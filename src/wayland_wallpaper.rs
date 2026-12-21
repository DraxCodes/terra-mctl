//! Native Linux Wayland (`wlr-layer-shell`) Live Wallpaper & Hyprland Auto-Pause Engine.
//!
//! Attaches directly to a single Wayland output's `zwlr_layer_shell_v1` `Background` (or `Bottom`)
//! layer with `exclusive_zone = -1`, `KeyboardInteractivity::None`, and an empty input region so
//! it sits cleanly behind Omarchy's bar, dock, notifications, and all windows without stealing focus.
//!
//! Performance architecture:
//! - True `calloop::timer::Timer` pacing at `--wallpaper-fps` (default 30 FPS) when visible.
//! - Zero-polling Hyprland IPC watcher (`$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket2.sock`
//!   + `.socket.sock`) that evaluates monitor visibility, window focus, fullscreen games, and DPMS.
//! - When paused (covered, focused window, fullscreen game, or DPMS off):
//!   * Frame timer is dropped completely (0 GPU submits, 0 wakeups, ~0.0% CPU).
//!   * Background telemetry feeds & WebSockets park on `feeds::set_feeds_paused(true)`.
//!   * GPU buffers & telemetry remain resident in memory for `<5 ms` instant resume via `calloop::ping`.
//! - When active:
//!   * SGP4 satellite propagation throttled to 10 Hz (camera uniforms still run at full target FPS).
//!   * Renderer entity/wind CPU rebuilds throttled to 10 Hz while GPU rotates smoothly every frame.
//!   * Passive `egui` pass skipped completely when `--no-hud` is set.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use calloop::ping::{make_ping, Ping};
use calloop::signals::{Signal, Signals};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopHandle, RegistrationToken};
use calloop_wayland_source::WaylandSource;
use chrono::Utc;
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
};
use serde::Deserialize;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::{
    delegate_compositor, delegate_layer, delegate_output, delegate_registry, registry_handlers,
};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_output, wl_surface};
use wayland_client::{Connection, Proxy, QueueHandle};

use crate::camera::PlanetCamera;
use crate::config::{AppConfig, HudMode, ProjectionMode, WallpaperLayer, WallpaperPauseMode};
use crate::feeds::satellite_tiles::request_satellite_tiles;
use crate::feeds::{
    request_bbox_metars, request_local_radar, request_regional_weather, request_regional_wind,
    request_vector_map_tiles, set_feeds_paused, spawn_feeds, SharedTelemetry, TelemetryState,
};
use crate::geo_data::GeoDataset;
use crate::hud;
use crate::quality::{negotiate_device_descriptor, AdapterCaps, RenderQuality, RuntimeHost};
use crate::renderer::PlanetRenderer;

/// Minimum seconds after startup before background feeds are allowed to park when launched paused,
/// ensuring the initial telemetry snapshot hydrates once so the very first reveal is fully populated.
const INITIAL_HYDRATION_GRACE_SECS: f32 = 6.0;

struct WaylandGpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    quality: RenderQuality,
    renderer: PlanetRenderer,
    egui_ctx: egui::Context,
    egui_renderer: egui_wgpu::Renderer,
}

struct WallpaperState {
    conn: Connection,
    registry_state: RegistryState,
    compositor_state: CompositorState,
    output_state: OutputState,
    layer_shell: LayerShell,
    layer_surface: Option<LayerSurface>,
    /// Keep empty input region alive for the lifetime of the surface.
    _input_region: Option<Region>,

    config: AppConfig,
    geo: Arc<GeoDataset>,
    telemetry: SharedTelemetry,
    camera: PlanetCamera,
    gpu: Option<WaylandGpuState>,

    logical_width: u32,
    logical_height: u32,
    scale_factor: i32,
    configured: bool,
    running: bool,

    started_at: Instant,
    last_frame: Instant,
    elapsed_sec: f32,
    fps_smooth: f32,
    last_sat_prop_sec: f32,
    last_tile_poll_sec: f32,
    frames_rendered: u64,
    hydration_refresh_done: bool,

    /// Shared pause flag driven by the Hyprland IPC watcher thread.
    paused_flag: Arc<AtomicBool>,
    /// Locally observed pause state to detect Paused <-> Active transitions.
    currently_paused: bool,
    /// Whether `feeds::set_feeds_paused(true)` has been asserted.
    feeds_parked: bool,
    /// Active calloop timer token (dropped completely when paused -> 0 wakeups).
    frame_timer_token: Option<RegistrationToken>,
    loop_handle: LoopHandle<'static, Self>,
}

impl WallpaperState {
    fn physical_size(&self) -> (u32, u32) {
        let scale = self.scale_factor.max(1) as u32;
        (
            self.logical_width.saturating_mul(scale).max(1),
            self.logical_height.saturating_mul(scale).max(1),
        )
    }

    fn frame_interval(&self) -> Duration {
        let fps = self
            .gpu
            .as_ref()
            .and_then(|g| g.quality.target_fps_cap)
            .or(self.config.quality_overrides.wallpaper_fps_cap)
            .unwrap_or(30)
            .clamp(10, 120);
        Duration::from_secs_f64(1.0 / fps as f64)
    }

