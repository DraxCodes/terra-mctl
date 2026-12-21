//! Hardware-Probed Runtime Capability Tiers & Frame Diagnostics for TERRA-MCTL.
//!
//! Decouples Standalone Desktop hardware headroom from Browser (WASM) and Wallpaper Engine limits:
//! - Desktop devices negotiate full native `wgpu::Limits` (never browser WebGL2 downlevel caps).
//! - Real dedicated GPU VRAM is probed (Windows DXGI `DedicatedVideoMemory`, Linux DRM sysfs,
//!   plus discrete GPU model heuristic fallback) so high-VRAM GPUs (e.g., 16 GB RX 7800 XT / RTX 4080+)
//!   automatically receive `DesktopUltra` with 4x MSAA up to 4K and top-tier visuals out of the gate.
//! - Every visual toggle can be overridden individually by the user and persisted in `config.json`.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Execution environment hosting the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RuntimeHost {
    Desktop,
    Headless,
    Browser,
    WallpaperNative,
    WallpaperWeb,
}

impl RuntimeHost {
    pub fn detect(wallpaper_mode: bool, headless: bool) -> Self {
        if headless {
            return Self::Headless;
        }
        #[cfg(target_arch = "wasm32")]
        {
            if wallpaper_mode {
                Self::WallpaperWeb
            } else {
                Self::Browser
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if wallpaper_mode {
                Self::WallpaperNative
            } else {
                Self::Desktop
            }
        }
    }

    pub fn is_desktop_like(self) -> bool {
        matches!(self, Self::Desktop | Self::Headless)
    }

    pub fn is_wallpaper(self) -> bool {
        matches!(self, Self::WallpaperNative | Self::WallpaperWeb)
    }
}

/// User-selectable or hardware-auto-selected visual quality tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum QualityPreset {
    /// Automatically choose the highest tier the probed GPU can comfortably run.
    #[default]
    Auto,
    /// Maxed-out desktop visuals (4x MSAA up to 4K, 4x GPU CAD, 4K liveries, 3D buildings, multires bloom).
    DesktopUltra,
    /// High desktop visuals (4x MSAA up to 1440p, 4K MSAA toggleable, 4x GPU CAD, 2K liveries, 3D buildings).
    DesktopHigh,
    /// Balanced desktop/iGPU visuals (1x scene MSAA with toggle, 4x GPU CAD, 1K/procedural liveries).
    DesktopBalanced,
    /// Browser WebGPU / WebGL2 bounded memory profile.
    WebStandard,
    /// Low-power Wallpaper Engine / WorkerW desktop background profile.
    WallpaperEco,
}

impl QualityPreset {
    pub const ALL: [QualityPreset; 6] = [
        Self::Auto,
        Self::DesktopUltra,
        Self::DesktopHigh,
        Self::DesktopBalanced,
        Self::WebStandard,
        Self::WallpaperEco,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::DesktopUltra => "DESKTOP ULTRA",
            Self::DesktopHigh => "DESKTOP HIGH",
            Self::DesktopBalanced => "DESKTOP BALANCED",
            Self::WebStandard => "WEB STANDARD",
            Self::WallpaperEco => "WALLPAPER ECO",
        }
    }
}

/// Optional per-feature user overrides layered on top of the resolved quality preset.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QualityOverrides {
    /// Explicit override for 4x scene MSAA (None = hardware-probed tier default).
    pub scene_msaa_4x: Option<bool>,
    /// Explicit override for offscreen 4x MSAA GPU CAD wireframe viewport.
    pub gpu_cad_preview: Option<bool>,
    /// Explicit override for 3D extruded vector buildings at street zoom.
    pub buildings_3d: Option<bool>,
    /// Explicit override for multiresolution bloom pyramid.
    pub multires_bloom: Option<bool>,
    /// Explicit override for high-detail solid PBR aircraft & 3D cockpit interior.
    pub aircraft_high_detail: Option<bool>,
    /// Explicit override for target FPS cap in wallpaper mode (None = host default 30).
    pub wallpaper_fps_cap: Option<u32>,
}

