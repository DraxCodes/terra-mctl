//! Opt-in, on-demand live video for the camera viewer & ISS live feeds.
//!
//! - Native Desktop builds:
//!   * Allowlisted Caltrans / Iowa DOT HLS streams decode via system `ffmpeg` into an egui texture.
//!   * YouTube live streams (World Cams + NASA ISS Live / Sen 4K SpaceTV-1) embed natively inside
//!     an in-window child WebView (`wry` / WebView2 on Windows, WKWebView on macOS, WebKitGTK on
//!     Linux) served from a strictly validated `127.0.0.1` loopback HTML host so YouTube receives
//!     a valid HTTP `Referer` (avoiding Error 153).
//! - Browser/WASM builds hand both HLS and YouTube playback to the DOM overlay in `web/cam_video.js`.
//!
//! Call [`show`] every frame inside the preview (never in wallpaper mode) and
//! [`sync_native_window`] (on native) or [`end_frame`] (on wasm/tests) once per frame after the HUD:
//! a frame without `show` stops playback and destroys any active WebView or ffmpeg child.

use std::sync::{Arc, Mutex, PoisonError};

use crate::hud::HudPalette;
use crate::worldcam::Camera;

#[cfg(not(target_arch = "wasm32"))]
use native::Session;
#[cfg(target_arch = "wasm32")]
use web::Session;

const HLS_ORIGIN: &str = "https://wzmedia.dot.ca.gov/";

/// Official curated ISS live video feeds embeddable on both Desktop and Web.
pub const ISS_LIVE_FEEDS: &[(&str, &str, &str, &str)] = &[
    (
        "iss-nasa-live",
        "NASA ISS LIVE",
        "-7rurBIgjgw",
        "https://www.nasa.gov/live/",
    ),
    (
        "iss-sen-4k",
        "SEN 4K SPACETV-1",
        "fO9e9jnhYK8",
        "https://www.sen.com/spacetv-1",
    ),
];

/// Desired native child WebView placement for the current frame (logical egui points).
#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
#[derive(Clone, Debug)]
struct DesiredWebView {
    key: String,
    youtube_id: String,
    rect_logical: egui::Rect,
}

enum Phase {
    Idle,
    Active(Session),
    Failed(String),
}

struct State {
    /// Identity of the camera `phase` belongs to.
    key: String,
    phase: Phase,
    /// Set by `show`, cleared by `end_frame`.
    shown: bool,
    /// Native YouTube WebView target recorded during `draw` and synced after `egui_ctx.run`.
    #[cfg(not(target_arch = "wasm32"))]
    desired_webview: Option<DesiredWebView>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            key: String::new(),
            phase: Phase::Idle,
            shown: false,
            #[cfg(not(target_arch = "wasm32"))]
            desired_webview: None,
        }
    }
}

/// What a running session reports after drawing one frame.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
enum Status {
    Playing,
    /// Stopped without an error, e.g. the viewer closed the overlay.
    Closed,
    Failed(String),
}

fn state(ctx: &egui::Context) -> Arc<Mutex<State>> {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<Mutex<State>>>(egui::Id::new("terra_cam_video"))
            .clone()
    })
}

/// Accept only documented DOT playlist paths, including their exact origin.
fn allowed_hls(url: &str) -> bool {
    if let Some(path) = url.strip_prefix("https://video.iowadot.gov/hls/") {
        let Some(stem) = path.strip_suffix("/playlist.m3u8") else {
            return false;
        };
        return stem.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        });
    }
    let Some(path) = url.strip_prefix(HLS_ORIGIN) else {
        return false;
    };
    let parts: Vec<&str> = path.split('/').collect();
    let [district, dirs @ .., stream, "playlist.m3u8"] = parts.as_slice() else {
        return false;
    };
    let segment = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-&".contains(&c))
    };
    district
        .strip_prefix('D')
        .is_some_and(|n| (1..=2).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit()))
        && dirs.iter().all(|s| segment(s))
        && segment(stream)
        && stream.ends_with(".stream")
}

pub fn valid_youtube(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
}