    fn ensure_gpu_initialized(&mut self) {
        if self.gpu.is_some() || !self.configured {
            return;
        }
        let Some(ref layer_surface) = self.layer_surface else {
            return;
        };
        let (width, height) = self.physical_size();
        if width <= 1 || height <= 1 {
            return;
        }

        let display_ptr = self.conn.backend().display_ptr();
        let surface_ptr = layer_surface.wl_surface().id().as_ptr();
        let (Some(display_nn), Some(surface_nn)) = (
            NonNull::new(display_ptr.cast()),
            NonNull::new(surface_ptr.cast()),
        ) else {
            log::error!("Wayland display/surface pointer was null");
            self.running = false;
            return;
        };

        let raw_display_handle = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(display_nn));
        let raw_window_handle = RawWindowHandle::Wayland(WaylandWindowHandle::new(surface_nn));

        let (surface, adapter) = match init_wayland_wgpu_surface(
            raw_display_handle,
            raw_window_handle,
        ) {
            Ok(pair) => pair,
            Err(e) => {
                log::error!("Wayland wallpaper GPU init failed: {e}");
                self.running = false;
                return;
            }
        };

        let host = RuntimeHost::WallpaperNative;
        let adapter_caps = AdapterCaps::probe(&adapter);
        let device_desc = negotiate_device_descriptor(host, &adapter);
        let (device, queue) = match pollster::block_on(adapter.request_device(&device_desc, None)) {
            Ok(dq) => dq,
            Err(e) => {
                log::error!("Wayland wallpaper wgpu device request failed: {e}");
                self.running = false;
                return;
            }
        };

