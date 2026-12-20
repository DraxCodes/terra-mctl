//! Demand-driven camera catalogue, with one selected snapshot per viewport.
use crate::{config::AppConfig, hud::HudPalette, worldcam::Camera};
use egui::{Context, Id, Ui};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

type Shared<T> = Arc<Mutex<T>>;

fn session<T: Default + Send + Sync + 'static>(ctx: &Context) -> Shared<T> {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Shared<T>>(Id::new("world-camera-session"))
            .clone()
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn launch(job: impl std::future::Future<Output = ()> + Send + 'static) {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("terra-camera")
            .enable_all()
            .build()
            .unwrap()
    })
    .spawn(job);
}
#[cfg(target_arch = "wasm32")]
fn launch(job: impl std::future::Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(job);
}

#[cfg(not(target_arch = "wasm32"))]
fn http() -> &'static reqwest::Client {
    static HTTP: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("TERRA-MCTL/0.2 (+https://github.com/DraxCodes/terra-mctl)")
            .timeout(std::time::Duration::from_secs(25))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    })
}

async fn read(url: &str, cap: usize) -> Option<Vec<u8>> {
    #[cfg(target_arch = "wasm32")]
    {
        let data = crate::feeds::wasm_fetch_bytes(url).await.ok()?;
        (data.len() <= cap).then_some(data)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut req = http().get(url);
        if url.starts_with("https://tie.digitraffic.fi/")
            || url.starts_with("https://weathercam.digitraffic.fi/")
        {
            req = req.header("Digitraffic-User", "TERRA-MCTL/0.2");
        }
        let mut response = req.send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        let mut data = Vec::new();
        while let Some(part) = response.chunk().await.ok()? {
            if data.len() + part.len() > cap {
                return None;
            }
            data.extend_from_slice(&part);
        }
        Some(data)
    }
}

fn curated() -> Vec<Camera> {
    serde_json::from_str(include_str!("../assets/world_cameras.json"))
        .expect("validated embedded camera directory")
}

type Parser = fn(&str, &str) -> Vec<Camera>;
struct Source {
    url: String,
    parse: Parser,
    interval: i64,
    next: i64,
    busy: bool,
    failed: bool,
    rows: Vec<Camera>,
}
#[derive(Default)]
struct Catalog {
    key: Option<(String, bool)>,
    sources: BTreeMap<String, Source>,
    rows: Arc<Vec<Camera>>,
    dirty: bool,
    generation: u64,
    started: i64,
    next_check: i64,
}
fn relay(config: &AppConfig) -> &str {
    config
        .relay_url
        .as_deref()
        .unwrap_or("")
        .trim()
        .trim_end_matches('/')
}

impl Catalog {
    fn init(&mut self, url: &str, wallpaper: bool, now: i64) {
        *self = Self {
            key: Some((url.into(), wallpaper)),
            generation: self.generation + 1,
            started: now,
            dirty: true,
            ..Default::default()
        };
        let mut add = |id: String, url: String, ttl: u64, parse: Parser, rows: Vec<Camera>| {
            self.sources.insert(
                id,
                Source {
                    url,
                    interval: ttl as i64,
                    parse,
                    rows,
                    busy: false,
                    failed: false,
                    next: 0,
                },
            );
        };
        if !wallpaper {
            add("!places".into(), String::new(), 0, |_, _| vec![], curated());
            #[cfg(not(target_arch = "wasm32"))]
            add(
                "!optional".into(),
                "optional".into(),
                1800,
                |_, _| vec![],
                vec![],
            );
        }
        if url.is_empty() {
            for (feeds, parse) in [
                (
                    crate::cam_agencies::sources(),
                    crate::cam_agencies::parse as Parser,
                ),
                (
                    crate::cam_extra::sources(),
                    crate::cam_extra::parse as Parser,
                ),
                (
                    crate::cam_pacific::sources(),
                    crate::cam_pacific::parse as Parser,
                ),
            ] {
                for (id, url, ttl) in feeds {
                    add(id, url, ttl, parse, vec![]);
                }
            }
        } else {
            // Bilbao may decline datacentre requests. Its public catalogue can
            // still be requested locally, with IDs shared by both paths.
            #[cfg(not(target_arch = "wasm32"))]
            if let Some((id, url, ttl)) = crate::cam_extra::sources()
                .into_iter()
                .find(|(id, _, _)| id == "bilbao")
            {
                add(id, url, ttl, crate::cam_extra::parse, vec![]);
            }
            add(
                "relay".into(),
                format!("{url}/api/cameras"),
                60,
                |_, body| serde_json::from_str(body).unwrap_or_default(),
                vec![],
            );
        }
    }
    fn rebuild(&mut self, wallpaper: bool) {
        let mut ids = HashSet::new();
        let mut rows = Vec::new();
        for cam in self.sources.values().flat_map(|v| &v.rows) {
            if !cam.valid() || (wallpaper && cam.image.is_empty()) || !ids.insert(&cam.id) {
                continue;
            }
            let mut cam = cam.clone();
            if wallpaper {
                cam.hls.clear();
                cam.youtube.clear();
                cam.page.clear();
            }
            rows.push(cam);
        }
        self.rows = Arc::new(rows);
        self.dirty = false;
    }
}