/// Draws the video controls & embedded viewport for `cam`.
///
/// Returns `true` while video is starting or playing, so the caller can hide the still.
/// Returns `false` when idle, failed, or when `cam` has no playable HLS or YouTube stream.
pub fn show(ui: &mut egui::Ui, cam: &Camera, pal: &HudPalette) -> bool {
    let shared = state(ui.ctx());
    let mut st = shared.lock().unwrap_or_else(PoisonError::into_inner);
    st.shown = true;

    let key = format!("{}|{}|{}", cam.id, cam.hls, cam.youtube);
    if st.key != key {
        st.key = key;
        st.phase = Phase::Idle;
        #[cfg(not(target_arch = "wasm32"))]
        {
            st.desired_webview = None;
        }
    }
    if !Session::playable(cam) {
        st.phase = Phase::Idle;
        #[cfg(not(target_arch = "wasm32"))]
        {
            st.desired_webview = None;
        }
        return false;
    }

    let button = |ui: &mut egui::Ui, label: &str| {
        ui.button(
            egui::RichText::new(label)
                .monospace()
                .color(pal.accent_bright),
        )
        .clicked()
    };

    let mut next = None;
    #[cfg(not(target_arch = "wasm32"))]
    let mut desired_wv: Option<DesiredWebView> = None;
    #[cfg(not(target_arch = "wasm32"))]
    let active_key = st.key.clone();

    let playing = match &mut st.phase {
        Phase::Idle => {
            let play_lbl = if !cam.youtube.is_empty() && cam.hls.is_empty() {
                "▶ PLAY LIVE EMBED"
            } else {
                "▶ PLAY LIVE VIDEO"
            };
            if button(ui, play_lbl) {
                match Session::start(cam) {
                    Ok(session) => next = Some(Phase::Active(session)),
                    Err(message) => next = Some(Phase::Failed(message)),
                }
                ui.ctx().request_repaint();
            }
            matches!(next, Some(Phase::Active(_)))
        }
        Phase::Active(session) => {
            #[cfg(not(target_arch = "wasm32"))]
            let status = session.draw(ui, pal, &active_key, &mut desired_wv);
            #[cfg(target_arch = "wasm32")]
            let status = session.draw(ui, pal);

            let stop = button(ui, "⏹ STOP VIDEO");
            match status {
                _ if stop => {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        desired_wv = None;
                    }
                    next = Some(Phase::Idle);
                }
                Status::Playing => {}
                Status::Closed => {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        desired_wv = None;
                    }
                    next = Some(Phase::Idle);
                }
                Status::Failed(message) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        desired_wv = None;
                    }
                    next = Some(Phase::Failed(message));
                }
            }
            next.is_none()
        }
        Phase::Failed(message) => {
            ui.label(
                egui::RichText::new(message.as_str())
                    .monospace()
                    .color(pal.warn),
            );
            if button(ui, "↻ RETRY VIDEO") {
                next = Some(Phase::Idle);
                ui.ctx().request_repaint();
            }
            false
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        st.desired_webview = desired_wv;
    }
    if let Some(phase) = next {
        st.phase = phase;
    }
    playing
}