        let quality = RenderQuality::resolve(
            host,
            self.config.quality_preset,
            &adapter_caps,
            &self.config.quality_overrides,
            width,
            height,
        );
        log::info!(
            "Wallpaper GPU Ready: {} ({}, VRAM={:?} MiB) -> {} ({}x{} @{}fps, {}x MSAA, bloom={}, 3D bldgs={})",
            adapter_caps.name,
            adapter_caps.backend_label(),
            adapter_caps.dedicated_vram_mb,
            quality.resolved_tier.label(),
            width,
            height,
            quality.target_fps_cap.unwrap_or(30),
            quality.scene_sample_count,
            quality.multires_bloom,
            quality.buildings_3d,
        );

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|m| *m == wgpu::CompositeAlphaMode::Opaque)
            .unwrap_or(caps.alpha_modes[0]);
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            wgpu::PresentMode::AutoVsync
        };

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &surface_config);

        let mut renderer = PlanetRenderer::new(&device, format, width, height, &self.geo);
        renderer.apply_quality(&device, &quality);

        let egui_ctx = egui::Context::default();
        let egui_renderer = egui_wgpu::Renderer::new(&device, format, None, 1, false);

        self.camera.aspect = width as f64 / height.max(1) as f64;
        self.gpu = Some(WaylandGpuState {
            surface,
            device,
            queue,
            surface_config,
            quality,
            renderer,
            egui_ctx,
            egui_renderer,
        });
    }

    fn resize_gpu(&mut self) {
        let (width, height) = self.physical_size();
        if let Some(gpu) = self.gpu.as_mut() {
            if gpu.surface_config.width != width || gpu.surface_config.height != height {
                gpu.surface_config.width = width;
                gpu.surface_config.height = height;
                gpu.surface.configure(&gpu.device, &gpu.surface_config);
                gpu.renderer.resize(&gpu.device, width, height);
                self.camera.aspect = width as f64 / height.max(1) as f64;
            }
        }
    }

    fn arm_frame_timer(&mut self) {
        if self.frame_timer_token.is_some() {
            return;
        }
        let interval = self.frame_interval();
        let timer = Timer::from_duration(interval);
        match self.loop_handle.insert_source(timer, |_, _, state| {
            state.on_frame_tick()
        }) {
            Ok(token) => self.frame_timer_token = Some(token),
            Err(e) => log::warn!("Failed to arm wallpaper frame timer: {e}"),
        }
    }

    fn disarm_frame_timer(&mut self) {
        if let Some(token) = self.frame_timer_token.take() {
            self.loop_handle.remove(token);
        }
    }

    fn sync_pause_state(&mut self) {
        let want_paused = self.paused_flag.load(Ordering::Acquire);
        let grace_elapsed = self.started_at.elapsed().as_secs_f32() >= INITIAL_HYDRATION_GRACE_SECS;

        // Park background network/WebSocket feeds when paused (after initial boot hydration grace).
        let should_park_feeds = want_paused && grace_elapsed;
        if should_park_feeds != self.feeds_parked {
            set_feeds_paused(should_park_feeds);
            self.feeds_parked = should_park_feeds;
        }

        if want_paused && !self.currently_paused {
            self.currently_paused = true;
            // If we haven't rendered an initial frame yet, draw one so the surface isn't blank.
            if self.frames_rendered == 0 && self.gpu.is_some() {
                self.render_wallpaper_frame(false);
            }
            // If we're still within the startup hydration window, schedule one delayed refresh
            // right after initial live feeds arrive so the paused backdrop shows live telemetry.
            self.disarm_frame_timer();
            if !grace_elapsed && !self.hydration_refresh_done {
                let remaining = Duration::from_secs_f32(
                    (INITIAL_HYDRATION_GRACE_SECS - self.started_at.elapsed().as_secs_f32())
                        .clamp(0.5, INITIAL_HYDRATION_GRACE_SECS),
                );
                let timer = Timer::from_duration(remaining);
                if let Ok(token) = self.loop_handle.insert_source(timer, |_, _, state| {
                    state.frame_timer_token = None;
                    state.hydration_refresh_done = true;
                    if state.gpu.is_some() {
                        state.render_wallpaper_frame(true);
                    }
                    // Now park feeds if still paused after hydration refresh.
                    if state.paused_flag.load(Ordering::Acquire) {
                        set_feeds_paused(true);
                        state.feeds_parked = true;
                    }
                    TimeoutAction::Drop
                }) {
                    self.frame_timer_token = Some(token);
                }
            }
        } else if !want_paused && self.currently_paused {
            self.currently_paused = false;
            self.disarm_frame_timer();
            // Reset frame clock so resuming after hours paused never causes a camera jump!
            self.last_frame = Instant::now();
            if self.gpu.is_some() {
                self.render_wallpaper_frame(true);
                self.arm_frame_timer();
            }
        } else if !want_paused && self.gpu.is_some() && self.frame_timer_token.is_none() {
            self.arm_frame_timer();
        }
    }

    fn on_frame_tick(&mut self) -> TimeoutAction {
        if !self.running {
            self.frame_timer_token = None;
            return TimeoutAction::Drop;
        }
        let want_paused = self.paused_flag.load(Ordering::Acquire);
        if want_paused {
            self.currently_paused = true;
            self.frame_timer_token = None;
            if self.started_at.elapsed().as_secs_f32() >= INITIAL_HYDRATION_GRACE_SECS
                && !self.feeds_parked
            {
                set_feeds_paused(true);
                self.feeds_parked = true;
            }
            return TimeoutAction::Drop;
        }
        self.render_wallpaper_frame(false);
        TimeoutAction::ToDuration(self.frame_interval())
    }

    fn render_wallpaper_frame(&mut self, force_propagate: bool) {
        let now_inst = Instant::now();
        let raw_s = (now_inst - self.last_frame).as_secs_f32();
        self.last_frame = now_inst;
        let dt = raw_s.clamp(0.001, 0.1);
        self.elapsed_sec += dt;
        let inst_fps = 1.0 / raw_s.max(0.001);
        self.fps_smooth = self.fps_smooth * 0.9 + inst_fps * 0.1;

        let utc_now = Utc::now();
        let need_sat_prop = force_propagate
            || self.frames_rendered == 0
            || (self.elapsed_sec - self.last_sat_prop_sec).abs() >= 0.10;
        let propagate_sats = self.config.layers.satellites && need_sat_prop;

        let iss_track_pos = if let Ok(mut tele) = self.telemetry.lock() {
            tele.elapsed_sec = self.elapsed_sec;
            if self.config.layers.weather_radar {
                tele.step_radar_playback(dt);
            }
            if !tele.lightning.is_empty() {
                tele.prune_expired_lightning();
            }
            if propagate_sats || (tele.track_iss && need_sat_prop) {
                tele.propagate_satellites(utc_now);
                self.last_sat_prop_sec = self.elapsed_sec;
            }
            if tele.track_iss {
                tele.iss()
                    .filter(|s| s.valid)
                    .map(|s| (s.lat_deg, s.lon_deg))
            } else {
                None
            }
        } else {
            None
        };

        if let Some((lat, lon)) = iss_track_pos {
            self.camera.focus_on(lat, lon, None);
        }
        self.camera.update(
            dt,
            self.config.auto_rotate && iss_track_pos.is_none(),
            self.config.auto_rotate_speed,
        );

        // Lightweight periodic tile/detail polling (every 0.5s in wallpaper mode)
        if force_propagate
            || self.frames_rendered == 0
            || (self.elapsed_sec - self.last_tile_poll_sec).abs() >= 0.5
        {
            self.last_tile_poll_sec = self.elapsed_sec;
            let cam_alt_km = self.camera.altitude_km();
            let eff_ground_alt_km = self.camera.effective_ground_alt_km();
            let (focus_lat, focus_lon) = self.camera.focus_lat_lon();

            if self.config.layers.street_detail
                && self.config.map_style != crate::config::MapStyle::Satellite
                && eff_ground_alt_km < 1_450.0
            {
                request_vector_map_tiles(
                    self.telemetry.clone(),
                    focus_lat,
                    focus_lon,
                    eff_ground_alt_km,
                    self.camera.aspect,
                    0.0,
                    0.0,
                    self.config.relay_url.clone(),
                );
            }
            if self.config.map_style.uses_satellite() {
                request_satellite_tiles(
                    self.telemetry.clone(),
                    focus_lat,
                    focus_lon,
                    eff_ground_alt_km,
                    self.camera.aspect,
                    None,
                    self.config.relay_url.clone(),
                    self.config.satellite_highres_esri,
                );
            }
            if self.config.layers.weather_radar && cam_alt_km < 3_000.0 {
                request_local_radar(self.telemetry.clone(), focus_lat, focus_lon, cam_alt_km);
            }
            if self.config.layers.weather_wind && cam_alt_km < 2_500.0 {
                request_regional_wind(self.telemetry.clone(), focus_lat, focus_lon, cam_alt_km);
            }
            if (self.config.layers.weather_stations || self.config.layers.weather_badges)
                && cam_alt_km < 3_500.0
            {
                request_bbox_metars(self.telemetry.clone(), focus_lat, focus_lon, cam_alt_km);
            }
            if self.config.layers.weather_badges && cam_alt_km <= 7_500.0 {
                request_regional_weather(
                    self.telemetry.clone(),
                    focus_lat,
                    focus_lon,
                    cam_alt_km,
                    self.config.relay_url.clone(),
                );
            }
        }

        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };

        let frame = match gpu.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                gpu.surface.configure(&gpu.device, &gpu.surface_config);
                return;
            }
            Err(e) => {
                log::warn!("Wallpaper surface acquire error: {e:?}");
                return;
            }
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let vw = gpu.surface_config.width as f32;
        let vh = gpu.surface_config.height as f32;
        let ppp = self.scale_factor.max(1) as f32;
        self.camera.aspect = (vw / vh.max(1.0)) as f64;

        if let Ok(mut tele) = self.telemetry.lock() {
            gpu.renderer
                .upload_satellite_tiles(&gpu.queue, &mut tele.sat_tiles);
            gpu.renderer.prepare_frame(
                &gpu.device,
                &gpu.queue,
                &self.camera,
                &self.config,
                &tele,
                &self.geo,
                self.elapsed_sec,
            );
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("WallpaperFrameEncoder"),
            });

        gpu.renderer.render(&mut encoder, &view, &self.config);

        // Passive HUD pass (clean map callouts + subtle UTC clock badge + attribution).
        // Completely skipped when `--no-hud` is set for zero egui CPU/GPU overhead!
        let mut free_textures = Vec::new();
        if self.config.show_hud {
            let screen_rect = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(vw / ppp, vh / ppp),
            );
            let raw_input = egui::RawInput {
                screen_rect: Some(screen_rect),
                viewports: std::iter::once((
                    egui::ViewportId::ROOT,
                    egui::ViewportInfo {
                        native_pixels_per_point: Some(ppp),
                        ..Default::default()
                    },
                ))
                .collect(),
                time: Some(self.elapsed_sec as f64),
                ..Default::default()
            };

            let full_output = gpu.egui_ctx.run(raw_input, |ctx| {
                if let Ok(mut tele) = self.telemetry.lock() {
                    let _ = hud::draw_hud(
                        ctx,
                        &mut self.config,
                        &self.camera,
                        &mut tele,
                        &self.geo,
                        self.fps_smooth,
                        vw,
                        vh,
                    );
                }
            });

            let tris = gpu
                .egui_ctx
                .tessellate(full_output.shapes, full_output.pixels_per_point);
            for (id, delta) in &full_output.textures_delta.set {
                gpu.egui_renderer
                    .update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
            let screen_descriptor = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [gpu.surface_config.width, gpu.surface_config.height],
                pixels_per_point: full_output.pixels_per_point,
            };
            gpu.egui_renderer.update_buffers(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &tris,
                &screen_descriptor,
            );
            {
                let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("WallpaperEguiPass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                gpu.egui_renderer.render(
                    &mut rpass.forget_lifetime(),
                    &tris,
                    &screen_descriptor,
                );
            }
            free_textures = full_output.textures_delta.free;
        }

        gpu.queue.submit(Some(encoder.finish()));
        for id in &free_textures {
            gpu.egui_renderer.free_texture(id);
        }

        frame.present();
        let _ = self.conn.flush();
        self.frames_rendered = self.frames_rendered.saturating_add(1);
    }
}