/// Probed physical GPU adapter capabilities & VRAM budget.
#[derive(Debug, Clone)]
pub struct AdapterCaps {
    pub name: String,
    pub backend: wgpu::Backend,
    pub device_type: wgpu::DeviceType,
    pub vendor_id: u32,
    pub device_id: u32,
    pub dedicated_vram_mb: Option<u64>,
    pub hdr_renderable: bool,
    pub hdr_msaa4: bool,
    pub depth_msaa4: bool,
    pub supports_storage_buffers: bool,
    pub max_texture_dimension_2d: u32,
    pub max_texture_array_layers: u32,
}

impl AdapterCaps {
    pub fn probe(adapter: &wgpu::Adapter) -> Self {
        let info = adapter.get_info();
        let limits = adapter.limits();
        let downlevel = adapter.get_downlevel_capabilities();

        let hdr_feats = adapter.get_texture_format_features(wgpu::TextureFormat::Rgba16Float);
        let hdr_renderable = hdr_feats
            .allowed_usages
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
            && hdr_feats
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE);
        let hdr_msaa4 = hdr_renderable
            && hdr_feats
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4)
            && hdr_feats
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE);

        let depth_feats = adapter.get_texture_format_features(wgpu::TextureFormat::Depth32Float);
        let depth_msaa4 = depth_feats
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4);

        let dedicated_vram_mb =
            probe_dedicated_vram_mb(info.vendor, info.device, &info.name, info.device_type);

        let supports_storage_buffers = limits.max_storage_buffers_per_shader_stage >= 4
            && downlevel
                .flags
                .contains(wgpu::DownlevelFlags::VERTEX_STORAGE);

        Self {
            name: info.name,
            backend: info.backend,
            device_type: info.device_type,
            vendor_id: info.vendor,
            device_id: info.device,
            dedicated_vram_mb,
            hdr_renderable,
            hdr_msaa4,
            depth_msaa4,
            supports_storage_buffers,
            max_texture_dimension_2d: limits.max_texture_dimension_2d,
            max_texture_array_layers: limits.max_texture_array_layers,
        }
    }

    pub fn backend_label(&self) -> &'static str {
        match self.backend {
            wgpu::Backend::Dx12 => "DX12",
            wgpu::Backend::Vulkan => "Vulkan",
            wgpu::Backend::Metal => "Metal",
            wgpu::Backend::BrowserWebGpu => "WebGPU",
            wgpu::Backend::Gl => "WebGL/GL",
            _ => "GPU",
        }
    }

    /// True when this adapter is a verified high-VRAM discrete GPU (≥12 GiB) that can
    /// comfortably drive 4K 4x MSAA and maxed-out desktop shaders out of the gate.
    pub fn is_high_vram_discrete(&self) -> bool {
        if self.device_type != wgpu::DeviceType::DiscreteGpu {
            return false;
        }
        self.dedicated_vram_mb.unwrap_or(0) >= 11_500
    }
}

/// Concrete resolved runtime rendering budgets for the active host + GPU + overrides.
#[derive(Debug, Clone)]
pub struct RenderQuality {
    pub host: RuntimeHost,
    pub resolved_tier: QualityPreset,
    pub scene_sample_count: u32,
    pub cad_preview_sample_count: u32,
    pub gpu_cad_preview: bool,
    pub use_hdr_scene: bool,
    pub multires_bloom: bool,
    pub buildings_3d: bool,
    pub aircraft_high_detail: bool,
    pub livery_atlas_px: u32,
    pub scene_scale: f32,
    pub max_entities: usize,
    pub max_dynamic_line_verts: usize,
    pub max_vec_poly_verts: usize,
    pub max_vec_road_segs: usize,
    pub sat_atlas_layers: u32,
    pub wind_streamlines: usize,
    pub wind_steps: usize,
    pub target_fps_cap: Option<u32>,
}