pub fn catalogue(ctx: &Context, config: &AppConfig) -> Arc<Vec<Camera>> {
    let state = session::<Catalog>(ctx);
    let mut c = state.lock().unwrap();
    let url = relay(config);
    let now = chrono::Utc::now().timestamp();
    if !c
        .key
        .as_ref()
        .is_some_and(|(k, w)| k == url && *w == config.wallpaper_mode)
    {
        c.init(url, config.wallpaper_mode, now);
    }
    if now >= c.next_check {
        c.next_check = now + 1;
        if c.sources
            .get("!windy")
            .is_some_and(|s| !s.busy && now >= s.next)
        {
            c.sources.remove("!windy");
            c.dirty = true;
        }
        let generation = c.generation;
        let slots = 4usize.saturating_sub(c.sources.values().filter(|s| s.busy).count());
        for (id, s) in c
            .sources
            .iter_mut()
            .filter(|(_, s)| !s.url.is_empty() && !s.busy && s.next <= now)
            .take(slots)
        {
            s.busy = true;
            let (id, url, parse, shared) = (id.clone(), s.url.clone(), s.parse, state.clone());
            launch(async move {
                let get = async {
                    let data = read(&url, 16 * 1024 * 1024).await?;
                    let body = std::str::from_utf8(&data).ok()?;
                    Some(parse(&id, body))
                };
                #[cfg(not(target_arch = "wasm32"))]
                let rows = if url == "optional" {
                    Some(crate::cam_optional::load(http()).await)
                } else {
                    get.await
                };
                #[cfg(target_arch = "wasm32")]
                let rows = get.await;
                let mut c = shared.lock().unwrap();
                if c.generation != generation {
                    return;
                }
                let now = chrono::Utc::now().timestamp();
                let warm = id == "relay"
                    && now - c.started < 35
                    && rows.as_ref().is_none_or(|rows| {
                        rows.is_empty() || rows.len() != c.sources[&id].rows.len()
                    });
                let s = c.sources.get_mut(&id).unwrap();
                s.busy = false;
                s.next = now + if warm { 4 } else { s.interval.max(30) };
                if let Some(rows) = rows.filter(|r| !r.is_empty() || url == "optional") {
                    s.failed = false;
                    s.rows = rows;
                    c.dirty = true;
                } else {
                    s.failed = !warm;
                    s.next = now + if warm { 3 } else { 60 };
                }
            });
        }
        if c.dirty {
            c.rebuild(config.wallpaper_mode);
        }
    }
    c.rows.clone()
}

pub fn status(ctx: &Context) -> String {
    let state = session::<Catalog>(ctx);
    let c = state.lock().unwrap();
    if let Some(windy) = c.sources.get("!windy") {
        if windy.busy {
            return "Searching Windy near the map centre…".into();
        }
        if windy.failed {
            return "Windy unavailable · check your API key".into();
        }
        if windy.rows.is_empty() {
            return "Windy · no cameras within 100 km".into();
        }
    }
    let failed = c.sources.values().filter(|s| s.failed).count();
    let busy = c.sources.values().any(|s| s.busy);
    let count = c.rows.len();
    if failed > 0 {
        format!("{count} views · {failed} unavailable")
    } else if busy {
        format!("{count} views · syncing")
    } else {
        if c.sources.contains_key("relay") {
            "Relay · catalogue ready".into()
        } else {
            "Direct · catalogue ready".into()
        }
    }
}