impl CompositorHandler for WallpaperState {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        let new_factor = new_factor.max(1);
        if new_factor != self.scale_factor {
            self.scale_factor = new_factor;
            surface.set_buffer_scale(new_factor);
            self.resize_gpu();
            if self.gpu.is_some() {
                self.render_wallpaper_frame(false);
            }
        }
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for WallpaperState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for WallpaperState {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        log::info!("Wayland layer surface closed by compositor; exiting wallpaper cleanly");
        self.running = false;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let (w, h) = configure.new_size;
        if w > 0 && h > 0 {
            self.logical_width = w;
            self.logical_height = h;
        }
        self.configured = true;
        layer.wl_surface().set_buffer_scale(self.scale_factor.max(1));

        if self.gpu.is_none() {
            self.ensure_gpu_initialized();
        } else {
            self.resize_gpu();
        }

        if self.gpu.is_some() {
            self.render_wallpaper_frame(true);
            self.sync_pause_state();
        }
    }
}

impl ProvidesRegistryState for WallpaperState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

delegate_compositor!(WallpaperState);
delegate_output!(WallpaperState);
delegate_layer!(WallpaperState);
delegate_registry!(WallpaperState);

/// Probe Vulkan first on Linux (avoiding unused Mesa EGL/GLES initialization & RAM overhead),
/// falling back to `VULKAN | GL` only if `WGPU_BACKEND` is explicitly set or no Vulkan adapter exists.
fn init_wayland_wgpu_surface(
    raw_display_handle: RawDisplayHandle,
    raw_window_handle: RawWindowHandle,
) -> Result<(wgpu::Surface<'static>, wgpu::Adapter), String> {
    let explicit = wgpu::Backends::from_env();
    let candidates: &[wgpu::Backends] = if let Some(b) = explicit {
        &[b][..]
    } else {
        &[wgpu::Backends::VULKAN, wgpu::Backends::VULKAN | wgpu::Backends::GL]
    };

    for &backends in candidates {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle,
            raw_window_handle,
        };
        let Ok(surface) = (unsafe { instance.create_surface_unsafe(target) }) else {
            continue;
        };
        if let Some(adapter) = pollster::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            },
        )) {
            return Ok((surface, adapter));
        }
    }
    Err("No compatible Vulkan/GL GPU adapter found for Wayland layer surface".into())
}