impl RenderQuality {
    pub fn resolve(
        host: RuntimeHost,
        requested: QualityPreset,
        caps: &AdapterCaps,
        overrides: &QualityOverrides,
        viewport_w: u32,
        viewport_h: u32,
    ) -> Self {
        let resolved_tier = match requested {
            QualityPreset::Auto => auto_select_tier(host, caps),
            explicit => {
                // Never allow browser/wallpaper hosts to silently exceed their safety ceiling
                if host == RuntimeHost::Browser
                    && matches!(explicit, QualityPreset::DesktopUltra | QualityPreset::DesktopHigh)
                {
                    QualityPreset::WebStandard
                } else {
                    explicit
                }
            }
        };

        let is_4k_or_above = (viewport_w as u64 * viewport_h as u64) >= (3200 * 1800);
        let can_msaa4 = caps.hdr_msaa4 && caps.depth_msaa4;

        let mut q = match resolved_tier {
            QualityPreset::DesktopUltra | QualityPreset::Auto => Self {
                host,
                resolved_tier: QualityPreset::DesktopUltra,
                // ≥12 GB dGPUs (e.g., 16 GB RX 7800 XT) enable 4x MSAA even at 4K out of the gate!
                scene_sample_count: if can_msaa4 && (!is_4k_or_above || caps.is_high_vram_discrete()) {
                    4
                } else {
                    1
                },
                cad_preview_sample_count: if can_msaa4 { 4 } else { 1 },
                gpu_cad_preview: true,
                use_hdr_scene: caps.hdr_renderable,
                multires_bloom: true,
                buildings_3d: true,
                aircraft_high_detail: true,
                livery_atlas_px: 2048,
                scene_scale: 1.0,
                max_entities: 200_000,
                max_dynamic_line_verts: 524_288,
                max_vec_poly_verts: 2_000_000,
                max_vec_road_segs: 900_000,
                sat_atlas_layers: caps.max_texture_array_layers.min(256),
                wind_streamlines: 1_200,
                wind_steps: 14,
                target_fps_cap: None,
            },
            QualityPreset::DesktopHigh => Self {
                host,
                resolved_tier: QualityPreset::DesktopHigh,
                scene_sample_count: if can_msaa4 && !is_4k_or_above { 4 } else { 1 },
                cad_preview_sample_count: if can_msaa4 { 4 } else { 1 },
                gpu_cad_preview: true,
                use_hdr_scene: caps.hdr_renderable,
                multires_bloom: true,
                buildings_3d: true,
                aircraft_high_detail: true,
                livery_atlas_px: 1024,
                scene_scale: 1.0,
                max_entities: 100_000,
                max_dynamic_line_verts: 262_144,
                max_vec_poly_verts: 1_200_000,
                max_vec_road_segs: 600_000,
                sat_atlas_layers: caps.max_texture_array_layers.min(192),
                wind_streamlines: 800,
                wind_steps: 12,
                target_fps_cap: None,
            },
            QualityPreset::DesktopBalanced => Self {
                host,
                resolved_tier: QualityPreset::DesktopBalanced,
                scene_sample_count: 1,
                cad_preview_sample_count: if can_msaa4 { 4 } else { 1 },
                gpu_cad_preview: true,
                use_hdr_scene: caps.hdr_renderable,
                multires_bloom: true,
                buildings_3d: true,
                aircraft_high_detail: true,
                livery_atlas_px: 1024,
                scene_scale: 1.0,
                max_entities: 60_000,
                max_dynamic_line_verts: 131_072,
                max_vec_poly_verts: 650_000,
                max_vec_road_segs: 450_000,
                sat_atlas_layers: caps.max_texture_array_layers.min(128),
                wind_streamlines: 540,
                wind_steps: 10,
                target_fps_cap: None,
            },
            QualityPreset::WebStandard => Self {
                host,
                resolved_tier: QualityPreset::WebStandard,
                scene_sample_count: 1,
                cad_preview_sample_count: 1,
                gpu_cad_preview: caps.backend == wgpu::Backend::BrowserWebGpu,
                use_hdr_scene: false,
                multires_bloom: false,
                buildings_3d: false,
                aircraft_high_detail: false,
                livery_atlas_px: 512,
                scene_scale: 1.0,
                max_entities: 35_000,
                max_dynamic_line_verts: 65_536,
                max_vec_poly_verts: 350_000,
                max_vec_road_segs: 220_000,
                sat_atlas_layers: 64,
                wind_streamlines: 360,
                wind_steps: 8,
                target_fps_cap: None,
            },
            QualityPreset::WallpaperEco => {
                let high_vram_native =
                    host == RuntimeHost::WallpaperNative && caps.is_high_vram_discrete();
                Self {
                    host,
                    resolved_tier: QualityPreset::WallpaperEco,
                    scene_sample_count: if high_vram_native && can_msaa4 && !is_4k_or_above {
                        4
                    } else {
                        1
                    },
                    cad_preview_sample_count: 1,
                    gpu_cad_preview: false,
                    use_hdr_scene: caps.hdr_renderable && host == RuntimeHost::WallpaperNative,
                    multires_bloom: high_vram_native,
                    buildings_3d: high_vram_native,
                    aircraft_high_detail: false,
                    livery_atlas_px: 512,
                    scene_scale: if high_vram_native { 1.0 } else { 0.85 },
                    max_entities: if high_vram_native { 35_000 } else { 25_000 },
                    max_dynamic_line_verts: if high_vram_native { 65_536 } else { 32_768 },
                    max_vec_poly_verts: if high_vram_native { 350_000 } else { 200_000 },
                    max_vec_road_segs: if high_vram_native { 220_000 } else { 120_000 },
                    sat_atlas_layers: if high_vram_native { 96 } else { 48 },
                    wind_streamlines: if high_vram_native { 360 } else { 220 },
                    wind_steps: 6,
                    target_fps_cap: Some(overrides.wallpaper_fps_cap.unwrap_or(30).clamp(10, 120)),
                }
            }
        };

        // Apply explicit user overrides cleanly while respecting hardware capability ceilings
        if let Some(msaa) = overrides.scene_msaa_4x {
            q.scene_sample_count = if msaa && can_msaa4 { 4 } else { 1 };
        }
        if let Some(cad) = overrides.gpu_cad_preview {
            q.gpu_cad_preview = cad;
        }
        if let Some(b3d) = overrides.buildings_3d {
            q.buildings_3d = b3d;
        }
        if let Some(mb) = overrides.multires_bloom {
            q.multires_bloom = mb;
        }
        if let Some(ahd) = overrides.aircraft_high_detail {
            q.aircraft_high_detail = ahd;
        }
        q
    }
}