pub fn health(ctx: &Context) -> (usize, usize, Vec<String>) {
    let shared = session::<Catalog>(ctx);
    let c = shared.lock().unwrap();
    let mut rows = 0;
    let mut pending = 0;
    let mut failed = Vec::new();
    for (id, s) in &c.sources {
        if id.starts_with('!') {
            continue;
        }
        rows += s.rows.len();
        if s.failed {
            failed.push(id.clone());
        } else if s.rows.is_empty() {
            pending += 1;
        }
    }
    (rows, pending, failed)
}

pub fn networks(ui: &mut Ui, focus: (f64, f64)) -> bool {
    #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
    let mut local = false;
    ui.menu_button("Networks", |ui| {
        #[cfg(not(target_arch = "wasm32"))]
        if let Ok(key) = std::env::var("WINDY_WEBCAMS_API_KEY") {
            let now = chrono::Utc::now().timestamp();
            let shared = session::<Catalog>(ui.ctx());
            let ready = shared
                .lock()
                .unwrap()
                .sources
                .get("!windy")
                .is_none_or(|s| !s.busy && now >= s.next - 510);
            if ui
                .add_enabled(ready, egui::Button::new("Search Windy within 100 km"))
                .clicked()
            {
                let mut state = shared.lock().unwrap();
                let generation = state.generation;
                state.sources.insert(
                    "!windy".into(),
                    Source {
                        url: String::new(),
                        interval: 0,
                        next: now + 540,
                        busy: true,
                        failed: false,
                        parse: |_, _| vec![],
                        rows: vec![],
                    },
                );
                state.dirty = true;
                drop(state);
                launch(async move {
                    let rows = crate::cam_optional::windy(http(), key, focus).await;
                    let mut state = shared.lock().unwrap();
                    if generation != state.generation {
                        return;
                    }
                    if let Some(s) = state.sources.get_mut("!windy") {
                        s.busy = false;
                        s.failed = rows.is_none();
                        s.rows = rows.unwrap_or_default();
                        state.dirty = true;
                    }
                });
                local = true;
                ui.close_menu();
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = focus;
        ui.label("Open provider site");
        egui::ScrollArea::vertical()
            .max_height(280.)
            .show(ui, |ui| {
                for (label, url) in NETWORKS {
                    ui.hyperlink_to(*label, *url);
                }
            });
    });
    local
}

const NETWORKS: &[(&str, &str)] = &[
    ("Windy · global", "https://www.windy.com/webcams"),
    ("SkylineWebcams", "https://www.skylinewebcams.com/"),
    ("EarthCam", "https://www.earthcam.com/"),
    ("Webcamtaxi", "https://www.webcamtaxi.com/"),
    ("WorldCam", "https://worldcam.eu/"),
    ("YouTube Live", "https://www.youtube.com/live"),
    (
        "Twitch · travel & outdoors",
        "https://www.twitch.tv/directory/category/travel-and-outdoors",
    ),
    ("PeerTube · live discovery", "https://sepiasearch.org/"),
    ("Vimeo · live", "https://vimeo.com/watch"),
    ("Explore · wildlife", "https://explore.org/livecams"),
    ("Africam", "https://explore.org/livecams/africam"),
    ("FAA · weather", "https://weathercams.faa.gov/"),
    ("Chile · aerodromes", "https://aipchile.dgac.gob.cl/camara/"),
    ("Virtual Railfan", "https://virtualrailfan.com/free-cameras"),
    ("DriveBC", "https://www.drivebc.ca/cameras"),
    ("Alberta 511", "https://511.alberta.ca/"),
    ("Georgia 511", "https://511ga.org/"),
    ("Bay Area 511", "https://511.org/"),
    (
        "New Zealand · highways",
        "https://www.journeys.nzta.govt.nz/traffic-cameras",
    ),
    ("Norway · roads", "https://www.vegvesen.no/trafikk/"),
    ("Taiwan · roads", "https://1968.freeway.gov.tw/"),
    ("ALERTCalifornia · fire", "https://alertcalifornia.org/"),
    (
        "Rotterdam · port",
        "https://www.portofrotterdam.com/en/experience-online/webcams",
    ),
    ("Nautilus · expeditions", "https://nautiluslive.org/"),
    (
        "RSV Nuyina · icebreaker",
        "https://www.antarctica.gov.au/antarctic-operations/webcams/rsv-nuyina/",
    ),
    (
        "NOAA · ocean exploration",
        "https://oceanexplorer.noaa.gov/",
    ),
    (
        "MBARI · hydrophone",
        "https://www.mbari.org/project/soundscape-listening-room/",
    ),
    (
        "Australian Antarctic Program",
        "https://www.antarctica.gov.au/antarctic-operations/webcams/",
    ),
    (
        "British Antarctic Survey",
        "https://www.bas.ac.uk/data/our-data/images/webcams/",
    ),
    ("NASA · ISS & launches", "https://www.nasa.gov/live/"),
    (
        "NOAA · solar observations",
        "https://services.swpc.noaa.gov/images/animations/suvi/secondary/304/latest.png",
    ),
    (
        "Al Jazeera English · live TV",
        "https://www.aljazeera.com/video/live/",
    ),
];

#[derive(Default)]
struct Snapshot {
    key: String,
    request: u64,
    busy: bool,
    next: i64,
    fetched: i64,
    failed: bool,
    texture: Option<egui::TextureHandle>,
    frame: Option<egui::ColorImage>,
}

fn decode(data: Vec<u8>) -> Option<egui::ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(6000);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let img = if img.width() > 960 || img.height() > 720 {
        img.thumbnail(960, 720)
    } else {
        img
    };
    Some(egui::ColorImage::from_rgb(
        [img.width() as usize, img.height() as usize],
        img.to_rgb8().as_raw(),
    ))
}

fn snapshot_url(cam: &Camera, base: &str) -> String {
    if !base.is_empty()
        && [
            "images.geonet.org.nz",
            "www.drivebc.ca",
            "images.data.gov.sg",
            "www.vegagerdin.is",
            "webcams.transport.nsw.gov.au",
            "www.trafikoa.eus",
            "www.bilbao.eus",
            "www.vitoria-gasteiz.org",
            "cctv.austinmobility.io",
            "atmsqf.iowadot.gov",
        ]
        .contains(&cam.image.split('/').nth(2).unwrap_or_default())
    {
        let id: String = cam
            .id
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        format!("{base}/api/cameras/image?id={id}")
    } else {
        cam.image.clone()
    }
}

fn still(ui: &mut Ui, config: &AppConfig, cam: &Camera, pal: &HudPalette) {
    let state = session::<Snapshot>(ui.ctx());
    let mut s = state.lock().unwrap();
    let now = chrono::Utc::now().timestamp();
    let key = format!("{}|{}|{}", relay(config), cam.id, cam.image);
    if s.key != key {
        *s = Snapshot {
            key,
            request: s.request + 1,
            ..Default::default()
        };
    }
    if !s.busy && s.next <= now {
        let request = s.request;
        let url = snapshot_url(cam, relay(config));
        let direct = cam.image.clone();
        let ttl = cam.interval.clamp(15, 1800) as i64;
        let state = state.clone();
        s.busy = true;
        launch(async move {
            let mut frame = read(&url, 6 * 1024 * 1024).await.and_then(decode);
            if frame.is_none() && url != direct {
                frame = read(&direct, 6 * 1024 * 1024).await.and_then(decode);
            }
            let mut s = state.lock().unwrap();
            if request != s.request {
                return;
            }
            s.busy = false;
            s.failed = frame.is_none();
            let now = chrono::Utc::now().timestamp();
            s.next = now + if s.failed { ttl.clamp(30, 90) } else { ttl };
            if let Some(frame) = frame {
                s.frame = Some(frame);
                s.fetched = now;
            }
        });
    }
    if let Some(frame) = s.frame.take() {
        s.texture = Some(ui.ctx().load_texture(
            "world-camera",
            frame,
            egui::TextureOptions::LINEAR,
        ));
    }
    if let Some(tex) = s.texture.as_ref() {
        let size = tex.size_vec2();
        let scale = (ui.available_width() / size.x).min(245. / size.y).min(1.);
        let img = ui.image((tex.id(), size * scale));
        if cam.provider == "Windy" && img.interact(egui::Sense::click()).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&cam.page));
        }
        let (label, time) = cam
            .captured
            .filter(|_| matches!(cam.provider.as_str(), "GeoNet" | "LTA Singapore" | "Windy"))
            .map_or(("Fetched", s.fetched), |t| ("Captured", t));
        if let Some(dt) = chrono::DateTime::from_timestamp(time, 0) {
            ui.colored_label(
                pal.text_dim,
                format!("SNAPSHOT · {label} {} UTC", dt.format("%d %b %H:%M:%S")),
            );
        }
    }
    if s.failed {
        ui.colored_label(
            pal.warn,
            if s.texture.is_some() {
                "Refresh failed · showing last image"
            } else {
                "Image unavailable · retrying"
            },
        );
    } else if s.texture.is_none() {
        ui.spinner();
    }
}