/// Select the target Wayland output:
/// - If `--monitor <NAME>` was requested, match by case-insensitive connector name (e.g. `DP-1`).
/// - Otherwise prefer the largest landscape monitor (e.g. 2560x1440 primary over a vertical side screen).
fn select_target_output(
    output_state: &OutputState,
    requested: Option<&str>,
) -> Option<(wl_output::WlOutput, String, u32, u32, i32)> {
    let mut candidates: Vec<(wl_output::WlOutput, String, u32, u32, i32)> = Vec::new();
    for out in output_state.outputs() {
        let Some(info) = output_state.info(&out) else {
            continue;
        };
        let name = info.name.clone().unwrap_or_else(|| format!("output-{}", info.id));
        let (w, h) = info
            .logical_size
            .map(|(w, h)| (w.max(1) as u32, h.max(1) as u32))
            .or_else(|| {
                info.modes
                    .iter()
                    .find(|m| m.current)
                    .or_else(|| info.modes.first())
                    .map(|m| (m.dimensions.0.max(1) as u32, m.dimensions.1.max(1) as u32))
            })
            .unwrap_or((1920, 1080));
        let scale = info.scale_factor.max(1);
        candidates.push((out, name, w, h, scale));
    }

    if let Some(req) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(found) = candidates
            .iter()
            .find(|(_, name, _, _, _)| name.eq_ignore_ascii_case(req))
        {
            return Some(found.clone());
        }
        let avail: Vec<&str> = candidates.iter().map(|(_, n, _, _, _)| n.as_str()).collect();
        log::warn!(
            "Requested monitor '{}' not found (available: {:?}); falling back to primary landscape monitor",
            req,
            avail
        );
    }

    // Prefer largest landscape output (w >= h), then largest overall.
    candidates
        .into_iter()
        .max_by_key(|(_, _, w, h, _)| {
            let landscape = u64::from(*w >= *h);
            let area = (*w as u64) * (*h as u64);
            (landscape, area)
        })
}

