use std::sync::{Mutex, OnceLock};

use crate::config::{LayerPreset, ProjectionMode, StyleTheme};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;

/// Pending configuration updates pushed from Wallpaper Engine (or JS host)
/// into the active Rust application loop.
#[derive(Debug, Clone, Default)]
pub struct WallpaperBridgeState {
    pub pending_theme: Option<StyleTheme>,
    pub pending_projection: Option<ProjectionMode>,
    pub pending_preset: Option<LayerPreset>,
    pub pending_auto_rotate: Option<bool>,
    pub pending_crt_intensity: Option<f32>,
    pub pending_bloom: Option<f32>,
    pub pending_show_hud: Option<bool>,
    pub pending_wallpaper_mode: Option<bool>,
    pub pending_fps_limit: Option<u32>,
    pub pending_paused: Option<bool>,
    pub pending_layers: Option<Vec<(String, bool)>>,
    pub pending_openweather_key: Option<String>,
    pub pending_openwaters_key: Option<String>,
    pub pending_ais_key: Option<String>,
    pub pending_nasa_firms_key: Option<String>,
    pub pending_acled_key: Option<String>,
    pub pending_acled_email: Option<String>,
    pub pending_argovis_key: Option<String>,
    pub pending_relay_url: Option<String>,
}

impl WallpaperBridgeState {
    /// Returns `true` if no updates are currently queued.
    pub fn is_empty(&self) -> bool {
        self.pending_theme.is_none()
            && self.pending_projection.is_none()
            && self.pending_preset.is_none()
            && self.pending_auto_rotate.is_none()
            && self.pending_crt_intensity.is_none()
            && self.pending_bloom.is_none()
            && self.pending_show_hud.is_none()
            && self.pending_wallpaper_mode.is_none()
            && self.pending_fps_limit.is_none()
            && self.pending_paused.is_none()
            && self.pending_layers.is_none()
            && self.pending_openweather_key.is_none()
            && self.pending_openwaters_key.is_none()
            && self.pending_ais_key.is_none()
            && self.pending_nasa_firms_key.is_none()
            && self.pending_acled_key.is_none()
            && self.pending_acled_email.is_none()
            && self.pending_argovis_key.is_none()
            && self.pending_relay_url.is_none()
    }
}

fn bridge_store() -> &'static Mutex<WallpaperBridgeState> {
    static BRIDGE: OnceLock<Mutex<WallpaperBridgeState>> = OnceLock::new();
    BRIDGE.get_or_init(|| Mutex::new(WallpaperBridgeState::default()))
}

#[cfg(target_arch = "wasm32")]
fn with_bridge<F: FnOnce(&mut WallpaperBridgeState)>(f: F) {
    match bridge_store().lock() {
        Ok(mut guard) => f(&mut guard),
        Err(poisoned) => {
            log::warn!("Wallpaper bridge mutex poisoned; recovering inner state");
            f(&mut poisoned.into_inner());
        }
    }
}

/// Drains and returns all pending wallpaper bridge updates accumulated since the last call.
pub fn take_wallpaper_updates() -> WallpaperBridgeState {
    match bridge_store().lock() {
        Ok(mut guard) => std::mem::take(&mut *guard),
        Err(poisoned) => {
            log::warn!("Wallpaper bridge mutex poisoned; recovering and draining inner state");
            std::mem::take(&mut *poisoned.into_inner())
        }
    }
}

#[cfg(any(target_arch = "wasm32", test))]
#[cfg(target_arch = "wasm32")]
fn parse_projection_name(value: &str) -> Option<ProjectionMode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "0" | "globe" | "globe3d" | "globe-3d" | "globe_3d" | "3d" | "wgs84" => {
            Some(ProjectionMode::Globe3D)
        }
        "1" | "flat" | "flatmctl" | "flat-mctl" | "flat_mctl" | "2d" | "mctl"
        | "equirectangular" => Some(ProjectionMode::FlatMctl),
        _ => None,
    }
}