/// Draws a multi-feed ISS Live Video selector (NASA ISS Live + Sen 4K SpaceTV-1) with inline
/// embedded playback on both Desktop and Web.
pub fn show_iss_live_feeds(
    ui: &mut egui::Ui,
    wallpaper_mode: bool,
    pal: &HudPalette,
    id_salt: &str,
) {
    let feed_id = egui::Id::new(("terra_iss_live_feed_idx", id_salt));
    let mut active_idx: usize = ui
        .ctx()
        .data_mut(|d| d.get_temp::<usize>(feed_id).unwrap_or(0))
        .min(ISS_LIVE_FEEDS.len().saturating_sub(1));

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (idx, (_, label, _, _)) in ISS_LIVE_FEEDS.iter().enumerate() {
            let selected = idx == active_idx;
            let btn = egui::Button::new(
                egui::RichText::new(*label)
                    .font(egui::FontId::monospace(9.0))
                    .color(if selected {
                        pal.accent_bright
                    } else {
                        pal.text_dim
                    })
                    .strong(),
            )
            .fill(if selected { pal.bg_active } else { pal.bg_deep })
            .stroke(egui::Stroke::new(
                1.0_f32,
                if selected { pal.accent } else { pal.border_dim },
            ));
            if ui.add(btn).clicked() {
                active_idx = idx;
            }
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(feed_id, active_idx));

    let (cam_id, name, yt_id, page) = ISS_LIVE_FEEDS[active_idx];
    let cam = Camera {
        id: format!("{id_salt}-{cam_id}"),
        name: name.to_string(),
        provider: if active_idx == 0 {
            "NASA".to_string()
        } else {
            "Sen SpaceTV-1".to_string()
        },
        youtube: yt_id.to_string(),
        page: page.to_string(),
        credit: if active_idx == 0 {
            "NASA Official Live ISS Stream".to_string()
        } else {
            "Sen 4K UHD Earth & Docking Cameras (ISS Bartolomeo)".to_string()
        },
        ..Camera::default()
    };

    if !wallpaper_mode {
        show(ui, &cam, pal);
        ui.horizontal_wrapped(|ui| {
            ui.hyperlink_to(
                egui::RichText::new("Source ↗")
                    .font(egui::FontId::monospace(9.0))
                    .color(pal.info),
                &cam.page,
            );
            ui.hyperlink_to(
                egui::RichText::new("YouTube ↗")
                    .font(egui::FontId::monospace(9.0))
                    .color(pal.info),
                format!("https://www.youtube.com/watch?v={yt_id}"),
            );
        });
    }
    ui.label(
        egui::RichText::new(&cam.credit)
            .font(egui::FontId::monospace(8.5))
            .color(pal.text_dim),
    );
}

/// Stops playback if [`show`] was not called since the previous `end_frame`.
pub fn end_frame(ctx: &egui::Context) {
    let shared = state(ctx);
    let mut st = shared.lock().unwrap_or_else(PoisonError::into_inner);
    if !std::mem::take(&mut st.shown) {
        st.phase = Phase::Idle;
        #[cfg(not(target_arch = "wasm32"))]
        {
            st.desired_webview = None;
        }
    }
}