pub fn preview(ui: &mut Ui, config: &AppConfig, cam: &Camera, pal: &HudPalette) {
    let playing = !config.wallpaper_mode && crate::cam_video::show(ui, cam, pal);
    if !playing && !cam.image.is_empty() {
        still(ui, config, cam, pal);
    }
    if !config.wallpaper_mode {
        ui.horizontal_wrapped(|ui| {
            if !cam.page.is_empty() {
                ui.hyperlink_to(
                    if cam.image.is_empty() && cam.hls.is_empty() {
                        "Watch at source ↗"
                    } else {
                        "Source ↗"
                    },
                    &cam.page,
                );
            }
            if !cam.youtube.is_empty() {
                ui.hyperlink_to(
                    "YouTube ↗",
                    format!("https://www.youtube.com/watch?v={}", cam.youtube),
                );
            }
            if !cam.image.is_empty() && cam.provider != "Windy" {
                ui.hyperlink_to("Full image ↗", &cam.image);
            }
            match cam.provider.as_str() {
                "Windy" => {
                    ui.hyperlink_to("Windy.com", "https://www.windy.com/");
                    ui.hyperlink_to("Add a webcam", "https://www.windy.com/webcams/add");
                }
                "GeoNet" => {
                    ui.hyperlink_to("Data policy", "https://www.geonet.org.nz/policy");
                }
                "Fintraffic Digitraffic" => {
                    ui.hyperlink_to("Digitraffic", "https://www.digitraffic.fi/en/road-traffic/");
                    ui.hyperlink_to("CC BY 4.0", "https://creativecommons.org/licenses/by/4.0/");
                }
                "LTA Singapore" => {
                    ui.hyperlink_to(
                        "Open Data Licence",
                        "https://developers.data.gov.sg/open-data-licence",
                    );
                }
                _ => {}
            }
        });
    }
    if !cam.credit.is_empty() {
        ui.label(egui::RichText::new(&cam.credit).small().color(pal.text_dim));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_views_are_distinct_usable_locations() {
        let mut ids = HashSet::new();
        for camera in curated() {
            assert!(camera.valid(), "{}", camera.id);
            assert!(ids.insert(camera.id.clone()), "{}", camera.id);
            assert_ne!((camera.lat, camera.lon), (0., 0.), "{}", camera.id);
            assert!(!camera.page.is_empty() && !camera.credit.is_empty());
        }
        assert!(!ids.is_empty());
    }

    #[test]
    fn wallpaper_excludes_player_and_page_only_cameras() {
        let mut c = Catalog::default();
        c.init("https://example.test", true, 100);
        assert!(!c.sources.contains_key("!places"));
        let mut camera = curated().remove(0);
        camera.image = "https://example.test/frame.jpg".into();
        camera.hls = "https://example.test/program.m3u8".into();
        let mut page = camera.clone();
        page.id = "external".into();
        page.image.clear();
        c.sources.get_mut("relay").unwrap().rows = vec![page, camera.clone(), camera];
        c.rebuild(true);
        assert_eq!(c.rows.len(), 1);
        let saved = &c.rows[0];
        assert!(
            saved.page.is_empty()
                && saved.youtube.is_empty()
                && saved.hls.is_empty()
                && saved.valid()
        );
    }

    #[test]
    fn snapshot_proxy_takes_an_escaped_identifier_only() {
        let mut camera = Camera {
            id: "a:b+1".into(),
            image: "https://images.geonet.org.nz/volcano/cameras/latest/test.jpg".into(),
            ..Default::default()
        };
        assert_eq!(
            snapshot_url(&camera, "https://relay.test"),
            "https://relay.test/api/cameras/image?id=a%3Ab%2B1"
        );
        camera.image = "https://images.geonet.org.nz.invalid/test.jpg".into();
        assert_eq!(snapshot_url(&camera, "https://relay.test"), camera.image);
        assert!(decode(b"<html>temporarily unavailable</html>".to_vec()).is_none());
    }
}