#[cfg(target_arch = "wasm32")]
fn parse_preset_name(value: &str) -> Option<LayerPreset> {
    LayerPreset::from_name(value)
}

#[cfg(any(target_arch = "wasm32", test))]
#[cfg(target_arch = "wasm32")]
fn normalize_layer_name(name: &str) -> String {
    name.trim().to_ascii_lowercase().replace('-', "_")
}

/// Sets the active visual theme from Wallpaper Engine / JS host.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_theme(name: &str) {
    if let Some(theme) = StyleTheme::from_name(name) {
        with_bridge(|state| state.pending_theme = Some(theme));
    } else {
        log::warn!("Ignoring unknown wallpaper theme: {:?}", name);
    }
}

/// Sets the map projection (`"globe"` / `"3d"` / `"0"` or `"flat"` / `"2d"` / `"1"`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_projection(mode: &str) {
    if let Some(projection) = parse_projection_name(mode) {
        with_bridge(|state| state.pending_projection = Some(projection));
    } else {
        log::warn!("Ignoring unknown wallpaper projection: {:?}", mode);
    }
}

/// Applies a named telemetry layer preset (`"all"`, `"weather"`, `"storms"`, `"aviation"`, `"maritime"`, `"defense"`, `"orbital"`, `"infra"`, `"seismic"`, `"clean"`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_preset(name: &str) {
    if let Some(preset) = parse_preset_name(name) {
        with_bridge(|state| state.pending_preset = Some(preset));
    } else {
        log::warn!("Ignoring unknown wallpaper layer preset: {:?}", name);
    }
}

/// Toggles a single named rendering/telemetry layer (e.g. `"satellites"`, `"shipping_lanes"`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_layer(name: &str, enabled: bool) {
    let key = normalize_layer_name(name);
    if key.is_empty() {
        return;
    }
    with_bridge(|state| {
        let layers = state.pending_layers.get_or_insert_with(Vec::new);
        if let Some(entry) = layers.iter_mut().find(|(existing, _)| existing == &key) {
            entry.1 = enabled;
        } else {
            layers.push((key, enabled));
        }
    });
}

/// Sets CRT post-processing intensity, clamped to `[0.0, 1.0]`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_crt_intensity(value: f32) {
    if value.is_finite() {
        let clamped = value.clamp(0.0, 1.0);
        with_bridge(|state| state.pending_crt_intensity = Some(clamped));
    }
}

/// Sets bloom glow strength, clamped to `[0.0, 2.0]`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_bloom(value: f32) {
    if value.is_finite() {
        let clamped = value.clamp(0.0, 2.0);
        with_bridge(|state| state.pending_bloom = Some(clamped));
    }
}

/// Enables or disables automatic globe rotation.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_auto_rotate(enabled: bool) {
    with_bridge(|state| state.pending_auto_rotate = Some(enabled));
}

/// Shows or hides the mission-control HUD overlay.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_show_hud(enabled: bool) {
    with_bridge(|state| state.pending_show_hud = Some(enabled));
}

/// Switches between interactive web app and passive Wallpaper Engine mode (keeps labels & attribution).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_wallpaper_mode(enabled: bool) {
    with_bridge(|state| state.pending_wallpaper_mode = Some(enabled));
}

/// Sets the host-requested FPS limit (from Wallpaper Engine `applyGeneralProperties`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_fps_limit(fps: u32) {
    if fps > 0 {
        with_bridge(|state| state.pending_fps_limit = Some(fps.clamp(10, 120)));
    }
}

/// Pauses or resumes rendering when Wallpaper Engine pauses background playback.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_paused(paused: bool) {
    with_bridge(|state| state.pending_paused = Some(paused));
}

/// Sets or clears the optional free OpenWeatherMap API key for global multi-zoom weather tiles.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_openweather_key(key: &str) {
    with_bridge(|state| state.pending_openweather_key = Some(key.trim().to_string()));
}

