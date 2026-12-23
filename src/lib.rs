//! TERRA-MCTL — 1:1 WGS-84 Real-Time Planetary & Oceanic Observatory
//! Runs natively on Desktop (Windows DX12 / macOS Metal / Linux Vulkan + Windows WorkerW wallpaper),
//! in Web Browsers (WASM + WebGPU/WebGL2), and natively in Wallpaper Engine.

pub mod camera;
pub mod config;
pub mod dossier;
pub mod feeds;
pub mod geo_data;
pub mod geodesy;
pub mod hud;
pub mod hud_history;
pub mod nadir_view;
pub mod quality;
pub mod renderer;
pub mod wallpaper;
#[cfg(target_os = "linux")]
pub mod wayland_wallpaper;
pub mod wireframe;
pub mod worldcam;
mod cam_agencies;
mod cam_extra;
mod cam_pacific;
mod cam_client;
mod cam_links;
#[cfg(not(target_arch = "wasm32"))]
mod cam_optional;
mod cam_ui;
mod cam_video;

use std::sync::Arc;

use chrono::Utc;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowAttributes, WindowId};

use crate::camera::{CameraViewMode, PlanetCamera};
use crate::config::{AppConfig, HudMode, ProjectionMode, StyleTheme};
use crate::quality::{
    negotiate_device_descriptor, AdapterCaps, FrameDiagnostics, QualityOverrides, QualityPreset,
    RenderQuality, RuntimeHost,
};
use crate::wireframe::classify_aircraft_wireframe;
use crate::wireframe::solid_aircraft::get_solid_aircraft;
use crate::feeds::events::DisasterKind;
use crate::feeds::satellite_tiles::request_satellite_tiles;
use crate::feeds::satellites::ISS_NORAD_ID;
use crate::feeds::ships::ShipCategory;
use crate::feeds::{
    request_aggregated_weather, request_aircraft_enrichment, request_bbox_metars,
    request_local_radar, request_news_article_body,
    request_regional_weather, request_regional_wind, request_street_labels,
    request_vector_map_tiles, request_viewport_aircraft, spawn_feeds, SelectedTarget,
    SharedTelemetry, TelemetryState, WeatherTargetSlot,
};
use crate::geo_data::GeoDataset;
use crate::geodesy::{dead_reckon, geodetic_to_flat_vec2, geodetic_to_world_vec3};
use crate::renderer::{
    aircraft_visual_alt_m, distance_to_aircraft_silhouette, map_screen_click_to_scene,
    PickFrameSnapshot, PlanetRenderer,
};
use crate::wallpaper::take_wallpaper_updates;

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

struct GpuState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    adapter_caps: AdapterCaps,
    quality: RenderQuality,
    renderer: PlanetRenderer,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
}

struct TerraApp {
    config: AppConfig,
    geo: Arc<GeoDataset>,
    telemetry: SharedTelemetry,
    camera: PlanetCamera,
    gpu: Option<GpuState>,
    diagnostics: FrameDiagnostics,
    paused_by_host: bool,
    dragging: bool,
    press_dragging: bool,
    press_cursor: Option<(f64, f64)>,
    press_snapshot: Option<PickFrameSnapshot>,
    last_cursor: Option<(f64, f64)>,
    elapsed_sec: f32,
    fps_smooth: f32,
    /// Camera-settle debounce state prevents firing throwaway zoom/pan API calls mid-scroll
    last_focus_lat: f64,
    last_focus_lon: f64,
    last_focus_alt: f64,
    cam_settled_sec: f32,
    /// Continuous pan velocity & light throttle for live zero-wait vector tile streaming
    prev_vtile_lat: f64,
    prev_vtile_lon: f64,
    pan_vel_lat: f64,
    pan_vel_lon: f64,
    vtile_poll_accum: f32,
    #[cfg(not(target_arch = "wasm32"))]
    last_frame: Instant,
    #[cfg(target_arch = "wasm32")]
    last_frame_ms: f64,
}

impl TerraApp {
    fn new(config: AppConfig) -> Self {
        let geo = Arc::new(GeoDataset::build_embedded());
        let mut init_tele = TelemetryState::new();
        if !config.layers.satellites {
            init_tele.selected = None;
        }
        let telemetry = Arc::new(std::sync::Mutex::new(init_tele));
        spawn_feeds(telemetry.clone(), &config);

        let mut camera = PlanetCamera::new(
            config.initial_lat_deg,
            config.initial_lon_deg,
            config.initial_altitude_km,
            16.0 / 9.0,
        );
        camera.set_projection(config.projection);
        if config.projection == ProjectionMode::FlatMctl {
            camera.morph = 1.0;
        }

        let init_lat = config.initial_lat_deg;
        let init_lon = config.initial_lon_deg;
        let init_alt = config.initial_altitude_km;
        Self {
            config,
            geo,
            telemetry,
            camera,
            gpu: None,
            diagnostics: FrameDiagnostics::default(),
            paused_by_host: false,
            dragging: false,
            press_dragging: false,
            press_cursor: None,
            press_snapshot: None,
            last_cursor: None,
            elapsed_sec: 0.0,
            fps_smooth: 60.0,
            last_focus_lat: init_lat,
            last_focus_lon: init_lon,
            last_focus_alt: init_alt,
            cam_settled_sec: 1.0,
            prev_vtile_lat: init_lat,
            prev_vtile_lon: init_lon,
            pan_vel_lat: 0.0,
            pan_vel_lon: 0.0,
            vtile_poll_accum: 1.0,
            #[cfg(not(target_arch = "wasm32"))]
            last_frame: Instant::now(),
            #[cfg(target_arch = "wasm32")]
            last_frame_ms: web_now_ms(),
        }
    }