fn auto_select_tier(host: RuntimeHost, caps: &AdapterCaps) -> QualityPreset {
    match host {
        RuntimeHost::WallpaperNative | RuntimeHost::WallpaperWeb => QualityPreset::WallpaperEco,
        RuntimeHost::Browser => QualityPreset::WebStandard,
        RuntimeHost::Desktop | RuntimeHost::Headless => {
            if caps.is_high_vram_discrete() {
                QualityPreset::DesktopUltra
            } else if caps.device_type == wgpu::DeviceType::DiscreteGpu
                && caps.dedicated_vram_mb.unwrap_or(8_192) >= 7_500
            {
                QualityPreset::DesktopHigh
            } else {
                QualityPreset::DesktopBalanced
            }
        }
    }
}

/// Unified wgpu device negotiation used by BOTH interactive and headless renderers.
/// Standalone desktop gets full native GPU limits; WebGL2 downlevel caps are used ONLY on GL fallback.
pub fn negotiate_device_descriptor(
    host: RuntimeHost,
    adapter: &wgpu::Adapter,
) -> wgpu::DeviceDescriptor<'static> {
    let info = adapter.get_info();
    let adapter_limits = adapter.limits();

    let required_limits = if info.backend == wgpu::Backend::Gl || host == RuntimeHost::Browser {
        if info.backend == wgpu::Backend::BrowserWebGpu {
            wgpu::Limits::default().using_resolution(adapter_limits)
        } else {
            wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter_limits)
        }
    } else {
        // Native Desktop / Headless DX12, Vulkan, Metal: unlock full native GPU limits!
        wgpu::Limits::default().using_resolution(adapter_limits)
    };

    wgpu::DeviceDescriptor {
        label: Some("TerraDevice"),
        required_features: wgpu::Features::empty(),
        required_limits,
        memory_hints: if host.is_wallpaper() {
            wgpu::MemoryHints::MemoryUsage
        } else {
            wgpu::MemoryHints::Performance
        },
    }
}