/// Launch TERRA-MCTL as a native Linux Wayland `wlr-layer-shell` live wallpaper.
pub fn run_wayland_wallpaper(mut config: AppConfig) -> Result<(), String> {
    config.wallpaper_mode = true;
    config.hud_mode = HudMode::Passive;

    let conn = Connection::connect_to_env()
        .map_err(|e| format!("Wayland connection failed: {e}"))?;
    let (globals, mut event_queue) = registry_queue_init::<WallpaperState>(&conn)
        .map_err(|e| format!("Wayland registry init failed: {e}"))?;
    let qh = event_queue.handle();

    let registry_state = RegistryState::new(&globals);
    let compositor_state = CompositorState::bind(&globals, &qh)
        .map_err(|e| format!("wl_compositor unavailable: {e}"))?;
    let output_state = OutputState::new(&globals, &qh);
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|e| format!("zwlr_layer_shell_v1 unavailable on this compositor: {e}"))?;

    let mut event_loop: EventLoop<WallpaperState> =
        EventLoop::try_new().map_err(|e| format!("calloop init failed: {e}"))?;
    let loop_handle = event_loop.handle();

    let geo = Arc::new(GeoDataset::build_embedded());
    let mut init_tele = TelemetryState::new();
    init_tele.selected = None; // Clean passive desktop backdrop
    let telemetry: SharedTelemetry = Arc::new(Mutex::new(init_tele));

    let mut camera = PlanetCamera::new(
        config.initial_lat_deg,
        config.initial_lon_deg,
        config.initial_altitude_km,
        16.0 / 9.0,
    );
    camera.target_tilt_deg = config.initial_tilt_deg.clamp(0.0, 55.0);
    camera.tilt_deg = camera.target_tilt_deg;
    camera.target_morph = match config.projection {
        ProjectionMode::Globe3D => 0.0,
        ProjectionMode::FlatMctl => 1.0,
    };
    camera.morph = camera.target_morph;

    let paused_flag = Arc::new(AtomicBool::new(false));

    let mut state = WallpaperState {
        conn: conn.clone(),
        registry_state,
        compositor_state,
        output_state,
        layer_shell,
        layer_surface: None,
        _input_region: None,
        config: config.clone(),
        geo,
        telemetry: telemetry.clone(),
        camera,
        gpu: None,
        logical_width: 1920,
        logical_height: 1080,
        scale_factor: 1,
        configured: false,
        running: true,
        started_at: Instant::now(),
        last_frame: Instant::now(),
        elapsed_sec: 0.0,
        fps_smooth: config
            .quality_overrides
            .wallpaper_fps_cap
            .unwrap_or(30) as f32,
        last_sat_prop_sec: -999.0,
        last_tile_poll_sec: -999.0,
        frames_rendered: 0,
        hydration_refresh_done: false,
        paused_flag: paused_flag.clone(),
        currently_paused: false,
        feeds_parked: false,
        frame_timer_token: None,
        loop_handle: loop_handle.clone(),
    };

    // Initial roundtrips so wl_output globals and their names/modes are fully populated.
    event_queue
        .roundtrip(&mut state)
        .map_err(|e| format!("Wayland initial roundtrip 1 failed: {e}"))?;
    event_queue
        .roundtrip(&mut state)
        .map_err(|e| format!("Wayland initial roundtrip 2 failed: {e}"))?;

    let selected = select_target_output(
        &state.output_state,
        state.config.wallpaper_monitor.as_deref(),
    );
    let (target_output, target_name) = if let Some((out, name, w, h, scale)) = selected {
        state.logical_width = w;
        state.logical_height = h;
        state.scale_factor = scale;
        log::info!(
            "Wayland wallpaper attached to monitor '{}' ({}x{}, scale={})",
            name,
            w,
            h,
            scale
        );
        (Some(out), name)
    } else {
        log::info!("Wayland wallpaper attached to compositor default output");
        (None, String::new())
    };

    let wl_surface = state.compositor_state.create_surface(&qh);
    // Empty input region -> mouse clicks and scrolls pass straight through to the compositor.
    let empty_region = Region::new(&state.compositor_state)
        .map_err(|e| format!("create empty wl_region failed: {e}"))?;
    wl_surface.set_input_region(Some(empty_region.wl_region()));

    let sctk_layer = match state.config.wallpaper_layer {
        WallpaperLayer::Background => Layer::Background,
        WallpaperLayer::Bottom => Layer::Bottom,
    };
    let layer_surface = state.layer_shell.create_layer_surface(
        &qh,
        wl_surface,
        sctk_layer,
        Some("terra-mctl-wallpaper"),
        target_output.as_ref(),
    );
    layer_surface.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
    layer_surface.set_exclusive_zone(-1);
    layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
    layer_surface.set_size(0, 0);
    layer_surface.commit();

    state.layer_surface = Some(layer_surface);
    state._input_region = Some(empty_region);

    // Start live background telemetry feeds (automatically pauseable via `feeds::set_feeds_paused`).
    spawn_feeds(telemetry, &state.config);

    // Wire Wayland event queue into calloop.
    WaylandSource::new(conn.clone(), event_queue)
        .insert(loop_handle.clone())
        .map_err(|e| format!("WaylandSource insert failed: {e}"))?;

    // Wire SIGTERM / SIGINT for clean shutdown.
    if let Ok(signals) = Signals::new(&[Signal::SIGTERM, Signal::SIGINT]) {
        let _ = loop_handle.insert_source(signals, |sig, _, st| {
            log::info!("Received {:?}; shutting down TERRA-MCTL wallpaper cleanly", sig.signal());
            st.running = false;
        });
    }

    // Wire instant wake ping + Hyprland real-time IPC visibility watcher.
    let (wake_ping, ping_source) =
        make_ping().map_err(|e| format!("calloop make_ping failed: {e}"))?;
    loop_handle
        .insert_source(ping_source, |_, _, st| {
            st.sync_pause_state();
        })
        .map_err(|e| format!("ping_source insert failed: {e}"))?;

    spawn_hyprland_pause_watcher(
        state.config.wallpaper_pause,
        target_name,
        paused_flag,
        wake_ping,
    );

    // Run until compositor closes layer surface or SIGTERM/SIGINT arrives.
    while state.running {
        if let Err(e) = event_loop.dispatch(None, &mut state) {
            log::error!("Wayland wallpaper event loop error: {e}");
            break;
        }
    }

    // Clean teardown: unpause feeds, drop wgpu::Surface BEFORE LayerSurface & Wayland Connection!
    set_feeds_paused(false);
    state.disarm_frame_timer();
    state.gpu = None;
    state.layer_surface = None;
    let _ = state.conn.flush();
    Ok(())
}