/// Synchronizes the native child WebView2/WKWebView overlay with the current egui frame.
/// Must be called on the main window thread right after `egui_ctx.run(...)`.
#[cfg(not(target_arch = "wasm32"))]
pub fn sync_native_window(
    ctx: &egui::Context,
    window: &winit::window::Window,
    pixels_per_point: f32,
    hide_overlay: bool,
) {
    end_frame(ctx);
    let desired = {
        let shared = state(ctx);
        let st = shared.lock().unwrap_or_else(PoisonError::into_inner);
        st.desired_webview.clone()
    };
    if let Err(err) = native::sync_webview(window, desired.as_ref(), pixels_per_point, hide_overlay)
    {
        let shared = state(ctx);
        let mut st = shared.lock().unwrap_or_else(PoisonError::into_inner);
        st.phase = Phase::Failed(err);
        st.desired_webview = None;
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    use std::cell::RefCell;
    use std::io::{ErrorKind, Read, Write};
    use std::net::TcpListener;
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
    use std::time::{Duration, Instant};

    use super::{allowed_hls, valid_youtube, DesiredWebView, Status};
    use crate::hud::HudPalette;
    use crate::worldcam::Camera;

    const WIDTH: usize = 640;
    const HEIGHT: usize = 360;
    const FRAME_BYTES: usize = WIDTH * HEIGHT * 3;
    const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(30);
    const STALL_TIMEOUT: Duration = Duration::from_secs(20);
    /// The HUD stopped drawing (e.g. minimized window), so nobody is watching.
    const UNWATCHED_TIMEOUT: Duration = Duration::from_secs(10);

    // -----------------------------------------------------------------------
    // Localhost loopback embed host for native WebView2 / WKWebView YouTube iframes
    // -----------------------------------------------------------------------
    // YouTube rejects embedded iframes loaded from `data:` / `about:blank` origins
    // with Error 153 ("Video player configuration error") because no valid HTTP
    // Referer is sent. Serving a minimal 10-line HTML wrapper on `127.0.0.1:<ephemeral>`
    // guarantees a clean HTTP origin and strict-origin-when-cross-origin Referer.

    #[allow(dead_code)]
    fn embed_server_port() -> Result<u16, String> {
        static PORT: OnceLock<Result<u16, String>> = OnceLock::new();
        PORT.get_or_init(|| {
            let listener = TcpListener::bind("127.0.0.1:0")
                .map_err(|e| format!("Could not bind local video embed host: {e}"))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("Could not inspect local embed port: {e}"))?
                .port();
            std::thread::Builder::new()
                .name("terra-yt-embed".into())
                .spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let _ = handle_embed_conn(stream);
                    }
                })
                .map_err(|e| format!("Could not spawn embed server: {e}"))?;
            Ok(port)
        })
        .clone()
    }

    fn handle_embed_conn(mut stream: std::net::TcpStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut buf = [0u8; 1024];
        let n = stream.read(&mut buf)?;
        let req = std::str::from_utf8(&buf[..n]).unwrap_or("");
        let first_line = req.lines().next().unwrap_or("");
        let mut parts = first_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let path = parts.next().unwrap_or("");

        if method != "GET" {
            return stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        let id = path
            .strip_prefix("/yt/")
            .map(|p| p.split('?').next().unwrap_or(p))
            .unwrap_or("");
        if !valid_youtube(id) {
            return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }

        let body = format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"/>\
             <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"/>\
             <style>html,body{{margin:0;padding:0;width:100%;height:100%;background:#040a0e;overflow:hidden}}\
             iframe{{position:fixed;inset:0;width:100%;height:100%;border:0}}</style></head>\
             <body><iframe src=\"https://www.youtube.com/embed/{id}?autoplay=1&mute=1&playsinline=1&rel=0&modestbranding=1\" \
             title=\"Live Stream\" \
             allow=\"accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share; fullscreen\" \
             referrerpolicy=\"strict-origin-when-cross-origin\" allowfullscreen></iframe></body></html>"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
             Cache-Control: no-store\r\nReferrer-Policy: strict-origin-when-cross-origin\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(resp.as_bytes())
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    struct ActiveWebView {
        key: String,
        youtube_id: String,
        webview: wry::WebView,
        last_bounds: (i32, i32, u32, u32),
        visible: bool,
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    thread_local! {
        static NATIVE_WEBVIEW: RefCell<Option<ActiveWebView>> = const { RefCell::new(None) };
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub(super) fn sync_webview(
        window: &winit::window::Window,
        desired: Option<&DesiredWebView>,
        pixels_per_point: f32,
        hide_overlay: bool,
    ) -> Result<(), String> {
        NATIVE_WEBVIEW.with(|slot| {
            let mut guard = slot.borrow_mut();
            let Some(req) = desired else {
                *guard = None;
                return Ok(());
            };

            let ppp = pixels_per_point.max(0.5);
            let x = (req.rect_logical.min.x * ppp).round().max(0.0) as i32;
            let y = (req.rect_logical.min.y * ppp).round().max(0.0) as i32;
            let w = (req.rect_logical.width() * ppp).round().max(0.0) as u32;
            let h = (req.rect_logical.height() * ppp).round().max(0.0) as u32;
            let should_show = !hide_overlay && w >= 64 && h >= 44;

            if let Some(active) = guard.as_mut() {
                if active.key == req.key && active.youtube_id == req.youtube_id {
                    if should_show && active.last_bounds != (x, y, w, h) {
                        let bounds = wry::Rect {
                            position: wry::dpi::PhysicalPosition::new(x, y).into(),
                            size: wry::dpi::PhysicalSize::new(w, h).into(),
                        };
                        let _ = active.webview.set_bounds(bounds);
                        active.last_bounds = (x, y, w, h);
                    }
                    if active.visible != should_show {
                        let _ = active.webview.set_visible(should_show);
                        active.visible = should_show;
                    }
                    return Ok(());
                }
            }

            // Destroy prior WebView before creating the new one.
            *guard = None;

            if !should_show {
                return Ok(());
            }

            let port = embed_server_port()?;
            let url = format!("http://127.0.0.1:{port}/yt/{}", req.youtube_id);
            let bounds = wry::Rect {
                position: wry::dpi::PhysicalPosition::new(x, y).into(),
                size: wry::dpi::PhysicalSize::new(w, h).into(),
            };
            let webview = wry::WebViewBuilder::new()
                .with_url(&url)
                .with_bounds(bounds)
                .with_autoplay(true)
                .with_background_color((4, 10, 14, 255))
                .build_as_child(window)
                .map_err(|e| {
                    format!("In-app YouTube embed unavailable ({e}) — use YouTube ↗ link")
                })?;

            *guard = Some(ActiveWebView {
                key: req.key.clone(),
                youtube_id: req.youtube_id.clone(),
                webview,
                last_bounds: (x, y, w, h),
                visible: true,
            });
            Ok(())
        })
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    pub(super) fn sync_webview(
        _window: &winit::window::Window,
        _desired: Option<&DesiredWebView>,
        _pixels_per_point: f32,
        _hide_overlay: bool,
    ) -> Result<(), String> {
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Native HLS (`ffmpeg`) + YouTube (`wry`) Session
    // -----------------------------------------------------------------------

    struct Feed {
        /// Newest undisplayed frame; older ones are overwritten.
        frame: Option<Vec<u8>>,
        last_frame: Option<Instant>,
        last_drawn: Instant,
        ended: bool,
    }

    fn lock(feed: &Mutex<Feed>) -> MutexGuard<'_, Feed> {
        feed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One `ffmpeg` process. Dropping it kills and reaps the child.
    pub(super) struct HlsSession {
        child: Child,
        feed: Arc<Mutex<Feed>>,
        started: Instant,
        texture: Option<egui::TextureHandle>,
    }

    impl Drop for HlsSession {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    pub(super) enum Session {
        Hls(HlsSession),
        YouTube { id: String },
    }

    pub(super) fn ffmpeg_command(url: &str) -> Command {
        let filter = format!(
            "fps=10,scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=decrease,\
             pad={WIDTH}:{HEIGHT}:(ow-iw)/2:(oh-ih)/2"
        );
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-hide_banner", "-loglevel", "quiet", "-nostdin"])
            // Input options: network TLS only, never file/pipe/concat/device inputs.
            .args(["-protocol_whitelist", "https,tls,tcp"])
            .args(["-rw_timeout", "15000000", "-re", "-f", "hls", "-i", url])
            .args(["-an", "-sn", "-dn", "-vf", &filter])
            .args(["-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd
    }

    impl Session {
        pub(super) fn playable(cam: &Camera) -> bool {
            if allowed_hls(&cam.hls) {
                return true;
            }
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            if valid_youtube(&cam.youtube) {
                return true;
            }
            false
        }

        pub(super) fn start(cam: &Camera) -> Result<Self, String> {
            if allowed_hls(&cam.hls) {
                return Self::spawn(ffmpeg_command(&cam.hls));
            }
            if valid_youtube(&cam.youtube) {
                // Ensure the loopback HTML host binds cleanly before entering Active state.
                let _ = embed_server_port()?;
                return Ok(Self::YouTube {
                    id: cam.youtube.clone(),
                });
            }
            Err("Video source is not allowed".into())
        }

        pub(super) fn spawn(mut cmd: Command) -> Result<Self, String> {
            let mut child = cmd
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| match e.kind() {
                    ErrorKind::NotFound => {
                        "In-app video needs ffmpeg installed and on PATH".to_string()
                    }
                    _ => format!("Could not start ffmpeg: {e}"),
                })?;
            let stdout = child.stdout.take();
            let started = Instant::now();
            let feed = Arc::new(Mutex::new(Feed {
                frame: None,
                last_frame: None,
                last_drawn: started,
                ended: false,
            }));
            let session = HlsSession {
                child,
                feed: feed.clone(),
                started,
                texture: None,
            };
            let mut stdout = stdout.ok_or("ffmpeg has no output pipe")?;
            std::thread::Builder::new()
                .name("cam-video".into())
                .spawn(move || {
                    let mut buf = vec![0; FRAME_BYTES];
                    while stdout.read_exact(&mut buf).is_ok() {
                        let mut f = lock(&feed);
                        if f.last_drawn.elapsed() > UNWATCHED_TIMEOUT {
                            break;
                        }
                        let spare = f.frame.take().unwrap_or_else(|| vec![0; FRAME_BYTES]);
                        f.frame = Some(std::mem::replace(&mut buf, spare));
                        f.last_frame = Some(Instant::now());
                    }
                    lock(&feed).ended = true;
                })
                .map_err(|e| format!("Could not start video reader: {e}"))?;
            Ok(Self::Hls(session))
        }

        pub(super) fn draw(
            &mut self,
            ui: &mut egui::Ui,
            pal: &HudPalette,
            key: &str,
            desired_wv: &mut Option<DesiredWebView>,
        ) -> Status {
            match self {
                Self::YouTube { id } => {
                    let width = ui.available_width().clamp(220.0, 640.0);
                    let size = egui::vec2(width, width * 9.0 / 16.0);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let visible = rect.intersect(ui.clip_rect());

                    ui.painter().rect_filled(rect, 2.0, pal.bg_deep);
                    ui.painter().rect_stroke(
                        rect,
                        2.0,
                        egui::Stroke::new(1.0_f32, pal.border_dim),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "YOUTUBE LIVE EMBED",
                        egui::FontId::monospace(11.0),
                        pal.text_dim,
                    );

                    *desired_wv = Some(DesiredWebView {
                        key: key.to_string(),
                        youtube_id: id.clone(),
                        rect_logical: visible,
                    });
                    Status::Playing
                }
                Self::Hls(hls) => {
                    let (frame, last_frame, ended) = {
                        let mut f = lock(&hls.feed);
                        if f.last_drawn.elapsed() > UNWATCHED_TIMEOUT {
                            return Status::Closed;
                        }
                        f.last_drawn = Instant::now();
                        (f.frame.take(), f.last_frame, f.ended)
                    };
                    if ended {
                        return Status::Failed(
                            if last_frame.is_some() {
                                "Live stream ended"
                            } else {
                                "Live stream unavailable"
                            }
                            .into(),
                        );
                    }
                    let stalled = match last_frame {
                        Some(at) => at.elapsed() > STALL_TIMEOUT,
                        None => hls.started.elapsed() > FIRST_FRAME_TIMEOUT,
                    };
                    if stalled {
                        return Status::Failed("Live stream stalled".into());
                    }

                    if let Some(rgb) = frame {
                        let image = egui::ColorImage::from_rgb([WIDTH, HEIGHT], &rgb);
                        match &mut hls.texture {
                            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                            None => {
                                hls.texture = Some(ui.ctx().load_texture(
                                    "cam_video",
                                    image,
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                        }
                    }

                    let width = ui.available_width().min(WIDTH as f32);
                    let size = egui::vec2(width, width * HEIGHT as f32 / WIDTH as f32);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    if let Some(texture) = &hls.texture {
                        egui::Image::new(texture).paint_at(ui, rect);
                    } else {
                        ui.painter().rect_filled(rect, 2.0, pal.bg_deep);
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "CONNECTING…",
                            egui::FontId::monospace(12.0),
                            pal.text_dim,
                        );
                    }
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                    Status::Playing
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::prelude::*;

    use super::{allowed_hls, valid_youtube, Status};
    use crate::hud::HudPalette;
    use crate::worldcam::Camera;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(catch, js_namespace = terraCamVideo, js_name = start)]
        fn js_start(key: &str, title: &str, hls: &str, youtube: &str) -> Result<bool, JsValue>;
        #[wasm_bindgen(catch, js_namespace = terraCamVideo, js_name = isActive)]
        fn js_is_active(key: &str) -> Result<bool, JsValue>;
        #[wasm_bindgen(catch, js_namespace = terraCamVideo, js_name = stop)]
        fn js_stop(key: &str) -> Result<(), JsValue>;
        #[wasm_bindgen(catch, js_namespace = terraCamVideo, js_name = theme)]
        fn js_theme(fg: &str, bg: &str) -> Result<(), JsValue>;
    }

    /// One DOM overlay. Dropping it removes the overlay and its media.
    pub(super) struct Session {
        key: String,
        palette: Option<(egui::Color32, egui::Color32)>,
    }

    impl Drop for Session {
        fn drop(&mut self) {
            let _ = js_stop(&self.key);
        }
    }

    impl Session {
        pub(super) fn playable(cam: &Camera) -> bool {
            if allowed_hls(&cam.hls) {
                return true;
            }
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            if valid_youtube(&cam.youtube) {
                return true;
            }
            false
        }

        pub(super) fn start(cam: &Camera) -> Result<Self, String> {
            let hls = if allowed_hls(&cam.hls) { &cam.hls } else { "" };
            let youtube = if valid_youtube(&cam.youtube) {
                &cam.youtube
            } else {
                ""
            };
            let key = format!("{}|{}|{}", cam.id, hls, youtube);
            match js_start(&key, &cam.name, hls, youtube) {
                Ok(true) => Ok(Self { key, palette: None }),
                _ => Err("In-browser video is unavailable here".into()),
            }
        }

        pub(super) fn draw(&mut self, ui: &mut egui::Ui, pal: &HudPalette) -> Status {
            if !js_is_active(&self.key).unwrap_or(false) {
                return Status::Closed;
            }
            let pair = (pal.accent_bright, pal.bg_deep);
            if self.palette != Some(pair) {
                let hex = |color: egui::Color32| {
                    let [r, g, b, _] = color.to_srgba_unmultiplied();
                    format!("#{r:02x}{g:02x}{b:02x}")
                };
                let _ = js_theme(&hex(pair.0), &hex(pair.1));
                self.palette = Some(pair);
            }
            ui.label(
                egui::RichText::new("LIVE VIDEO IN OVERLAY")
                    .monospace()
                    .color(pal.text_dim),
            );
            Status::Playing
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::process::Command;
    use std::time::{Duration, Instant};

    use super::*;

    const URL: &str = "https://wzmedia.dot.ca.gov/D7/CCTV-196.stream/playlist.m3u8";

    #[test]
    fn allows_only_caltrans_playlists() {
        assert!(allowed_hls(URL));
        assert!(allowed_hls(
            "https://wzmedia.dot.ca.gov/D12/SB5SO57&22.stream/playlist.m3u8"
        ));
        assert!(allowed_hls(
            "https://video.iowadot.gov/hls/ankeny/dmtv100lb/playlist.m3u8"
        ));
        assert!(!allowed_hls(
            "https://video.iowadot.gov/hls/../secret/playlist.m3u8"
        ));
        assert!(allowed_hls(
            "https://wzmedia.dot.ca.gov/D12/a_b/C.1.stream/playlist.m3u8"
        ));
        for bad in [
            "",
            "file:///etc/passwd",
            "concat:https://wzmedia.dot.ca.gov/D7/a.stream/playlist.m3u8",
            "http://wzmedia.dot.ca.gov/D7/a.stream/playlist.m3u8",
            "https://wzmedia.dot.ca.gov.example.com/D7/a.stream/playlist.m3u8",
            "https://wzmedia.dot.ca.gov@example.com/D7/a.stream/playlist.m3u8",
            "https://wzmedia.dot.ca.gov:444/D7/a.stream/playlist.m3u8",
            "https://wzmedia.dot.ca.gov/D7/playlist.m3u8",
            "https://wzmedia.dot.ca.gov/a.stream/playlist.m3u8",
            "https://wzmedia.dot.ca.gov/D/a.stream/playlist.m3u8",
            "https://wzmedia.dot.ca.gov/D7/../a.stream/playlist.m3u8",
            "https://wzmedia.dot.ca.gov/D7/%2e%2e/a.stream/playlist.m3u8",
            "https://wzmedia.dot.ca.gov/D7//a.stream/playlist.m3u8",
            "https://wzmedia.dot.ca.gov/D7/a.stream/playlist.m3u8?x=1",
            "https://wzmedia.dot.ca.gov/D7/a.stream/other.m3u8",
            "https://wzmedia.dot.ca.gov/D7/a b.stream/playlist.m3u8",
        ] {
            assert!(!allowed_hls(bad), "{bad}");
        }
    }

    #[test]
    fn youtube_ids_are_exactly_eleven_safe_characters() {
        assert!(valid_youtube("aZ09_-aZ09_"));
        assert!(valid_youtube("-7rurBIgjgw"));
        assert!(valid_youtube("fO9e9jnhYK8"));
        for bad in ["", "short", "twelvechars1", "abc?autopla", "abc/../defg"] {
            assert!(!valid_youtube(bad), "{bad}");
        }
    }

    #[test]
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    fn native_youtube_cameras_are_playable() {
        let yt_cam = Camera {
            id: "yt".into(),
            youtube: "-7rurBIgjgw".into(),
            ..Camera::default()
        };
        assert!(Session::playable(&yt_cam));
        let sess = Session::start(&yt_cam).expect("native YouTube session starts cleanly");
        assert!(matches!(sess, Session::YouTube { ref id } if id == "-7rurBIgjgw"));
    }

    #[test]
    fn ffmpeg_restricts_protocols_before_the_input() {
        let cmd = native::ffmpeg_command(URL);
        assert_eq!(cmd.get_program(), "ffmpeg");
        let args: Vec<_> = cmd.get_args().map(|a| a.to_str().unwrap()).collect();
        let at = |wanted: &str| args.iter().position(|a| *a == wanted).unwrap();
        assert_eq!(args[at("-protocol_whitelist") + 1], "https,tls,tcp");
        assert!(at("-protocol_whitelist") < at("-i"));
        assert_eq!(args[at("-i") + 1], URL);
    }

    #[test]
    fn missing_ffmpeg_is_explained() {
        let error = Session::spawn(Command::new("terra-no-such-ffmpeg"))
            .err()
            .unwrap();
        assert!(error.contains("ffmpeg installed"), "{error}");
    }

    fn stalled() -> Session {
        let cmd = if cfg!(windows) {
            let mut c = Command::new("ping");
            c.args(["-n", "60", "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("60");
            c
        };
        Session::spawn(cmd).unwrap()
    }

    fn is_active(ctx: &egui::Context) -> bool {
        matches!(state(ctx).lock().unwrap().phase, Phase::Active(_))
    }

    fn camera(hls: &str) -> Camera {
        Camera {
            id: "a".into(),
            hls: hls.into(),
            ..Camera::default()
        }
    }

    fn activate(ctx: &egui::Context, cam: &Camera) {
        let shared = state(ctx);
        let mut st = shared.lock().unwrap();
        st.key = format!("{}|{}|{}", cam.id, cam.hls, cam.youtube);
        st.phase = Phase::Active(stalled());
        st.shown = true;
    }

    fn palette() -> HudPalette {
        let c = egui::Color32::WHITE;
        HudPalette {
            bg: c,
            bg_deep: c,
            bg_hover: c,
            bg_active: c,
            accent: c,
            accent_bright: c,
            border: c,
            border_dim: c,
            text: c,
            text_dim: c,
            ok: c,
            warn: c,
            err: c,
            info: c,
            iss_col: c,
            air_col: c,
            ship_col: c,
            ocean_col: c,
            quake_col: c,
            net_col: c,
            dsn_col: c,
        }
    }

    fn frame(ctx: &egui::Context, cam: Option<&Camera>) -> bool {
        let mut playing = false;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            if let Some(cam) = cam {
                egui::CentralPanel::default().show(ctx, |ui| {
                    playing = show(ui, cam, &palette());
                });
            }
            end_frame(ctx);
        });
        playing
    }

    #[test]
    fn a_frame_without_show_stops_and_reaps_a_stalled_player() {
        let ctx = egui::Context::default();
        let cam = camera(URL);
        activate(&ctx, &cam);
        assert!(frame(&ctx, Some(&cam)));
        assert!(is_active(&ctx));

        let before = Instant::now();
        frame(&ctx, None);
        assert!(!is_active(&ctx));
        assert!(before.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn selecting_another_camera_stops_without_autoplaying() {
        let ctx = egui::Context::default();
        activate(&ctx, &camera(URL));
        let other = Camera {
            id: "b".into(),
            ..camera(URL)
        };
        assert!(!frame(&ctx, Some(&other)));
        assert!(!is_active(&ctx));
    }

    #[test]
    fn unplayable_cameras_never_start() {
        let ctx = egui::Context::default();
        for cam in [
            camera(""),
            camera("https://example.com/live.m3u8"),
            Camera {
                youtube: "bad!id".into(),
                ..camera("")
            },
        ] {
            assert!(!frame(&ctx, Some(&cam)));
            assert!(!is_active(&ctx));
        }
    }
}