/// Probe dedicated GPU VRAM in MiB using OS-native APIs with a discrete model heuristic fallback.
fn probe_dedicated_vram_mb(
    vendor_id: u32,
    device_id: u32,
    adapter_name: &str,
    device_type: wgpu::DeviceType,
) -> Option<u64> {
    #[cfg(windows)]
    if let Some(mb) = probe_dxgi_vram_mb(vendor_id, device_id, adapter_name) {
        return Some(mb);
    }

    #[cfg(target_os = "linux")]
    if let Some(mb) = probe_linux_drm_vram_mb(vendor_id, device_id) {
        return Some(mb);
    }

    let _ = (vendor_id, device_id);
    estimate_vram_from_name(adapter_name, device_type)
}

#[cfg(windows)]
fn probe_dxgi_vram_mb(vendor_id: u32, device_id: u32, adapter_name: &str) -> Option<u64> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1().ok()? };
    let mut best_fallback: Option<u64> = None;
    let needle = adapter_name.to_ascii_lowercase();

    for idx in 0..16 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        let vram_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
        if desc.VendorId == vendor_id && desc.DeviceId == device_id && vram_mb > 0 {
            return Some(vram_mb);
        }
        let end = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end]).to_ascii_lowercase();
        if !needle.is_empty() && (name.contains(&needle) || needle.contains(&name)) && vram_mb > 0 {
            best_fallback = Some(vram_mb);
        }
    }
    best_fallback
}

#[cfg(target_os = "linux")]
fn probe_linux_drm_vram_mb(vendor_id: u32, device_id: u32) -> Option<u64> {
    probe_linux_drm_vram_mb_in(std::path::Path::new("/sys/class/drm"), vendor_id, device_id)
}

#[cfg(target_os = "linux")]
fn probe_linux_drm_vram_mb_in(
    drm_dir: &std::path::Path,
    vendor_id: u32,
    device_id: u32,
) -> Option<u64> {
    let entries = std::fs::read_dir(drm_dir).ok()?;
    for entry in entries.flatten() {
        let dev = entry.path().join("device");
        let Ok(v_str) = std::fs::read_to_string(dev.join("vendor")) else {
            continue;
        };
        let Ok(d_str) = std::fs::read_to_string(dev.join("device")) else {
            continue;
        };
        let Ok(v) = u32::from_str_radix(v_str.trim().trim_start_matches("0x"), 16) else {
            continue;
        };
        let Ok(d) = u32::from_str_radix(d_str.trim().trim_start_matches("0x"), 16) else {
            continue;
        };
        if v == vendor_id && d == device_id {
            if let Ok(bytes_str) = std::fs::read_to_string(dev.join("mem_info_vram_total")) {
                if let Ok(bytes) = bytes_str.trim().parse::<u64>() {
                    return Some(bytes / (1024 * 1024));
                }
            }
        }
    }
    None
}

/// Fallback heuristic for environments where OS VRAM APIs are unavailable.
fn estimate_vram_from_name(name: &str, device_type: wgpu::DeviceType) -> Option<u64> {
    if device_type != wgpu::DeviceType::DiscreteGpu {
        return None;
    }
    let u = name.to_ascii_uppercase();
    // 16–32 GB flagship & upper-midrange cards
    for kw in [
        "5090", "5080", "5070 TI", "4090", "4080", "4070 TI SUPER", "3090",
        "7900 XTX", "7900 XT", "7900 GRE", "7800 XT", "9070 XT", "9070",
        "6950 XT", "6900 XT", "6800 XT", "6800", "ARC A770",
    ] {
        if u.contains(kw) {
            return Some(16_384);
        }
    }
    // 12 GB class
    for kw in [
        "5070", "4070", "3080 TI", "3080", "3060 12", "7700 XT", "6750 XT", "6700 XT", "B580",
    ] {
        if u.contains(kw) {
            return Some(12_288);
        }
    }
    // 8 GB class
    for kw in ["4060", "3070", "3060", "7600", "6650", "6600", "2080", "2070"] {
        if u.contains(kw) {
            return Some(8_192);
        }
    }
    None
}