// ---------------------------------------------------------------------------
// Hyprland Native Unix Socket Auto-Pause Watcher (0% Idle CPU, Zero Subprocesses)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
struct HyprWorkspaceRef {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct HyprMonitor {
    name: String,
    #[serde(rename = "activeWorkspace", default)]
    active_workspace: HyprWorkspaceRef,
    #[serde(rename = "specialWorkspace", default)]
    special_workspace: HyprWorkspaceRef,
    #[serde(rename = "dpmsStatus", default = "default_true")]
    dpms_status: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct HyprClient {
    #[serde(default)]
    workspace: HyprWorkspaceRef,
    #[serde(default)]
    mapped: bool,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    fullscreen: i64,
    #[serde(rename = "fullscreenClient", default)]
    fullscreen_client: i64,
}

#[derive(Debug, Deserialize, Default)]
struct HyprActiveWindow {
    #[serde(default)]
    address: String,
    #[serde(default)]
    class: String,
}

fn hyprland_socket_paths() -> Option<(PathBuf, PathBuf)> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    if sig.trim().is_empty() {
        return None;
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let base = runtime.join("hypr").join(sig);
    let req = base.join(".socket.sock");
    let evt = base.join(".socket2.sock");
    if req.exists() && evt.exists() {
        Some((req, evt))
    } else {
        None
    }
}

fn query_hyprland_raw(sock_path: &Path, command: &str) -> Option<String> {
    let mut stream = UnixStream::connect(sock_path).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    stream.write_all(command.as_bytes()).ok()?;
    let mut out = String::new();
    stream.read_to_string(&mut out).ok()?;
    Some(out)
}

fn is_relevant_hyprland_event(line: &str) -> bool {
    let event = line.split(">>").next().unwrap_or("");
    matches!(
        event,
        "workspace"
            | "workspacev2"
            | "focusedmon"
            | "focusedmonv2"
            | "activespecial"
            | "activespecialv2"
            | "openwindow"
            | "closewindow"
            | "movewindow"
            | "movewindowv2"
            | "changefloatingmode"
            | "fullscreen"
            | "pin"
            | "minimized"
            | "activewindow"
            | "activewindowv2"
            | "dpms"
            | "monitoradded"
            | "monitorremoved"
            | "monitoraddedv2"
            | "monitorremovedv2"
    )
}

/// Pure, unit-tested visibility & pause evaluator for Hyprland state snapshots.
fn evaluate_hyprland_pause(
    mode: WallpaperPauseMode,
    target_monitor: &str,
    monitors: &[HyprMonitor],
    clients: &[HyprClient],
    active_window: Option<&HyprActiveWindow>,
) -> (bool, &'static str) {
    let target_mon = if !target_monitor.is_empty() {
        monitors
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(target_monitor))
            .or_else(|| monitors.first())
    } else {
        monitors.first()
    };

    // Always pause when the target display is powered off via DPMS.
    if let Some(mon) = target_mon {
        if !mon.dpms_status {
            return (true, "dpms-off");
        }
    }

    if mode == WallpaperPauseMode::Never {
        return (false, "pause-never");
    }

    // Any fullscreen window/game on ANY monitor pauses the wallpaper so zero GPU bandwidth is stolen.
    let any_fullscreen = clients
        .iter()
        .any(|c| c.mapped && !c.hidden && (c.fullscreen != 0 || c.fullscreen_client != 0));
    if any_fullscreen {
        return (true, "fullscreen-app");
    }

    if mode == WallpaperPauseMode::Fullscreen {
        return (false, "no-fullscreen");
    }

    if mode == WallpaperPauseMode::Focus {
        let focused = active_window.is_some_and(|w| !w.address.is_empty() || !w.class.is_empty());
        return if focused {
            (true, "window-focused")
        } else {
            (false, "desktop-focused")
        };
    }

    // `WallpaperPauseMode::Auto`: pause when target monitor's active workspace (or active special
    // workspace) has any visible mapped window; resume instantly when desktop is clear.
    if let Some(mon) = target_mon {
        let active_ws_id = mon.active_workspace.id;
        let special_ws_id = mon.special_workspace.id;
        let special_ws_name = mon.special_workspace.name.as_str();

        let monitor_has_window = clients.iter().any(|c| {
            if !c.mapped || c.hidden {
                return false;
            }
            if c.workspace.id == active_ws_id {
                return true;
            }
            if special_ws_id != 0 && c.workspace.id == special_ws_id {
                return true;
            }
            if !special_ws_name.is_empty() && c.workspace.name == special_ws_name {
                return true;
            }
            false
        });

        if monitor_has_window {
            return (true, "monitor-covered");
        }
    }