/// Sets or clears the optional free Open Waters AIS API key.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_openwaters_key(key: &str) {
    with_bridge(|state| state.pending_openwaters_key = Some(key.trim().to_string()));
}

/// Sets or clears the optional AISStream.io API key for live WebSocket vessels.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_aisstream_key(key: &str) {
    with_bridge(|state| state.pending_ais_key = Some(key.trim().to_string()));
}

/// Sets or clears the optional free NASA FIRMS MAP_KEY for orbital VIIRS thermal hotspots.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_nasa_firms_key(key: &str) {
    with_bridge(|state| state.pending_nasa_firms_key = Some(key.trim().to_string()));
}

/// Sets or clears the optional free ACLED API key for geolocated armed conflict events.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_acled_key(key: &str) {
    with_bridge(|state| state.pending_acled_key = Some(key.trim().to_string()));
}

/// Sets or clears the optional ACLED account email paired with the ACLED API key.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_acled_email(email: &str) {
    with_bridge(|state| state.pending_acled_email = Some(email.trim().to_string()));
}

/// Sets or clears the optional free Argovis API key for expanded robotic ocean float windows.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_argovis_key(key: &str) {
    with_bridge(|state| state.pending_argovis_key = Some(key.trim().to_string()));
}

/// Sets or clears the optional local CORS telemetry relay base URL (e.g. `http://127.0.0.1:8787`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_relay_url(url: &str) {
    with_bridge(|state| state.pending_relay_url = Some(url.trim().to_string()));
}