    fn apply_wallpaper_bridge_updates(&mut self) {
        let upd = take_wallpaper_updates();
        if upd.is_empty() {
            return;
        }
        if let Some(theme) = upd.pending_theme {
            self.set_theme(theme);
        }
        if let Some(proj) = upd.pending_projection {
            self.config.projection = proj;
            self.camera.set_projection(proj);
        }
        if let Some(preset) = upd.pending_preset {
            self.config.layers.apply_preset(preset);
            self.config.active_preset = Some(preset);
        }
        if let Some(ar) = upd.pending_auto_rotate {
            self.config.auto_rotate = ar;
        }
        if let Some(crt) = upd.pending_crt_intensity {
            self.config.crt_intensity = crt;
        }
        if let Some(bloom) = upd.pending_bloom {
            self.config.bloom_strength = bloom;
        }
        if let Some(hud) = upd.pending_show_hud {
            self.config.show_hud = hud;
        }
        if let Some(wm) = upd.pending_wallpaper_mode {
            self.config.wallpaper_mode = wm;
            self.config.hud_mode = if wm {
                HudMode::Passive
            } else {
                HudMode::Interactive
            };
        }
        if let Some(fps) = upd.pending_fps_limit {
            self.config.quality_overrides.wallpaper_fps_cap = Some(fps);
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.quality.target_fps_cap = Some(fps);
            }
        }
        if let Some(paused) = upd.pending_paused {
            self.paused_by_host = paused;
        }
        if let Some(layers) = upd.pending_layers {
            for (name, enabled) in layers {
                if name == "world_cams" {
                    self.config.world_cams = enabled;
                } else {
                    self.config.layers.set_by_name(&name, enabled);
                }
            }
        }
        let mut restart_feeds = false;
        let mut update_opt = |slot: &mut Option<String>, incoming: Option<String>| {
            if let Some(raw) = incoming {
                let next = if raw.is_empty() { None } else { Some(raw) };
                if *slot != next {
                    *slot = next;
                    restart_feeds = true;
                }
            }
        };
        update_opt(&mut self.config.openweather_api_key, upd.pending_openweather_key);
        update_opt(&mut self.config.aisstream_api_key, upd.pending_ais_key);
        update_opt(&mut self.config.openwaters_api_key, upd.pending_openwaters_key);
        update_opt(&mut self.config.nasa_firms_key, upd.pending_nasa_firms_key);
        update_opt(&mut self.config.acled_api_key, upd.pending_acled_key);
        update_opt(&mut self.config.acled_email, upd.pending_acled_email);
        update_opt(&mut self.config.argovis_api_key, upd.pending_argovis_key);
        update_opt(&mut self.config.relay_url, upd.pending_relay_url);
        if restart_feeds {
            self.config.save_persisted();
            spawn_feeds(self.telemetry.clone(), &self.config);
        }
    }

    fn set_theme(&mut self, theme: StyleTheme) {
        self.config.theme = theme;
    }

    fn fly_to_target(&mut self, target: &SelectedTarget) {
        let now = Utc::now();
        let Ok(tele) = self.telemetry.lock() else {
            return;
        };
        match target {
            SelectedTarget::Satellite(id) => {
                if let Some(sat) = tele.find_satellite(*id).filter(|s| s.valid) {
                    self.camera.fly_to(sat.lat_deg, sat.lon_deg, sat.alt_km, 8_500.0);
                }
            }
            SelectedTarget::Aircraft(icao) => {
                if let Some(ac) = tele.aircraft.iter().find(|a| a.icao24 == *icao) {
                    let (lat, lon, alt_m) = ac.current_position(now);
                    self.camera.fly_to(lat, lon, alt_m / 1000.0, 2_800.0);
                }
            }
            SelectedTarget::Ship(mmsi) => {
                if let Some(s) = tele.ships.get(mmsi) {
                    let (lat, lon) = s.current_position(now);
                    self.camera.fly_to(lat, lon, 0.0, 2_200.0);
                }
            }
            SelectedTarget::Station(idx) => {
                if let Some(st) = self.geo.landing_stations.get(*idx) {
                    self.camera.fly_to(st.lat, st.lon, 0.0, 3_600.0);
                }
            }
            SelectedTarget::SubmarineCable(idx) => {
                if let Some(c) = self.geo.cables.get(*idx) {
                    self.camera.fly_to(c.anchor_lat, c.anchor_lon, 0.0, 5_200.0);
                }
            }
            SelectedTarget::Buoy(id) => {
                if let Some(b) = tele.buoys.iter().find(|b| b.id == *id) {
                    self.camera.fly_to(b.lat_deg, b.lon_deg, 0.0, 3_200.0);
                }
            }
            SelectedTarget::ArgoFloat(id) => {
                if let Some(a) = tele.argo_floats.iter().find(|a| a.id == *id) {
                    self.camera.fly_to(a.lat_deg, a.lon_deg, 0.0, 3_800.0);
                }
            }
            SelectedTarget::Glider(id) => {
                if let Some(g) = tele.gliders.iter().find(|g| g.id == *id) {
                    self.camera.fly_to(g.lat_deg, g.lon_deg, 0.0, 3_200.0);
                }
            }
            SelectedTarget::Earthquake(id) => {
                if let Some(q) = tele.earthquakes.iter().find(|q| q.id == *id) {
                    self.camera.fly_to(q.lat_deg, q.lon_deg, 0.0, 3_500.0);
                }
            }
            SelectedTarget::GlobalEvent(id) => {
                if let Some(e) = tele.global_events.iter().find(|e| e.id == *id) {
                    self.camera.fly_to(e.lat_deg, e.lon_deg, 0.0, 3_800.0);
                }
            }
            SelectedTarget::WeatherWarning(id) => {
                if let Some(w) = tele.weather_warnings.iter().find(|w| w.id == *id) {
                    self.camera.fly_to(w.lat_deg, w.lon_deg, 0.0, 2_600.0);
                }
            }
            SelectedTarget::WeatherStation(id) => {
                if let Some(s) = tele.weather_stations.iter().find(|s| s.icao_id == *id) {
                    self.camera.fly_to(s.lat_deg, s.lon_deg, 0.0, 2_800.0);
                }
            }
            SelectedTarget::WeatherPoint => {
                if let Some(w) = tele.selected_weather.as_ref() {
                    self.camera.fly_to(w.lat_deg, w.lon_deg, 0.0, 3_200.0);
                }
            }
            SelectedTarget::InternetOutage(id) => {
                if let Some(o) = tele.internet_outages.iter().find(|o| o.id == *id) {
                    self.camera.fly_to(o.lat_deg, o.lon_deg, 0.0, 5_000.0);
                }
            }
            SelectedTarget::GpsJam(hex) => {
                if let Some(z) = tele.gps_jam_zones.iter().find(|z| z.hex_id == *hex) {
                    self.camera.fly_to(z.lat_deg, z.lon_deg, 0.0, 3_200.0);
                }
            }
            SelectedTarget::DsnDish(name) => {
                if let Some(d) = tele.dsn_links.iter().find(|d| d.dish_name == *name) {
                    self.camera.fly_to(d.station_lat, d.station_lon, 0.0, 6_500.0);
                }
            }
            SelectedTarget::OrbitalLaunch(id) => {
                if let Some(l) = tele.launches.iter().find(|l| l.id == *id) {
                    self.camera.fly_to(l.lat_deg, l.lon_deg, 0.0, 3_600.0);
                }
            }
            SelectedTarget::NewsItem(id) => {
                if let Some(n) = tele.news_items.iter().find(|n| n.id == *id) {
                    let target_alt = match n.location_precision {
                        crate::feeds::events::LocationPrecision::Street => 1.8,
                        crate::feeds::events::LocationPrecision::Landmark => 3.2,
                        crate::feeds::events::LocationPrecision::City => 18.0,
                        crate::feeds::events::LocationPrecision::Region => 650.0,
                        crate::feeds::events::LocationPrecision::Country => 2_200.0,
                    };
                    self.camera.fly_to(n.lat_deg, n.lon_deg, 0.0, target_alt);
                }
            }
            SelectedTarget::PowerPlant(id) => {
                if let Some(p) = tele.power_plants.iter().find(|p| p.id == *id) {
                    self.camera.fly_to(p.lat_deg, p.lon_deg, 0.0, 2_400.0);
                }
            }
            SelectedTarget::RadiationSensor(id) => {
                if let Some(r) = tele.radiation_sensors.iter().find(|r| r.id == *id) {
                    self.camera.fly_to(r.lat_deg, r.lon_deg, 0.0, 2_200.0);
                }
            }
            SelectedTarget::FinancialHub(id) => {
                if let Some(h) = tele.financial_hubs.iter().find(|h| h.id == *id) {
                    self.camera.fly_to(h.lat_deg, h.lon_deg, 0.0, 2_800.0);
                }
            }
            SelectedTarget::Datacenter(id) => {
                if let Some(d) = tele.datacenters.iter().find(|d| d.id == *id) {
                    self.camera.fly_to(d.lat_deg, d.lon_deg, 0.0, 2_400.0);
                }
            }
            SelectedTarget::NearEarthObject(id) => {
                if let Some(n) = tele.near_earth_objects.iter().find(|n| n.id == *id) {
                    self.camera.fly_to(n.lat_deg, n.lon_deg, 1_650.0, 8_500.0);
                }
            }
            SelectedTarget::Train(id) => {
                if let Some(tr) = tele.trains.iter().find(|t| t.id == *id) {
                    let (lat, lon) = tr.current_position(now);
                    self.camera.fly_to(lat, lon, 0.0, 28.0);
                }
            }
            SelectedTarget::RailStatus(id) => {
                if let Some(rs) = tele.rail_statuses.iter().find(|r| r.id == *id) {
                    self.camera.fly_to(rs.lat_deg, rs.lon_deg, 0.0, 45.0);
                }
            }
            SelectedTarget::WeatherBalloon(id) => {
                if let Some(b) = tele.weather_balloons.iter().find(|b| b.id == *id) {
                    self.camera.fly_to(b.lat_deg, b.lon_deg, b.alt_m / 1000.0, 320.0);
                }
            }
            SelectedTarget::AirportDelay(iata) => {
                if let Some(d) = tele.airport_delays.iter().find(|d| d.iata == *iata) {
                    self.camera.fly_to(d.lat_deg, d.lon_deg, 0.0, 120.0);
                }
            }
            SelectedTarget::TideGauge(code) => {
                if let Some(t) = tele.tide_gauges.iter().find(|t| t.code == *code) {
                    self.camera.fly_to(t.lat_deg, t.lon_deg, 0.0, 140.0);
                }
            }
            SelectedTarget::Chokepoint(id) => {
                if let Some(c) = tele.chokepoints.iter().find(|c| c.id == *id) {
                    self.camera.fly_to(c.lat_deg, c.lon_deg, 0.0, 620.0);
                }
            }
            SelectedTarget::RiverFlood(id) => {
                if let Some(f) = tele.river_floods.iter().find(|f| f.id == *id) {
                    self.camera.fly_to(f.lat_deg, f.lon_deg, 0.0, 380.0);
                }
            }
            SelectedTarget::GridNode(id) => {
                if let Some(n) = tele.grid_nodes.iter().find(|n| n.id == *id) {
                    self.camera.fly_to(n.lat_deg, n.lon_deg, 0.0, 260.0);
                }
            }
            SelectedTarget::DeepSpaceEvent(id) => {
                if let Some(e) = tele.deep_space_events.iter().find(|e| e.id == *id) {
                    self.camera.fly_to(e.lat_deg, e.lon_deg, 0.0, 2_400.0);
                }
            }
            SelectedTarget::Humanitarian(id) => {
                if let Some(h) = tele.humanitarian_alerts.iter().find(|h| h.id == *id) {
                    self.camera.fly_to(h.lat_deg, h.lon_deg, 0.0, 1_400.0);
                }
            }
            SelectedTarget::GroundActivity(id) => {
                if let Some(a) = tele.ground_activities.iter().find(|a| a.id == *id) {
                    self.camera.fly_to(a.lat_deg, a.lon_deg, 0.0, 65.0);
                }
            }
            SelectedTarget::BioSighting(id) => {
                if let Some(b) = tele.bio_sightings.iter().find(|b| b.id == *id) {
                    self.camera.fly_to(b.lat_deg, b.lon_deg, 0.0, 120.0);
                }
            }
        }
    }

    fn pick_entity_at(&mut self, px: f32, py: f32, snapshot: Option<PickFrameSnapshot>) {
        let Some(gpu) = &self.gpu else { return };
        let vw = gpu.surface_config.width as f32;
        let vh = gpu.surface_config.height as f32;
        let scale_factor = (gpu.window.scale_factor() as f32).max(1.0);
        let (cam, cam_alt_km, now, rendered_aircraft, has_rendered_frame) =
            if let Some(snap) = snapshot {
                (
                    snap.cam,
                    snap.cam_alt_km,
                    snap.now,
                    snap.rendered_aircraft,
                    true,
                )
            } else if let Some(snap) = gpu.renderer.capture_pick_snapshot() {
                (
                    snap.cam,
                    snap.cam_alt_km,
                    snap.now,
                    snap.rendered_aircraft,
                    true,
                )
            } else {
                (
                    self.camera.frame(vw, vh),
                    self.camera.altitude_km(),
                    Utc::now(),
                    Vec::new(),
                    false,
                )
            };
        let click = map_screen_click_to_scene(px, py, vw, vh, &self.config);

        let Ok(mut tele) = self.telemetry.lock() else {
            return;
        };

        let base_pick_px = (22.0 * scale_factor).clamp(22.0, 44.0);
        let mut best_dist = base_pick_px;
        let mut best_target: Option<SelectedTarget> = None;

        // Priority 1: Satellites & ISS (filtered by active mission categories)
        if self.config.layers.satellites {
            for sat in &tele.satellites {
                if !sat.valid || !sat.category.is_enabled(&self.config.layers) {
                    continue;
                }
                let f = geodetic_to_flat_vec2(sat.lat_deg, sat.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(sat.world_pos.as_vec3(), f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Satellite(sat.norad_id));
                    }
                }
            }
        }

        // Priority 1b: Orbital Launch Pads
        if self.config.layers.launches {
            for l in &tele.launches {
                let g = geodetic_to_world_vec3(l.lat_deg, l.lon_deg, 5_000.0);
                let f = geodetic_to_flat_vec2(l.lat_deg, l.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::OrbitalLaunch(l.id.clone()));
                    }
                }
            }
        }

        // Priority 2: Earthquakes, Disasters, Severe Warnings, Outages, DSN Complexes
        if self.config.layers.earthquakes {
            for q in &tele.earthquakes {
                if q.magnitude < self.config.layers.quake_min_mag {
                    continue;
                }
                let g = geodetic_to_world_vec3(q.lat_deg, q.lon_deg, 4_600.0);
                let f = geodetic_to_flat_vec2(q.lat_deg, q.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Earthquake(q.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.disasters || self.config.layers.conflicts || self.config.layers.thermal_firms {
            for ev in &tele.global_events {
                let enabled = match ev.category {
                    DisasterKind::ThermalHotspot => self.config.layers.thermal_firms,
                    DisasterKind::Conflict | DisasterKind::Explosion => self.config.layers.conflicts,
                    _ => self.config.layers.disasters,
                };
                if !enabled {
                    continue;
                }
                let g = geodetic_to_world_vec3(ev.lat_deg, ev.lon_deg, 4_800.0);
                let f = geodetic_to_flat_vec2(ev.lat_deg, ev.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::GlobalEvent(ev.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.severe_weather {
            for w in &tele.weather_warnings {
                let g = geodetic_to_world_vec3(w.lat_deg, w.lon_deg, 4_900.0);
                let f = geodetic_to_flat_vec2(w.lat_deg, w.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::WeatherWarning(w.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.weather_stations {
            for s in &tele.weather_stations {
                let g = geodetic_to_world_vec3(s.lat_deg, s.lon_deg, 4_700.0);
                let f = geodetic_to_flat_vec2(s.lat_deg, s.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::WeatherStation(s.icao_id.clone()));
                    }
                }
            }
        }
        let mut clicked_regional_wx: Option<(String, f64, f64)> = None;
        if self.config.layers.weather_badges {
            let pts: &[crate::feeds::weather::RegionalWeatherPoint] =
                if cam_alt_km > 7_500.0 {
                    &tele.global_weather.zone_badges
                } else {
                    &tele.regional_weather
                };
            for pt in pts {
                let g = geodetic_to_world_vec3(pt.lat_deg, pt.lon_deg, 4_700.0);
                let f = geodetic_to_flat_vec2(pt.lat_deg, pt.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::WeatherPoint);
                        clicked_regional_wx = Some((pt.name.clone(), pt.lat_deg, pt.lon_deg));
                    }
                }
            }
        }
        if self.config.layers.internet_outages {
            for o in &tele.internet_outages {
                let g = geodetic_to_world_vec3(o.lat_deg, o.lon_deg, 5_000.0);
                let f = geodetic_to_flat_vec2(o.lat_deg, o.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::InternetOutage(o.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.gps_jamming {
            for z in &tele.gps_jam_zones {
                let g = geodetic_to_world_vec3(z.lat_deg, z.lon_deg, 4_400.0);
                let f = geodetic_to_flat_vec2(z.lat_deg, z.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::GpsJam(z.hex_id.clone()));
                    }
                }
            }
        }
        if self.config.layers.news_events {
            for item in &tele.news_items {
                if !crate::feeds::news::news_visible(item, cam_alt_km, tele.active_news_filter) {
                    continue;
                }
                let g = geodetic_to_world_vec3(item.lat_deg, item.lon_deg, 4_850.0);
                let f = geodetic_to_flat_vec2(item.lat_deg, item.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::NewsItem(item.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.nuclear_reactors || self.config.layers.power_plants {
            for plant in &tele.power_plants {
                let is_nuc = plant.kind == crate::feeds::global_intel::PowerPlantKind::Nuclear;
                if (is_nuc && !self.config.layers.nuclear_reactors)
                    || (!is_nuc && !self.config.layers.power_plants)
                {
                    continue;
                }
                let g = geodetic_to_world_vec3(plant.lat_deg, plant.lon_deg, 4_750.0);
                let f = geodetic_to_flat_vec2(plant.lat_deg, plant.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::PowerPlant(plant.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.radiation_monitors {
            for r in &tele.radiation_sensors {
                let g = geodetic_to_world_vec3(r.lat_deg, r.lon_deg, 4_650.0);
                let f = geodetic_to_flat_vec2(r.lat_deg, r.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::RadiationSensor(r.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.financial_hubs {
            for hub in &tele.financial_hubs {
                let g = geodetic_to_world_vec3(hub.lat_deg, hub.lon_deg, 4_900.0);
                let f = geodetic_to_flat_vec2(hub.lat_deg, hub.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::FinancialHub(hub.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.datacenters {
            for dc in &tele.datacenters {
                let g = geodetic_to_world_vec3(dc.lat_deg, dc.lon_deg, 4_450.0);
                let f = geodetic_to_flat_vec2(dc.lat_deg, dc.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Datacenter(dc.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.near_earth_objects {
            for neo in &tele.near_earth_objects {
                let g = geodetic_to_world_vec3(neo.lat_deg, neo.lon_deg, 1_650_000.0);
                let f = geodetic_to_flat_vec2(neo.lat_deg, neo.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::NearEarthObject(neo.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.dsn_beams {
            for dsn in &tele.dsn_links {
                let g = geodetic_to_world_vec3(dsn.station_lat, dsn.station_lon, 5_000.0);
                let f = geodetic_to_flat_vec2(dsn.station_lat, dsn.station_lon);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::DsnDish(dsn.dish_name.clone()));
                    }
                }
            }
        }
        if self.config.layers.trains {
            for tr in &tele.trains {
                let (lat, lon) = tr.current_position(now);
                let g = geodetic_to_world_vec3(lat, lon, 4_250.0);
                let f = geodetic_to_flat_vec2(lat, lon);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Train(tr.id.clone()));
                    }
                }
            }
            for rs in &tele.rail_statuses {
                if rs.severity < 10 {
                    let g = geodetic_to_world_vec3(rs.lat_deg, rs.lon_deg, 4_450.0);
                    let f = geodetic_to_flat_vec2(rs.lat_deg, rs.lon_deg);
                    if let Some((screen, _)) = cam.project_to_screen(g, f) {
                        let d = screen.distance(click);
                        if d < best_dist {
                            best_dist = d;
                            best_target = Some(SelectedTarget::RailStatus(rs.id.clone()));
                        }
                    }
                }
            }
        }
        if self.config.layers.weather_balloons {
            for b in &tele.weather_balloons {
                let vis_alt_m = (b.alt_m.clamp(0.0, 42_000.0) * 6.5).max(18_000.0);
                let g = geodetic_to_world_vec3(b.lat_deg, b.lon_deg, vis_alt_m);
                let f = geodetic_to_flat_vec2(b.lat_deg, b.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::WeatherBalloon(b.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.airport_delays {
            for ad in &tele.airport_delays {
                let g = geodetic_to_world_vec3(ad.lat_deg, ad.lon_deg, 5_100.0);
                let f = geodetic_to_flat_vec2(ad.lat_deg, ad.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::AirportDelay(ad.iata.clone()));
                    }
                }
            }
        }
        if self.config.layers.tide_gauges {
            for tg in &tele.tide_gauges {
                let g = geodetic_to_world_vec3(tg.lat_deg, tg.lon_deg, 4_100.0);
                let f = geodetic_to_flat_vec2(tg.lat_deg, tg.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::TideGauge(tg.code.clone()));
                    }
                }
            }
        }
        if self.config.layers.chokepoints {
            for cp in &tele.chokepoints {
                let g = geodetic_to_world_vec3(cp.lat_deg, cp.lon_deg, 4_950.0);
                let f = geodetic_to_flat_vec2(cp.lat_deg, cp.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Chokepoint(cp.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.river_floods {
            for rf in &tele.river_floods {
                let g = geodetic_to_world_vec3(rf.lat_deg, rf.lon_deg, 4_550.0);
                let f = geodetic_to_flat_vec2(rf.lat_deg, rf.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::RiverFlood(rf.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.grid_monitors {
            for gn in &tele.grid_nodes {
                let g = geodetic_to_world_vec3(gn.lat_deg, gn.lon_deg, 4_650.0);
                let f = geodetic_to_flat_vec2(gn.lat_deg, gn.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::GridNode(gn.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.deep_space_events {
            for ds in &tele.deep_space_events {
                let g = geodetic_to_world_vec3(ds.lat_deg, ds.lon_deg, 5_350.0);
                let f = geodetic_to_flat_vec2(ds.lat_deg, ds.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::DeepSpaceEvent(ds.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.humanitarian_events {
            for hu in &tele.humanitarian_alerts {
                let g = geodetic_to_world_vec3(hu.lat_deg, hu.lon_deg, 4_950.0);
                let f = geodetic_to_flat_vec2(hu.lat_deg, hu.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Humanitarian(hu.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.ground_mobility {
            for ga in &tele.ground_activities {
                let g = geodetic_to_world_vec3(ga.lat_deg, ga.lon_deg, 4_350.0);
                let f = geodetic_to_flat_vec2(ga.lat_deg, ga.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::GroundActivity(ga.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.biodiversity {
            for bs in &tele.bio_sightings {
                let g = geodetic_to_world_vec3(bs.lat_deg, bs.lon_deg, 4_200.0);
                let f = geodetic_to_flat_vec2(bs.lat_deg, bs.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::BioSighting(bs.id.clone()));
                    }
                }
            }
        }

        // Priority 3: Ocean Science Sensors (DART, Buoys, Argo, Gliders)
        if self.config.layers.ocean_buoys || self.config.layers.dart_tsunami {
            for b in &tele.buoys {
                let g = geodetic_to_world_vec3(b.lat_deg, b.lon_deg, 3_600.0);
                let f = geodetic_to_flat_vec2(b.lat_deg, b.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Buoy(b.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.argo_floats {
            for fl in &tele.argo_floats {
                let g = geodetic_to_world_vec3(fl.lat_deg, fl.lon_deg, 3_600.0);
                let f = geodetic_to_flat_vec2(fl.lat_deg, fl.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::ArgoFloat(fl.id.clone()));
                    }
                }
            }
        }
        if self.config.layers.ocean_gliders {
            for gl in &tele.gliders {
                let g = geodetic_to_world_vec3(gl.lat_deg, gl.lon_deg, 3_600.0);
                let f = geodetic_to_flat_vec2(gl.lat_deg, gl.lon_deg);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Glider(gl.id.clone()));
                    }
                }
            }
        }

        // Priority 4: Aircraft (Civil + Military), Ships (Civil + Military + Fishing), Landing Stations / IXPs
        if self.config.layers.aircraft || self.config.layers.military_aircraft {
            if has_rendered_frame {
                // Match against the exact rendered aircraft silhouettes from the presented frame
                // (exact altitude compression, clustering, camera frame, heading, and size).
                for hit in &rendered_aircraft {
                    if hit.is_military && !self.config.layers.military_aircraft {
                        continue;
                    }
                    if !hit.is_military && !self.config.layers.aircraft {
                        continue;
                    }
                    let (hull_dist, center_dist) = distance_to_aircraft_silhouette(click, hit);
                    let max_radius = base_pick_px.max(hit.size_px * 1.15);
                    if hull_dist <= max_radius {
                        let score = hull_dist + center_dist * 0.15;
                        if score < best_dist {
                            best_dist = score;
                            best_target = Some(SelectedTarget::Aircraft(hit.icao24.clone()));
                        }
                    }
                }
            } else {
                for ac in &tele.aircraft {
                    if ac.is_military && !self.config.layers.military_aircraft {
                        continue;
                    }
                    if !ac.is_military && !self.config.layers.aircraft {
                        continue;
                    }
                    let (lat, lon, alt) = ac.current_position(now);
                    let vis_alt_m = aircraft_visual_alt_m(alt, ac.on_ground, cam_alt_km);
                    let g = geodetic_to_world_vec3(lat, lon, vis_alt_m);
                    let f = geodetic_to_flat_vec2(lat, lon);
                    if let Some((screen, _)) = cam.project_to_screen(g, f) {
                        let d = screen.distance(click);
                        if d < best_dist {
                            best_dist = d;
                            best_target = Some(SelectedTarget::Aircraft(ac.icao24.clone()));
                        }
                    }
                }
            }
        }
        if self.config.layers.ships || self.config.layers.military_ships || self.config.layers.fishing_ships {
            for ship in tele.ships.values() {
                let allowed = match ship.category {
                    ShipCategory::Military => self.config.layers.military_ships,
                    ShipCategory::Fishing => self.config.layers.fishing_ships,
                    _ => self.config.layers.ships,
                };
                if !allowed {
                    continue;
                }
                let (lat, lon) = ship.current_position(now);
                let g = geodetic_to_world_vec3(lat, lon, 3_600.0);
                let f = geodetic_to_flat_vec2(lat, lon);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Ship(ship.mmsi));
                    }
                }
            }
        }
        if self.config.layers.landing_points {
            for (idx, st) in self.geo.landing_stations.iter().enumerate() {
                let g = glam::Vec3::from_array(st.pos_globe);
                let f = glam::Vec2::from_array(st.pos_flat);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::Station(idx));
                    }
                }
            }
        }
        if self.config.layers.submarine_cables {
            for (idx, cab) in self.geo.cables.iter().enumerate() {
                let g = glam::Vec3::from_array(cab.pos_globe);
                let f = glam::Vec2::from_array(cab.pos_flat);
                if let Some((screen, _)) = cam.project_to_screen(g, f) {
                    let d = screen.distance(click);
                    if d < best_dist {
                        best_dist = d;
                        best_target = Some(SelectedTarget::SubmarineCable(idx));
                    }
                }
            }
        }

        let mut enrich_air: Option<(String, String)> = None;
        let mut fetch_wx: Option<(String, f64, f64)> = None;
        let mut fetch_news: Option<String> = None;
        if let Some(target) = best_target {
            match target {
                SelectedTarget::Aircraft(ref icao) => {
                    if let Some(ac) = tele.aircraft.iter().find(|a| &a.icao24 == icao) {
                        enrich_air = Some((ac.icao24.clone(), ac.callsign.clone()));
                    }
                }
                SelectedTarget::WeatherStation(ref icao) => {
                    if let Some(st) = tele.weather_stations.iter().find(|s| &s.icao_id == icao) {
                        fetch_wx = Some((format!("{} ({})", st.name, st.icao_id), st.lat_deg, st.lon_deg));
                    }
                }
                SelectedTarget::WeatherPoint => {
                    if let Some(rw) = clicked_regional_wx {
                        fetch_wx = Some(rw);
                    }
                }
                SelectedTarget::NewsItem(ref id) => {
                    fetch_news = Some(id.clone());
                }
                _ => {}
            }
            tele.track_iss = false;
            tele.selected = Some(target);
        }
        drop(tele);
        if let Some((icao, cs)) = enrich_air {
            request_aircraft_enrichment(
                self.telemetry.clone(),
                icao,
                cs,
                self.config.relay_url.clone(),
            );
        }
        if let Some((lbl, lat, lon)) = fetch_wx {
            request_aggregated_weather(
                self.telemetry.clone(),
                lbl,
                lat,
                lon,
                WeatherTargetSlot::Selected,
            );
        }
        if let Some(news_id) = fetch_news {
            request_news_article_body(self.telemetry.clone(), news_id);
        }
    }

    fn handle_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Digit1 => self.set_theme(StyleTheme::MctlGreen),
            KeyCode::Digit2 => self.set_theme(StyleTheme::MctlAmber),
            KeyCode::Digit3 => self.set_theme(StyleTheme::Matrix),
            KeyCode::Digit4 => self.set_theme(StyleTheme::CrispModern),
            KeyCode::Digit5 => self.set_theme(StyleTheme::UltraOrbital),
            KeyCode::Digit6 => self.set_theme(StyleTheme::NostromoBlueprint),
            KeyCode::Digit7 => self.set_theme(StyleTheme::Telemetry),
            KeyCode::Tab | KeyCode::KeyP => {
                self.camera.exit_flight_view();
                self.config.projection = match self.config.projection {
                    ProjectionMode::Globe3D => ProjectionMode::FlatMctl,
                    ProjectionMode::FlatMctl => ProjectionMode::Globe3D,
                };
                self.camera.set_projection(self.config.projection);
            }
            KeyCode::Home => {
                self.camera.exit_flight_view();
                if let Ok(mut tele) = self.telemetry.lock() {
                    tele.track_iss = false;
                }
                self.camera.reset_home(
                    self.config.initial_lat_deg,
                    self.config.initial_lon_deg,
                    self.config.initial_altitude_km,
                );
            }
            KeyCode::Space => {
                self.config.auto_rotate = !self.config.auto_rotate;
            }
            KeyCode::KeyH => {
                self.config.show_hud = !self.config.show_hud;
            }
            KeyCode::KeyI => {
                if let Ok(mut tele) = self.telemetry.lock() {
                    tele.track_iss = !tele.track_iss;
                    tele.selected = Some(SelectedTarget::Satellite(ISS_NORAD_ID));
                    if let Some(iss) = tele.iss().filter(|s| s.valid) {
                        self.camera
                            .fly_to(iss.lat_deg, iss.lon_deg, iss.alt_km, 8_500.0);
                    }
                }
            }
            KeyCode::F1 => {
                let space_on = self.config.layers.satellites
                    || self.config.layers.orbits
                    || self.config.layers.aurora
                    || self.config.layers.dsn_beams
                    || self.config.layers.launches;
                let next = !space_on;
                self.config.layers.satellites = next;
                self.config.layers.orbits = next;
                self.config.layers.aurora = next;
                self.config.layers.dsn_beams = next;
                self.config.layers.launches = next;
            }
            KeyCode::F2 => self.config.layers.aircraft = !self.config.layers.aircraft,
            KeyCode::F3 => {
                let ocean_on = self.config.layers.ships
                    || self.config.layers.ocean_buoys
                    || self.config.layers.dart_tsunami
                    || self.config.layers.argo_floats
                    || self.config.layers.ocean_gliders;
                let next = !ocean_on;
                self.config.layers.ships = next;
                self.config.layers.shipping_lanes = next;
                self.config.layers.ocean_buoys = next;
                self.config.layers.dart_tsunami = next;
                self.config.layers.argo_floats = next;
                self.config.layers.ocean_gliders = next;
            }
            KeyCode::F4 => {
                let net_on = self.config.layers.submarine_cables
                    || self.config.layers.landing_points
                    || self.config.layers.internet_outages
                    || self.config.layers.gps_jamming;
                let next = !net_on;
                self.config.layers.submarine_cables = next;
                self.config.layers.landing_points = next;
                self.config.layers.internet_outages = next;
                self.config.layers.gps_jamming = next;
            }
            KeyCode::F5 => {
                let earth_on = self.config.layers.earthquakes
                    || self.config.layers.lightning
                    || self.config.layers.severe_weather
                    || self.config.layers.disasters
                    || self.config.layers.thermal_firms
                    || self.config.layers.conflicts
                    || self.config.layers.news_events;
                let next = !earth_on;
                self.config.layers.earthquakes = next;
                self.config.layers.lightning = next;
                self.config.layers.severe_weather = next;
                self.config.layers.disasters = next;
                self.config.layers.thermal_firms = next;
                self.config.layers.conflicts = next;
                self.config.layers.news_events = next;
            }
            KeyCode::F6 => self.config.layers.crt_fx = !self.config.layers.crt_fx,
            KeyCode::F7 => {
                self.config.map_style = self.config.map_style.next();
                self.config.save_persisted();
            }
            KeyCode::KeyR => {
                if self.camera.view_mode.is_flight_view() {
                    self.camera.reset_flight_look();
                } else {
                    self.camera.target_tilt_deg = 0.0;
                }
            }
            KeyCode::PageUp | KeyCode::KeyE => {
                if !self.camera.view_mode.is_flight_view() {
                    self.camera.set_tilt_delta(6.0);
                }
            }
            KeyCode::PageDown | KeyCode::KeyQ => {
                if !self.camera.view_mode.is_flight_view() {
                    self.camera.set_tilt_delta(-6.0);
                }
            }
            KeyCode::KeyC => {
                // Quick-cycle Orbital -> Cockpit View -> Chase Cam 3D -> Orbital on selected aircraft
                let sel_icao = self
                    .telemetry
                    .lock()
                    .ok()
                    .and_then(|t| match &t.selected {
                        Some(SelectedTarget::Aircraft(id)) => Some(id.clone()),
                        _ => None,
                    });
                if let Some(icao) = sel_icao {
                    let next = match &self.camera.view_mode {
                        CameraViewMode::Orbital => CameraViewMode::Cockpit(icao),
                        CameraViewMode::Cockpit(_) => CameraViewMode::Chase(icao),
                        CameraViewMode::Chase(_) => CameraViewMode::Orbital,
                    };
                    if next.is_flight_view() {
                        self.config.projection = ProjectionMode::Globe3D;
                    }
                    self.camera.set_view_mode(next);
                } else if self.camera.view_mode.is_flight_view() {
                    self.camera.exit_flight_view();
                }
            }
            _ => {}
        }
    }

    fn render_frame(&mut self) {
        self.apply_wallpaper_bridge_updates();
        if self.paused_by_host {
            return;
        }

        // Avoid burning GPU/CPU when native window is minimized
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(gpu) = self.gpu.as_ref() {
            if gpu.window.is_minimized() == Some(true) {
                std::thread::sleep(std::time::Duration::from_millis(50));
                return;
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        let (dt, raw_ms) = {
            let now = Instant::now();
            let raw_s = (now - self.last_frame).as_secs_f32();
            // Honor target FPS cap cleanly in wallpaper mode without blocking desktop interactive mode
            if let Some(fps_cap) = self.gpu.as_ref().and_then(|g| g.quality.target_fps_cap) {
                let target_s = 1.0 / (fps_cap.max(10) as f32);
                if raw_s < target_s {
                    let sleep_ms = ((target_s - raw_s) * 1000.0).min(100.0) as u64;
                    if sleep_ms > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
                    }
                    return;
                }
            }
            self.last_frame = now;
            (raw_s.clamp(0.001, 0.1), raw_s * 1000.0)
        };
        #[cfg(target_arch = "wasm32")]
        let (dt, raw_ms) = {
            let now = web_now_ms();
            let raw_ms = (now - self.last_frame_ms) as f32;
            self.last_frame_ms = now;
            ((raw_ms / 1000.0).clamp(0.001, 0.1), raw_ms)
        };
        self.diagnostics.record_frame_ms(raw_ms);

        self.elapsed_sec += dt;
        let inst_fps = 1.0 / dt.max(0.0001);
        self.fps_smooth = self.fps_smooth * 0.92 + inst_fps * 0.08;

        let utc_now = Utc::now();
        let propagate_sats = self.config.layers.satellites;
        let followed_icao = self.camera.view_mode.followed_aircraft().map(str::to_string);
        let mut flight_update: Option<(f64, f64, f64, f64, f64, f64, glam::Vec3, glam::Vec3)> =
            None;
        let iss_track_pos = if let Ok(mut tele) = self.telemetry.lock() {
            tele.elapsed_sec = self.elapsed_sec;
            if self.config.layers.weather_radar {
                tele.step_radar_playback(dt);
            }
            if !tele.lightning.is_empty() {
                tele.prune_expired_lightning();
            }
            if propagate_sats || tele.track_iss {
                tele.propagate_satellites(utc_now);
            }
            if let Some(ref icao) = followed_icao {
                if let Some(ac) = tele.aircraft.iter().find(|a| &a.icao24 == icao) {
                    let kin = ac.current_kinematics(utc_now);
                    let enrich = tele.aircraft_enrichment.get(icao);
                    let icao_type = enrich
                        .filter(|e| !e.icao_type.is_empty())
                        .map(|e| e.icao_type.as_str())
                        .unwrap_or(ac.aircraft_type.as_str());
                    let wf_kind = classify_aircraft_wireframe(
                        icao_type,
                        &ac.emitter_category,
                        ac.is_military,
                    );
                    let (cockpit_eye, chase_off) = get_solid_aircraft(wf_kind)
                        .map(|m| (m.anchors.cockpit_eye_local, m.anchors.chase_offset_local))
                        .unwrap_or((glam::vec3(16.0, 1.8, 0.0), glam::vec3(-48.0, 14.0, 0.0)));
                    flight_update = Some((
                        kin.lat_deg,
                        kin.lon_deg,
                        kin.alt_m,
                        kin.fuselage_heading_deg,
                        kin.pitch_deg,
                        kin.roll_deg,
                        cockpit_eye,
                        chase_off,
                    ));
                }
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

        if let Some((lat, lon, alt_m, hdg, pitch, roll, cockpit_eye, chase_off)) = flight_update {
            self.camera.update_flight_pose(
                dt,
                lat,
                lon,
                alt_m,
                hdg,
                pitch,
                roll,
                cockpit_eye,
                chase_off,
            );
            // Keep fast 6-8s live ADS-B viewport updates streaming around the followed aircraft!
            request_viewport_aircraft(
                self.telemetry.clone(),
                lat,
                lon,
                (alt_m / 1000.0).min(30.0),
                self.config.relay_url.clone(),
            );
        } else {
            if followed_icao.is_some() {
                self.camera.exit_flight_view();
            }
            if let Some((lat, lon)) = iss_track_pos {
                self.camera.focus_on(lat, lon, None);
            }
            self.camera.update(
                dt,
                self.config.auto_rotate && !self.dragging && iss_track_pos.is_none(),
                self.config.auto_rotate_speed,
            );
        }

        // Debounced zoom-in detail triggers for quota-sensitive external APIs,
        // PLUS live zero-wait vector tile streaming during pan/zoom!
        // Uses camera.focus_lat_lon() so BOTH 3D Globe and 2D Flat Map trigger detail at the true focus!
        let cam_alt_km = self.camera.altitude_km();
        let eff_ground_alt_km = self.camera.effective_ground_alt_km();
        let (focus_lat, focus_lon) = self.camera.focus_lat_lon();

        // Smooth pan velocity vector for predictive vector-tile preloading
        let step_dlat = focus_lat - self.prev_vtile_lat;
        let mut step_dlon = focus_lon - self.prev_vtile_lon;
        if step_dlon > 180.0 {
            step_dlon -= 360.0;
        } else if step_dlon < -180.0 {
            step_dlon += 360.0;
        }
        self.prev_vtile_lat = focus_lat;
        self.prev_vtile_lon = focus_lon;
        self.pan_vel_lat = self.pan_vel_lat * 0.78 + step_dlat * 0.22;
        self.pan_vel_lon = self.pan_vel_lon * 0.78 + step_dlon * 0.22;

        // Live streaming vector + satellite tiles (20 Hz check, key-deduped in microseconds — ZERO drag stall!)
        self.vtile_poll_accum += dt;
        if self.vtile_poll_accum >= 0.045 {
            self.vtile_poll_accum = 0.0;
            let flight_look = self.camera.flight_pose.map(|fp| {
                let view_hdg = (fp.heading_deg + self.camera.look_yaw_rad.to_degrees()).rem_euclid(360.0);
                let lookahead_km = (fp.real_alt_m / 1000.0 * 3.8).clamp(8.0, 55.0);
                let (la, lo) = dead_reckon(fp.lat_deg, fp.lon_deg, 1_000.0, view_hdg, lookahead_km);
                let stream_alt_km = (fp.real_alt_m / 1000.0 * 7.5).clamp(24.0, 220.0);
                (fp, view_hdg, la, lo, stream_alt_km)
            });

            if self.config.layers.street_detail
                && self.config.map_style != crate::config::MapStyle::Satellite
            {
                if let Some((_, _, la, lo, stream_alt_km)) = flight_look {
                    request_vector_map_tiles(
                        self.telemetry.clone(),
                        la,
                        lo,
                        stream_alt_km,
                        self.camera.aspect,
                        0.0,
                        0.0,
                        self.config.relay_url.clone(),
                    );
                } else if eff_ground_alt_km < 1_450.0 {
                    request_vector_map_tiles(
                        self.telemetry.clone(),
                        focus_lat,
                        focus_lon,
                        eff_ground_alt_km,
                        self.camera.aspect,
                        self.pan_vel_lat,
                        self.pan_vel_lon,
                        self.config.relay_url.clone(),
                    );
                }
            }

            if self.config.map_style.uses_satellite() {
                if let Some((fp, view_hdg, _, _, _)) = flight_look {
                    request_satellite_tiles(
                        self.telemetry.clone(),
                        fp.lat_deg,
                        fp.lon_deg,
                        (fp.real_alt_m / 1000.0).max(0.5),
                        self.camera.aspect,
                        Some(view_hdg),
                        self.config.relay_url.clone(),
                        self.config.satellite_highres_esri,
                    );
                } else {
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
            }
        }

        let moved = (focus_lat - self.last_focus_lat).abs() > 0.08
            || (focus_lon - self.last_focus_lon).abs() > 0.08
            || ((cam_alt_km - self.last_focus_alt).abs() / self.last_focus_alt.max(100.0)) > 0.035;
        if moved || self.dragging {
            self.last_focus_lat = focus_lat;
            self.last_focus_lon = focus_lon;
            self.last_focus_alt = cam_alt_km;
            self.cam_settled_sec = 0.0;
        } else {
            self.cam_settled_sec = (self.cam_settled_sec + dt).min(10.0);
        }

        if self.cam_settled_sec >= 0.22 {
            if self.config.layers.street_detail && cam_alt_km < 250.0 {
                let (lbl_lat, lbl_lon) = if let Some(fp) = self.camera.flight_pose {
                    let view_hdg =
                        (fp.heading_deg + self.camera.look_yaw_rad.to_degrees()).rem_euclid(360.0);
                    dead_reckon(
                        fp.lat_deg,
                        fp.lon_deg,
                        1_000.0,
                        view_hdg,
                        (fp.real_alt_m / 1000.0 * 3.0).clamp(6.0, 35.0),
                    )
                } else {
                    (focus_lat, focus_lon)
                };
                request_street_labels(
                    self.telemetry.clone(),
                    lbl_lat,
                    lbl_lon,
                    self.config.relay_url.clone(),
                );
            }

            // High-res adaptive z=5..7 local Doppler / GIBS IMERG precipitation patch (< 3,000 km)
            if self.config.layers.weather_radar && cam_alt_km < 3_000.0 {
                request_local_radar(
                    self.telemetry.clone(),
                    focus_lat,
                    focus_lon,
                    cam_alt_km,
                );
            }

            // High-res 5x5 regional Open-Meteo wind grid when zoomed in (< 2,500 km)
            if self.config.layers.weather_wind && cam_alt_km < 2_500.0 {
                request_regional_wind(
                    self.telemetry.clone(),
                    focus_lat,
                    focus_lon,
                    cam_alt_km,
                );
            }

            // Zoom-in live AWC METAR bounding-box discovery (< 3,500 km, zero key, zero Open-Meteo quota!)
            if (self.config.layers.weather_stations || self.config.layers.weather_badges)
                && cam_alt_km < 3_500.0
            {
                request_bbox_metars(
                    self.telemetry.clone(),
                    focus_lat,
                    focus_lon,
                    cam_alt_km,
                );
            }

            // Camera-centered live ADS-B radar sweep (< 3,800 km) so Scotland/Norway/Sweden & every zoomed zone is populated!
            if (self.config.layers.aircraft || self.config.layers.military_aircraft)
                && cam_alt_km < 3_800.0
            {
                request_viewport_aircraft(
                    self.telemetry.clone(),
                    focus_lat,
                    focus_lon,
                    cam_alt_km,
                    self.config.relay_url.clone(),
                );
            }

            // Zoom-adaptive Regional / City / Local-Area / Pinpoint weather badges & auto-aggregation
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
                log::warn!("Surface acquire error: {e:?}");
                return;
            }
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let vw = gpu.surface_config.width as f32;
        let vh = gpu.surface_config.height as f32;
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

        #[allow(unused_mut)]
        let mut raw_input = gpu.egui_state.take_egui_input(&gpu.window);
        #[cfg(target_arch = "wasm32")]
        {
            WASM_PASTE_QUEUE.with(|q| {
                for text in q.borrow_mut().drain(..) {
                    raw_input.events.push(egui::Event::Paste(text));
                }
            });
        }
        let mut hud_action = hud::HudAction::default();
        let prev_quality_preset = self.config.quality_preset;
        let prev_quality_overrides = self.config.quality_overrides.clone();
        let full_output = gpu.egui_ctx.run(raw_input, |ctx| {
            if self.config.world_cams && ctx.cumulative_pass_nr() == 0 && !self.config.wallpaper_mode {
                cam_ui::set_open(ctx, true);
            }
            if let Ok(mut tele) = self.telemetry.lock() {
                tele.news_preset_active =
                    self.config.active_preset == Some(config::LayerPreset::News);
                hud_action = hud::draw_hud(
                    ctx,
                    &mut self.config,
                    &self.camera,
                    &mut tele,
                    &self.geo,
                    self.fps_smooth,
                    vw,
                    vh,
                );
                let chip = ctx
                    .data(|d| d.get_temp::<String>(egui::Id::new("terra_news_filter")))
                    .unwrap_or_else(|| "ALL".to_string());
                tele.active_news_filter = match chip.as_str() {
                    "MIL" => feeds::news::NewsFilter::Military,
                    "AMERICAS" => feeds::news::NewsFilter::Americas,
                    "EUROPE" => feeds::news::NewsFilter::Europe,
                    "MENA" => feeds::news::NewsFilter::Mena,
                    "AFRICA" => feeds::news::NewsFilter::Africa,
                    "ASIA-PAC" => feeds::news::NewsFilter::AsiaPac,
                    "OCEANIA" => feeds::news::NewsFilter::Oceania,
                    _ => feeds::news::NewsFilter::All,
                };
            }
        });
        #[cfg(not(target_arch = "wasm32"))]
        {
            let health_open = gpu.egui_ctx.data(|d| {
                d.get_temp::<bool>(egui::Id::new("terra_health_drawer_open"))
                    .unwrap_or(false)
            });
            let hide_overlay = self.config.wallpaper_mode
                || health_open
                || self.telemetry.lock().is_ok_and(|t| t.wave2.history.open);
            cam_video::sync_native_window(
                &gpu.egui_ctx,
                &gpu.window,
                full_output.pixels_per_point,
                hide_overlay,
            );
        }
        #[cfg(target_arch = "wasm32")]
        cam_video::end_frame(&gpu.egui_ctx);
        if self.config.quality_preset != prev_quality_preset
            || self.config.quality_overrides != prev_quality_overrides
        {
            let host = RuntimeHost::detect(self.config.wallpaper_mode, false);
            let next_q = RenderQuality::resolve(
                host,
                self.config.quality_preset,
                &gpu.adapter_caps,
                &self.config.quality_overrides,
                gpu.surface_config.width,
                gpu.surface_config.height,
            );
            gpu.renderer.apply_quality(&gpu.device, &next_q);
            self.diagnostics.set_adapter(&gpu.adapter_caps, &next_q);
            gpu.quality = next_q;
            self.config.save_persisted();
        }
        gpu.egui_state
            .handle_platform_output(&gpu.window, full_output.platform_output);
        if let Some(field) = hud_action.paste_key_field {
            if let Some(raw) = gpu.egui_state.clipboard_text() {
                if let Some(cleaned) = config::sanitize_pasted_key(&raw) {
                    *self.config.api_key_slot_mut(field) = Some(cleaned);
                }
            }
        }

        let tris = gpu
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);
        for (id, image_delta) in &full_output.textures_delta.set {
            gpu.egui_renderer
                .update_texture(&gpu.device, &gpu.queue, *id, image_delta);
        }

        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [gpu.surface_config.width, gpu.surface_config.height],
            pixels_per_point: full_output.pixels_per_point,
        };

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("TerraFrameEncoder"),
            });

        gpu.renderer.render(&mut encoder, &view, &self.config);

        gpu.egui_renderer.update_buffers(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &tris,
            &screen_descriptor,
        );
        {
            let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("EguiHudPass"),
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
            gpu.egui_renderer
                .render(&mut rpass.forget_lifetime(), &tris, &screen_descriptor);
        }

        gpu.queue.submit(Some(encoder.finish()));

        // Free textures marked for destruction **after** queue submit since they may still be
        // referenced by the command buffer just encoded (`free_texture` calls `wgpu::Texture::destroy`,
        // which would invalidate any unsubmitted command buffer referencing the texture).
        for id in &full_output.textures_delta.free {
            gpu.egui_renderer.free_texture(id);
        }

        gpu.window.pre_present_notify();
        frame.present();

        // Process HUD actions
        if let Some(theme) = hud_action.theme_changed {
            self.set_theme(theme);
        }
        if let Some(style) = hud_action.map_style_changed {
            self.config.map_style = style;
            self.config.save_persisted();
        }
        if hud_action.satellite_highres_toggled {
            self.config.save_persisted();
            if let Ok(mut tele) = self.telemetry.lock() {
                tele.sat_tiles.failed.clear();
                tele.sat_tiles.last_plan_key = None;
            }
        }
        if hud_action.reset_flight_look {
            self.camera.reset_flight_look();
        }
        if let Some(angle) = hud_action.set_chase_angle {
            self.camera.chase_angle = angle;
        }
        if let Some(nreq) = hud_action.nadir_fetch {
            feeds::satellite_tiles::request_nadir_tiles(
                self.telemetry.clone(),
                nreq.lat_deg,
                nreq.lon_deg,
                nreq.heading_deg,
                nreq.z,
                nreq.mode,
                nreq.is_night_orbital,
                self.config.relay_url.clone(),
            );
        }
        if let Some(proj) = hud_action.projection_changed {
            if proj == ProjectionMode::FlatMctl {
                self.camera.exit_flight_view();
            }
            self.config.projection = proj;
            self.camera.set_projection(proj);
        }
        if let Some(view_mode) = hud_action.set_camera_view {
            if view_mode.is_flight_view() {
                self.config.projection = ProjectionMode::Globe3D;
                if let Ok(mut tele) = self.telemetry.lock() {
                    tele.track_iss = false;
                }
            }
            self.camera.set_view_mode(view_mode);
        }
        if let Some(preset) = hud_action.preset_applied {
            self.config.layers.apply_preset(preset);
            self.config.active_preset = Some(preset);
        }
        if hud_action.focus_iss {
            self.camera.exit_flight_view();
            if let Ok(mut tele) = self.telemetry.lock() {
                tele.selected = Some(SelectedTarget::Satellite(ISS_NORAD_ID));
            }
            self.fly_to_target(&SelectedTarget::Satellite(ISS_NORAD_ID));
        }
        if let Some((lat, lon, alt_km)) = hud_action.fly_to_camera {
            self.camera.exit_flight_view();
            if let Ok(mut tele) = self.telemetry.lock() {
                tele.track_iss = false;
            }
            self.camera.fly_to(lat, lon, 0.0, alt_km);
        }
        if let Some(target) = hud_action.fly_to {
            self.camera.exit_flight_view();
            self.fly_to_target(&target);
        }
        if hud_action.reset_view {
            self.camera.exit_flight_view();
            if let Ok(mut tele) = self.telemetry.lock() {
                tele.track_iss = false;
            }
            self.camera.reset_home(
                self.config.initial_lat_deg,
                self.config.initial_lon_deg,
                self.config.initial_altitude_km,
            );
        }
        if hud_action.reconnect_feeds {
            self.config.save_persisted();
            if let Ok(mut tele) = self.telemetry.lock() {
                // Reset zoom-in cache keys so newly unlocked API keys load fresh detail immediately
                tele.local_radar_key = None;
                tele.regional_weather_key = None;
                tele.regional_wind_key = None;
                tele.pinpoint_weather_key = None;
                tele.metar_bbox_key = None;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    tele.open_meteo_cooldown_until = None;
                }
            }
            spawn_feeds(self.telemetry.clone(), &self.config);
        }
        if let Some((lbl, lat, lon)) = hud_action.query_weather {
            if let Ok(mut tele) = self.telemetry.lock() {
                tele.selected = Some(SelectedTarget::WeatherPoint);
            }
            request_aggregated_weather(
                self.telemetry.clone(),
                lbl,
                lat,
                lon,
                WeatherTargetSlot::Selected,
            );
        }
        if let Some(news_id) = hud_action.fetch_news_detail {
            request_news_article_body(self.telemetry.clone(), news_id);
        }
        if hud_action.fetch_history {
            crate::feeds::request_history_series(self.telemetry.clone(), self.config.relay_url.clone());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_app_icons() -> Option<(winit::window::Icon, winit::window::Icon)> {
    const ICON_PNG: &[u8] = include_bytes!("../assets/branding/terra-mctl-icon-512.png");
    let decoded = image::load_from_memory(ICON_PNG).ok()?;
    let small = decoded
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let large = decoded
        .resize_exact(256, 256, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let win_icon = winit::window::Icon::from_rgba(small.into_raw(), 64, 64).ok()?;
    let taskbar_icon = winit::window::Icon::from_rgba(large.into_raw(), 256, 256).ok()?;
    Some((win_icon, taskbar_icon))
}

impl ApplicationHandler<GpuState> for TerraApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }

        #[allow(unused_mut)]
        let mut attrs = WindowAttributes::default()
            .with_title("TERRA-MCTL // 1:1 WGS-84 Planetary & Oceanic Observatory")
            .with_inner_size(PhysicalSize::new(1600, 960))
            .with_decorations(!self.config.borderless && !self.config.wallpaper_mode);

        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            attrs = WindowAttributesExtWayland::with_name(attrs, "terra-mctl", "terra-mctl");
            attrs = WindowAttributesExtX11::with_name(attrs, "terra-mctl", "terra-mctl");
        }

        #[cfg(not(target_arch = "wasm32"))]
        if let Some((win_icon, taskbar_icon)) = load_app_icons() {
            attrs = attrs.with_window_icon(Some(win_icon));
            #[cfg(windows)]
            {
                use winit::platform::windows::WindowAttributesExtWindows;
                attrs = attrs.with_taskbar_icon(Some(taskbar_icon));
            }
            #[cfg(not(windows))]
            let _ = taskbar_icon;
        }

        if self.config.fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }

        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::JsCast;
            use winit::platform::web::WindowAttributesExtWebSys;
            let doc = web_sys::window()
                .and_then(|w| w.document())
                .expect("DOM document");
            let canvas = doc
                .get_element_by_id("terra-canvas")
                .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
                .expect("#terra-canvas element in index.html");
            attrs = attrs.with_canvas(Some(canvas));
        }

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("create winit window"),
        );

        if self.config.wallpaper_mode {
            match wallpaper::attach_to_desktop_wallpaper(&window) {
                Ok(()) => log::info!("Attached TERRA-MCTL to Windows desktop wallpaper layer!"),
                Err(e) => log::warn!("Wallpaper mode fallback: {e}"),
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let host = RuntimeHost::detect(self.config.wallpaper_mode, false);
            let gpu = pollster::block_on(init_gpu(
                window,
                self.geo.clone(),
                host,
                self.config.quality_preset,
                self.config.quality_overrides.clone(),
            ));
            self.diagnostics.set_adapter(&gpu.adapter_caps, &gpu.quality);
            self.camera.aspect =
                gpu.surface_config.width as f64 / gpu.surface_config.height.max(1) as f64;
            gpu.window.request_redraw();
            self.gpu = Some(gpu);
        }

        #[cfg(target_arch = "wasm32")]
        {
            if let Some(proxy) = WASM_PROXY.with(|p| p.borrow().clone()) {
                let geo = self.geo.clone();
                let host = RuntimeHost::detect(self.config.wallpaper_mode, false);
                let preset = self.config.quality_preset;
                let overrides = self.config.quality_overrides.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    let gpu = init_gpu(window, geo, host, preset, overrides).await;
                    let _ = proxy.send_event(gpu);
                });
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, gpu: GpuState) {
        self.diagnostics.set_adapter(&gpu.adapter_caps, &gpu.quality);
        self.camera.aspect =
            gpu.surface_config.width as f64 / gpu.surface_config.height.max(1) as f64;
        gpu.window.request_redraw();
        self.gpu = Some(gpu);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let mut consumed_by_hud = false;
        if let Some(gpu) = self.gpu.as_mut() {
            let resp = gpu.egui_state.on_window_event(&gpu.window, &event);
            consumed_by_hud = resp.consumed;
        }

        match event {
            WindowEvent::CloseRequested => {
                self.config.save_persisted();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(gpu) = self.gpu.as_mut() {
                    if size.width > 0 && size.height > 0 {
                        gpu.surface_config.width = size.width;
                        gpu.surface_config.height = size.height;
                        gpu.surface.configure(&gpu.device, &gpu.surface_config);
                        gpu.renderer.resize(&gpu.device, size.width, size.height);
                        self.camera.aspect = size.width as f64 / size.height as f64;
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if !consumed_by_hud && event.state == ElementState::Pressed {
                    if let PhysicalKey::Code(code) = event.physical_key {
                        if code == KeyCode::Escape {
                            let closed_modal = self
                                .telemetry
                                .lock()
                                .ok()
                                .map(|mut tele| {
                                    if tele.dossier_open {
                                        tele.dossier_open = false;
                                        true
                                    } else {
                                        false
                                    }
                                })
                                .unwrap_or(false);
                            if closed_modal {
                                // Overlay dismissed cleanly without exiting the application
                            } else if let Some(gpu) = self.gpu.as_ref().filter(|g| cam_ui::is_open(&g.egui_ctx)) {
                                cam_ui::set_open(&gpu.egui_ctx, false);
                            } else if self.camera.view_mode.is_flight_view() {
                                self.camera.exit_flight_view();
                            } else if !self.config.wallpaper_mode {
                                event_loop.exit();
                            }
                        } else {
                            self.handle_key(code);
                        }
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if button == MouseButton::Left {
                    match state {
                        ElementState::Pressed if !consumed_by_hud => {
                            self.dragging = true;
                            self.press_dragging = false;
                            self.press_cursor = self.last_cursor;
                            self.press_snapshot = self
                                .gpu
                                .as_ref()
                                .and_then(|g| g.renderer.capture_pick_snapshot());
                            if let Ok(mut tele) = self.telemetry.lock() {
                                tele.track_iss = false;
                            }
                        }
                        ElementState::Released => {
                            let click_pos = self.press_cursor.or(self.last_cursor);
                            let snap = self.press_snapshot.take();
                            if self.dragging && !self.press_dragging && !consumed_by_hud {
                                if let Some((x, y)) = click_pos {
                                    self.pick_entity_at(x as f32, y as f32, snap);
                                }
                            }
                            self.dragging = false;
                            self.press_dragging = false;
                            self.press_cursor = None;
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.dragging {
                    if self.press_cursor.is_none() {
                        self.press_cursor = Some((position.x, position.y));
                    }
                    let (vh, scale_factor) = self
                        .gpu
                        .as_ref()
                        .map(|g| {
                            (
                                g.surface_config.height as f32,
                                (g.window.scale_factor() as f32).max(1.0),
                            )
                        })
                        .unwrap_or((960.0, 1.0));
                    if !self.press_dragging {
                        if let Some((px, py)) = self.press_cursor {
                            let dist = ((position.x - px).hypot(position.y - py)) as f32;
                            let deadzone = (6.0 * scale_factor).clamp(6.0, 14.0);
                            if dist >= deadzone {
                                self.press_dragging = true;
                            }
                        }
                    }
                    if self.press_dragging {
                        if let Some((lx, ly)) = self.last_cursor {
                            let dx = (position.x - lx) as f32;
                            let dy = (position.y - ly) as f32;
                            self.camera.orbit_drag(dx, dy, vh);
                        }
                    }
                }
                self.last_cursor = Some((position.x, position.y));
            }
            WindowEvent::MouseWheel { delta, .. } if !consumed_by_hud => {
                let scroll = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pos) => (pos.y / 48.0) as f32,
                };
                self.camera.zoom(scroll);
            }
            WindowEvent::RedrawRequested => {
                self.render_frame();
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(gpu) = &self.gpu {
            gpu.window.request_redraw();
        }
    }
}

fn default_wgpu_backends() -> wgpu::Backends {
    wgpu::Backends::from_env().unwrap_or_else(|| {
        #[cfg(target_os = "windows")]
        {
            wgpu::Backends::DX12
        }
        #[cfg(target_os = "macos")]
        {
            wgpu::Backends::METAL
        }
        #[cfg(target_arch = "wasm32")]
        {
            wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL
        }
        #[cfg(all(
            not(target_os = "windows"),
            not(target_os = "macos"),
            not(target_arch = "wasm32")
        ))]
        {
            wgpu::Backends::VULKAN | wgpu::Backends::GL
        }
    })
}

async fn init_gpu(
    window: Arc<Window>,
    geo: Arc<GeoDataset>,
    host: RuntimeHost,
    quality_preset: QualityPreset,
    quality_overrides: QualityOverrides,
) -> GpuState {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: default_wgpu_backends(),
        ..Default::default()
    });
    let surface = instance
        .create_surface(window.clone())
        .expect("create wgpu surface");

    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        })
        .await
        .expect("find compatible GPU adapter");

    let adapter_caps = AdapterCaps::probe(&adapter);
    let device_desc = negotiate_device_descriptor(host, &adapter);
    let (device, queue) = adapter
        .request_device(&device_desc, None)
        .await
        .expect("request wgpu device");

    let size = window.inner_size();
    let width = size.width.max(1);
    let height = size.height.max(1);
    let quality = RenderQuality::resolve(
        host,
        quality_preset,
        &adapter_caps,
        &quality_overrides,
        width,
        height,
    );
    log::info!(
        "GPU Ready: {} ({}, VRAM={:?} MiB) -> {} (scene {}x MSAA, CAD {}x MSAA, 3D bldgs={})",
        adapter_caps.name,
        adapter_caps.backend_label(),
        adapter_caps.dedicated_vram_mb,
        quality.resolved_tier.label(),
        quality.scene_sample_count,
        quality.cad_preview_sample_count,
        quality.buildings_3d,
    );

    let caps = surface.get_capabilities(&adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| !f.is_srgb())
        .unwrap_or(caps.formats[0]);

    let surface_config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width,
        height,
        present_mode: wgpu::PresentMode::AutoVsync,
        alpha_mode: caps.alpha_modes[0],
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
    };
    surface.configure(&device, &surface_config);

    let mut renderer = PlanetRenderer::new(&device, format, width, height, &geo);
    renderer.apply_quality(&device, &quality);
    let egui_ctx = egui::Context::default();
    let egui_state = egui_winit::State::new(
        egui_ctx.clone(),
        egui::ViewportId::ROOT,
        &window,
        Some(window.scale_factor() as f32),
        None,
        None,
    );
    let egui_renderer = egui_wgpu::Renderer::new(&device, format, None, 1, false);

    GpuState {
        window,
        surface,
        device,
        queue,
        surface_config,
        adapter_caps,
        quality,
        renderer,
        egui_ctx,
        egui_state,
        egui_renderer,
    }
}

pub fn run_app(config: AppConfig) {
    #[cfg(target_os = "linux")]
    if config.wallpaper_mode && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        match crate::wayland_wallpaper::run_wayland_wallpaper(config.clone()) {
            Ok(()) => return,
            Err(e) => {
                log::warn!(
                    "Wayland wlr-layer-shell wallpaper unavailable ({e}); falling back to standard window"
                );
            }
        }
    }

    let event_loop = EventLoop::<GpuState>::with_user_event()
        .build()
        .expect("create event loop");
    event_loop.set_control_flow(ControlFlow::Wait);

    #[cfg(target_arch = "wasm32")]
    {
        let proxy = event_loop.create_proxy();
        WASM_PROXY.with(|p| *p.borrow_mut() = Some(proxy));
        install_wasm_paste_listener();
    }

    let mut app = TerraApp::new(config);
    event_loop.run_app(&mut app).expect("run event loop");
}

#[cfg(not(target_arch = "wasm32"))]
pub fn render_headless_screenshot(
    mut config: AppConfig,
    out_path: &str,
    wait_live_secs: u64,
) -> Result<(), String> {
    let geo = GeoDataset::build_embedded();
    let mut init_tele = TelemetryState::new();
    if !config.layers.satellites {
        init_tele.selected = None;
    }
    let telemetry = Arc::new(std::sync::Mutex::new(init_tele));
    let egui_ctx = egui::Context::default();
    if wait_live_secs > 0 {
        spawn_feeds(telemetry.clone(), &config);
        if config.layers.weather_badges && config.initial_altitude_km <= 7_500.0 {
            request_regional_weather(
                telemetry.clone(),
                config.initial_lat_deg,
                config.initial_lon_deg,
                config.initial_altitude_km,
                config.relay_url.clone(),
            );
        }
        if config.layers.weather_wind && config.initial_altitude_km < 2_500.0 {
            request_regional_wind(
                telemetry.clone(),
                config.initial_lat_deg,
                config.initial_lon_deg,
                config.initial_altitude_km,
            );
        }
        if config.layers.street_detail && config.initial_altitude_km < 1_450.0 {
            request_vector_map_tiles(
                telemetry.clone(),
                config.initial_lat_deg,
                config.initial_lon_deg,
                config.initial_altitude_km,
                config.screenshot_width as f64 / config.screenshot_height.max(1) as f64,
                0.0,
                0.0,
                config.relay_url.clone(),
            );
        }
        if (config.layers.weather_stations || config.layers.weather_badges)
            && config.initial_altitude_km < 3_500.0
        {
            request_bbox_metars(
                telemetry.clone(),
                config.initial_lat_deg,
                config.initial_lon_deg,
                config.initial_altitude_km,
            );
        }
        if config.map_style.uses_satellite() {
            request_satellite_tiles(
                telemetry.clone(),
                config.initial_lat_deg,
                config.initial_lon_deg,
                config.initial_altitude_km,
                config.screenshot_width as f64 / config.screenshot_height.max(1) as f64,
                None,
                config.relay_url.clone(),
                config.satellite_highres_esri,
            );
        }
        if (config.layers.aircraft || config.layers.military_aircraft)
            && config.initial_altitude_km < 3_800.0
        {
            request_viewport_aircraft(
                telemetry.clone(),
                config.initial_lat_deg,
                config.initial_lon_deg,
                config.initial_altitude_km,
                config.relay_url.clone(),
            );
        }
        log::info!(
            "Waiting {wait_live_secs}s for live API telemetry (Space, Ocean, Seismic, Disasters, ADS-B, AIS, Aurora, Weather/Radar/GIBS, DSN, Lightning)..."
        );
        // Tick elapsed_sec so live lightning arrivals get fresh timestamps, and pump tile batches
        let aspect_hs = config.screenshot_width as f64 / config.screenshot_height.max(1) as f64;
        for step in 0..(wait_live_secs * 5) {
            if config.world_cams && config.render_hud_in_screenshot && step % 5 == 0 {
                cam_client::catalogue(&egui_ctx, &config);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            if let Ok(mut g) = telemetry.lock() {
                g.elapsed_sec = step as f32 * 0.2;
            }
            if config.map_style.uses_satellite() {
                request_satellite_tiles(
                    telemetry.clone(),
                    config.initial_lat_deg,
                    config.initial_lon_deg,
                    config.initial_altitude_km,
                    aspect_hs,
                    None,
                    config.relay_url.clone(),
                    config.satellite_highres_esri,
                );
            }
            if config.layers.weather_radar && config.initial_altitude_km < 3_000.0 {
                request_local_radar(
                    telemetry.clone(),
                    config.initial_lat_deg,
                    config.initial_lon_deg,
                    config.initial_altitude_km,
                );
            }
        }
    }

    let utc_now = Utc::now();
    let final_sec = wait_live_secs as f32 + 0.1;
    if let Ok(mut tele) = telemetry.lock() {
        tele.elapsed_sec = final_sec;
        tele.propagate_satellites(utc_now);
        // Optional headless target pre-selection for wireframe & dossier visual verification
        let mut headless_news_fetch: Option<String> = None;
        if let Some(ref kind) = config.screenshot_select_target {
            match kind.to_ascii_lowercase().as_str() {
                "nuclear" | "npp" => {
                    // Pick the nuclear plant closest to the requested --lat/--lon (so Sizewell B,
                    // Gravelines, Heysham, Chooz B etc. can all be inspected directly by coordinates!)
                    if let Some(p) = tele
                        .power_plants
                        .iter()
                        .filter(|p| p.kind == crate::feeds::global_intel::PowerPlantKind::Nuclear)
                        .min_by(|a, b| {
                            let da = crate::geodesy::haversine_km(
                                config.initial_lat_deg,
                                config.initial_lon_deg,
                                a.lat_deg,
                                a.lon_deg,
                            );
                            let db = crate::geodesy::haversine_km(
                                config.initial_lat_deg,
                                config.initial_lon_deg,
                                b.lat_deg,
                                b.lon_deg,
                            );
                            da.total_cmp(&db)
                        })
                    {
                        tele.selected = Some(SelectedTarget::PowerPlant(p.id.clone()));
                    }
                }
                other if other.starts_with("plant:") || other.starts_with("npp_") => {
                    let needle = other.trim_start_matches("plant:");
                    if let Some(p) = tele.power_plants.iter().find(|p| {
                        p.id.eq_ignore_ascii_case(needle)
                            || p.name.to_ascii_lowercase().contains(needle)
                    }) {
                        tele.selected = Some(SelectedTarget::PowerPlant(p.id.clone()));
                    }
                }
        // Prefer an airborne aircraft near the requested lat/lon for headless cockpit/chase testing!
                "aircraft" | "plane" | "b737" => {
                    let best = tele
                        .aircraft
                        .iter()
                        .filter(|a| !a.on_ground && a.alt_m >= 600.0 && a.velocity_mps >= 60.0)
                        .min_by(|a, b| {
                            let da = crate::geodesy::haversine_km(
                                config.initial_lat_deg,
                                config.initial_lon_deg,
                                a.lat_deg,
                                a.lon_deg,
                            );
                            let db = crate::geodesy::haversine_km(
                                config.initial_lat_deg,
                                config.initial_lon_deg,
                                b.lat_deg,
                                b.lon_deg,
                            );
                            da.total_cmp(&db)
                        });
                    if let Some(ac) = best
                        .or_else(|| {
                            tele.aircraft
                                .iter()
                                .find(|a| a.aircraft_type.starts_with("B73") || a.aircraft_type.starts_with("A32"))
                        })
                        .or_else(|| tele.aircraft.iter().find(|a| !a.aircraft_type.is_empty()))
                        .or_else(|| tele.aircraft.first())
                    {
                        tele.selected = Some(SelectedTarget::Aircraft(ac.icao24.clone()));
                    }
                }
                "datacenter" | "dc" => {
                    if let Some(d) = tele.datacenters.first() {
                        tele.selected = Some(SelectedTarget::Datacenter(d.id.clone()));
                    }
                }
                "weather" | "metar" => {
                    if let Some(s) = tele
                        .weather_stations
                        .iter()
                        .find(|s| s.icao_id == "EGLL" || s.icao_id == "EGPH")
                        .or_else(|| tele.weather_stations.first())
                    {
                        tele.selected = Some(SelectedTarget::WeatherStation(s.icao_id.clone()));
                    }
                }
                "ship" => {
                    if let Some(s) = tele.ships.values().next() {
                        tele.selected = Some(SelectedTarget::Ship(s.mmsi.clone()));
                    }
                }
                "train" | "rail" => {
                    if let Some(tr) = tele
                        .trains
                        .iter()
                        .min_by(|a, b| {
                            let da = crate::geodesy::haversine_km(
                                config.initial_lat_deg,
                                config.initial_lon_deg,
                                a.lat_deg,
                                a.lon_deg,
                            );
                            let db = crate::geodesy::haversine_km(
                                config.initial_lat_deg,
                                config.initial_lon_deg,
                                b.lat_deg,
                                b.lon_deg,
                            );
                            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                        })
                    {
                        tele.selected = Some(SelectedTarget::Train(tr.id.clone()));
                    }
                }
                "balloon" | "sonde" => {
                    if let Some(b) = tele.weather_balloons.first() {
                        tele.selected = Some(SelectedTarget::WeatherBalloon(b.id.clone()));
                    }
                }
                "chokepoint" | "strait" => {
                    if let Some(c) = tele.chokepoints.first() {
                        tele.selected = Some(SelectedTarget::Chokepoint(c.id.clone()));
                    }
                }
                "iss" | "station" => {
                    tele.selected = Some(SelectedTarget::Satellite(
                        crate::feeds::satellites::ISS_NORAD_ID,
                    ));
                }
                "news" | "article" => {
                    if let Some(nid) = tele.news_items.first().map(|n| n.id.clone()) {
                        tele.selected = Some(SelectedTarget::NewsItem(nid.clone()));
                        headless_news_fetch = Some(nid);
                    }
                }
                _ => {}
            }
        }
        if config.screenshot_open_dossier {
            tele.dossier_open = true;
        }
        drop(tele);
        if let Some(nid) = headless_news_fetch {
            request_news_article_body(telemetry.clone(), nid);
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
    }

    // Pre-fetch Live Nadir "VIEW BELOW" tiles for the selected target in headless screenshots
    if config.render_hud_in_screenshot && !config.screenshot_open_dossier && !config.screenshot_open_health {
        let maybe_nreq = telemetry.lock().ok().and_then(|tele| {
            let sel = tele.selected.as_ref()?;
            let nt = nadir_view::resolve_nadir_target(sel, &tele, &geo, utc_now)?;
            let (_, _, sun_dir) = geodesy::subsolar_point(utc_now);
            let sub_u = geodesy::geodetic_to_world_dvec3(nt.lat_deg, nt.lon_deg, 0.0).normalize();
            let is_night = nt.is_orbital && sub_u.dot(sun_dir) < -0.05;
            let z = feeds::satellite_tiles::select_nadir_zoom(
                nt.lat_deg,
                nt.base_swath_km,
                324.0,
                19,
            );
            Some((nt, z, is_night))
        });
        if let Some((nt, z, is_night)) = maybe_nreq {
            for _ in 0..16 {
                feeds::satellite_tiles::request_nadir_tiles(
                    telemetry.clone(),
                    nt.lat_deg,
                    nt.lon_deg,
                    nt.heading_deg,
                    z,
                    feeds::satellite_tiles::NadirImageryMode::Auto,
                    is_night,
                    config.relay_url.clone(),
                );
                let done = telemetry
                    .lock()
                    .map(|g| g.nadir_tiles.tiles.len() >= 9 && g.nadir_tiles.inflight.is_empty())
                    .unwrap_or(false);
                if done {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(220));
            }
        }
    }
    if let Ok(tele) = telemetry.lock() {
        log::info!(
            "Live weather/radar snapshot: global_wx={}, global_sat_v={} (imerg={}, ir={}, owm={}), global_radar_v={}, local_radar={}, vec_map={} (z={}, tiles={}, polys={}, segs={}, lbls={}), regional_wx={}, metars={}, news={}",
            tele.global_weather.valid,
            tele.global_sat_weather.version,
            tele.global_sat_weather.has_imerg,
            tele.global_sat_weather.has_sat_clouds,
            tele.global_sat_weather.has_owm,
            tele.global_radar.version,
            tele.local_radar.valid,
            tele.vector_scene.valid,
            tele.vector_scene.zoom,
            tele.vector_scene.tile_count,
            tele.vector_scene.poly_verts.len() / 3,
            tele.vector_scene.road_segs.len(),
            tele.vector_scene.labels.len(),
            tele.regional_weather.len(),
            tele.weather_stations.len(),
            tele.news_items.len(),
        );
        log::info!(
            "Live telemetry snapshot: sats={}, launches={}, neos={}, aircraft={}, ships={}, buoys={} (DART={}), argo={}, gliders={}, quakes={}, lightning={}, warnings={}, events={}, outages={}, gpsjam={}, plants={}, rad={}, hubs={}, dcs={}, dsn={}, aurora_max={}% (Kp={:.1}, SW={:?}km/s, XRAY={}, R{}S{}G{})",
            tele.satellites.len(),
            tele.launches.len(),
            tele.near_earth_objects.len(),
            tele.aircraft.len(),
            tele.ships.len(),
            tele.buoys.len(),
            tele.dart_count(),
            tele.argo_floats.len(),
            tele.gliders.len(),
            tele.earthquakes.len(),
            tele.lightning.len(),
            tele.weather_warnings.len(),
            tele.global_events.len(),
            tele.internet_outages.len(),
            tele.gps_jam_zones.len(),
            tele.power_plants.len(),
            tele.radiation_sensors.len(),
            tele.financial_hubs.len(),
            tele.datacenters.len(),
            tele.dsn_links.len(),
            tele.aurora.max_prob,
            tele.aurora.kp_index,
            tele.space_weather.solar_wind_kms,
            tele.space_weather.xray_class,
            tele.space_weather.r_scale,
            tele.space_weather.s_scale,
            tele.space_weather.g_scale,
        );
    }

    let width = config.screenshot_width.max(64);
    let height = config.screenshot_height.max(64);
    let mut camera = PlanetCamera::new(
        config.initial_lat_deg,
        config.initial_lon_deg,
        config.initial_altitude_km,
        width as f64 / height as f64,
    );
    camera.set_projection(config.projection);
    if config.projection == ProjectionMode::FlatMctl {
        camera.morph = 1.0;
        camera.flat_center = camera.target_flat_center;
        camera.flat_zoom = camera.target_flat_zoom;
    }

    // Optional headless Cockpit / Chase 3D flight view: bind to selected aircraft & stream forward tiles!
    if let Some(ref view_str) = config.screenshot_camera_view {
        let mode_str = view_str.trim().to_ascii_lowercase();
        if mode_str == "cockpit" || mode_str == "chase" {
            let ac_info = telemetry.lock().ok().and_then(|tele| {
                let icao = match &tele.selected {
                    Some(SelectedTarget::Aircraft(id)) => id.clone(),
                    _ => return None,
                };
                let ac = tele.aircraft.iter().find(|a| a.icao24 == icao)?;
                let kin = ac.current_kinematics(utc_now);
                let enrich = tele.aircraft_enrichment.get(&icao);
                let icao_type = enrich
                    .filter(|e| !e.icao_type.is_empty())
                    .map(|e| e.icao_type.as_str())
                    .unwrap_or(ac.aircraft_type.as_str());
                let wf_kind =
                    classify_aircraft_wireframe(icao_type, &ac.emitter_category, ac.is_military);
                let (cockpit_eye, chase_off) = get_solid_aircraft(wf_kind)
                    .map(|m| (m.anchors.cockpit_eye_local, m.anchors.chase_offset_local))
                    .unwrap_or((glam::vec3(16.0, 1.8, 0.0), glam::vec3(-48.0, 14.0, 0.0)));
                Some((
                    icao,
                    kin.lat_deg,
                    kin.lon_deg,
                    kin.alt_m,
                    kin.fuselage_heading_deg,
                    kin.pitch_deg,
                    kin.roll_deg,
                    cockpit_eye,
                    chase_off,
                ))
            });
            if let Some((icao, lat, lon, alt_m, hdg, pitch, roll, cockpit_eye, chase_off)) = ac_info
            {
                config.projection = ProjectionMode::Globe3D;
                let vm = if mode_str == "cockpit" {
                    CameraViewMode::Cockpit(icao)
                } else {
                    CameraViewMode::Chase(icao)
                };
                if let Some(ref ca) = config.screenshot_chase_angle {
                    camera.chase_angle = match ca.trim().to_ascii_lowercase().as_str() {
                        "close" | "tail" | "close-tail" => crate::camera::ChaseCameraAngle::CloseTail,
                        "wing" | "wing-view" => crate::camera::ChaseCameraAngle::WingView,
                        "top" | "overhead" => crate::camera::ChaseCameraAngle::Overhead,
                        _ => crate::camera::ChaseCameraAngle::RearQuarter,
                    };
                }
                camera.set_view_mode(vm);
                camera.update_flight_pose(
                    1.0,
                    lat,
                    lon,
                    alt_m,
                    hdg,
                    pitch,
                    roll,
                    cockpit_eye,
                    chase_off,
                );
                // Stream forward-looking vector & satellite tiles ahead of the aircraft!
                let aspect = width as f64 / height as f64;
                if config.layers.street_detail && config.map_style != crate::config::MapStyle::Satellite {
                    let lookahead_km = (alt_m / 1000.0 * 3.8).clamp(8.0, 55.0);
                    let (la, lo) = dead_reckon(lat, lon, 1_000.0, hdg, lookahead_km);
                    let stream_alt_km = (alt_m / 1000.0 * 7.5).clamp(24.0, 220.0);
                    request_vector_map_tiles(
                        telemetry.clone(),
                        la,
                        lo,
                        stream_alt_km,
                        aspect,
                        0.0,
                        0.0,
                        config.relay_url.clone(),
                    );
                }
                for _ in 0..24 {
                    if config.map_style.uses_satellite() {
                        request_satellite_tiles(
                            telemetry.clone(),
                            lat,
                            lon,
                            (alt_m / 1000.0).max(0.5),
                            aspect,
                            Some(hdg),
                            config.relay_url.clone(),
                            config.satellite_highres_esri,
                        );
                    }
                    std::thread::sleep(std::time::Duration::from_millis(180));
                }
            }
        }
    }

    pollster::block_on(async move {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: default_wgpu_backends(),
            ..Default::default()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
            .ok_or("No GPU adapter found for headless render")?;

        let adapter_caps = AdapterCaps::probe(&adapter);
        let device_desc = negotiate_device_descriptor(RuntimeHost::Headless, &adapter);
        let (device, queue) = adapter
            .request_device(&device_desc, None)
            .await
            .map_err(|e| format!("request_device: {e}"))?;
        let quality = RenderQuality::resolve(
            RuntimeHost::Headless,
            config.quality_preset,
            &adapter_caps,
            &config.quality_overrides,
            width,
            height,
        );
        log::info!(
            "Headless GPU: {} ({}, VRAM={:?} MiB) -> {}",
            adapter_caps.name,
            adapter_caps.backend_label(),
            adapter_caps.dedicated_vram_mb,
            quality.resolved_tier.label()
        );

        if config.initial_tilt_deg > 0.01 && !camera.view_mode.is_flight_view() {
            camera.tilt_deg = config.initial_tilt_deg.clamp(0.0, 55.0);
            camera.target_tilt_deg = camera.tilt_deg;
        }
        let target_format = wgpu::TextureFormat::Rgba8Unorm;
        let mut renderer = PlanetRenderer::new(&device, target_format, width, height, &geo);
        renderer.apply_quality(&device, &quality);
        if let Ok(mut tele) = telemetry.lock() {
            // Drain all decoded satellite tiles for headless screenshots (no per-frame 6-tile throttle!)
            while !tele.sat_tiles.ready_uploads.is_empty() {
                renderer.upload_satellite_tiles(&queue, &mut tele.sat_tiles);
            }
            renderer.prepare_frame(&device, &queue, &camera, &config, &tele, &geo, final_sec);
        }

        let target_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("HeadlessTarget"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let bytes_per_row = ((width * 4 + 255) / 256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ScreenshotReadback"),
            size: (bytes_per_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("HeadlessEncoder"),
        });
        renderer.render(&mut encoder, &target_view, &config);

        let mut headless_egui_cleanup: Option<(egui_wgpu::Renderer, Vec<egui::TextureId>)> = None;
        if config.render_hud_in_screenshot && config.show_hud {
            // Disable fade-in animations in static headless screenshots so Area panels render at full opacity
            egui_ctx.style_mut(|s| s.animation_time = 0.0);
            if config.world_cams && !config.wallpaper_mode {
                cam_ui::set_open(&egui_ctx, true);
            }
            if config.screenshot_open_health {
                egui_ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("terra_health_drawer_open"), true);
                });
            }
            let mut egui_renderer =
                egui_wgpu::Renderer::new(&device, target_format, None, 1, false);
            let screen_rect = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(width as f32, height as f32),
            );
            let mut full_output = egui::FullOutput::default();
            let mut pending_free: Vec<egui::TextureId> = Vec::new();
            // Run two passes so egui lays out panels, collapsers, and text galleys cleanly
            for pass_i in 0..2 {
                let raw_input = egui::RawInput {
                    screen_rect: Some(screen_rect),
                    time: Some((final_sec + pass_i as f32 * 0.5) as f64),
                    ..Default::default()
                };
                full_output = egui_ctx.run(raw_input, |ctx| {
                    if let Ok(mut tele) = telemetry.lock() {
                        tele.news_preset_active =
                            config.active_preset == Some(config::LayerPreset::News);
                        let _ = hud::draw_hud(
                            ctx,
                            &mut config,
                            &camera,
                            &mut tele,
                            &geo,
                            60.0,
                            width as f32,
                            height as f32,
                        );
                    }
                });
                for (id, image_delta) in &full_output.textures_delta.set {
                    egui_renderer.update_texture(&device, &queue, *id, image_delta);
                }
                pending_free.extend(full_output.textures_delta.free.iter().copied());
            }
            let tris = egui_ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
            let screen_descriptor = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [width, height],
                pixels_per_point: full_output.pixels_per_point,
            };
            egui_renderer.update_buffers(&device, &queue, &mut encoder, &tris, &screen_descriptor);
            {
                let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("HeadlessEguiHudPass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target_view,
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
                egui_renderer.render(&mut rpass.forget_lifetime(), &tris, &screen_descriptor);
            }
            headless_egui_cleanup = Some((egui_renderer, pending_free));
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        if let Some((mut egui_renderer, pending_free)) = headless_egui_cleanup {
            for id in &pending_free {
                egui_renderer.free_texture(id);
            }
        }

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("map recv: {e}"))?
            .map_err(|e| format!("map_async: {e:?}"))?;

        let data = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height as usize {
            let start = row * bytes_per_row as usize;
            rgba.extend_from_slice(&data[start..start + (width as usize * 4)]);
        }
        drop(data);
        readback.unmap();

        if let Some(parent) = std::path::Path::new(out_path).parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        image::save_buffer(out_path, &rgba, width, height, image::ColorType::Rgba8)
            .map_err(|e| format!("save PNG: {e}"))?;
        log::info!("Saved headless render to {out_path} ({width}x{height})");
        Ok(())
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub fn render_headless_video(
    mut config: AppConfig,
    out_mp4: &str,
    wait_live_secs: u64,
    duration_secs: u32,
    fps: u32,
    demo_script: Option<&str>,
) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let fps = fps.clamp(10, 60);
    let duration_secs = duration_secs.clamp(2, 60);
    let total_frames = duration_secs * fps;
    let width = (config.screenshot_width.max(320) / 2) * 2;
    let height = (config.screenshot_height.max(240) / 2) * 2;
    let script = demo_script.unwrap_or("").trim().to_ascii_lowercase();

    let geo = GeoDataset::build_embedded();
    let mut init_tele = TelemetryState::new();
    if !config.layers.satellites {
        init_tele.selected = None;
    }
    let telemetry = Arc::new(std::sync::Mutex::new(init_tele));
    let egui_ctx = egui::Context::default();

    if wait_live_secs > 0 {
        spawn_feeds(telemetry.clone(), &config);
        let aspect_hs = width as f64 / height as f64;
        if config.layers.street_detail && config.initial_altitude_km < 1_450.0 {
            request_vector_map_tiles(
                telemetry.clone(),
                config.initial_lat_deg,
                config.initial_lon_deg,
                config.initial_altitude_km,
                aspect_hs,
                0.0,
                0.0,
                config.relay_url.clone(),
            );
        }
        if config.layers.weather_badges && config.initial_altitude_km <= 7_500.0 {
            request_regional_weather(
                telemetry.clone(),
                config.initial_lat_deg,
                config.initial_lon_deg,
                config.initial_altitude_km,
                config.relay_url.clone(),
            );
        }
        if (config.layers.aircraft || config.layers.military_aircraft)
            && config.initial_altitude_km < 3_800.0
        {
            request_viewport_aircraft(
                telemetry.clone(),
                config.initial_lat_deg,
                config.initial_lon_deg,
                config.initial_altitude_km,
                config.relay_url.clone(),
            );
        }
        log::info!("Waiting {wait_live_secs}s for live API telemetry before recording {out_mp4}...");
        for step in 0..(wait_live_secs * 5) {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if let Ok(mut g) = telemetry.lock() {
                g.elapsed_sec = step as f32 * 0.2;
            }
            if config.map_style.uses_satellite() {
                request_satellite_tiles(
                    telemetry.clone(),
                    config.initial_lat_deg,
                    config.initial_lon_deg,
                    config.initial_altitude_km,
                    aspect_hs,
                    None,
                    config.relay_url.clone(),
                    config.satellite_highres_esri,
                );
            }
        }
    }

    // Pre-select target and fetch article/nadir data before recording starts
    let start_utc = Utc::now();
    if let Ok(mut tele) = telemetry.lock() {
        tele.propagate_satellites(start_utc);
        let mut news_fetch: Option<String> = None;
        if let Some(ref kind) = config.screenshot_select_target {
            match kind.to_ascii_lowercase().as_str() {
                "train" | "rail" => {
                    // Prefer a fast moving train near the initial coordinate so motion is obvious
                    let picked = tele
                        .trains
                        .iter()
                        .filter(|t| t.speed_kmh >= 22.0)
                        .min_by(|a, b| {
                            let da = crate::geodesy::haversine_km(
                                config.initial_lat_deg,
                                config.initial_lon_deg,
                                a.lat_deg,
                                a.lon_deg,
                            );
                            let db = crate::geodesy::haversine_km(
                                config.initial_lat_deg,
                                config.initial_lon_deg,
                                b.lat_deg,
                                b.lon_deg,
                            );
                            da.total_cmp(&db)
                        })
                        .or_else(|| tele.trains.first());
                    if let Some(tr) = picked {
                        tele.selected = Some(SelectedTarget::Train(tr.id.clone()));
                    }
                }
                "news" | "article" => {
                    if let Some(nid) = tele.news_items.first().map(|n| n.id.clone()) {
                        tele.selected = Some(SelectedTarget::NewsItem(nid.clone()));
                        news_fetch = Some(nid);
                    }
                }
                "balloon" | "sonde" => {
                    if let Some(b) = tele.weather_balloons.first() {
                        tele.selected = Some(SelectedTarget::WeatherBalloon(b.id.clone()));
                    }
                }
                _ => {}
            }
        }
        drop(tele);
        if let Some(nid) = news_fetch {
            request_news_article_body(telemetry.clone(), nid);
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }

    // Pre-warm nadir view tiles for selected target
    if config.render_hud_in_screenshot {
        let maybe_nreq = telemetry.lock().ok().and_then(|tele| {
            let sel = tele.selected.as_ref()?;
            let nt = nadir_view::resolve_nadir_target(sel, &tele, &geo, start_utc)?;
            let z = feeds::satellite_tiles::select_nadir_zoom(nt.lat_deg, nt.base_swath_km, 324.0, 19);
            Some((nt, z))
        });
        if let Some((nt, z)) = maybe_nreq {
            for _ in 0..10 {
                feeds::satellite_tiles::request_nadir_tiles(
                    telemetry.clone(),
                    nt.lat_deg,
                    nt.lon_deg,
                    nt.heading_deg,
                    z,
                    feeds::satellite_tiles::NadirImageryMode::Auto,
                    false,
                    config.relay_url.clone(),
                );
                let done = telemetry
                    .lock()
                    .map(|g| g.nadir_tiles.tiles.len() >= 9 && g.nadir_tiles.inflight.is_empty())
                    .unwrap_or(false);
                if done {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(160));
            }
        }
    }

    if let Some(parent) = std::path::Path::new(out_mp4).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }

    let mut ffmpeg = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "warning",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{width}x{height}"),
            "-r",
            &fps.to_string(),
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-preset",
            "fast",
            "-crf",
            "21",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            out_mp4,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("spawn ffmpeg: {e}"))?;
    let mut ff_in = ffmpeg
        .stdin
        .take()
        .ok_or_else(|| "ffmpeg stdin unavailable".to_string())?;

    let mut camera = PlanetCamera::new(
        config.initial_lat_deg,
        config.initial_lon_deg,
        config.initial_altitude_km,
        width as f64 / height as f64,
    );
    camera.set_projection(config.projection);
    if config.initial_tilt_deg > 0.01 {
        camera.tilt_deg = config.initial_tilt_deg.clamp(0.0, 55.0);
        camera.target_tilt_deg = camera.tilt_deg;
    }

    pollster::block_on(async move {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: default_wgpu_backends(),
            ..Default::default()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
            .ok_or("No GPU adapter found for headless video")?;
        let adapter_caps = AdapterCaps::probe(&adapter);
        let device_desc = negotiate_device_descriptor(RuntimeHost::Headless, &adapter);
        let (device, queue) = adapter
            .request_device(&device_desc, None)
            .await
            .map_err(|e| format!("request_device: {e}"))?;
        let quality = RenderQuality::resolve(
            RuntimeHost::Headless,
            config.quality_preset,
            &adapter_caps,
            &config.quality_overrides,
            width,
            height,
        );
        let target_format = wgpu::TextureFormat::Rgba8Unorm;
        let mut renderer = PlanetRenderer::new(&device, target_format, width, height, &geo);
        renderer.apply_quality(&device, &quality);

        let target_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("HeadlessVideoTarget"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let bytes_per_row = ((width * 4 + 255) / 256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("VideoReadback"),
            size: (bytes_per_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut egui_renderer = egui_wgpu::Renderer::new(&device, target_format, None, 1, false);
        egui_ctx.style_mut(|s| s.animation_time = 0.08);
        let screen_rect = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(width as f32, height as f32),
        );

        let mut frame_rgba = vec![0u8; (width * height * 4) as usize];
        let start_inst = std::time::Instant::now();
        let dt_target = 1.0_f64 / fps as f64;
        let aspect = width as f64 / height as f64;

        for frame_i in 0..total_frames {
            // Pace recording in real wall-clock time so live telemetry & train kinematics move naturally
            let target_t = frame_i as f64 * dt_target;
            let elapsed_now = start_inst.elapsed().as_secs_f64();
            if target_t > elapsed_now {
                std::thread::sleep(std::time::Duration::from_secs_f64(target_t - elapsed_now));
            }
            let t = target_t as f32;
            let frac = frame_i as f64 / total_frames.max(1) as f64;
            let smooth = frac * frac * (3.0 - 2.0 * frac);

            // Apply choreography script
            match script.as_str() {
                "uk-rail" => {
                    // Glide smoothly in over Central London & Elizabeth Line so moving trains are crystal clear
                    let alt = 58.0 + (16.0 - 58.0) * smooth;
                    let lat = 51.512 + 0.008 * (frac * std::f64::consts::PI).sin();
                    let lon = -0.140 + 0.045 * smooth;
                    camera.target_lat_deg = lat;
                    camera.target_lon_deg = lon;
                    camera.target_altitude_km = alt;
                    camera.lat_deg = lat;
                    camera.lon_deg = lon;
                    camera.altitude_km = alt;
                    camera.tilt_deg = 16.0 + 10.0 * smooth;
                    camera.target_tilt_deg = camera.tilt_deg;
                    if frame_i % (fps * 2) == 0 {
                        request_vector_map_tiles(
                            telemetry.clone(),
                            lat,
                            lon,
                            alt,
                            aspect,
                            0.0,
                            0.0,
                            config.relay_url.clone(),
                        );
                    }
                }
                "eu-rail" => {
                    // First half: zoom smoothly into Berlin (149 live VBB trains); second half: glide to Helsinki (FI)
                    let (lat, lon, alt) = if frac < 0.55 {
                        let f = frac / 0.55;
                        let s = f * f * (3.0 - 2.0 * f);
                        (52.515 + 0.01 * s, 13.38 + 0.06 * s, 68.0 + (24.0 - 68.0) * s)
                    } else if frac < 0.72 {
                        let f = (frac - 0.55) / 0.17;
                        let s = f * f * (3.0 - 2.0 * f);
                        let arc = (f * std::f64::consts::PI).sin();
                        (
                            52.525 + (60.20 - 52.525) * s,
                            13.44 + (24.94 - 13.44) * s,
                            24.0 + 900.0 * arc + (65.0 - 24.0) * s,
                        )
                    } else {
                        let f = (frac - 0.72) / 0.28;
                        let s = f * f * (3.0 - 2.0 * f);
                        (60.20 + 0.04 * s, 24.94 + 0.08 * s, 65.0 + (32.0 - 65.0) * s)
                    };
                    camera.lat_deg = lat;
                    camera.lon_deg = lon;
                    camera.altitude_km = alt;
                    camera.target_lat_deg = lat;
                    camera.target_lon_deg = lon;
                    camera.target_altitude_km = alt;
                    if frame_i == (total_frames as f64 * 0.73) as u32 {
                        if let Ok(mut tele) = telemetry.lock() {
                            if let Some(fi) = tele
                                .trains
                                .iter()
                                .filter(|tr| tr.country == "FI" && tr.speed_kmh > 40.0)
                                .min_by(|a, b| {
                                    let da = crate::geodesy::haversine_km(60.20, 24.94, a.lat_deg, a.lon_deg);
                                    let db = crate::geodesy::haversine_km(60.20, 24.94, b.lat_deg, b.lon_deg);
                                    da.total_cmp(&db)
                                })
                            {
                                tele.selected = Some(SelectedTarget::Train(fi.id.clone()));
                            }
                        }
                    }
                    if frame_i % (fps * 2) == 0 && alt < 300.0 {
                        request_vector_map_tiles(
                            telemetry.clone(),
                            lat,
                            lon,
                            alt,
                            aspect,
                            0.0,
                            0.0,
                            config.relay_url.clone(),
                        );
                    }
                }
                "news-health" => {
                    // Gently rotate globe; open undimmed Full Article Reader mid-clip, then [F8] Health Drawer
                    camera.update(dt_target as f32, true, 4.0);
                    let open_article = t >= 2.2 && t < 7.8;
                    let open_health = t >= 8.4;
                    if let Ok(mut tele) = telemetry.lock() {
                        tele.dossier_open = open_article;
                    }
                    egui_ctx.data_mut(|d| {
                        d.insert_temp(egui::Id::new("terra_health_drawer_open"), open_health);
                    });
                }
                "new-layers" => {
                    // Sweep across Europe -> Atlantic -> North America showing Phases 2-8 layers, then BIOSPHERE
                    let lon = 14.0 - 92.0 * smooth;
                    let lat = 44.0 - 12.0 * smooth;
                    let alt = 8_200.0 - 3_600.0 * (frac * std::f64::consts::PI).sin();
                    camera.lat_deg = lat;
                    camera.lon_deg = lon;
                    camera.altitude_km = alt;
                    camera.target_lat_deg = lat;
                    camera.target_lon_deg = lon;
                    camera.target_altitude_km = alt;
                    if frame_i == total_frames / 2 {
                        config.layers.apply_preset(config::LayerPreset::Biosphere);
                        config.active_preset = Some(config::LayerPreset::Biosphere);
                    }
                }
                "wave2-history" => {
                    // Showcase Wave 2 WSPR HF arcs + 3D GMN meteors + neutrinos, then [F8] live TimescaleDB stats, then [F9] live graphs!
                    camera.update(dt_target as f32, true, 5.0);
                    let show_health = t >= 4.0 && t < 8.2;
                    let show_hist = t >= 8.6;
                    if frame_i == (5.5 * fps as f32) as u32 {
                        crate::feeds::request_history_series(telemetry.clone(), config.relay_url.clone());
                    }
                    egui_ctx.data_mut(|d| {
                        d.insert_temp(egui::Id::new("terra_health_drawer_open"), show_health);
                    });
                    if let Ok(mut tele) = telemetry.lock() {
                        tele.wave2.history.open = show_hist;
                    }
                }
                _ => {
                    camera.update(dt_target as f32, config.auto_rotate, 3.0);
                }
            }

            let now = Utc::now();
            let sim_sec = wait_live_secs as f32 + t;
            if let Ok(mut tele) = telemetry.lock() {
                tele.elapsed_sec = sim_sec;
                if frame_i % 6 == 0 {
                    tele.propagate_satellites(now);
                }
                while !tele.sat_tiles.ready_uploads.is_empty() {
                    renderer.upload_satellite_tiles(&queue, &mut tele.sat_tiles);
                }
                renderer.prepare_frame(&device, &queue, &camera, &config, &tele, &geo, sim_sec);
            }

            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("HeadlessVideoEncoder"),
            });
            renderer.render(&mut encoder, &target_view, &config);

            let mut pending_free: Vec<egui::TextureId> = Vec::new();
            if config.render_hud_in_screenshot && config.show_hud {
                let raw_input = egui::RawInput {
                    screen_rect: Some(screen_rect),
                    time: Some(sim_sec as f64),
                    ..Default::default()
                };
                let full_output = egui_ctx.run(raw_input, |ctx| {
                    if let Ok(mut tele) = telemetry.lock() {
                        tele.news_preset_active =
                            config.active_preset == Some(config::LayerPreset::News);
                        let _ = hud::draw_hud(
                            ctx,
                            &mut config,
                            &camera,
                            &mut tele,
                            &geo,
                            fps as f32,
                            width as f32,
                            height as f32,
                        );
                    }
                });
                for (id, image_delta) in &full_output.textures_delta.set {
                    egui_renderer.update_texture(&device, &queue, *id, image_delta);
                }
                pending_free.extend(full_output.textures_delta.free.iter().copied());
                let tris = egui_ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
                let screen_descriptor = egui_wgpu::ScreenDescriptor {
                    size_in_pixels: [width, height],
                    pixels_per_point: full_output.pixels_per_point,
                };
                egui_renderer.update_buffers(&device, &queue, &mut encoder, &tris, &screen_descriptor);
                {
                    let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("HeadlessVideoHudPass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &target_view,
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
                    egui_renderer.render(&mut rpass.forget_lifetime(), &tris, &screen_descriptor);
                }
            }

            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(height),
                    },
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit(Some(encoder.finish()));

            let slice = readback.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            device.poll(wgpu::Maintain::Wait);
            rx.recv()
                .map_err(|e| format!("map recv: {e}"))?
                .map_err(|e| format!("map_async: {e:?}"))?;

            // Free egui textures strictly AFTER GPU submission + completion (never destroy in-flight textures)
            for id in &pending_free {
                egui_renderer.free_texture(id);
            }

            let data = slice.get_mapped_range();
            let row_bytes = width as usize * 4;
            for row in 0..height as usize {
                let src_start = row * bytes_per_row as usize;
                let dst_start = row * row_bytes;
                frame_rgba[dst_start..dst_start + row_bytes]
                    .copy_from_slice(&data[src_start..src_start + row_bytes]);
            }
            drop(data);
            readback.unmap();

            ff_in
                .write_all(&frame_rgba)
                .map_err(|e| format!("ffmpeg write frame {frame_i}: {e}"))?;
        }

        drop(ff_in);
        let status = ffmpeg
            .wait()
            .map_err(|e| format!("ffmpeg wait: {e}"))?;
        if !status.success() {
            return Err(format!("ffmpeg exited with status {status}"));
        }
        log::info!(
            "Saved headless live video to {out_mp4} ({width}x{height} @ {fps}fps, {duration_secs}s)"
        );
        Ok(())
    })
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static WASM_PROXY: std::cell::RefCell<Option<winit::event_loop::EventLoopProxy<GpuState>>> =
        const { std::cell::RefCell::new(None) };
    static WASM_PASTE_QUEUE: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(target_arch = "wasm32")]
fn install_wasm_paste_listener() {
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsCast;

    let Some(window) = web_sys::window() else {
        return;
    };
    let cb = Closure::<dyn FnMut(web_sys::ClipboardEvent)>::new(
        move |event: web_sys::ClipboardEvent| {
            if let Some(data) = event.clipboard_data() {
                if let Ok(text) = data.get_data("text/plain") {
                    let text = text.replace("\r\n", "\n");
                    if !text.is_empty() {
                        WASM_PASTE_QUEUE.with(|q| q.borrow_mut().push(text));
                    }
                }
            }
        },
    );
    let _ = window.add_event_listener_with_callback("paste", cb.as_ref().unchecked_ref());
    cb.forget();
}

#[cfg(target_arch = "wasm32")]
fn web_now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now())
        .unwrap_or(0.0)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn wasm_main() {
    console_error_panic_hook::set_once();
    let _ = console_log::init_with_level(log::Level::Info);
    let config = AppConfig::default();
    run_app(config);
}