    (false, "desktop-visible")
}

fn spawn_hyprland_pause_watcher(
    mode: WallpaperPauseMode,
    target_monitor: String,
    paused_flag: Arc<AtomicBool>,
    wake_ping: Ping,
) {
    let Some((req_sock, evt_sock)) = hyprland_socket_paths() else {
        log::info!(
            "Hyprland IPC sockets not detected; wallpaper auto-pause inactive (running continuously)"
        );
        return;
    };

    log::info!(
        "Hyprland real-time auto-pause active (policy={}, monitor='{}')",
        mode.label(),
        if target_monitor.is_empty() {
            "primary"
        } else {
            target_monitor.as_str()
        }
    );

    let _ = std::thread::Builder::new()
        .name("terra-hypr-watch".into())
        .spawn(move || {
            let mut last_state: Option<(bool, &'static str)> = None;

            let evaluate_and_apply = |last: &mut Option<(bool, &'static str)>| {
                let monitors: Vec<HyprMonitor> = query_hyprland_raw(&req_sock, "j/monitors")
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();
                let clients: Vec<HyprClient> = query_hyprland_raw(&req_sock, "j/clients")
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();
                let active_win: Option<HyprActiveWindow> = if mode == WallpaperPauseMode::Focus {
                    query_hyprland_raw(&req_sock, "j/activewindow")
                        .and_then(|s| serde_json::from_str(&s).ok())
                } else {
                    None
                };

                let (paused, reason) = evaluate_hyprland_pause(
                    mode,
                    &target_monitor,
                    &monitors,
                    &clients,
                    active_win.as_ref(),
                );
                if *last != Some((paused, reason)) {
                    let changed_pause = last.map(|(p, _)| p) != Some(paused);
                    *last = Some((paused, reason));
                    if changed_pause {
                        paused_flag.store(paused, Ordering::Release);
                        wake_ping.ping();
                        log::info!(
                            "Wallpaper state -> {} ({})",
                            if paused { "PAUSED" } else { "ACTIVE" },
                            reason
                        );
                    }
                }
            };

            // Evaluate immediately at startup so we start in the exact right state.
            evaluate_and_apply(&mut last_state);

            // Subscribe to Hyprland `.socket2.sock` event stream (blocking read -> 0% idle CPU).
            loop {
                match UnixStream::connect(&evt_sock) {
                    Ok(stream) => {
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        loop {
                            line.clear();
                            match reader.read_line(&mut line) {
                                Ok(0) => break, // EOF / compositor reloaded
                                Ok(_) => {
                                    if is_relevant_hyprland_event(&line) {
                                        evaluate_and_apply(&mut last_state);
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                    }
                    Err(_) => {
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_mon(name: &str, active_ws: i64, special_ws: i64, dpms: bool) -> HyprMonitor {
        HyprMonitor {
            name: name.to_string(),
            active_workspace: HyprWorkspaceRef {
                id: active_ws,
                name: active_ws.to_string(),
            },
            special_workspace: HyprWorkspaceRef {
                id: special_ws,
                name: if special_ws != 0 {
                    "special:magic".to_string()
                } else {
                    String::new()
                },
            },
            dpms_status: dpms,
        }
    }

    fn mk_client(ws: i64, mapped: bool, hidden: bool, fullscreen: i64) -> HyprClient {
        HyprClient {
            workspace: HyprWorkspaceRef {
                id: ws,
                name: ws.to_string(),
            },
            mapped,
            hidden,
            fullscreen,
            fullscreen_client: 0,
        }
    }

    #[test]
    fn auto_mode_pauses_when_target_monitor_covered_and_resumes_when_clear() {
        let monitors = vec![mk_mon("DP-1", 2, 0, true), mk_mon("DP-2", 11, 0, true)];

        // Window only on DP-2 (ws 11), DP-1 (ws 2) is clear -> ACTIVE!
        let clients_other = vec![mk_client(11, true, false, 0)];
        assert_eq!(
            evaluate_hyprland_pause(WallpaperPauseMode::Auto, "DP-1", &monitors, &clients_other, None),
            (false, "desktop-visible")
        );

        // Window on DP-1 (ws 2) -> PAUSED!
        let clients_same = vec![mk_client(2, true, false, 0), mk_client(11, true, false, 0)];
        assert_eq!(
            evaluate_hyprland_pause(WallpaperPauseMode::Auto, "DP-1", &monitors, &clients_same, None),
            (true, "monitor-covered")
        );

        // Hidden/unmapped window on DP-1 -> ACTIVE!
        let clients_hidden = vec![mk_client(2, true, true, 0), mk_client(2, false, false, 0)];
        assert_eq!(
            evaluate_hyprland_pause(WallpaperPauseMode::Auto, "DP-1", &monitors, &clients_hidden, None),
            (false, "desktop-visible")
        );
    }

    #[test]
    fn fullscreen_game_on_any_monitor_pauses_wallpaper() {
        let monitors = vec![mk_mon("DP-1", 2, 0, true), mk_mon("DP-2", 11, 0, true)];
        let clients = vec![mk_client(11, true, false, 2)]; // fullscreen on DP-2
        assert_eq!(
            evaluate_hyprland_pause(WallpaperPauseMode::Auto, "DP-1", &monitors, &clients, None),
            (true, "fullscreen-app")
        );
        assert_eq!(
            evaluate_hyprland_pause(WallpaperPauseMode::Fullscreen, "DP-1", &monitors, &clients, None),
            (true, "fullscreen-app")
        );
    }

    #[test]
    fn focus_mode_pauses_whenever_any_window_is_focused() {
        let monitors = vec![mk_mon("DP-1", 2, 0, true)];
        let clients = vec![mk_client(11, true, false, 0)];
        let focused = HyprActiveWindow {
            address: "0x1234".into(),
            class: "foot".into(),
        };
        let empty = HyprActiveWindow::default();
        assert_eq!(
            evaluate_hyprland_pause(WallpaperPauseMode::Focus, "DP-1", &monitors, &clients, Some(&focused)),
            (true, "window-focused")
        );
        assert_eq!(
            evaluate_hyprland_pause(WallpaperPauseMode::Focus, "DP-1", &monitors, &clients, Some(&empty)),
            (false, "desktop-focused")
        );
    }

    #[test]
    fn dpms_off_pauses_even_in_never_mode() {
        let monitors = vec![mk_mon("DP-1", 2, 0, false)];
        assert_eq!(
            evaluate_hyprland_pause(WallpaperPauseMode::Never, "DP-1", &monitors, &[], None),
            (true, "dpms-off")
        );
    }

    #[test]
    fn special_workspace_overlay_pauses_auto_mode() {
        let monitors = vec![mk_mon("DP-1", 2, -98, true)];
        let clients = vec![mk_client(-98, true, false, 0)];
        assert_eq!(
            evaluate_hyprland_pause(WallpaperPauseMode::Auto, "DP-1", &monitors, &clients, None),
            (true, "monitor-covered")
        );
    }
}