/// Rolling raw frame-time & runtime diagnostics for the Client Status panel (no clamped-dt distortion).
#[derive(Debug, Clone)]
pub struct FrameDiagnostics {
    samples_ms: VecDeque<f32>,
    pub gpu_name: String,
    pub backend: String,
    pub dedicated_vram_mb: Option<u64>,
    pub active_tier_label: String,
    pub scene_sample_count: u32,
    pub cad_sample_count: u32,
    pub last_entity_count: usize,
    pub last_line_verts: usize,
}

impl Default for FrameDiagnostics {
    fn default() -> Self {
        Self {
            samples_ms: VecDeque::with_capacity(120),
            gpu_name: "Detecting GPU...".to_string(),
            backend: "wgpu".to_string(),
            dedicated_vram_mb: None,
            active_tier_label: "AUTO".to_string(),
            scene_sample_count: 1,
            cad_sample_count: 1,
            last_entity_count: 0,
            last_line_verts: 0,
        }
    }
}

impl FrameDiagnostics {
    pub fn set_adapter(&mut self, caps: &AdapterCaps, quality: &RenderQuality) {
        self.gpu_name = caps.name.clone();
        self.backend = caps.backend_label().to_string();
        self.dedicated_vram_mb = caps.dedicated_vram_mb;
        self.active_tier_label = quality.resolved_tier.label().to_string();
        self.scene_sample_count = quality.scene_sample_count;
        self.cad_sample_count = quality.cad_preview_sample_count;
    }

    pub fn record_frame_ms(&mut self, ms: f32) {
        if !ms.is_finite() || ms <= 0.0 || ms > 5000.0 {
            return;
        }
        if self.samples_ms.len() >= 120 {
            self.samples_ms.pop_front();
        }
        self.samples_ms.push_back(ms);
    }

