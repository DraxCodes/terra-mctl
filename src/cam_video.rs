//! Opt-in, on-demand live video for the camera viewer.
//!
//! Native builds decode allowlisted Caltrans HLS with the system `ffmpeg` into an egui
//! texture. Browser builds hand playback to the DOM overlay in `web/cam_video.js`.
//! Nothing plays until the viewer presses PLAY.
//!
//! Call [`show`] every frame inside the preview (never in wallpaper mode) and
//! [`end_frame`] once per frame after the HUD: a frame without `show` stops playback.

use std::sync::{Arc, Mutex, PoisonError};

use crate::hud::HudPalette;
use crate::worldcam::Camera;

#[cfg(not(target_arch = "wasm32"))]
use native::Session;
#[cfg(target_arch = "wasm32")]
use web::Session;

const HLS_ORIGIN: &str = "https://wzmedia.dot.ca.gov/";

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
}

impl Default for State {
    fn default() -> Self {
        Self {
            key: String::new(),
            phase: Phase::Idle,
            shown: false,
        }
    }
}

/// What a running session reports after drawing one frame.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // Errors show in the DOM overlay.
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
    // No leading dot (so no `.`/`..`), and no `%`, `?`, `#`, `\` or whitespace.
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

#[cfg(any(target_arch = "wasm32", test))]
fn valid_youtube(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
}

/// Draws the video controls for `cam`.
///
/// Returns `true` while video is starting or playing, so the caller can hide the still.
/// Returns `false` when idle, failed, or when `cam` has nothing playable here (native
/// YouTube cameras are left to the caller's external link).
pub fn show(ui: &mut egui::Ui, cam: &Camera, pal: &HudPalette) -> bool {
    let shared = state(ui.ctx());
    let mut st = shared.lock().unwrap_or_else(PoisonError::into_inner);
    st.shown = true;

    let key = format!("{}|{}|{}", cam.id, cam.hls, cam.youtube);
    if st.key != key {
        st.key = key;
        st.phase = Phase::Idle;
    }
    if !Session::playable(cam) {
        st.phase = Phase::Idle;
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
    let playing = match &mut st.phase {
        Phase::Idle => {
            if button(ui, "▶ PLAY LIVE VIDEO") {
                match Session::start(cam) {
                    Ok(session) => next = Some(Phase::Active(session)),
                    Err(message) => next = Some(Phase::Failed(message)),
                }
                ui.ctx().request_repaint();
            }
            matches!(next, Some(Phase::Active(_)))
        }
        Phase::Active(session) => {
            let status = session.draw(ui, pal);
            let stop = button(ui, "⏹ STOP VIDEO");
            match status {
                _ if stop => next = Some(Phase::Idle),
                Status::Playing => {}
                Status::Closed => next = Some(Phase::Idle),
                Status::Failed(message) => next = Some(Phase::Failed(message)),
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
    if let Some(phase) = next {
        st.phase = phase;
    }
    playing
}

/// Stops playback if [`show`] was not called since the previous `end_frame`.
pub fn end_frame(ctx: &egui::Context) {
    let shared = state(ctx);
    let mut st = shared.lock().unwrap_or_else(PoisonError::into_inner);
    if !std::mem::take(&mut st.shown) {
        st.phase = Phase::Idle;
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::io::{ErrorKind, Read};
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, Instant};

    use super::{allowed_hls, Status};
    use crate::hud::HudPalette;
    use crate::worldcam::Camera;

    const WIDTH: usize = 640;
    const HEIGHT: usize = 360;
    const FRAME_BYTES: usize = WIDTH * HEIGHT * 3;
    const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(30);
    const STALL_TIMEOUT: Duration = Duration::from_secs(20);
    /// The HUD stopped drawing (e.g. minimized window), so nobody is watching.
    const UNWATCHED_TIMEOUT: Duration = Duration::from_secs(10);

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
    pub(super) struct Session {
        child: Child,
        feed: Arc<Mutex<Feed>>,
        started: Instant,
        texture: Option<egui::TextureHandle>,
    }

    impl Drop for Session {
        fn drop(&mut self) {
            // Killing closes the pipe, which also ends the reader thread.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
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
            allowed_hls(&cam.hls)
        }

        pub(super) fn start(cam: &Camera) -> Result<Self, String> {
            if !Self::playable(cam) {
                return Err("Video source is not allowed".into());
            }
            Self::spawn(ffmpeg_command(&cam.hls))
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
            // Built before the thread so an early return still reaps the child.
            let session = Self {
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
                            break; // Dropping the pipe makes ffmpeg exit.
                        }
                        let spare = f.frame.take().unwrap_or_else(|| vec![0; FRAME_BYTES]);
                        f.frame = Some(std::mem::replace(&mut buf, spare));
                        f.last_frame = Some(Instant::now());
                    }
                    lock(&feed).ended = true;
                })
                .map_err(|e| format!("Could not start video reader: {e}"))?;
            Ok(session)
        }

        pub(super) fn draw(&mut self, ui: &mut egui::Ui, pal: &HudPalette) -> Status {
            let (frame, last_frame, ended) = {
                let mut f = lock(&self.feed);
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
                None => self.started.elapsed() > FIRST_FRAME_TIMEOUT,
            };
            if stalled {
                return Status::Failed("Live stream stalled".into());
            }

            if let Some(rgb) = frame {
                let image = egui::ColorImage::from_rgb([WIDTH, HEIGHT], &rgb);
                match &mut self.texture {
                    Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        self.texture = Some(ui.ctx().load_texture(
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
            if let Some(texture) = &self.texture {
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

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::prelude::*;

    use super::{allowed_hls, valid_youtube, Status};
    use crate::hud::HudPalette;
    use crate::worldcam::Camera;

    // Defined by web/cam_video.js; `catch` turns a missing script into an error.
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
            allowed_hls(&cam.hls) || valid_youtube(&cam.youtube)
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
        for bad in ["", "short", "twelvechars1", "abc?autopla", "abc/../defg"] {
            assert!(!valid_youtube(bad), "{bad}");
        }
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

    /// A child that stays silent far longer than the test, like a stalled stream.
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

    /// Runs one egui frame, optionally showing `cam`, then `end_frame`.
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
                youtube: "aZ09_-aZ09_".into(),
                ..camera("")
            },
        ] {
            assert!(!frame(&ctx, Some(&cam)));
            assert!(!is_active(&ctx));
        }
    }

    #[test]
    #[ignore = "needs ffmpeg and a live Caltrans stream"]
    fn plays_a_live_stream() {
        let ctx = egui::Context::default();
        let cam = camera(URL);
        activate(&ctx, &cam);
        state(&ctx).lock().unwrap().phase = Phase::Active(Session::start(&cam).unwrap());
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            assert!(frame(&ctx, Some(&cam)), "player stopped");
            if ctx
                .tex_manager()
                .read()
                .allocated()
                .any(|(_, meta)| meta.size == [640, 360])
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("no video frame");
    }
}