/// Attaches the given `winit` window behind desktop icons on Windows by spawning
/// and parenting it to the desktop `WorkerW` window spanning the virtual desktop.
#[cfg(windows)]
pub fn attach_to_desktop_wallpaper(window: &winit::window::Window) -> Result<(), String> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT};
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, FindWindowW, GetSystemMetrics, SendMessageTimeoutW, SetParent,
        SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, HWND_TOP, SMTO_NORMAL,
        SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOW, WS_BORDER,
        WS_CAPTION, WS_CHILD, WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    #[cfg(target_pointer_width = "64")]
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW as get_window_long, SetWindowLongPtrW as set_window_long,
    };
    #[cfg(target_pointer_width = "32")]
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW as get_window_long, SetWindowLongW as set_window_long,
    };

    fn wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    struct EnumState {
        shelldll_class: Vec<u16>,
        workerw_class: Vec<u16>,
        workerw: HWND,
    }

    unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut EnumState);
        let shell_view = FindWindowExW(hwnd, null_mut(), state.shelldll_class.as_ptr(), null());
        if !shell_view.is_null() {
            let candidate =
                FindWindowExW(null_mut(), hwnd, state.workerw_class.as_ptr(), null());
            if !candidate.is_null() {
                state.workerw = candidate;
                return 0; // stop enumeration
            }
        }
        1 // continue enumeration
    }

    let raw_handle = window
        .window_handle()
        .map_err(|e| format!("Failed to acquire native window handle: {e}"))?;

    let hwnd: HWND = match raw_handle.as_raw() {
        RawWindowHandle::Win32(win32) => win32.hwnd.get() as isize as HWND,
        other => {
            return Err(format!(
                "Expected Win32 window handle for WorkerW embedding, got {other:?}"
            ));
        }
    };

    if hwnd.is_null() {
        return Err("Win32 window handle was null".into());
    }

    let progman_class = wide_null("Progman");
    let workerw_class = wide_null("WorkerW");
    let shelldll_class = wide_null("SHELLDLL_DefView");

    // Safety: Win32 window manipulation using valid null-terminated UTF-16 class names
    // and a verified non-null HWND belonging to our winit window.
    unsafe {
        let progman = FindWindowW(progman_class.as_ptr(), null());
        if progman.is_null() {
            log::error!("Desktop wallpaper attach failed: Progman window not found");
            return Err("Could not locate Windows Progman shell window".into());
        }

        // Ask Progman to split out the desktop WorkerW layer behind SHELLDLL_DefView.
        let mut sm_result: usize = 0;
        let sm_ret = SendMessageTimeoutW(
            progman,
            0x052C,
            0x0000_000D,
            0x0000_0001,
            SMTO_NORMAL,
            1000,
            &mut sm_result,
        );
        if sm_ret == 0 {
            log::warn!(
                "SendMessageTimeoutW(0x052C, 0xD, 0x1) timed out or failed; retrying simple 0x052C"
            );
            let _ = SendMessageTimeoutW(
                progman,
                0x052C,
                0,
                0,
                SMTO_NORMAL,
                1000,
                &mut sm_result,
            );
        }

        let mut enum_state = EnumState {
            shelldll_class,
            workerw_class: workerw_class.clone(),
            workerw: null_mut(),
        };
        let _ = EnumWindows(
            Some(enum_windows_proc),
            (&mut enum_state as *mut EnumState) as LPARAM,
        );

        let mut target_parent = enum_state.workerw;
        if target_parent.is_null() {
            // Fallback for Windows 11 24H2+, where WorkerW may be a direct child of Progman.
            target_parent = FindWindowExW(progman, null_mut(), workerw_class.as_ptr(), null());
        }

        if target_parent.is_null() {
            log::error!(
                "Desktop wallpaper attach failed: no WorkerW window found after Progman 0x052C"
            );
            return Err(
                "Could not locate desktop WorkerW window behind desktop icons".into(),
            );
        }

        // Strip caption/border/sizing chrome and convert into a child window.
        let strip_style =
            (WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_POPUP) as isize;
        let cur_style = get_window_long(hwnd, GWL_STYLE) as isize;
        let new_style = (cur_style & !strip_style) | (WS_CHILD as isize);
        let _ = set_window_long(hwnd, GWL_STYLE, new_style as _);

        let cur_ex_style = get_window_long(hwnd, GWL_EXSTYLE) as isize;
        let new_ex_style =
            (cur_ex_style & !(WS_EX_APPWINDOW as isize)) | (WS_EX_TOOLWINDOW as isize);
        let _ = set_window_long(hwnd, GWL_EXSTYLE, new_ex_style as _);

        let prev_parent = SetParent(hwnd, target_parent);
        if prev_parent.is_null() {
            log::error!("SetParent(hwnd, WorkerW) failed (returned null)");
            return Err("SetParent to desktop WorkerW failed".into());
        }

        // Position across the entire virtual desktop (multi-monitor aware).
        // Convert the virtual-desktop top-left into the WorkerW client coordinate space
        // so negative-offset monitors align cleanly without double-offsetting.
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);

        let mut origin = POINT { x: vx, y: vy };
        let (px, py) = if ScreenToClient(target_parent, &mut origin) != 0 {
            (origin.x, origin.y)
        } else {
            (vx, vy)
        };

        let width = if vw > 0 { vw } else { 1920 };
        let height = if vh > 0 { vh } else { 1080 };

        let ok = SetWindowPos(
            hwnd,
            HWND_TOP,
            px,
            py,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
        if ok == 0 {
            log::warn!(
                "SetWindowPos returned 0 while sizing wallpaper window to ({px}, {py}, {width}x{height})"
            );
        }

        let _ = ShowWindow(hwnd, SW_SHOW);
        log::info!(
            "Attached window to desktop WorkerW ({target_parent:?}) at ({px}, {py}) [virtual ({vx}, {vy})] {width}x{height}"
        );
    }

    Ok(())
}

/// Non-Windows stub explaining supported wallpaper modes.
#[cfg(not(windows))]
pub fn attach_to_desktop_wallpaper(_window: &winit::window::Window) -> Result<(), String> {
    Err(
        "Native desktop WorkerW embedding is Windows-only; use --borderless --fullscreen or Web Wallpaper Engine"
            .into(),
    )
}