    pub fn percentiles_ms(&self) -> (f32, f32, f32) {
        if self.samples_ms.is_empty() {
            return (16.7, 16.7, 16.7);
        }
        let mut sorted: Vec<f32> = self.samples_ms.iter().copied().collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let idx = |p: f32| -> f32 {
            let i = ((sorted.len() as f32 - 1.0) * p).round() as usize;
            sorted[i.min(sorted.len() - 1)]
        };
        (idx(0.50), idx(0.95), idx(0.99))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_caps(name: &str, device_type: wgpu::DeviceType, vram_mb: Option<u64>) -> AdapterCaps {
        AdapterCaps {
            name: name.to_string(),
            backend: wgpu::Backend::Dx12,
            device_type,
            vendor_id: 0x1002,
            device_id: 0x747E,
            dedicated_vram_mb: vram_mb,
            hdr_renderable: true,
            hdr_msaa4: true,
            depth_msaa4: true,
            supports_storage_buffers: true,
            max_texture_dimension_2d: 16384,
            max_texture_array_layers: 2048,
        }
    }

    #[test]
    fn rx_7800_xt_auto_selects_desktop_ultra_with_4k_msaa4() {
        let caps = mock_caps("AMD Radeon RX 7800 XT", wgpu::DeviceType::DiscreteGpu, Some(16_384));
        let q = RenderQuality::resolve(
            RuntimeHost::Desktop,
            QualityPreset::Auto,
            &caps,
            &QualityOverrides::default(),
            3840,
            2160,
        );
        assert_eq!(q.resolved_tier, QualityPreset::DesktopUltra);
        assert_eq!(q.scene_sample_count, 4);
        assert_eq!(q.cad_preview_sample_count, 4);
        assert!(q.gpu_cad_preview);
        assert!(q.buildings_3d);
        assert!(q.multires_bloom);
    }

    #[test]
    fn mid_vram_dgpu_selects_desktop_high_and_defers_4k_msaa_to_toggle() {
        let caps = mock_caps("NVIDIA RTX 4060", wgpu::DeviceType::DiscreteGpu, Some(8_192));
        let q_4k = RenderQuality::resolve(
            RuntimeHost::Desktop,
            QualityPreset::Auto,
            &caps,
            &QualityOverrides::default(),
            3840,
            2160,
        );
        assert_eq!(q_4k.resolved_tier, QualityPreset::DesktopHigh);
        assert_eq!(q_4k.scene_sample_count, 1);

        let q_1440 = RenderQuality::resolve(
            RuntimeHost::Desktop,
            QualityPreset::Auto,
            &caps,
            &QualityOverrides::default(),
            2560,
            1440,
        );
        assert_eq!(q_1440.scene_sample_count, 4);

        let q_4k_forced = RenderQuality::resolve(
            RuntimeHost::Desktop,
            QualityPreset::Auto,
            &caps,
            &QualityOverrides {
                scene_msaa_4x: Some(true),
                ..Default::default()
            },
            3840,
            2160,
        );
        assert_eq!(q_4k_forced.scene_sample_count, 4);
    }

    #[test]
    fn wallpaper_and_browser_never_leak_into_desktop() {
        let caps = mock_caps("AMD Radeon RX 7800 XT", wgpu::DeviceType::DiscreteGpu, Some(16_384));
        let q_wall = RenderQuality::resolve(
            RuntimeHost::WallpaperNative,
            QualityPreset::Auto,
            &caps,
            &QualityOverrides::default(),
            3840,
            2160,
        );
        assert_eq!(q_wall.resolved_tier, QualityPreset::WallpaperEco);
        assert_eq!(q_wall.target_fps_cap, Some(30));

        let q_web = RenderQuality::resolve(
            RuntimeHost::Browser,
            QualityPreset::Auto,
            &caps,
            &QualityOverrides::default(),
            1920,
            1080,
        );
        assert_eq!(q_web.resolved_tier, QualityPreset::WebStandard);
    }

    #[test]
    fn name_heuristic_identifies_high_vram_gpus() {
        assert_eq!(
            estimate_vram_from_name("AMD Radeon RX 7800 XT", wgpu::DeviceType::DiscreteGpu),
            Some(16_384)
        );
        assert_eq!(
            estimate_vram_from_name("Intel UHD Graphics 770", wgpu::DeviceType::IntegratedGpu),
            None
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_drm_probe_skips_connectors_and_finds_matching_card() {
        let root = std::env::temp_dir().join(format!("terra_drm_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("card0-DP-1")).unwrap();
        std::fs::write(root.join("version"), "drm 1.1.0\n").unwrap();

        let igpu = root.join("card0/device");
        std::fs::create_dir_all(&igpu).unwrap();
        std::fs::write(igpu.join("vendor"), "0x1002\n").unwrap();
        std::fs::write(igpu.join("device"), "0x164e\n").unwrap();
        std::fs::write(igpu.join("mem_info_vram_total"), "536870912\n").unwrap();

        let dgpu = root.join("card1/device");
        std::fs::create_dir_all(&dgpu).unwrap();
        std::fs::write(dgpu.join("vendor"), "0x1002\n").unwrap();
        std::fs::write(dgpu.join("device"), "0x747e\n").unwrap();
        std::fs::write(dgpu.join("mem_info_vram_total"), "17163091968\n").unwrap();

        assert_eq!(probe_linux_drm_vram_mb_in(&root, 0x1002, 0x747e), Some(16_368));
        assert_eq!(probe_linux_drm_vram_mb_in(&root, 0x1002, 0x164e), Some(512));
        assert_eq!(probe_linux_drm_vram_mb_in(&root, 0x10de, 0x2684), None);

        let _ = std::fs::remove_dir_all(&root);
    }
}
