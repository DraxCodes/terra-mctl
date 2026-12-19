//! Unified real-time planetary telemetry state and cross-platform live feed runner:
//! - Space: CelesTrak GP/OMM (SGP4 60FPS, 2h polite refresh), NOAA SWPC OVATION Aurora + Kp +
//!   Solar Wind + GOES X-Ray + R/S/G Scales + SWPC Alerts, NASA DSN Now, Launch Library 2 Orbital Launches
//! - Aviation: OpenSky Network (45s polite refresh + 429 backoff) + ADSB.lol (20s multi-hub)
//! - Maritime: Digitraffic Finland AIS + Open Waters AIS WS (anon/keyed) + AISStream.io WS (keyed)
//! - Ocean Science: NOAA NDBC Buoys + DART Tsunami Stations + Argovis Argo Floats + IOOS Gliders
//! - Earth & Disasters: USGS Earthquakes + USGS Volcanoes + NASA EONET + GDACS + NOAA NWS Polygons +
//!   NOAA NHC Tropical Cyclones + NOAA NTWC/PTWC Tsunami Bulletins + Blitzortung Lightning WS
//! - Internet & EW: TeleGeography Cables + Georgia Tech IODA Outages + GPSJam GNSS EW + optional FIRMS / ACLED

pub mod aircraft;
pub mod events;
pub mod ocean;
pub mod satellites;
pub mod ships;
pub mod space_weather;
pub mod weather;

use chrono::{DateTime, Utc};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::config::AppConfig;
use crate::feeds::aircraft::{Aircraft, AircraftEnrichment};
use crate::feeds::events::{
    DisasterKind, Earthquake, GlobalEvent, GpsJamZone, InternetOutage, NewsItem, StreetLabel,
    WeatherWarning,
};
use crate::feeds::ocean::{ArgoFloat, OceanBuoy, OceanGlider};
use crate::feeds::satellites::{
    load_fallback_satellites, merge_satellites, TrackedSatellite, ISS_NORAD_ID,
};
use crate::feeds::ships::{Ship, ShipStaticMeta};
use crate::feeds::space_weather::{
    AuroraGrid, DsnLink, LightningStrike, OrbitalLaunch, SpaceWeatherAlert, SpaceWeatherSummary,
};
use crate::feeds::weather::{
    AggregatedWeather, GlobalRadarGrid, GlobalWeatherGrid, LocalRadarPatch, RadarFrameMeta,
    RegionalWeatherPoint, RegionalWindGrid, WeatherStation,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedStatus {
    Connecting,
    Live,
    Propagated,
    Cached,
    RateLimited,
    Offline,
}

impl FeedStatus {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Connecting => "SYNC...",
            Self::Live => "LIVE",
            Self::Propagated => "SGP4-LIVE",
            Self::Cached => "CACHED",
            Self::RateLimited => "RATE-LIM",
            Self::Offline => "OFFLINE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherTargetSlot {
    /// Explicit user click / LOCAL WX / details inspection (never overwritten by auto-pinpoint)
    Selected,
    /// Automatic crosshair pinpoint aggregation below 320 km altitude
    Pinpoint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectedTarget {
    Satellite(u64),
    Aircraft(String),
    Ship(u64),
    Station(usize),
    SubmarineCable(usize),
    Buoy(String),
    ArgoFloat(String),
    Glider(String),
    Earthquake(String),
    GlobalEvent(String),
    WeatherWarning(String),
    WeatherStation(String),
    WeatherPoint,
    InternetOutage(String),
    GpsJam(String),
    DsnDish(String),
    OrbitalLaunch(String),
    NewsItem(String),
}

#[derive(Debug, Clone)]
pub struct TickerAlert {
    pub severity_rank: u8, // higher = more urgent
    pub badge: String,
    pub headline: String,
    pub detail: String,
    pub source: String,
    pub time_utc: DateTime<Utc>,
    pub target: SelectedTarget,
    pub lat_deg: f64,
    pub lon_deg: f64,
}

pub struct FeedMeta {
    pub status: FeedStatus,
    pub source: String,
    pub last_updated: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

impl Default for FeedMeta {
    fn default() -> Self {
        Self {
            status: FeedStatus::Connecting,
            source: "INIT".to_string(),
            last_updated: None,
            last_error: None,
        }
    }
}

impl FeedMeta {
    pub fn mark_live(&mut self, source: impl Into<String>) {
        self.status = FeedStatus::Live;
        self.source = source.into();
        self.last_updated = Some(Utc::now());
        self.last_error = None;
    }

    pub fn mark_http_error(&mut self, code: u16, context: &str) {
        if code == 429 || code == 403 {
            if self.status != FeedStatus::Live && self.status != FeedStatus::Propagated {
                self.status = FeedStatus::RateLimited;
            }
            self.last_error = Some(format!("{context}: HTTP {code} (rate limited)"));
        } else {
            if self.last_updated.is_none() {
                self.status = FeedStatus::Offline;
            }
            self.last_error = Some(format!("{context}: HTTP {code}"));
        }
    }

    pub fn mark_net_error(&mut self, msg: impl Into<String>) {
        if self.last_updated.is_none() {
            self.status = FeedStatus::Offline;
        }
        self.last_error = Some(msg.into());
    }
}

pub struct TelemetryState {
    // Space
    pub satellites: Vec<TrackedSatellite>,
    pub sat_meta: FeedMeta,
    pub aurora: AuroraGrid,
    pub aurora_meta: FeedMeta,
    pub space_weather: SpaceWeatherSummary,
    pub swpc_meta: FeedMeta,
    pub swpc_alerts: Vec<SpaceWeatherAlert>,
    pub dsn_links: Vec<DsnLink>,
    pub dsn_meta: FeedMeta,
    pub launches: Vec<OrbitalLaunch>,
    pub launch_meta: FeedMeta,
    // Aviation & Maritime
    pub aircraft: Vec<Aircraft>,
    pub aircraft_enrichment: HashMap<String, AircraftEnrichment>,
    pub air_meta: FeedMeta,
    pub ships: HashMap<u64, Ship>,
    pub ship_meta_cache: HashMap<u64, ShipStaticMeta>,
    pub ship_meta: FeedMeta,
    // Ocean Science
    pub buoys: Vec<OceanBuoy>,
    pub buoy_meta: FeedMeta,
    pub argo_floats: Vec<ArgoFloat>,
    pub argo_meta: FeedMeta,
    pub gliders: Vec<OceanGlider>,
    // Earth, Weather, Lightning & OSINT
    pub earthquakes: Vec<Earthquake>,
    pub quake_meta: FeedMeta,
    pub lightning: VecDeque<LightningStrike>,
    pub lightning_meta: FeedMeta,
    pub weather_warnings: Vec<WeatherWarning>,
    pub weather_meta: FeedMeta,
    pub weather_stations: Vec<WeatherStation>,
    pub weather_stations_meta: FeedMeta,
    /// Explicitly selected weather point (clicked badge / METAR / LOCAL WX / banner DETAILS)
    pub selected_weather: Option<AggregatedWeather>,
    /// Automatic crosshair pinpoint weather below 320 km altitude (decoupled from selected_weather)
    pub pinpoint_weather: Option<AggregatedWeather>,
    pub global_weather: GlobalWeatherGrid,
    pub global_weather_meta: FeedMeta,
    pub regional_wind: RegionalWindGrid,
    pub regional_wind_key: Option<(u8, i32, i32)>,
    pub global_radar: GlobalRadarGrid,
    pub local_radar: LocalRadarPatch,
    pub radar_meta: FeedMeta,
    /// Cached RainViewer past + nowcast timeline frames for smooth animated radar playback
    pub radar_frames: Vec<RadarFrameMeta>,
    pub radar_global_frames: HashMap<i64, Vec<u8>>,
    pub radar_local_frames: HashMap<(u32, u32, u32, i64), LocalRadarPatch>,
    pub radar_frame_idx: usize,
    pub radar_playback_playing: bool,
    pub radar_anim_accum: f32,
    pub regional_weather: Vec<RegionalWeatherPoint>,
    pub regional_weather_key: Option<(u8, i32, i32)>,
    pub local_radar_key: Option<(u32, u32, u32, i64)>,
    pub pinpoint_weather_key: Option<(i32, i32)>,
    pub global_events: Vec<GlobalEvent>,
    pub events_meta: FeedMeta,
    pub internet_outages: Vec<InternetOutage>,
    pub outage_meta: FeedMeta,
    pub gps_jam_zones: Vec<GpsJamZone>,
    pub gpsjam_meta: FeedMeta,
    pub news_items: Vec<NewsItem>,
    pub news_meta: FeedMeta,
    pub street_labels: Vec<StreetLabel>,
    pub last_street_tile: Option<(i32, i32)>,
    // Cached alert ticker (rebuilt only when feeds update!)
    pub ticker_alerts: Vec<TickerAlert>,
    pub ticker_dirty: bool,
    // Interactive state & monotonic clock
    pub selected: Option<SelectedTarget>,
    pub track_iss: bool,
    pub elapsed_sec: f32,
    // Monotonic generation counter to cancel superseded background feed supervisors cleanly
    pub feed_generation: Arc<AtomicU64>,
}

impl TelemetryState {
    pub fn new() -> Self {
        let fallback_sats = load_fallback_satellites();
        Self {
            satellites: fallback_sats,
            sat_meta: FeedMeta {
                status: FeedStatus::Cached,
                source: "CELESTRAK-CACHE".to_string(),
                last_updated: Some(Utc::now()),
                last_error: None,
            },
            aurora: AuroraGrid::empty(),
            aurora_meta: FeedMeta::default(),
            space_weather: SpaceWeatherSummary::default(),
            swpc_meta: FeedMeta::default(),
            swpc_alerts: Vec::new(),
            dsn_links: Vec::new(),
            dsn_meta: FeedMeta::default(),
            launches: Vec::new(),
            launch_meta: FeedMeta::default(),
            aircraft: Vec::new(),
            aircraft_enrichment: HashMap::new(),
            air_meta: FeedMeta::default(),
            ships: HashMap::new(),
            ship_meta_cache: HashMap::new(),
            ship_meta: FeedMeta::default(),
            buoys: Vec::new(),
            buoy_meta: FeedMeta::default(),
            argo_floats: Vec::new(),
            argo_meta: FeedMeta::default(),
            gliders: Vec::new(),
            earthquakes: Vec::new(),
            quake_meta: FeedMeta::default(),
            lightning: VecDeque::with_capacity(256),
            lightning_meta: FeedMeta::default(),
            weather_warnings: Vec::new(),
            weather_meta: FeedMeta::default(),
            weather_stations: Vec::new(),
            weather_stations_meta: FeedMeta::default(),
            selected_weather: None,
            pinpoint_weather: None,
            global_weather: GlobalWeatherGrid::empty(),
            global_weather_meta: FeedMeta::default(),
            regional_wind: RegionalWindGrid::empty(),
            regional_wind_key: None,
            global_radar: GlobalRadarGrid::empty(),
            local_radar: LocalRadarPatch::empty(),
            radar_meta: FeedMeta::default(),
            radar_frames: Vec::new(),
            radar_global_frames: HashMap::new(),
            radar_local_frames: HashMap::new(),
            radar_frame_idx: 0,
            radar_playback_playing: false,
            radar_anim_accum: 0.0,
            regional_weather: Vec::new(),
            regional_weather_key: None,
            local_radar_key: None,
            pinpoint_weather_key: None,
            global_events: Vec::new(),
            events_meta: FeedMeta::default(),
            internet_outages: Vec::new(),
            outage_meta: FeedMeta::default(),
            gps_jam_zones: Vec::new(),
            gpsjam_meta: FeedMeta::default(),
            news_items: Vec::new(),
            news_meta: FeedMeta::default(),
            street_labels: Vec::new(),
            last_street_tile: None,
            ticker_alerts: Vec::new(),
            ticker_dirty: true,
            selected: Some(SelectedTarget::Satellite(ISS_NORAD_ID)),
            track_iss: false,
            elapsed_sec: 0.0,
            feed_generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn propagate_satellites(&mut self, utc: DateTime<Utc>) {
        for sat in &mut self.satellites {
            sat.propagate(utc);
        }
    }

    pub fn prune_expired_lightning(&mut self) {
        let cutoff_sec = self.elapsed_sec - 12.0;
        while let Some(front) = self.lightning.front() {
            if front.received_sec < cutoff_sec {
                self.lightning.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn find_satellite(&self, norad_id: u64) -> Option<&TrackedSatellite> {
        self.satellites.iter().find(|s| s.norad_id == norad_id)
    }

    pub fn iss(&self) -> Option<&TrackedSatellite> {
        self.find_satellite(ISS_NORAD_ID)
    }

    pub fn dart_count(&self) -> usize {
        self.buoys.iter().filter(|b| b.is_dart).count()
    }

    /// Active timeline frame metadata for Doppler radar playback (if available).
    pub fn active_radar_frame(&self) -> Option<&RadarFrameMeta> {
        if self.radar_frames.is_empty() {
            return None;
        }
        let idx = self.radar_frame_idx.min(self.radar_frames.len() - 1);
        self.radar_frames.get(idx)
    }

    /// Select a radar timeline frame by index, immediately swapping cached global/local textures.
    pub fn select_radar_frame(&mut self, idx: usize) {
        if self.radar_frames.is_empty() {
            return;
        }
        let clamped = idx.min(self.radar_frames.len() - 1);
        self.radar_frame_idx = clamped;
        self.radar_anim_accum = 0.0;
        let frame = self.radar_frames[clamped].clone();
        if let Some(rgba) = self.radar_global_frames.get(&frame.time) {
            self.global_radar.rgba = rgba.clone();
            self.global_radar.path = frame.path.clone();
            self.global_radar.radar_time = frame.time;
            self.global_radar.version = self.global_radar.version.wrapping_add(1);
        }
        // Also swap local patch immediately if this frame is already cached for current tile key
        if let Some((z, cx, cy, _)) = self.local_radar_key {
            if let Some(patch) = self.radar_local_frames.get(&(z, cx, cy, frame.time)) {
                let mut swapped = patch.clone();
                swapped.version = self.local_radar.version.wrapping_add(1);
                self.local_radar = swapped;
                self.local_radar_key = Some((z, cx, cy, frame.time));
            }
        }
    }

    /// Advance animated Doppler radar playback smoothly when `radar_playback_playing` is active.
    pub fn step_radar_playback(&mut self, dt_sec: f32) {
        if !self.radar_playback_playing || self.radar_frames.len() < 2 {
            return;
        }
        let is_last = self.radar_frame_idx + 1 >= self.radar_frames.len();
        let hold_sec = if is_last { 1.35 } else { 0.65 };
        self.radar_anim_accum += dt_sec.max(0.0);
        if self.radar_anim_accum >= hold_sec {
            let next_idx = (self.radar_frame_idx + 1) % self.radar_frames.len();
            self.select_radar_frame(next_idx);
        }
    }

    /// Return cached prioritized alert ticker items, rebuilding only when marked dirty.
    pub fn cached_ticker_alerts(&mut self) -> &[TickerAlert] {
        if self.ticker_dirty {
            self.ticker_alerts = self.build_ticker_alerts();
            self.ticker_dirty = false;
        }
        &self.ticker_alerts
    }

    /// Build a prioritized list of active alerts for the bottom mission-control ticker.
    pub fn build_ticker_alerts(&self) -> Vec<TickerAlert> {
        let now = Utc::now();
        let mut alerts = Vec::with_capacity(20);

        // 1. Major Earthquakes (M4.5+)
        for q in self.earthquakes.iter().filter(|q| q.magnitude >= 4.5).take(5) {
            let rank = if q.magnitude >= 7.0 {
                100
            } else if q.magnitude >= 6.0 {
                90
            } else if q.magnitude >= 5.0 {
                80
            } else {
                60
            };
            alerts.push(TickerAlert {
                severity_rank: rank,
                badge: format!("M{:.1}", q.magnitude),
                headline: q.place.clone(),
                detail: format!("{:.0} km deep", q.depth_km),
                source: "USGS".to_string(),
                time_utc: q.time_utc,
                target: SelectedTarget::Earthquake(q.id.clone()),
                lat_deg: q.lat_deg,
                lon_deg: q.lon_deg,
            });
        }

        // 2. Extreme / Tornado NWS Warnings
        for w in self.weather_warnings.iter().take(4) {
            let is_tornado = w.event.to_ascii_lowercase().contains("tornado");
            let rank = if is_tornado {
                98
            } else if w.severity.eq_ignore_ascii_case("Extreme") {
                88
            } else {
                72
            };
            alerts.push(TickerAlert {
                severity_rank: rank,
                badge: if is_tornado { "TORNADO" } else { "WEATHER" }.to_string(),
                headline: w.event.clone(),
                detail: w.area_desc.chars().take(42).collect(),
                source: "NOAA-NWS".to_string(),
                time_utc: w.sent_utc.unwrap_or(now),
                target: SelectedTarget::WeatherWarning(w.id.clone()),
                lat_deg: w.lat_deg,
                lon_deg: w.lon_deg,
            });
        }

        // 3. Tsunamis, Cyclones, Conflicts, Volcanoes, Red/Orange Disasters
        for ev in self.global_events.iter().take(24) {
            let rank = match ev.category {
                DisasterKind::Tsunami => {
                    if ev.severity.eq_ignore_ascii_case("WARNING") {
                        99
                    } else if ev.severity.eq_ignore_ascii_case("WATCH")
                        || ev.severity.eq_ignore_ascii_case("ADVISORY")
                    {
                        91
                    } else {
                        74
                    }
                }
                DisasterKind::Explosion | DisasterKind::Conflict => 92,
                DisasterKind::Cyclone => 84,
                DisasterKind::Volcano => 78,
                _ if ev.severity.eq_ignore_ascii_case("Red") => 85,
                _ if ev.severity.eq_ignore_ascii_case("Orange") => 70,
                _ => continue,
            };
            alerts.push(TickerAlert {
                severity_rank: rank,
                badge: ev.category.label().to_string(),
                headline: ev.title.clone(),
                detail: ev.severity.clone(),
                source: ev.source.clone(),
                time_utc: ev.time_utc,
                target: SelectedTarget::GlobalEvent(ev.id.clone()),
                lat_deg: ev.lat_deg,
                lon_deg: ev.lon_deg,
            });
        }

        // 4. Internet Outages (IODA)
        for out in self.internet_outages.iter().take(3) {
            let rank = if out.level.eq_ignore_ascii_case("critical") {
                84
            } else {
                68
            };
            alerts.push(TickerAlert {
                severity_rank: rank,
                badge: "OUTAGE".to_string(),
                headline: format!("{} ({})", out.entity_name, out.entity_code),
                detail: format!("{} {}", out.datasource, out.level),
                source: "IODA".to_string(),
                time_utc: out.time_utc,
                target: SelectedTarget::InternetOutage(out.id.clone()),
                lat_deg: out.lat_deg,
                lon_deg: out.lon_deg,
            });
        }

        // 5. Upcoming Orbital Launches within next 48 hours
        for launch in self.launches.iter().take(4) {
            let delta_h = (launch.net_utc - now).num_hours();
            if (-2..=48).contains(&delta_h) {
                let countdown = if delta_h > 0 {
                    format!("T-{}h · {}", delta_h, launch.status_abbrev)
                } else if delta_h == 0 {
                    let mins = (launch.net_utc - now).num_minutes();
                    if mins >= 0 {
                        format!("T-{}m · {}", mins, launch.status_abbrev)
                    } else {
                        format!("T+{}m · {}", -mins, launch.status_abbrev)
                    }
                } else {
                    format!("T+{}h · {}", -delta_h, launch.status_abbrev)
                };
                alerts.push(TickerAlert {
                    severity_rank: if (0..=6).contains(&delta_h) { 75 } else { 58 },
                    badge: "LAUNCH".to_string(),
                    headline: launch.name.clone(),
                    detail: format!("{countdown} · {}", launch.pad_name),
                    source: "LAUNCHLIB".to_string(),
                    time_utc: launch.net_utc,
                    target: SelectedTarget::OrbitalLaunch(launch.id.clone()),
                    lat_deg: launch.lat_deg,
                    lon_deg: launch.lon_deg,
                });
            }
        }

        // 6. Recent NOAA SWPC Space Weather Alerts (focuses ISS/Polar)
        if let Some(sw) = self.swpc_alerts.first() {
            if (now - sw.issue_utc).num_hours() <= 36 {
                alerts.push(TickerAlert {
                    severity_rank: sw.severity_rank,
                    badge: "SWPC".to_string(),
                    headline: sw.title.clone(),
                    detail: sw.detail.chars().take(44).collect(),
                    source: "NOAA-SWPC".to_string(),
                    time_utc: sw.issue_utc,
                    target: SelectedTarget::Satellite(ISS_NORAD_ID),
                    lat_deg: 68.0,
                    lon_deg: 0.0,
                });
            }
        }

        // 6b. Geolocated Military & Breaking World News
        for item in self.news_items.iter().take(6) {
            let rank = if item.is_military_related { 76 } else { 52 };
            alerts.push(TickerAlert {
                severity_rank: rank,
                badge: if item.is_military_related { "MIL NEWS" } else { "WORLD" }.to_string(),
                headline: item.title.clone(),
                detail: item.region_label.clone(),
                source: item.source.clone(),
                time_utc: item.time_utc,
                target: SelectedTarget::NewsItem(item.id.clone()),
                lat_deg: item.lat_deg,
                lon_deg: item.lon_deg,
            });
        }

        // 7. Active Deep Space Network link
        if let Some(dsn) = self.dsn_links.first() {
            alerts.push(TickerAlert {
                severity_rank: 40,
                badge: "DSN LINK".to_string(),
                headline: format!("{} ↔ {}", dsn.station_name, dsn.spacecraft),
                detail: format!("{} {}", dsn.dish_name, dsn.activity),
                source: "NASA-DSN".to_string(),
                time_utc: now,
                target: SelectedTarget::DsnDish(dsn.dish_name.clone()),
                lat_deg: dsn.station_lat,
                lon_deg: dsn.station_lon,
            });
        }

        alerts.sort_by(|a, b| {
            b.severity_rank
                .cmp(&a.severity_rank)
                .then_with(|| b.time_utc.cmp(&a.time_utc))
        });
        alerts.truncate(16);
        alerts
    }
}

impl Default for TelemetryState {
    fn default() -> Self {
        Self::new()
    }
}

pub type SharedTelemetry = Arc<Mutex<TelemetryState>>;

fn bump_generation(state: &SharedTelemetry) -> (Arc<AtomicU64>, u64) {
    let gen_arc = state
        .lock()
        .map(|g| Arc::clone(&g.feed_generation))
        .unwrap_or_else(|_| Arc::new(AtomicU64::new(0)));
    let my_gen = gen_arc.fetch_add(1, Ordering::SeqCst) + 1;
    (gen_arc, my_gen)
}

fn is_active_gen(gen_arc: &AtomicU64, my_gen: u64) -> bool {
    gen_arc.load(Ordering::Relaxed) == my_gen
}

fn prune_stale_ships(ships: &mut HashMap<u64, Ship>) {
    let cutoff = Utc::now() - chrono::Duration::minutes(25);
    ships.retain(|_, v| v.updated_utc > cutoff);
}

/// Launch live background API tasks on Native Desktop (tokio multi-thread runtime).
/// Automatically cancels any previous feed generation when restarted with new keys/relay.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_feeds(state: SharedTelemetry, config: &AppConfig) {
    let cfg = config.clone();
    let (gen_arc, my_gen) = bump_generation(&state);
    std::thread::Builder::new()
        .name(format!("terra-telemetry-{my_gen}"))
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(3)
                .enable_all()
                .build()
                .expect("tokio telemetry runtime");
            rt.block_on(native_feed_supervisor(state, cfg, gen_arc, my_gen));
        })
        .expect("spawn telemetry thread");
}

#[cfg(not(target_arch = "wasm32"))]
async fn native_feed_supervisor(
    state: SharedTelemetry,
    cfg: AppConfig,
    gen_arc: Arc<AtomicU64>,
    my_gen: u64,
) {
    let client = reqwest::Client::builder()
        .user_agent("TERRA-MCTL/0.2 (+https://github.com/terra-mctl; planetary-observatory)")
        .timeout(std::time::Duration::from_secs(18))
        .gzip(true)
        .build()
        .expect("reqwest client");

    let relay_url = cfg.relay_url.clone().filter(|s| !s.trim().is_empty());

    // 1. Satellites (CelesTrak GP/OMM -> SGP4, polite 2-hour cadence per CelesTrak policy)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            while is_active_gen(&gen_arc, my_gen) {
                let mut rate_limited = false;
                for &(group, cat) in satellites::CELESTRAK_GROUPS {
                    if !is_active_gen(&gen_arc, my_gen) {
                        return;
                    }
                    let url = satellites::celestrak_url(group, relay.as_deref());
                    match client.get(&url).header("Accept", "application/json").send().await {
                        Ok(resp) if resp.status().is_success() => {
                            if let Ok(body) = resp.text().await {
                                let parsed = satellites::parse_celestrak_json(&body, cat);
                                if !parsed.is_empty() {
                                    if let Ok(mut g) = state.lock() {
                                        merge_satellites(&mut g.satellites, parsed);
                                        g.sat_meta.status = FeedStatus::Propagated;
                                        g.sat_meta.source = "CELESTRAK+SGP4".to_string();
                                        g.sat_meta.last_updated = Some(Utc::now());
                                        g.sat_meta.last_error = None;
                                    }
                                }
                            }
                        }
                        Ok(resp) => {
                            let code = resp.status().as_u16();
                            if code == 403 || code == 429 {
                                rate_limited = true;
                            }
                            if let Ok(mut g) = state.lock() {
                                g.sat_meta.mark_http_error(code, "CelesTrak");
                            }
                            if rate_limited {
                                break;
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = state.lock() {
                                g.sat_meta.mark_net_error(format!("CelesTrak: {e}"));
                            }
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                let wait_secs = if rate_limited { 1800 } else { 7200 };
                tokio::time::sleep(std::time::Duration::from_secs(wait_secs)).await;
            }
        });
    }

    // 2. NOAA SWPC Space Weather Suite (Solar Wind, IMF Mag, GOES X-Ray, R/S/G Scales, OVATION Aurora, Kp, Alerts)
    {
        let client = client.clone();
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let mut cycle = 0u64;
            while is_active_gen(&gen_arc, my_gen) {
                // Fast tiny telemetry every 3 min: Solar Wind, IMF Bz, GOES X-Ray, NOAA Scales
                let wind_speed = match client.get(space_weather::solar_wind_speed_url()).send().await {
                    Ok(r) if r.status().is_success() => r
                        .text()
                        .await
                        .ok()
                        .and_then(|b| space_weather::parse_solar_wind_speed(&b)),
                    _ => None,
                };
                let wind_mag = match client.get(space_weather::solar_wind_mag_url()).send().await {
                    Ok(r) if r.status().is_success() => r
                        .text()
                        .await
                        .ok()
                        .and_then(|b| space_weather::parse_solar_wind_mag(&b)),
                    _ => None,
                };
                let xray = match client.get(space_weather::xray_flares_url()).send().await {
                    Ok(r) if r.status().is_success() => r
                        .text()
                        .await
                        .ok()
                        .and_then(|b| space_weather::parse_xray_flares_latest(&b)),
                    _ => None,
                };
                let scales = match client.get(space_weather::noaa_scales_url()).send().await {
                    Ok(r) if r.status().is_success() => r
                        .text()
                        .await
                        .ok()
                        .and_then(|b| space_weather::parse_noaa_scales(&b)),
                    _ => None,
                };
                if wind_speed.is_some() || wind_mag.is_some() || xray.is_some() || scales.is_some() {
                    if let Ok(mut g) = state.lock() {
                        if let Some(spd) = wind_speed {
                            g.space_weather.solar_wind_kms = Some(spd);
                        }
                        if let Some((bt, bz)) = wind_mag {
                            g.space_weather.imf_bt_nt = Some(bt);
                            g.space_weather.imf_bz_nt = Some(bz);
                        }
                        if let Some((cur, max_c, sat)) = xray {
                            g.space_weather.xray_class = cur;
                            g.space_weather.xray_max_class = max_c;
                            g.space_weather.goes_sat = sat;
                        }
                        if let Some((r, rt, s, st, gs, gt)) = scales {
                            g.space_weather.r_scale = r;
                            g.space_weather.r_text = rt;
                            g.space_weather.s_scale = s;
                            g.space_weather.s_text = st;
                            g.space_weather.g_scale = gs;
                            g.space_weather.g_text = gt;
                        }
                        g.space_weather.updated_utc = Some(Utc::now());
                        g.swpc_meta.mark_live("NOAA-SWPC");
                    }
                }

                // OVATION Aurora + Planetary Kp + SWPC Alerts (every 3-6 min)
                if cycle % 2 == 0 {
                    let mut kp = state.lock().map(|g| g.aurora.kp_index).unwrap_or(1.0);
                    if let Ok(resp) = client.get(space_weather::kp_index_url()).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                if let Some(v) = space_weather::parse_kp_index(&body) {
                                    kp = v;
                                }
                            }
                        }
                    }
                    match client.get(space_weather::ovation_aurora_url()).send().await {
                        Ok(resp) if resp.status().is_success() => {
                            if let Ok(body) = resp.text().await {
                                let prev_v = state.lock().map(|g| g.aurora.version).unwrap_or(0);
                                if let Some(grid) =
                                    space_weather::parse_ovation_aurora(&body, prev_v, kp)
                                {
                                    if let Ok(mut g) = state.lock() {
                                        g.aurora = grid;
                                        g.aurora_meta.mark_live("NOAA-OVATION");
                                    }
                                }
                            }
                        }
                        Ok(resp) => {
                            if let Ok(mut g) = state.lock() {
                                g.aurora_meta.mark_http_error(resp.status().as_u16(), "NOAA-OVATION");
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = state.lock() {
                                g.aurora_meta.mark_net_error(format!("NOAA-OVATION: {e}"));
                            }
                        }
                    }

                    if let Ok(resp) = client.get(space_weather::swpc_alerts_url()).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                let alerts = space_weather::parse_swpc_alerts(&body);
                                if let Ok(mut g) = state.lock() {
                                    g.swpc_alerts = alerts;
                                    g.ticker_dirty = true;
                                }
                            }
                        }
                    }
                }

                cycle = cycle.wrapping_add(1);
                tokio::time::sleep(std::time::Duration::from_secs(180)).await;
            }
        });
    }

    // 3. NASA Deep Space Network Now (dsn.xml every 15s)
    {
        let client = client.clone();
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            while is_active_gen(&gen_arc, my_gen) {
                match client.get(space_weather::nasa_dsn_url()).send().await {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(body) = resp.text().await {
                            let links = space_weather::parse_nasa_dsn_xml(&body);
                            if let Ok(mut g) = state.lock() {
                                g.dsn_links = links;
                                g.dsn_meta.mark_live("NASA-DSN-NOW");
                                g.ticker_dirty = true;
                            }
                        }
                    }
                    Ok(resp) => {
                        if let Ok(mut g) = state.lock() {
                            g.dsn_meta.mark_http_error(resp.status().as_u16(), "NASA-DSN");
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.dsn_meta.mark_net_error(format!("NASA-DSN: {e}"));
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            }
        });
    }

    // 3b. Launch Library 2 Upcoming Orbital Rocket Launches (polite 30-min cadence = 2 req/hr vs 15 req/hr free limit)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            while is_active_gen(&gen_arc, my_gen) {
                let url = space_weather::launches_upcoming_url(relay.as_deref());
                let mut wait_secs = 1800u64;
                match client.get(&url).header("Accept", "application/json").send().await {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(body) = resp.text().await {
                            let launches = space_weather::parse_launch_library_upcoming(&body);
                            if let Ok(mut g) = state.lock() {
                                g.launches = launches;
                                g.launch_meta.mark_live("LAUNCHLIB-2");
                                g.ticker_dirty = true;
                            }
                        }
                    }
                    Ok(resp) => {
                        let code = resp.status().as_u16();
                        if code == 429 {
                            wait_secs = 3600;
                        }
                        if let Ok(mut g) = state.lock() {
                            g.launch_meta.mark_http_error(code, "LaunchLib2");
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.launch_meta.mark_net_error(format!("LaunchLib2: {e}"));
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(wait_secs)).await;
            }
        });
    }

    // 4. Aircraft ADS-B (OpenSky 45s polite + 5-min 429 cooldown, ADSB.lol 20s multi-hub)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let hubs: &[(f64, f64)] = &[
                (50.85, 2.80),   // Western Europe (London/Paris/Brussels/Amsterdam/Frankfurt)
                (47.80, 12.20),  // Central Europe (Munich/Zurich/Milan/Vienna)
                (40.64, -73.78), // US East Coast
                (33.94, -118.40),
                (35.55, 139.78),
                (25.25, 55.36),
            ];
            let mut hub_idx = 0usize;
            let mut opensky_cooldown_until = std::time::Instant::now();
            let mut last_opensky_fetch: Option<std::time::Instant> = None;

            while is_active_gen(&gen_arc, my_gen) {
                let mut combined: HashMap<String, Aircraft> = HashMap::new();
                let mut source_label = String::new();
                let mut got_opensky = false;
                let now_inst = std::time::Instant::now();

                let should_poll_opensky = now_inst >= opensky_cooldown_until
                    && last_opensky_fetch.map_or(true, |t| t.elapsed().as_secs() >= 45);

                // Query OpenSky (capped at 5s timeout) AND ADSB.lol military + regional hubs IN PARALLEL
                // so live civil + military traffic arrives quickly even when OpenSky is slow or 429!
                let (hlat, hlon) = hubs[hub_idx % hubs.len()];
                let (hlat2, hlon2) = hubs[(hub_idx + 1) % hubs.len()];
                hub_idx = hub_idx.wrapping_add(2);

                let opensky_fut = async {
                    if !should_poll_opensky {
                        return (None, false);
                    }
                    let req = client
                        .get(aircraft::opensky_url(relay.as_deref()))
                        .timeout(std::time::Duration::from_secs(5));
                    match req.send().await {
                        Ok(resp) if resp.status().is_success() => {
                            let body = resp.text().await.ok();
                            (body, false)
                        }
                        Ok(resp) if resp.status().as_u16() == 429 => (None, true),
                        _ => (None, false),
                    }
                };
                if should_poll_opensky {
                    last_opensky_fetch = Some(now_inst);
                }

                let adsb_reqs = vec![
                    (aircraft::adsblol_mil_url(relay.as_deref()), "ADSB.LOL-MIL"),
                    (aircraft::adsblol_ladd_url(relay.as_deref()), "ADSB.LOL"),
                    (
                        aircraft::adsblol_point_url(hlat, hlon, 250, relay.as_deref()),
                        "ADSB.LOL",
                    ),
                    (
                        aircraft::adsblol_point_url(hlat2, hlon2, 250, relay.as_deref()),
                        "ADSB.LOL",
                    ),
                ];
                let adsb_fut = futures_util::future::join_all(adsb_reqs.into_iter().map(|(u, tag)| {
                    let c = client.clone();
                    async move {
                        let body = match c
                            .get(&u)
                            .timeout(std::time::Duration::from_secs(5))
                            .send()
                            .await
                        {
                            Ok(resp) if resp.status().is_success() => resp.text().await.ok(),
                            _ => None,
                        };
                        (tag, body)
                    }
                }));

                let ((opensky_body, opensky_429), adsb_results) =
                    tokio::join!(opensky_fut, adsb_fut);

                if opensky_429 {
                    opensky_cooldown_until = now_inst + std::time::Duration::from_secs(300);
                    if let Ok(mut g) = state.lock() {
                        g.air_meta.last_error =
                            Some("OpenSky HTTP 429; using ADSB.lol for 5m".to_string());
                    }
                }
                if let Some(body) = opensky_body {
                    let parsed = aircraft::parse_opensky_states(&body);
                    if !parsed.is_empty() {
                        got_opensky = true;
                        source_label = "OPENSKY".to_string();
                        for ac in parsed {
                            combined.insert(ac.icao24.clone(), ac);
                        }
                    }
                }

                for (tag, body_opt) in adsb_results {
                    if let Some(body) = body_opt {
                        for ac in aircraft::parse_adsblol_v2(&body, tag) {
                            // Always prefer richer ADSB.lol military/type metadata over bare OpenSky entry
                            if let Some(existing) = combined.get_mut(&ac.icao24) {
                                if ac.is_military {
                                    existing.is_military = true;
                                }
                                if existing.aircraft_type.is_empty() && !ac.aircraft_type.is_empty() {
                                    existing.aircraft_type = ac.aircraft_type.clone();
                                }
                                if existing.registration.is_empty() && !ac.registration.is_empty() {
                                    existing.registration = ac.registration.clone();
                                }
                                if existing.emitter_category.is_empty()
                                    && !ac.emitter_category.is_empty()
                                {
                                    existing.emitter_category = ac.emitter_category.clone();
                                }
                            } else {
                                combined.insert(ac.icao24.clone(), ac);
                            }
                        }
                        if source_label.is_empty() {
                            source_label = "ADSB.LOL".to_string();
                        } else if !source_label.contains("ADSB.LOL") {
                            source_label.push_str("+ADSB.LOL");
                        }
                    }
                }

                // Polite fallback to opendata.adsb.fi (1 req/sec spacing) if both OpenSky & ADSB.lol returned empty/429
                if combined.is_empty() {
                    let fi_urls = [
                        (aircraft::adsbfi_mil_url().to_string(), "ADSB.FI-MIL"),
                        (aircraft::adsbfi_point_url(hlat, hlon, 250), "ADSB.FI"),
                        (aircraft::adsbfi_point_url(hlat2, hlon2, 250), "ADSB.FI"),
                    ];
                    for (fi_idx, (u, tag)) in fi_urls.iter().enumerate() {
                        if fi_idx > 0 {
                            tokio::time::sleep(std::time::Duration::from_millis(1150)).await;
                        }
                        if let Ok(resp) = client
                            .get(u)
                            .timeout(std::time::Duration::from_secs(5))
                            .send()
                            .await
                        {
                            if resp.status().is_success() {
                                if let Ok(body) = resp.text().await {
                                    for ac in aircraft::parse_adsblol_v2(&body, tag) {
                                        if let Some(existing) = combined.get_mut(&ac.icao24) {
                                            if ac.is_military {
                                                existing.is_military = true;
                                            }
                                        } else {
                                            combined.insert(ac.icao24.clone(), ac);
                                        }
                                    }
                                    source_label = "ADSB.FI".to_string();
                                }
                            }
                        }
                    }
                }

                if let Ok(mut g) = state.lock() {
                    if !combined.is_empty() {
                        let cutoff = Utc::now() - chrono::Duration::seconds(90);
                        for old in g.aircraft.drain(..) {
                            if let Some(new_ac) = combined.get_mut(&old.icao24) {
                                new_ac.carry_trail_from(&old);
                            } else if !got_opensky && old.updated_utc > cutoff {
                                combined.insert(old.icao24.clone(), old);
                            }
                        }
                        g.aircraft = combined.into_values().collect();
                        g.air_meta.mark_live(source_label);
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(20)).await;
            }
        });
    }

    // 5a. Ships AIS (Digitraffic Finland zero-key REST + Vessel Static Metadata every 10m)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let mut cycle = 0u64;
            while is_active_gen(&gen_arc, my_gen) {
                // Fetch vessel static metadata (real vessel names, shipType 30=Fishing/35=Military, dimensions, destination) every 10m
                if cycle % 10 == 0 {
                    let meta_url = ships::digitraffic_vessels_url(relay.as_deref());
                    if let Ok(resp) = client
                        .get(&meta_url)
                        .header("Digitraffic-User", "TERRA-MCTL/0.2")
                        .header("Accept", "application/json")
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                let metas = ships::parse_digitraffic_vessels_meta(&body);
                                if !metas.is_empty() {
                                    if let Ok(mut g) = state.lock() {
                                        for m in metas {
                                            if let Some(sh) = g.ships.get_mut(&m.mmsi) {
                                                sh.apply_static_meta(&m);
                                            }
                                            g.ship_meta_cache.insert(m.mmsi, m);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                let url = ships::digitraffic_url(relay.as_deref());
                match client
                    .get(&url)
                    .header("Digitraffic-User", "TERRA-MCTL/0.2")
                    .header("Accept", "application/json")
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(body) = resp.text().await {
                            let parsed = ships::parse_digitraffic_ais(&body);
                            if !parsed.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    prune_stale_ships(&mut g.ships);
                                    for mut s in parsed {
                                        if let Some(meta) = g.ship_meta_cache.get(&s.mmsi) {
                                            s.apply_static_meta(meta);
                                        }
                                        g.ships.insert(s.mmsi, s);
                                    }
                                    let src = if g.ship_meta.source.contains("AISSTREAM")
                                        || g.ship_meta.source.contains("OPENWATERS")
                                    {
                                        g.ship_meta.source.clone()
                                    } else {
                                        "DIGITRAFFIC-AIS".to_string()
                                    };
                                    g.ship_meta.mark_live(src);
                                }
                            }
                        }
                    }
                    Ok(resp) => {
                        if let Ok(mut g) = state.lock() {
                            g.ship_meta.mark_http_error(resp.status().as_u16(), "Digitraffic");
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.ship_meta.mark_net_error(format!("Digitraffic: {e}"));
                        }
                    }
                }
                cycle = cycle.wrapping_add(1);
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            }
        });
    }

    // 5b. Ships AIS (Open Waters AIS WebSocket — works anonymously, expanded globally with token)
    {
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        let ow_key = cfg
            .openwaters_api_key
            .clone()
            .or_else(|| std::env::var("OPENWATERS_API_KEY").ok())
            .filter(|s| !s.trim().is_empty());
        tokio::spawn(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;

            let ws_url = if let Some(ref k) = ow_key {
                format!("wss://ais.openwaters.io/v1/stream?token={k}")
            } else {
                "wss://ais.openwaters.io/v1/stream".to_string()
            };
            let mut backoff_secs = 5u64;

            while is_active_gen(&gen_arc, my_gen) {
                if let Ok((mut ws, _)) = tokio_tungstenite::connect_async(&ws_url).await {
                    let sub = ocean::openwaters_subscribe_json(ow_key.is_some());
                    if ws.send(Message::Text(sub.into())).await.is_ok() {
                        backoff_secs = 5;
                        while is_active_gen(&gen_arc, my_gen) {
                            let next_msg = tokio::time::timeout(
                                std::time::Duration::from_secs(45),
                                ws.next(),
                            )
                            .await;
                            match next_msg {
                                Ok(Some(Ok(msg))) => {
                                    let txt = match msg {
                                        Message::Text(t) => Some(t.to_string()),
                                        Message::Binary(b) => String::from_utf8(b.to_vec()).ok(),
                                        Message::Ping(p) => {
                                            let _ = ws.send(Message::Pong(p)).await;
                                            None
                                        }
                                        Message::Close(_) => break,
                                        _ => None,
                                    };
                                    if let Some(s) = txt {
                                        if let Some(ship) = ocean::parse_openwaters_ais_message(&s) {
                                            if let Ok(mut g) = state.lock() {
                                                if g.ships.len() > 15_000 {
                                                    prune_stale_ships(&mut g.ships);
                                                }
                                                g.ships.insert(ship.mmsi, ship);
                                                let src = if g.ship_meta.source.contains("AISSTREAM") {
                                                    "AISSTREAM+OPENWATERS".to_string()
                                                } else {
                                                    "OPENWATERS+DIGITRAFFIC".to_string()
                                                };
                                                g.ship_meta.mark_live(src);
                                            }
                                        }
                                    }
                                }
                                Ok(Some(Err(_))) | Ok(None) => break,
                                Err(_) => {
                                    // Idle timeout: verify generation and keep waiting
                                    continue;
                                }
                            }
                        }
                    }
                }
                if !is_active_gen(&gen_arc, my_gen) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_secs(backoff_secs)).await;
                backoff_secs = (backoff_secs * 2).min(60);
            }
        });
    }

    // 5c. Ships AIS (AISStream.io Global Live WebSocket when AISSTREAM_API_KEY / --aisstream-key is provided)
    if let Some(ais_key) = cfg
        .aisstream_api_key
        .clone()
        .or_else(|| std::env::var("AISSTREAM_API_KEY").ok())
        .filter(|s| !s.trim().is_empty())
    {
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;

            let ws_url = "wss://stream.aisstream.io/v0/stream";
            let sub_payload = ships::aisstream_subscription_json(&ais_key);
            let mut backoff_secs = 5u64;

            while is_active_gen(&gen_arc, my_gen) {
                match tokio_tungstenite::connect_async(ws_url).await {
                    Ok((mut ws, _)) => {
                        if ws.send(Message::Text(sub_payload.clone().into())).await.is_ok() {
                            backoff_secs = 5;
                            while is_active_gen(&gen_arc, my_gen) {
                                let next_msg = tokio::time::timeout(
                                    std::time::Duration::from_secs(45),
                                    ws.next(),
                                )
                                .await;
                                match next_msg {
                                    Ok(Some(Ok(msg))) => {
                                        let txt = match msg {
                                            Message::Text(t) => Some(t.to_string()),
                                            Message::Binary(b) => String::from_utf8(b.to_vec()).ok(),
                                            Message::Ping(p) => {
                                                let _ = ws.send(Message::Pong(p)).await;
                                                None
                                            }
                                            Message::Close(_) => break,
                                            _ => None,
                                        };
                                        if let Some(s) = txt {
                                            if let Some(meta) = ships::parse_aisstream_static(&s) {
                                                if let Ok(mut g) = state.lock() {
                                                    if let Some(sh) = g.ships.get_mut(&meta.mmsi) {
                                                        sh.apply_static_meta(&meta);
                                                    }
                                                    g.ship_meta_cache.insert(meta.mmsi, meta);
                                                }
                                            } else if let Some(mut ship) = ships::parse_aisstream_message(&s) {
                                                if let Ok(mut g) = state.lock() {
                                                    if g.ships.len() > 18_000 {
                                                        prune_stale_ships(&mut g.ships);
                                                    }
                                                    if let Some(meta) = g.ship_meta_cache.get(&ship.mmsi) {
                                                        ship.apply_static_meta(meta);
                                                    }
                                                    g.ships.insert(ship.mmsi, ship);
                                                    g.ship_meta.mark_live("AISSTREAM-GLOBAL");
                                                }
                                            }
                                        }
                                    }
                                    Ok(Some(Err(_))) | Ok(None) => break,
                                    Err(_) => continue,
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.ship_meta.last_error = Some(format!("AISStream WS: {e}"));
                        }
                    }
                }
                if !is_active_gen(&gen_arc, my_gen) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_secs(backoff_secs)).await;
                backoff_secs = (backoff_secs * 2).min(60);
            }
        });
    }

    // 6. Ocean Science Fleet (NOAA NDBC Buoys + DART Tsunami Stations + Argovis Argo Floats + IOOS Gliders, 10m cadence)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        let argo_key = cfg
            .argovis_api_key
            .clone()
            .or_else(|| std::env::var("ARGOVIS_API_KEY").ok())
            .filter(|s| !s.trim().is_empty());
        tokio::spawn(async move {
            while is_active_gen(&gen_arc, my_gen) {
                let mut stations = Vec::new();
                if let Ok(resp) = client
                    .get(ocean::ndbc_stations_url(relay.as_deref()))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(xml) = resp.text().await {
                            stations = ocean::parse_ndbc_activestations_xml(&xml);
                        }
                    }
                }
                let mut obs = Vec::new();
                match client.get(ocean::ndbc_obs_url(relay.as_deref())).send().await {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(txt) = resp.text().await {
                            obs = ocean::parse_ndbc_latest_obs(&txt);
                        }
                    }
                    Ok(resp) => {
                        if let Ok(mut g) = state.lock() {
                            g.buoy_meta.mark_http_error(resp.status().as_u16(), "NDBC");
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.buoy_meta.mark_net_error(format!("NDBC: {e}"));
                        }
                    }
                }
                let merged = ocean::merge_buoys(obs, stations);
                if !merged.is_empty() {
                    if let Ok(mut g) = state.lock() {
                        g.buoys = merged;
                        g.buoy_meta.mark_live("NOAA-NDBC+DART");
                    }
                }

                // Argovis robotic ocean floats (24h rolling)
                let mut argo_req = client.get(ocean::argovis_url(Utc::now()));
                if let Some(ref k) = argo_key {
                    argo_req = argo_req.header("x-argokey", k);
                }
                match argo_req.send().await {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(body) = resp.text().await {
                            let floats = ocean::parse_argovis_minimal(&body);
                            if !floats.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    g.argo_floats = floats;
                                    g.argo_meta.mark_live("ARGOVIS-ARGO");
                                }
                            }
                        }
                    }
                    Ok(resp) => {
                        if let Ok(mut g) = state.lock() {
                            g.argo_meta.mark_http_error(resp.status().as_u16(), "Argovis");
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.argo_meta.mark_net_error(format!("Argovis: {e}"));
                        }
                    }
                }

                // IOOS underwater ocean gliders
                if let Ok(resp) = client.get(ocean::ioos_gliders_url(Utc::now())).send().await {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let gliders = ocean::parse_ioos_gliders_json(&body);
                            if !gliders.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    g.gliders = gliders;
                                }
                            }
                        }
                    }
                }

                tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            }
        });
    }

    // 7. Earth Events, Seismic, Severe Weather, NHC Cyclones, NOAA Tsunamis, Outages & GPSJam
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        let firms_key = cfg
            .nasa_firms_key
            .clone()
            .or_else(|| std::env::var("NASA_FIRMS_KEY").ok())
            .filter(|s| !s.trim().is_empty());
        let acled_key = cfg
            .acled_api_key
            .clone()
            .or_else(|| std::env::var("ACLED_API_KEY").ok())
            .filter(|s| !s.trim().is_empty());
        let acled_email = cfg
            .acled_email
            .clone()
            .or_else(|| std::env::var("ACLED_EMAIL").ok())
            .filter(|s| !s.trim().is_empty());

        tokio::spawn(async move {
            let mut cycle = 0u64;
            while is_active_gen(&gen_arc, my_gen) {
                // USGS Earthquakes (every 60s)
                match client.get(events::usgs_quakes_url()).send().await {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(body) = resp.text().await {
                            let quakes = events::parse_usgs_earthquakes(&body);
                            if let Ok(mut g) = state.lock() {
                                g.earthquakes = quakes;
                                g.quake_meta.mark_live("USGS-24H");
                                g.ticker_dirty = true;
                            }
                        }
                    }
                    Ok(resp) => {
                        if let Ok(mut g) = state.lock() {
                            g.quake_meta.mark_http_error(resp.status().as_u16(), "USGS");
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.quake_meta.mark_net_error(format!("USGS: {e}"));
                        }
                    }
                }

                // NOAA NWS Extreme/Severe Alerts (every 2 min)
                if cycle % 2 == 0 {
                    match client
                        .get(events::nws_alerts_url())
                        .header("Accept", "application/geo+json")
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => {
                            if let Ok(body) = resp.text().await {
                                let warnings = events::parse_nws_alerts(&body);
                                if let Ok(mut g) = state.lock() {
                                    g.weather_warnings = warnings;
                                    g.weather_meta.mark_live("NOAA-NWS");
                                    g.ticker_dirty = true;
                                }
                            }
                        }
                        Ok(resp) => {
                            if let Ok(mut g) = state.lock() {
                                g.weather_meta.mark_http_error(resp.status().as_u16(), "NOAA-NWS");
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = state.lock() {
                                g.weather_meta.mark_net_error(format!("NOAA-NWS: {e}"));
                            }
                        }
                    }
                }

                // Global Disasters: USGS Volcanoes + NASA EONET + GDACS + NOAA NHC Cyclones + NOAA Tsunamis + Global METARs + FIRMS/ACLED (every 5 min)
                if cycle % 5 == 0 {
                    // Global Live Surface Weather Stations (Aviation Weather Center METARs, 5m cadence)
                    match client
                        .get(weather::avwx_metar_url(relay.as_deref()))
                        .header("Accept", "application/json")
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => {
                            if let Ok(body) = resp.text().await {
                                let stations = weather::parse_avwx_metars(&body);
                                if !stations.is_empty() {
                                    if let Ok(mut g) = state.lock() {
                                        g.weather_stations = stations;
                                        g.weather_stations_meta.mark_live("AVWX-METAR");
                                    }
                                }
                            }
                        }
                        Ok(resp) => {
                            if let Ok(mut g) = state.lock() {
                                g.weather_stations_meta
                                    .mark_http_error(resp.status().as_u16(), "AVWX-METAR");
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = state.lock() {
                                g.weather_stations_meta
                                    .mark_net_error(format!("AVWX-METAR: {e}"));
                            }
                        }
                    }

                    let mut all_events = Vec::new();
                    if let Ok(resp) = client.get(events::usgs_volcanoes_url()).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                all_events.extend(events::parse_usgs_volcanoes(&body));
                            }
                        }
                    }
                    if let Ok(resp) = client.get(events::nasa_eonet_url()).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                all_events.extend(events::parse_nasa_eonet(&body));
                            }
                        }
                    }
                    if let Ok(resp) = client.get(events::gdacs_url(relay.as_deref())).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                all_events.extend(events::parse_gdacs_geojson(&body));
                            }
                        }
                    }
                    if let Ok(resp) = client
                        .get(events::nhc_storms_url(relay.as_deref()))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                all_events.extend(events::parse_nhc_current_storms(&body));
                            }
                        }
                    }
                    if let Ok(resp) = client
                        .get(events::tsunami_ntwc_url(relay.as_deref()))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                all_events.extend(events::parse_tsunami_atom_xml(&body, "NTWC"));
                            }
                        }
                    }
                    if let Ok(resp) = client
                        .get(events::tsunami_ptwc_url(relay.as_deref()))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                all_events.extend(events::parse_tsunami_atom_xml(&body, "PTWC"));
                            }
                        }
                    }
                    if cycle % 10 == 0 {
                        if let Some(ref fk) = firms_key {
                            if let Ok(resp) = client
                                .get(events::nasa_firms_url(fk, relay.as_deref()))
                                .send()
                                .await
                            {
                                if resp.status().is_success() {
                                    if let Ok(body) = resp.text().await {
                                        all_events.extend(events::parse_nasa_firms_csv(&body));
                                    }
                                }
                            }
                        }
                        if let (Some(ref ak), Some(ref em)) = (&acled_key, &acled_email) {
                            if let Ok(resp) = client
                                .get(events::acled_url(ak, em, relay.as_deref()))
                                .send()
                                .await
                            {
                                if resp.status().is_success() {
                                    if let Ok(body) = resp.text().await {
                                        all_events.extend(events::parse_acled_json(&body));
                                    }
                                }
                            }
                        }
                    } else if let Ok(g) = state.lock() {
                        // Preserve FIRMS/ACLED events between 10-min refreshes
                        for prev in &g.global_events {
                            if matches!(
                                prev.category,
                                DisasterKind::ThermalHotspot
                                    | DisasterKind::Conflict
                                    | DisasterKind::Explosion
                            ) {
                                all_events.push(prev.clone());
                            }
                        }
                    }

                    if !all_events.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            g.global_events = all_events;
                            g.events_meta.mark_live("EONET+GDACS+NOAA");
                            g.ticker_dirty = true;
                        }
                    }

                    // Georgia Tech IODA Internet Outages (5m)
                    match client
                        .get(events::ioda_outages_url(Utc::now(), relay.as_deref()))
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => {
                            if let Ok(body) = resp.text().await {
                                let outages = events::parse_ioda_outages(&body);
                                if let Ok(mut g) = state.lock() {
                                    g.internet_outages = outages;
                                    g.outage_meta.mark_live("IODA-GATECH");
                                    g.ticker_dirty = true;
                                }
                            }
                        }
                        Ok(resp) => {
                            if let Ok(mut g) = state.lock() {
                                g.outage_meta.mark_http_error(resp.status().as_u16(), "IODA");
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = state.lock() {
                                g.outage_meta.mark_net_error(format!("IODA: {e}"));
                            }
                        }
                    }

                    // Live Geolocated World & Military News RSS (BBC World + Al Jazeera, 5m)
                    let mut news = Vec::new();
                    if let Ok(resp) = client
                        .get(events::bbc_world_rss_url(relay.as_deref()))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(xml) = resp.text().await {
                                news.extend(events::parse_geolocated_news_rss(&xml, "BBC-WORLD"));
                            }
                        }
                    }
                    if let Ok(resp) = client
                        .get(events::aljazeera_rss_url(relay.as_deref()))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(xml) = resp.text().await {
                                news.extend(events::parse_geolocated_news_rss(&xml, "AL-JAZEERA"));
                            }
                        }
                    }
                    if !news.is_empty() {
                        news.sort_by(|a, b| {
                            b.is_military_related
                                .cmp(&a.is_military_related)
                                .then_with(|| b.time_utc.cmp(&a.time_utc))
                        });
                        news.truncate(48);
                        if let Ok(mut g) = state.lock() {
                            g.news_items = news;
                            g.news_meta.mark_live("BBC+AJ-RSS");
                            g.ticker_dirty = true;
                        }
                    }
                }

                // GPSJam GNSS Electronic Warfare Interference (hourly)
                if cycle % 60 == 0 {
                    match client
                        .get(events::gpsjam_manifest_url(relay.as_deref()))
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => {
                            if let Ok(manifest) = resp.text().await {
                                if let Some(latest_date) =
                                    events::parse_gpsjam_manifest_latest(&manifest)
                                {
                                    let day_url =
                                        events::gpsjam_day_url(&latest_date, relay.as_deref());
                                    if let Ok(r2) = client.get(&day_url).send().await {
                                        if r2.status().is_success() {
                                            if let Ok(csv) = r2.text().await {
                                                let zones = events::parse_gpsjam_h3_csv(&csv);
                                                if let Ok(mut g) = state.lock() {
                                                    g.gps_jam_zones = zones;
                                                    g.gpsjam_meta
                                                        .mark_live(format!("GPSJAM-{latest_date}"));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Ok(resp) => {
                            if let Ok(mut g) = state.lock() {
                                g.gpsjam_meta.mark_http_error(resp.status().as_u16(), "GPSJam");
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = state.lock() {
                                g.gpsjam_meta.mark_net_error(format!("GPSJam: {e}"));
                            }
                        }
                    }
                }

                cycle = cycle.wrapping_add(1);
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            }
        });
    }

    // 8. Real-Time Lightning (Blitzortung LZW WebSocket with ws1/ws7/ws8 failover & backoff)
    {
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;

            const WS_URLS: &[&str] = &[
                "wss://ws1.blitzortung.org/",
                "wss://ws7.blitzortung.org/",
                "wss://ws8.blitzortung.org/",
            ];
            let mut url_idx = 0usize;
            let mut backoff_secs = 5u64;

            while is_active_gen(&gen_arc, my_gen) {
                let ws_url = WS_URLS[url_idx % WS_URLS.len()];
                if let Ok((mut ws, _)) = tokio_tungstenite::connect_async(ws_url).await {
                    if ws.send(Message::Text("{\"a\":111}".into())).await.is_ok() {
                        backoff_secs = 5;
                        if let Ok(mut g) = state.lock() {
                            g.lightning_meta.mark_live("BLITZORTUNG-WS");
                        }
                        while is_active_gen(&gen_arc, my_gen) {
                            let next_msg = tokio::time::timeout(
                                std::time::Duration::from_secs(30),
                                ws.next(),
                            )
                            .await;
                            match next_msg {
                                Ok(Some(Ok(Message::Text(encoded)))) => {
                                    let decoded = space_weather::decompress_blitzortung_lzw(&encoded);
                                    let now_sec =
                                        state.lock().map(|g| g.elapsed_sec).unwrap_or(0.0);
                                    if let Some(strike) =
                                        space_weather::parse_blitzortung_json(&decoded, now_sec)
                                    {
                                        if let Ok(mut g) = state.lock() {
                                            g.prune_expired_lightning();
                                            g.lightning.push_back(strike);
                                            while g.lightning.len() > 220 {
                                                g.lightning.pop_front();
                                            }
                                            g.lightning_meta.mark_live("BLITZORTUNG-WS");
                                        }
                                    }
                                }
                                Ok(Some(Ok(Message::Ping(p)))) => {
                                    let _ = ws.send(Message::Pong(p)).await;
                                }
                                Ok(Some(Ok(Message::Close(_))))
                                | Ok(Some(Err(_)))
                                | Ok(None) => break,
                                _ => continue,
                            }
                        }
                    }
                }
                url_idx = url_idx.wrapping_add(1);
                if !is_active_gen(&gen_arc, my_gen) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_secs(backoff_secs)).await;
                backoff_secs = (backoff_secs * 2).min(45);
            }
        });
    }

    // 9. Global Atmospheric Grid (24x12 Open-Meteo Forecast + Air Quality, 15m polite cadence)
    {
        let client = client.clone();
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            while is_active_gen(&gen_arc, my_gen) {
                let wx_fut = client.get(weather::open_meteo_global_grid_url()).send();
                let aq_fut = client.get(weather::open_meteo_global_aq_grid_url()).send();
                let (wx_r, aq_r) = tokio::join!(wx_fut, aq_fut);
                let wx_body = match wx_r {
                    Ok(r) if r.status().is_success() => r.text().await.ok(),
                    Ok(r) => {
                        if let Ok(mut g) = state.lock() {
                            g.global_weather_meta
                                .mark_http_error(r.status().as_u16(), "Open-Meteo Grid");
                        }
                        None
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.global_weather_meta
                                .mark_net_error(format!("Open-Meteo Grid: {e}"));
                        }
                        None
                    }
                };
                let aq_body = match aq_r {
                    Ok(r) if r.status().is_success() => r.text().await.ok(),
                    _ => None,
                };
                if let Some(wx_txt) = wx_body {
                    let prev_v = state.lock().map(|g| g.global_weather.version).unwrap_or(0);
                    if let Some(grid) =
                        weather::parse_open_meteo_global_grid(&wx_txt, aq_body.as_deref(), prev_v)
                    {
                        if let Ok(mut g) = state.lock() {
                            g.global_weather = grid;
                            g.global_weather_meta.mark_live("OPEN-METEO-GLOBAL");
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(900)).await;
            }
        });
    }

    // 10. Global Live Doppler Precipitation Radar (RainViewer z=2 4x4 512px tiles + timeline cache, 10m cadence)
    {
        let client = client.clone();
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            async fn fetch_tile_512_or_256(
                client: &reqwest::Client,
                host: &str,
                path: &str,
                z: u32,
                tx: u32,
                ty: u32,
            ) -> Option<Vec<u8>> {
                let url512 = weather::rainviewer_tile_url_sized(host, path, 512, z, tx, ty);
                if let Ok(resp) = client.get(&url512).send().await {
                    if resp.status().is_success() {
                        if let Ok(bytes) = resp.bytes().await {
                            if !bytes.is_empty() {
                                return Some(bytes.to_vec());
                            }
                        }
                    }
                }
                let url256 = weather::rainviewer_tile_url_sized(host, path, 256, z, tx, ty);
                match client.get(&url256).send().await {
                    Ok(resp) if resp.status().is_success() => {
                        resp.bytes().await.ok().map(|b| b.to_vec())
                    }
                    _ => None,
                }
            }

            while is_active_gen(&gen_arc, my_gen) {
                match client.get(weather::rainviewer_maps_url()).send().await {
                    Ok(r) if r.status().is_success() => {
                        if let Ok(body) = r.text().await {
                            if let Some((host, frames)) =
                                weather::parse_rainviewer_radar_timeline(&body)
                            {
                                let latest_idx = frames
                                    .iter()
                                    .rposition(|f| !f.is_nowcast)
                                    .unwrap_or(frames.len().saturating_sub(1));

                                // Order: latest frame FIRST for instant startup, then remaining frames
                                let mut fetch_order: Vec<usize> = Vec::with_capacity(frames.len());
                                fetch_order.push(latest_idx);
                                for i in (0..frames.len()).rev() {
                                    if i != latest_idx {
                                        fetch_order.push(i);
                                    }
                                }

                                if let Ok(mut g) = state.lock() {
                                    g.global_radar.host = host.clone();
                                    let was_empty = g.radar_frames.is_empty();
                                    g.radar_frames = frames.clone();
                                    if was_empty || g.radar_frame_idx >= g.radar_frames.len() {
                                        g.radar_frame_idx = latest_idx;
                                    }
                                }

                                for (step_i, frame_idx) in fetch_order.into_iter().enumerate() {
                                    if !is_active_gen(&gen_arc, my_gen) {
                                        return;
                                    }
                                    let frame = &frames[frame_idx];
                                    let already_cached = state
                                        .lock()
                                        .map(|g| g.radar_global_frames.contains_key(&frame.time))
                                        .unwrap_or(false);
                                    if already_cached && step_i > 0 {
                                        continue;
                                    }
                                    let mut futs = Vec::with_capacity(16);
                                    for ty in 0..4u32 {
                                        for tx in 0..4u32 {
                                            let c = client.clone();
                                            let h = host.clone();
                                            let p = frame.path.clone();
                                            futs.push(async move {
                                                let bytes =
                                                    fetch_tile_512_or_256(&c, &h, &p, 2, tx, ty)
                                                        .await;
                                                (tx, ty, bytes)
                                            });
                                        }
                                    }
                                    let results = futures_util::future::join_all(futs).await;
                                    let tiles: Vec<(u32, u32, Vec<u8>)> = results
                                        .into_iter()
                                        .filter_map(|(tx, ty, b)| b.map(|v| (tx, ty, v)))
                                        .collect();
                                    if !tiles.is_empty() {
                                        let rgba = weather::reproject_rainviewer_z2_global(&tiles);
                                        if let Ok(mut g) = state.lock() {
                                            g.radar_global_frames.insert(frame.time, rgba.clone());
                                            // Keep cache bounded to active timeline frames
                                            let valid_times: Vec<i64> =
                                                g.radar_frames.iter().map(|f| f.time).collect();
                                            g.radar_global_frames
                                                .retain(|t, _| valid_times.contains(t));
                                            if step_i == 0
                                                || g.radar_frame_idx == frame_idx
                                                || g.global_radar.version == 0
                                            {
                                                g.global_radar.rgba = rgba;
                                                g.global_radar.host = host.clone();
                                                g.global_radar.path = frame.path.clone();
                                                g.global_radar.radar_time = frame.time;
                                                g.global_radar.version =
                                                    g.global_radar.version.wrapping_add(1);
                                            }
                                            g.radar_meta.mark_live("RAINVIEWER-DOPPLER");
                                        }
                                    }
                                    if step_i > 0 {
                                        tokio::time::sleep(std::time::Duration::from_millis(260))
                                            .await;
                                    }
                                }
                            }
                        }
                    }
                    Ok(r) => {
                        if let Ok(mut g) = state.lock() {
                            g.radar_meta.mark_http_error(r.status().as_u16(), "RainViewer");
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.radar_meta.mark_net_error(format!("RainViewer: {e}"));
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            }
        });
    }

    // Keep tokio runtime alive until superseded by a newer feed generation
    while is_active_gen(&gen_arc, my_gen) {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
}

/// WASM Browser & Wallpaper Engine Web live feed launcher:
/// Uses CORS-native feeds directly + live browser WebSockets (Open Waters, AISStream, Blitzortung) +
/// optional local `terra-relay` for non-CORS endpoints (OpenSky, ADSB.lol, Digitraffic, NDBC, NHC,
/// Tsunami, IODA, GDACS, GPSJam, LaunchLib2, FIRMS, ACLED).
#[cfg(target_arch = "wasm32")]
pub fn spawn_feeds(state: SharedTelemetry, config: &AppConfig) {
    use wasm_bindgen_futures::spawn_local;

    let (gen_arc, my_gen) = bump_generation(&state);
    let relay_url = config.relay_url.clone().filter(|s| !s.trim().is_empty());
    let ow_key = config.openwaters_api_key.clone().filter(|s| !s.trim().is_empty());
    let ais_key = config.aisstream_api_key.clone().filter(|s| !s.trim().is_empty());
    let firms_key = config.nasa_firms_key.clone().filter(|s| !s.trim().is_empty());
    let acled_key = config.acled_api_key.clone().filter(|s| !s.trim().is_empty());
    let acled_email = config.acled_email.clone().filter(|s| !s.trim().is_empty());
    let argo_key = config.argovis_api_key.clone().filter(|s| !s.trim().is_empty());

    // 1. Satellites (CelesTrak via relay or direct, polite 2h cadence)
    {
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            while is_active_gen(&gen_arc, my_gen) {
                for &(group, cat) in satellites::CELESTRAK_GROUPS {
                    if !is_active_gen(&gen_arc, my_gen) {
                        return;
                    }
                    let url = satellites::celestrak_url(group, relay.as_deref());
                    match wasm_fetch_text(&url, &[]).await {
                        Ok(text) => {
                            let parsed = satellites::parse_celestrak_json(&text, cat);
                            if !parsed.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    merge_satellites(&mut g.satellites, parsed);
                                    g.sat_meta.status = FeedStatus::Propagated;
                                    g.sat_meta.source = "CELESTRAK+SGP4".to_string();
                                    g.sat_meta.last_updated = Some(Utc::now());
                                    g.sat_meta.last_error = None;
                                }
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = state.lock() {
                                g.sat_meta.mark_net_error(format!("CelesTrak: {e}"));
                            }
                        }
                    }
                    gloo_timers::future::TimeoutFuture::new(500).await;
                }
                gloo_timers::future::TimeoutFuture::new(7_200_000).await;
            }
        });
    }

    // 2. NOAA SWPC Space Weather Suite + NASA DSN (all CORS *!)
    {
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            let mut cycle = 0u64;
            while is_active_gen(&gen_arc, my_gen) {
                // NASA DSN every 30s
                if let Ok(xml) = wasm_fetch_text(&space_weather::nasa_dsn_url(), &[]).await {
                    let links = space_weather::parse_nasa_dsn_xml(&xml);
                    if let Ok(mut g) = state.lock() {
                        g.dsn_links = links;
                        g.dsn_meta.mark_live("NASA-DSN-NOW");
                        g.ticker_dirty = true;
                    }
                }

                // Solar Wind, IMF Mag, X-Ray, Scales every 3 min
                if cycle % 6 == 0 {
                    let wind_spd = wasm_fetch_text(&space_weather::solar_wind_speed_url(), &[])
                        .await
                        .ok()
                        .and_then(|t| space_weather::parse_solar_wind_speed(&t));
                    let wind_mag = wasm_fetch_text(&space_weather::solar_wind_mag_url(), &[])
                        .await
                        .ok()
                        .and_then(|t| space_weather::parse_solar_wind_mag(&t));
                    let xray = wasm_fetch_text(&space_weather::xray_flares_url(), &[])
                        .await
                        .ok()
                        .and_then(|t| space_weather::parse_xray_flares_latest(&t));
                    let scales = wasm_fetch_text(&space_weather::noaa_scales_url(), &[])
                        .await
                        .ok()
                        .and_then(|t| space_weather::parse_noaa_scales(&t));
                    if wind_spd.is_some() || wind_mag.is_some() || xray.is_some() || scales.is_some()
                    {
                        if let Ok(mut g) = state.lock() {
                            if let Some(s) = wind_spd {
                                g.space_weather.solar_wind_kms = Some(s);
                            }
                            if let Some((bt, bz)) = wind_mag {
                                g.space_weather.imf_bt_nt = Some(bt);
                                g.space_weather.imf_bz_nt = Some(bz);
                            }
                            if let Some((cur, max_c, sat)) = xray {
                                g.space_weather.xray_class = cur;
                                g.space_weather.xray_max_class = max_c;
                                g.space_weather.goes_sat = sat;
                            }
                            if let Some((r, rt, s, st, gs, gt)) = scales {
                                g.space_weather.r_scale = r;
                                g.space_weather.r_text = rt;
                                g.space_weather.s_scale = s;
                                g.space_weather.s_text = st;
                                g.space_weather.g_scale = gs;
                                g.space_weather.g_text = gt;
                            }
                            g.space_weather.updated_utc = Some(Utc::now());
                            g.swpc_meta.mark_live("NOAA-SWPC");
                        }
                    }
                }

                // OVATION Aurora + Kp + SWPC Alerts every 5 min
                if cycle % 10 == 0 {
                    let mut kp = state.lock().map(|g| g.aurora.kp_index).unwrap_or(1.0);
                    if let Ok(txt) = wasm_fetch_text(&space_weather::kp_index_url(), &[]).await {
                        if let Some(v) = space_weather::parse_kp_index(&txt) {
                            kp = v;
                        }
                    }
                    if let Ok(txt) =
                        wasm_fetch_text(&space_weather::ovation_aurora_url(), &[]).await
                    {
                        let prev_v = state.lock().map(|g| g.aurora.version).unwrap_or(0);
                        if let Some(grid) = space_weather::parse_ovation_aurora(&txt, prev_v, kp) {
                            if let Ok(mut g) = state.lock() {
                                g.aurora = grid;
                                g.aurora_meta.mark_live("NOAA-OVATION");
                            }
                        }
                    }
                    if let Ok(txt) = wasm_fetch_text(&space_weather::swpc_alerts_url(), &[]).await {
                        let alerts = space_weather::parse_swpc_alerts(&txt);
                        if let Ok(mut g) = state.lock() {
                            g.swpc_alerts = alerts;
                            g.ticker_dirty = true;
                        }
                    }
                }

                cycle = cycle.wrapping_add(1);
                gloo_timers::future::TimeoutFuture::new(30_000).await;
            }
        });
    }

    // 3. Earth, Ocean, Disasters, Aviation, Ships & EW (CORS-* direct + relay-backed full parity)
    {
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            let mut cycle = 0u64;
            while is_active_gen(&gen_arc, my_gen) {
                // USGS Earthquakes (60s)
                if let Ok(txt) = wasm_fetch_text(&events::usgs_quakes_url(), &[]).await {
                    let quakes = events::parse_usgs_earthquakes(&txt);
                    if let Ok(mut g) = state.lock() {
                        g.earthquakes = quakes;
                        g.quake_meta.mark_live("USGS-24H");
                        g.ticker_dirty = true;
                    }
                }

                // NOAA NWS Severe Alerts (CORS *, every 2 min)
                if cycle % 2 == 0 {
                    if let Ok(txt) = wasm_fetch_text(
                        &events::nws_alerts_url(),
                        &[("Accept", "application/geo+json")],
                    )
                    .await
                    {
                        let warnings = events::parse_nws_alerts(&txt);
                        if let Ok(mut g) = state.lock() {
                            g.weather_warnings = warnings;
                            g.weather_meta.mark_live("NOAA-NWS");
                            g.ticker_dirty = true;
                        }
                    }
                }

                // Relay-backed Aviation & Digitraffic Ships every 60s
                if let Some(ref r) = relay {
                    if let Ok(ac_txt) =
                        wasm_fetch_text(&aircraft::opensky_url(Some(r)), &[]).await
                    {
                        let acs = aircraft::parse_opensky_states(&ac_txt);
                        if !acs.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.aircraft = acs;
                                g.air_meta.mark_live("OPENSKY");
                            }
                        }
                    } else if let Ok(mil_txt) =
                        wasm_fetch_text(&aircraft::adsblol_mil_url(Some(r)), &[]).await
                    {
                        let acs = aircraft::parse_adsblol_v2(&mil_txt, "ADSB.LOL-MIL");
                        if !acs.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.aircraft = acs;
                                g.air_meta.mark_live("ADSB.LOL");
                            }
                        }
                    }
                    if let Ok(ship_txt) =
                        wasm_fetch_text(&ships::digitraffic_url(Some(r)), &[]).await
                    {
                        let parsed = ships::parse_digitraffic_ais(&ship_txt);
                        if !parsed.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                prune_stale_ships(&mut g.ships);
                                for s in parsed {
                                    g.ships.insert(s.mmsi, s);
                                }
                                g.ship_meta.mark_live("DIGITRAFFIC-AIS");
                            }
                        }
                    }
                }

                // Disasters, Tsunamis, NHC, IODA, Optional FIRMS/ACLED (every 5 min)
                if cycle % 5 == 0 {
                    let mut evs = Vec::new();
                    if let Ok(txt) = wasm_fetch_text(&events::usgs_volcanoes_url(), &[]).await {
                        evs.extend(events::parse_usgs_volcanoes(&txt));
                    }
                    if let Ok(txt) = wasm_fetch_text(&events::nasa_eonet_url(), &[]).await {
                        evs.extend(events::parse_nasa_eonet(&txt));
                    }
                    if let Some(ref r) = relay {
                        if let Ok(txt) =
                            wasm_fetch_text(&weather::avwx_metar_url(Some(r)), &[]).await
                        {
                            let stations = weather::parse_avwx_metars(&txt);
                            if !stations.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    g.weather_stations = stations;
                                    g.weather_stations_meta.mark_live("AVWX-METAR");
                                }
                            }
                        }
                        if let Ok(txt) = wasm_fetch_text(&events::gdacs_url(Some(r)), &[]).await {
                            evs.extend(events::parse_gdacs_geojson(&txt));
                        }
                        if let Ok(txt) =
                            wasm_fetch_text(&events::nhc_storms_url(Some(r)), &[]).await
                        {
                            evs.extend(events::parse_nhc_current_storms(&txt));
                        }
                        if let Ok(txt) =
                            wasm_fetch_text(&events::tsunami_ntwc_url(Some(r)), &[]).await
                        {
                            evs.extend(events::parse_tsunami_atom_xml(&txt, "NTWC"));
                        }
                        if let Ok(txt) =
                            wasm_fetch_text(&events::tsunami_ptwc_url(Some(r)), &[]).await
                        {
                            evs.extend(events::parse_tsunami_atom_xml(&txt, "PTWC"));
                        }
                        if let Ok(txt) =
                            wasm_fetch_text(&events::ioda_outages_url(Utc::now(), Some(r)), &[])
                                .await
                        {
                            let outages = events::parse_ioda_outages(&txt);
                            if let Ok(mut g) = state.lock() {
                                g.internet_outages = outages;
                                g.outage_meta.mark_live("IODA-GATECH");
                                g.ticker_dirty = true;
                            }
                        }
                        let mut news = Vec::new();
                        if let Ok(xml) =
                            wasm_fetch_text(&events::bbc_world_rss_url(Some(r)), &[]).await
                        {
                            news.extend(events::parse_geolocated_news_rss(&xml, "BBC-WORLD"));
                        }
                        if let Ok(xml) =
                            wasm_fetch_text(&events::aljazeera_rss_url(Some(r)), &[]).await
                        {
                            news.extend(events::parse_geolocated_news_rss(&xml, "AL-JAZEERA"));
                        }
                        if !news.is_empty() {
                            news.sort_by(|a, b| {
                                b.is_military_related
                                    .cmp(&a.is_military_related)
                                    .then_with(|| b.time_utc.cmp(&a.time_utc))
                            });
                            news.truncate(48);
                            if let Ok(mut g) = state.lock() {
                                g.news_items = news;
                                g.news_meta.mark_live("BBC+AJ-RSS");
                                g.ticker_dirty = true;
                            }
                        }
                    }
                    if let Some(ref fk) = firms_key {
                        if let Ok(txt) =
                            wasm_fetch_text(&events::nasa_firms_url(fk, relay.as_deref()), &[])
                                .await
                        {
                            evs.extend(events::parse_nasa_firms_csv(&txt));
                        }
                    }
                    if let (Some(ref ak), Some(ref em)) = (&acled_key, &acled_email) {
                        if let Ok(txt) =
                            wasm_fetch_text(&events::acled_url(ak, em, relay.as_deref()), &[]).await
                        {
                            evs.extend(events::parse_acled_json(&txt));
                        }
                    }
                    if !evs.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            g.global_events = evs;
                            g.events_meta.mark_live("EONET+USGS+NOAA");
                            g.ticker_dirty = true;
                        }
                    }
                }

                // Ocean Science (every 10 min)
                if cycle % 10 == 0 {
                    let argo_hdrs: Vec<(&str, &str)> = argo_key
                        .as_deref()
                        .map(|k| vec![("x-argokey", k)])
                        .unwrap_or_default();
                    if let Ok(txt) =
                        wasm_fetch_text(&ocean::argovis_url(Utc::now()), &argo_hdrs).await
                    {
                        let floats = ocean::parse_argovis_minimal(&txt);
                        if !floats.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.argo_floats = floats;
                                g.argo_meta.mark_live("ARGOVIS-ARGO");
                            }
                        }
                    }
                    if let Ok(txt) = wasm_fetch_text(&ocean::ioos_gliders_url(Utc::now()), &[]).await
                    {
                        let gliders = ocean::parse_ioos_gliders_json(&txt);
                        if !gliders.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.gliders = gliders;
                            }
                        }
                    }
                    if let Some(ref r) = relay {
                        if let Ok(obs_txt) =
                            wasm_fetch_text(&ocean::ndbc_obs_url(Some(r)), &[]).await
                        {
                            let obs = ocean::parse_ndbc_latest_obs(&obs_txt);
                            let st = if let Ok(xml) =
                                wasm_fetch_text(&ocean::ndbc_stations_url(Some(r)), &[]).await
                            {
                                ocean::parse_ndbc_activestations_xml(&xml)
                            } else {
                                Vec::new()
                            };
                            let merged = ocean::merge_buoys(obs, st);
                            if !merged.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    g.buoys = merged;
                                    g.buoy_meta.mark_live("NOAA-NDBC+DART");
                                }
                            }
                        }
                    }
                }

                // Launch Library 2 (every 30 min via relay)
                if cycle % 30 == 0 {
                    if let Some(ref r) = relay {
                        if let Ok(txt) =
                            wasm_fetch_text(&space_weather::launches_upcoming_url(Some(r)), &[])
                                .await
                        {
                            let launches = space_weather::parse_launch_library_upcoming(&txt);
                            if let Ok(mut g) = state.lock() {
                                g.launches = launches;
                                g.launch_meta.mark_live("LAUNCHLIB-2");
                                g.ticker_dirty = true;
                            }
                        }
                    }
                }

                // GPSJam EW Zones (every 60 min via relay)
                if cycle % 60 == 0 {
                    if let Some(ref r) = relay {
                        if let Ok(manifest) =
                            wasm_fetch_text(&events::gpsjam_manifest_url(Some(r)), &[]).await
                        {
                            if let Some(latest_date) =
                                events::parse_gpsjam_manifest_latest(&manifest)
                            {
                                if let Ok(csv) = wasm_fetch_text(
                                    &events::gpsjam_day_url(&latest_date, Some(r)),
                                    &[],
                                )
                                .await
                                {
                                    let zones = events::parse_gpsjam_h3_csv(&csv);
                                    if let Ok(mut g) = state.lock() {
                                        g.gps_jam_zones = zones;
                                        g.gpsjam_meta.mark_live(format!("GPSJAM-{latest_date}"));
                                    }
                                }
                            }
                        }
                    }
                }

                cycle = cycle.wrapping_add(1);
                gloo_timers::future::TimeoutFuture::new(60_000).await;
            }
        });
    }

    // 4. WASM Live WebSockets: Open Waters AIS + Optional AISStream.io + Blitzortung Lightning (or relay poll)
    {
        let ow_url = if let Some(ref k) = ow_key {
            format!("wss://ais.openwaters.io/v1/stream?token={k}")
        } else {
            "wss://ais.openwaters.io/v1/stream".to_string()
        };
        let ow_sub = ocean::openwaters_subscribe_json(ow_key.is_some());
        let st_ow = state.clone();
        let gen_ow = gen_arc.clone();
        wasm_spawn_ws(ow_url, ow_sub, gen_ow, my_gen, move |txt| {
            if let Some(ship) = ocean::parse_openwaters_ais_message(&txt) {
                if let Ok(mut g) = st_ow.lock() {
                    if g.ships.len() > 15_000 {
                        prune_stale_ships(&mut g.ships);
                    }
                    g.ships.insert(ship.mmsi, ship);
                    g.ship_meta.mark_live("OPENWATERS-WS");
                }
            }
        });
    }

    if let Some(k) = ais_key {
        let sub = ships::aisstream_subscription_json(&k);
        let st_ais = state.clone();
        let gen_ais = gen_arc.clone();
        wasm_spawn_ws(
            "wss://stream.aisstream.io/v0/stream".to_string(),
            sub,
            gen_ais,
            my_gen,
            move |txt| {
                if let Some(ship) = ships::parse_aisstream_message(&txt) {
                    if let Ok(mut g) = st_ais.lock() {
                        if g.ships.len() > 18_000 {
                            prune_stale_ships(&mut g.ships);
                        }
                        g.ships.insert(ship.mmsi, ship);
                        g.ship_meta.mark_live("AISSTREAM-GLOBAL");
                    }
                }
            },
        );
    }

    if let Some(r) = relay_url {
        // Poll local relay's live Blitzortung lightning buffer every 2s
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            let mut last_seen_id = 0u64;
            let url = format!("{}/api/lightning/recent", r.trim_end_matches('/'));
            while is_active_gen(&gen_arc, my_gen) {
                if let Ok(txt) = wasm_fetch_text(&url, &[]).await {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                        if let Some(arr) = val.get("strikes").and_then(|v| v.as_array()) {
                            if let Ok(mut g) = state.lock() {
                                g.prune_expired_lightning();
                                let now_sec = g.elapsed_sec;
                                for item in arr {
                                    let id = item.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                                    if id <= last_seen_id {
                                        continue;
                                    }
                                    last_seen_id = id;
                                    if let (Some(lat), Some(lon)) = (
                                        item.get("lat").and_then(|v| v.as_f64()),
                                        item.get("lon").and_then(|v| v.as_f64()),
                                    ) {
                                        g.lightning.push_back(LightningStrike {
                                            id,
                                            lat_deg: lat,
                                            lon_deg: lon,
                                            received_sec: now_sec,
                                            obs_utc: Utc::now(),
                                        });
                                    }
                                }
                                while g.lightning.len() > 220 {
                                    g.lightning.pop_front();
                                }
                                g.lightning_meta.mark_live("BLITZORTUNG-RELAY");
                            }
                        }
                    }
                }
                gloo_timers::future::TimeoutFuture::new(2_000).await;
            }
        });
    } else {
        // Direct browser WebSocket to Blitzortung when running standalone without relay
        let st_lt = state.clone();
        let gen_lt = gen_arc.clone();
        wasm_spawn_ws(
            "wss://ws1.blitzortung.org/".to_string(),
            "{\"a\":111}".to_string(),
            gen_lt,
            my_gen,
            move |encoded| {
                let decoded = space_weather::decompress_blitzortung_lzw(&encoded);
                let now_sec = st_lt.lock().map(|g| g.elapsed_sec).unwrap_or(0.0);
                if let Some(strike) = space_weather::parse_blitzortung_json(&decoded, now_sec) {
                    if let Ok(mut g) = st_lt.lock() {
                        g.prune_expired_lightning();
                        g.lightning.push_back(strike);
                        while g.lightning.len() > 220 {
                            g.lightning.pop_front();
                        }
                        g.lightning_meta.mark_live("BLITZORTUNG-WS");
                    }
                }
            },
        );
    }
    // 5. WASM Global Atmospheric Grid (Open-Meteo 24x12, CORS-native, 15m cadence)
    {
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            while is_active_gen(&gen_arc, my_gen) {
                if let Ok(wx_txt) = wasm_fetch_text(&weather::open_meteo_global_grid_url(), &[]).await {
                    let aq_txt = wasm_fetch_text(&weather::open_meteo_global_aq_grid_url(), &[]).await.ok();
                    let prev_v = state.lock().map(|g| g.global_weather.version).unwrap_or(0);
                    if let Some(grid) =
                        weather::parse_open_meteo_global_grid(&wx_txt, aq_txt.as_deref(), prev_v)
                    {
                        if let Ok(mut g) = state.lock() {
                            g.global_weather = grid;
                            g.global_weather_meta.mark_live("OPEN-METEO-GLOBAL");
                        }
                    }
                }
                gloo_timers::future::TimeoutFuture::new(900_000).await;
            }
        });
    }

    // 6. WASM Global RainViewer Doppler Radar (z=2 512px tiles + timeline cache, CORS-native, 10m cadence)
    {
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            while is_active_gen(&gen_arc, my_gen) {
                if let Ok(body) = wasm_fetch_text(weather::rainviewer_maps_url(), &[]).await {
                    if let Some((host, frames)) = weather::parse_rainviewer_radar_timeline(&body) {
                        let latest_idx = frames
                            .iter()
                            .rposition(|f| !f.is_nowcast)
                            .unwrap_or(frames.len().saturating_sub(1));
                        let mut fetch_order: Vec<usize> = Vec::with_capacity(frames.len());
                        fetch_order.push(latest_idx);
                        for i in (0..frames.len()).rev() {
                            if i != latest_idx {
                                fetch_order.push(i);
                            }
                        }
                        if let Ok(mut g) = state.lock() {
                            g.global_radar.host = host.clone();
                            let was_empty = g.radar_frames.is_empty();
                            g.radar_frames = frames.clone();
                            if was_empty || g.radar_frame_idx >= g.radar_frames.len() {
                                g.radar_frame_idx = latest_idx;
                            }
                        }
                        for (step_i, frame_idx) in fetch_order.into_iter().enumerate() {
                            if !is_active_gen(&gen_arc, my_gen) {
                                return;
                            }
                            let frame = &frames[frame_idx];
                            let mut tiles = Vec::with_capacity(16);
                            for ty in 0..4u32 {
                                for tx in 0..4u32 {
                                    let url512 = weather::rainviewer_tile_url_sized(
                                        &host,
                                        &frame.path,
                                        512,
                                        2,
                                        tx,
                                        ty,
                                    );
                                    let bytes = match wasm_fetch_bytes(&url512).await {
                                        Ok(b) if !b.is_empty() => Ok(b),
                                        _ => {
                                            let url256 = weather::rainviewer_tile_url_sized(
                                                &host,
                                                &frame.path,
                                                256,
                                                2,
                                                tx,
                                                ty,
                                            );
                                            wasm_fetch_bytes(&url256).await
                                        }
                                    };
                                    if let Ok(b) = bytes {
                                        tiles.push((tx, ty, b));
                                    }
                                }
                            }
                            if !tiles.is_empty() {
                                let rgba = weather::reproject_rainviewer_z2_global(&tiles);
                                if let Ok(mut g) = state.lock() {
                                    g.radar_global_frames.insert(frame.time, rgba.clone());
                                    if step_i == 0
                                        || g.radar_frame_idx == frame_idx
                                        || g.global_radar.version == 0
                                    {
                                        g.global_radar.rgba = rgba;
                                        g.global_radar.host = host.clone();
                                        g.global_radar.path = frame.path.clone();
                                        g.global_radar.radar_time = frame.time;
                                        g.global_radar.version =
                                            g.global_radar.version.wrapping_add(1);
                                    }
                                    g.radar_meta.mark_live("RAINVIEWER-DOPPLER");
                                }
                            }
                            if step_i > 0 {
                                gloo_timers::future::TimeoutFuture::new(300).await;
                            }
                        }
                    }
                }
                gloo_timers::future::TimeoutFuture::new(600_000).await;
            }
        });
    }
}

#[cfg(target_arch = "wasm32")]
async fn wasm_fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    let opts = web_sys::RequestInit::new();
    opts.set_method("GET");
    opts.set_mode(web_sys::RequestMode::Cors);
    let req = web_sys::Request::new_with_str_and_init(url, &opts)
        .map_err(|e| format!("{e:?}"))?;
    let window = web_sys::window().ok_or_else(|| "no window".to_string())?;
    let resp_val = JsFuture::from(window.fetch_with_request(&req))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let resp: web_sys::Response = resp_val.dyn_into().map_err(|e| format!("{e:?}"))?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let ab_promise = resp.array_buffer().map_err(|e| format!("{e:?}"))?;
    let ab = JsFuture::from(ab_promise).await.map_err(|e| format!("{e:?}"))?;
    let u8_arr = js_sys::Uint8Array::new(&ab);
    Ok(u8_arr.to_vec())
}

#[cfg(target_arch = "wasm32")]
fn wasm_spawn_ws<F>(
    url: String,
    subscribe_msg: String,
    gen_arc: Arc<AtomicU64>,
    my_gen: u64,
    on_text: F,
) where
    F: Fn(String) + 'static,
{
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsCast;

    let Ok(ws) = web_sys::WebSocket::new(&url) else {
        return;
    };
    let ws_open = ws.clone();
    let sub_clone = subscribe_msg;
    let gen_open = gen_arc.clone();
    let onopen = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        if !is_active_gen(&gen_open, my_gen) {
            let _ = ws_open.close();
            return;
        }
        let _ = ws_open.send_with_str(&sub_clone);
    });
    ws.set_onopen(Some(onopen.as_ref().unchecked_ref()));
    onopen.forget();

    let ws_msg = ws.clone();
    let gen_msg = gen_arc;
    let onmessage = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        if !is_active_gen(&gen_msg, my_gen) {
            let _ = ws_msg.close();
            return;
        }
        if let Some(txt) = e.data().as_string() {
            on_text(txt);
        }
    });
    ws.set_onmessage(Some(onmessage.as_ref().unchecked_ref()));
    onmessage.forget();
}

#[cfg(target_arch = "wasm32")]
async fn wasm_fetch_text(url: &str, headers: &[(&str, &str)]) -> Result<String, String> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    let opts = web_sys::RequestInit::new();
    opts.set_method("GET");
    opts.set_mode(web_sys::RequestMode::Cors);

    if !headers.is_empty() {
        let hdrs = web_sys::Headers::new().map_err(|e| format!("{e:?}"))?;
        for &(k, v) in headers {
            let _ = hdrs.set(k, v);
        }
        opts.set_headers(&hdrs);
    }

    let req = web_sys::Request::new_with_str_and_init(url, &opts)
        .map_err(|e| format!("{e:?}"))?;
    let window = web_sys::window().ok_or_else(|| "no window".to_string())?;
    let resp_val = JsFuture::from(window.fetch_with_request(&req))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let resp: web_sys::Response = resp_val.dyn_into().map_err(|e| format!("{e:?}"))?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let text_promise = resp.text().map_err(|e| format!("{e:?}"))?;
    let text_val = JsFuture::from(text_promise)
        .await
        .map_err(|e| format!("{e:?}"))?;
    text_val
        .as_string()
        .ok_or_else(|| "non-string response".to_string())
}

/// On-demand non-blocking public enrichment for a selected aircraft (HexDB aircraft + route + airports).
pub fn request_aircraft_enrichment(state: SharedTelemetry, icao24: String, callsign: String) {
    let key = icao24.trim().to_ascii_uppercase();
    if key.is_empty() {
        return;
    }
    {
        let Ok(mut g) = state.lock() else { return };
        if g.aircraft_enrichment.contains_key(&key) {
            return;
        }
        g.aircraft_enrichment.insert(
            key.clone(),
            AircraftEnrichment {
                icao24: key.clone(),
                loading: true,
                ..Default::default()
            },
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::Builder::new()
            .name(format!("hexdb-{key}"))
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let Ok(client) = reqwest::Client::builder()
                        .user_agent("TERRA-MCTL/0.2 (+https://github.com/DraxCodes/terra-mctl)")
                        .timeout(std::time::Duration::from_secs(8))
                        .build()
                    else {
                        return;
                    };
                    let mut enr = AircraftEnrichment {
                        icao24: key.clone(),
                        loading: false,
                        ..Default::default()
                    };

                    if let Ok(resp) = client.get(aircraft::hexdb_aircraft_url(&key)).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                aircraft::parse_hexdb_aircraft(&body, &mut enr);
                            }
                        }
                    }

                    let cs = callsign.trim();
                    if cs.len() >= 3 {
                        if let Ok(resp) = client.get(aircraft::hexdb_route_url(cs)).send().await {
                            if resp.status().is_success() {
                                if let Ok(body) = resp.text().await {
                                    if let Some((orig, dest, route_str)) =
                                        aircraft::parse_hexdb_route(&body)
                                    {
                                        enr.origin_icao = orig.clone();
                                        enr.dest_icao = dest.clone();
                                        enr.route_str = route_str;
                                        if let Ok(r1) =
                                            client.get(aircraft::hexdb_airport_url(&orig)).send().await
                                        {
                                            if r1.status().is_success() {
                                                if let Ok(b1) = r1.text().await {
                                                    if let Some((lbl, la, lo)) =
                                                        aircraft::parse_hexdb_airport(&b1)
                                                    {
                                                        enr.origin_name = lbl;
                                                        enr.origin_lat_lon = Some((la, lo));
                                                    }
                                                }
                                            }
                                        }
                                        if let Ok(r2) =
                                            client.get(aircraft::hexdb_airport_url(&dest)).send().await
                                        {
                                            if r2.status().is_success() {
                                                if let Ok(b2) = r2.text().await {
                                                    if let Some((lbl, la, lo)) =
                                                        aircraft::parse_hexdb_airport(&b2)
                                                    {
                                                        enr.dest_name = lbl;
                                                        enr.dest_lat_lon = Some((la, lo));
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if let Ok(mut g) = state.lock() {
                        g.aircraft_enrichment.insert(key, enr);
                    }
                });
            })
            .ok();
    }

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let mut enr = AircraftEnrichment {
                icao24: key.clone(),
                loading: false,
                ..Default::default()
            };
            if let Ok(body) = wasm_fetch_text(&aircraft::hexdb_aircraft_url(&key), &[]).await {
                aircraft::parse_hexdb_aircraft(&body, &mut enr);
            }
            let cs = callsign.trim();
            if cs.len() >= 3 {
                if let Ok(body) = wasm_fetch_text(&aircraft::hexdb_route_url(cs), &[]).await {
                    if let Some((orig, dest, route_str)) = aircraft::parse_hexdb_route(&body) {
                        enr.origin_icao = orig.clone();
                        enr.dest_icao = dest.clone();
                        enr.route_str = route_str;
                        if let Ok(b1) =
                            wasm_fetch_text(&aircraft::hexdb_airport_url(&orig), &[]).await
                        {
                            if let Some((lbl, la, lo)) = aircraft::parse_hexdb_airport(&b1) {
                                enr.origin_name = lbl;
                                enr.origin_lat_lon = Some((la, lo));
                            }
                        }
                        if let Ok(b2) =
                            wasm_fetch_text(&aircraft::hexdb_airport_url(&dest), &[]).await
                        {
                            if let Some((lbl, la, lo)) = aircraft::parse_hexdb_airport(&b2) {
                                enr.dest_name = lbl;
                                enr.dest_lat_lon = Some((la, lo));
                            }
                        }
                    }
                }
            }
            if let Ok(mut g) = state.lock() {
                g.aircraft_enrichment.insert(key, enr);
            }
        });
    }
}

/// On-demand Multi-Provider Aggregated Global & Local Weather query for any `(lat, lon)`.
/// Queries Open-Meteo (ECMWF + NOAA GFS + DWD ICON + 5-day forecast + Air Quality + Marine),
/// MET Norway, Bright Sky DWD (in Europe), plus blends nearest live METAR station & NOAA NDBC buoy!
pub fn request_aggregated_weather(
    state: SharedTelemetry,
    label: String,
    lat_deg: f64,
    lon_deg: f64,
    slot: WeatherTargetSlot,
) {
    // Capture nearby live ground-truth METAR station & NDBC ocean buoy already in memory (< ~120 km)
    let mut local_samples: Vec<weather::ProviderSample> = Vec::new();
    let mut buoy_marine: Option<weather::MarineWeatherSnapshot> = None;
    {
        let Ok(mut g) = state.lock() else { return };
        let placeholder = AggregatedWeather::loading_placeholder(label.clone(), lat_deg, lon_deg);
        match slot {
            WeatherTargetSlot::Selected => g.selected_weather = Some(placeholder),
            WeatherTargetSlot::Pinpoint => g.pinpoint_weather = Some(placeholder),
        }

        let deg_dist_sq = |a_lat: f64, a_lon: f64| -> f64 {
            let dlat = a_lat - lat_deg;
            let dlon = (a_lon - lon_deg) * lat_deg.to_radians().cos().abs().max(0.2);
            dlat * dlat + dlon * dlon
        };

        // Nearest METAR station within ~1.2 deg (~130 km)
        if let Some(st) = g
            .weather_stations
            .iter()
            .filter(|s| deg_dist_sq(s.lat_deg, s.lon_deg) < 1.44)
            .min_by(|a, b| {
                deg_dist_sq(a.lat_deg, a.lon_deg)
                    .partial_cmp(&deg_dist_sq(b.lat_deg, b.lon_deg))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            local_samples.push(weather::ProviderSample {
                provider: format!("METAR {} (Local)", st.icao_id),
                is_local_obs: true,
                weight: 1.45,
                temp_c: st.temp_c,
                feels_like_c: None,
                dewpoint_c: st.dewpoint_c,
                humidity_pct: None,
                pressure_hpa: st.pressure_hpa,
                wind_speed_mps: st.wind_speed_kt.map(|kt| kt * 0.514_444),
                wind_gust_mps: st.wind_gust_kt.map(|kt| kt * 0.514_444),
                wind_dir_deg: st.wind_dir_deg,
                cloud_cover_pct: None,
                precip_mm_h: None,
                visibility_km: st.visibility_km,
                condition: if !st.wx_string.is_empty() {
                    format!("{} ({})", st.wx_string, st.flight_cat)
                } else {
                    st.flight_cat.clone()
                },
            });
        }

        // Nearest NOAA NDBC buoy within ~1.4 deg (~150 km)
        if let Some(b) = g
            .buoys
            .iter()
            .filter(|b| (b.air_temp_c.is_some() || b.wave_height_m.is_some()) && deg_dist_sq(b.lat_deg, b.lon_deg) < 1.96)
            .min_by(|a, b| {
                deg_dist_sq(a.lat_deg, a.lon_deg)
                    .partial_cmp(&deg_dist_sq(b.lat_deg, b.lon_deg))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            if b.air_temp_c.is_some() || b.wind_speed_mps.is_some() || b.pressure_hpa.is_some() {
                local_samples.push(weather::ProviderSample {
                    provider: format!("NOAA NDBC {} (Buoy)", b.id),
                    is_local_obs: true,
                    weight: 1.35,
                    temp_c: b.air_temp_c,
                    feels_like_c: None,
                    dewpoint_c: None,
                    humidity_pct: None,
                    pressure_hpa: b.pressure_hpa,
                    wind_speed_mps: b.wind_speed_mps,
                    wind_gust_mps: None,
                    wind_dir_deg: b.wind_dir_deg,
                    cloud_cover_pct: None,
                    precip_mm_h: None,
                    visibility_km: None,
                    condition: String::new(),
                });
            }
            if b.wave_height_m.is_some() || b.water_temp_c.is_some() {
                buoy_marine = Some(weather::MarineWeatherSnapshot {
                    wave_height_m: b.wave_height_m,
                    wave_period_s: b.wave_period_s,
                    sea_surface_temp_c: b.water_temp_c,
                });
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::Builder::new()
            .name("terra-weather-agg".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let Ok(client) = reqwest::Client::builder()
                        .user_agent("TERRA-MCTL/0.2 (+https://github.com/DraxCodes/terra-mctl)")
                        .timeout(std::time::Duration::from_secs(9))
                        .gzip(true)
                        .build()
                    else {
                        return;
                    };

                    let mut samples = local_samples;
                    let mut daily = Vec::new();
                    let mut aq = weather::AirQualitySnapshot::default();
                    let mut marine = buoy_marine.unwrap_or_default();

                    let om_fut = client.get(weather::open_meteo_ensemble_url(lat_deg, lon_deg)).send();
                    let aq_fut = client.get(weather::open_meteo_aq_url(lat_deg, lon_deg)).send();
                    let mar_fut = client.get(weather::open_meteo_marine_url(lat_deg, lon_deg)).send();
                    let met_fut = client.get(weather::met_norway_url(lat_deg, lon_deg)).send();

                    let (om_r, aq_r, mar_r, met_r) = tokio::join!(om_fut, aq_fut, mar_fut, met_fut);

                    if let Ok(r) = om_r {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                let (s, d) = weather::parse_open_meteo_ensemble(&body);
                                samples.extend(s);
                                daily = d;
                            }
                        }
                    }
                    if let Ok(r) = aq_r {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                aq = weather::parse_open_meteo_aq(&body);
                            }
                        }
                    }
                    if let Ok(r) = mar_r {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                let m = weather::parse_open_meteo_marine(&body);
                                if marine.wave_height_m.is_none() {
                                    marine.wave_height_m = m.wave_height_m;
                                }
                                if marine.wave_period_s.is_none() {
                                    marine.wave_period_s = m.wave_period_s;
                                }
                                if marine.sea_surface_temp_c.is_none() {
                                    marine.sea_surface_temp_c = m.sea_surface_temp_c;
                                }
                            }
                        }
                    }
                    if let Ok(r) = met_r {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                if let Some(s) = weather::parse_met_norway(&body) {
                                    samples.push(s);
                                }
                            }
                        }
                    }

                    // Regional Local Provider: Bright Sky (German Weather Service DWD) for Central Europe
                    if weather::in_central_europe(lat_deg, lon_deg) {
                        if let Ok(r) = client.get(weather::brightsky_url(lat_deg, lon_deg)).send().await {
                            if r.status().is_success() {
                                if let Ok(body) = r.text().await {
                                    if let Some(s) = weather::parse_brightsky_dwd(&body) {
                                        samples.push(s);
                                    }
                                }
                            }
                        }
                    }

                    let report = weather::aggregate_weather_samples(
                        label, lat_deg, lon_deg, samples, aq, marine, daily,
                    );
                    if let Ok(mut g) = state.lock() {
                        match slot {
                            WeatherTargetSlot::Selected => g.selected_weather = Some(report),
                            WeatherTargetSlot::Pinpoint => g.pinpoint_weather = Some(report),
                        }
                    }
                });
            })
            .ok();
    }

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let mut samples = local_samples;
            let mut daily = Vec::new();
            let mut aq = weather::AirQualitySnapshot::default();
            let marine = buoy_marine.unwrap_or_default();

            if let Ok(body) = wasm_fetch_text(&weather::met_norway_url(lat_deg, lon_deg), &[]).await {
                if let Some(s) = weather::parse_met_norway(&body) {
                    samples.push(s);
                }
            }
            if let Ok(body) =
                wasm_fetch_text(&weather::open_meteo_ensemble_url(lat_deg, lon_deg), &[]).await
            {
                let (s, d) = weather::parse_open_meteo_ensemble(&body);
                samples.extend(s);
                daily = d;
            }
            if let Ok(body) = wasm_fetch_text(&weather::open_meteo_aq_url(lat_deg, lon_deg), &[]).await {
                aq = weather::parse_open_meteo_aq(&body);
            }
            let report = weather::aggregate_weather_samples(
                label, lat_deg, lon_deg, samples, aq, marine, daily,
            );
            if let Ok(mut g) = state.lock() {
                match slot {
                    WeatherTargetSlot::Selected => g.selected_weather = Some(report),
                    WeatherTargetSlot::Pinpoint => g.pinpoint_weather = Some(report),
                }
            }
        });
    }
}

/// On-demand tile-cached street & neighborhood reverse geocoder via Photon (OSM/Komoot).
/// Only fires when `street_detail` is enabled and camera zooms below 250 km altitude,
/// deduplicated per ~0.033° (~3.5 km) tile so upstream is never spammed.
pub fn request_street_labels(
    state: SharedTelemetry,
    lat_deg: f64,
    lon_deg: f64,
    relay_url: Option<String>,
) {
    let tile = ((lat_deg * 30.0).round() as i32, (lon_deg * 30.0).round() as i32);
    {
        let Ok(mut g) = state.lock() else { return };
        if g.last_street_tile == Some(tile) {
            return;
        }
        g.last_street_tile = Some(tile);
    }

    let url = events::photon_reverse_url(lat_deg, lon_deg, relay_url.as_deref());

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::Builder::new()
            .name("terra-photon-streets".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let Ok(client) = reqwest::Client::builder()
                        .user_agent("TERRA-MCTL/0.2 (+https://github.com/DraxCodes/terra-mctl)")
                        .timeout(std::time::Duration::from_secs(7))
                        .build()
                    else {
                        return;
                    };
                    if let Ok(resp) = client.get(&url).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                let labels = events::parse_photon_reverse_streets(&body);
                                if let Ok(mut g) = state.lock() {
                                    g.street_labels = labels;
                                }
                            }
                        }
                    }
                });
            })
            .ok();
    }

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(body) = wasm_fetch_text(&url, &[]).await {
                let labels = events::parse_photon_reverse_streets(&body);
                if let Ok(mut g) = state.lock() {
                    g.street_labels = labels;
                }
            }
        });
    }
}

/// On-demand adaptive high-resolution `z=5..7` (`3x3` 512px tiles) RainViewer Doppler radar patch
/// around `(lat, lon)`. Strictly cached by `(zoom, tile_x, tile_y, radar_timestamp)` so timeline
/// playback and panning reuse cached patches with zero redundant network requests.
pub fn request_local_radar(state: SharedTelemetry, lat_deg: f64, lon_deg: f64, alt_km: f64) {
    let z = weather::local_radar_zoom_for_altitude(alt_km);
    let n = 1u32 << z;
    let (fx, fy) = weather::lat_lon_to_mercator_tile_f(lat_deg, lon_deg, z);
    let center_tx = (fx.floor() as u32).min(n - 1);
    let center_ty = (fy.floor() as u32).min(n - 1);

    let (host, path, radar_time, prev_ver) = {
        let Ok(mut g) = state.lock() else { return };
        if g.global_radar.host.is_empty() {
            return;
        }
        let (path, rtime) = if let Some(frame) = g.active_radar_frame() {
            (frame.path.clone(), frame.time)
        } else if !g.global_radar.path.is_empty() {
            (g.global_radar.path.clone(), g.global_radar.radar_time)
        } else {
            return;
        };

        let key = (z, center_tx, center_ty, rtime);
        if g.local_radar_key == Some(key) {
            return;
        }
        // Instant zero-latency swap if this (z, tile, frame) patch is already cached!
        if let Some(cached) = g.radar_local_frames.get(&key).cloned() {
            let mut swapped = cached;
            swapped.version = g.local_radar.version.wrapping_add(1);
            g.local_radar = swapped;
            g.local_radar_key = Some(key);
            return;
        }
        g.local_radar_key = Some(key);
        (g.global_radar.host.clone(), path, rtime, g.local_radar.version)
    };

    let tile_coords: Vec<(u32, u32)> = (-1i32..=1)
        .flat_map(|dy| {
            let ty = (center_ty as i32 + dy).clamp(0, (n - 1) as i32) as u32;
            (-1i32..=1).map(move |dx| {
                let tx = (center_tx as i32 + dx).rem_euclid(n as i32) as u32;
                (tx, ty)
            })
        })
        .collect();

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::Builder::new()
            .name("terra-local-radar".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let Ok(client) = reqwest::Client::builder()
                        .user_agent("TERRA-MCTL/0.2 (+https://github.com/DraxCodes/terra-mctl)")
                        .timeout(std::time::Duration::from_secs(9))
                        .build()
                    else {
                        return;
                    };
                    let futs = tile_coords.into_iter().map(|(tx, ty)| {
                        let c = client.clone();
                        let h = host.clone();
                        let p = path.clone();
                        async move {
                            let url512 =
                                weather::rainviewer_tile_url_sized(&h, &p, 512, z, tx, ty);
                            let mut bytes = match c.get(&url512).send().await {
                                Ok(r) if r.status().is_success() => {
                                    r.bytes().await.ok().map(|b| b.to_vec())
                                }
                                _ => None,
                            };
                            if bytes.as_ref().is_none_or(|v| v.is_empty()) {
                                let url256 =
                                    weather::rainviewer_tile_url_sized(&h, &p, 256, z, tx, ty);
                                bytes = match c.get(&url256).send().await {
                                    Ok(r) if r.status().is_success() => {
                                        r.bytes().await.ok().map(|b| b.to_vec())
                                    }
                                    _ => None,
                                };
                            }
                            (tx, ty, bytes)
                        }
                    });
                    let tiles: Vec<(u32, u32, Vec<u8>)> = futures_util::future::join_all(futs)
                        .await
                        .into_iter()
                        .filter_map(|(tx, ty, b)| b.map(|v| (tx, ty, v)))
                        .collect();
                    if !tiles.is_empty() {
                        let patch = weather::reproject_rainviewer_local(
                            z,
                            center_tx,
                            center_ty,
                            &tiles,
                            radar_time,
                            prev_ver,
                        );
                        if let Ok(mut g) = state.lock() {
                            if g.radar_local_frames.len() >= 32 {
                                g.radar_local_frames.clear();
                            }
                            g.radar_local_frames
                                .insert((z, center_tx, center_ty, radar_time), patch.clone());
                            // Apply immediately if still viewing the same radar frame
                            let cur_time = g
                                .active_radar_frame()
                                .map(|f| f.time)
                                .unwrap_or(g.global_radar.radar_time);
                            if cur_time == radar_time || !g.local_radar.valid {
                                g.local_radar = patch;
                            }
                        }
                    }
                });
            })
            .ok();
    }

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let mut tiles = Vec::with_capacity(9);
            for (tx, ty) in tile_coords {
                let url512 = weather::rainviewer_tile_url_sized(&host, &path, 512, z, tx, ty);
                let bytes = match wasm_fetch_bytes(&url512).await {
                    Ok(b) if !b.is_empty() => Ok(b),
                    _ => {
                        let url256 =
                            weather::rainviewer_tile_url_sized(&host, &path, 256, z, tx, ty);
                        wasm_fetch_bytes(&url256).await
                    }
                };
                if let Ok(b) = bytes {
                    tiles.push((tx, ty, b));
                }
            }
            if !tiles.is_empty() {
                let patch = weather::reproject_rainviewer_local(
                    z,
                    center_tx,
                    center_ty,
                    &tiles,
                    radar_time,
                    prev_ver,
                );
                if let Ok(mut g) = state.lock() {
                    if g.radar_local_frames.len() >= 24 {
                        g.radar_local_frames.clear();
                    }
                    g.radar_local_frames
                        .insert((z, center_tx, center_ty, radar_time), patch.clone());
                    g.local_radar = patch;
                }
            }
        });
    }
}

/// Zoom-adaptive Regional / City / Local-Area / Pinpoint Weather engine:
/// - `alt_km > 7,500`: uses pre-computed global climatic zone averages (zero extra API calls)
/// - `1,200 .. 7,500 km` (Tier 1): batch-fetches Open-Meteo weather + AQI for visible cities
/// - `< 1,200 km` (Tier 2): discovers real local suburbs/districts/towns via Photon around the camera
///   (e.g. Parson Cross, Hillsborough, Sheffield) + nearby cities, and batch-fetches weather + AQI!
/// - `< 320 km` (Tier 3): automatically runs full Multi-Provider Consensus aggregation for exact center!
pub fn request_regional_weather(
    state: SharedTelemetry,
    lat_deg: f64,
    lon_deg: f64,
    alt_km: f64,
    relay_url: Option<String>,
) {
    if alt_km > 7_500.0 {
        return;
    }

    let tier: u8 = if alt_km < 1_200.0 { 2 } else { 1 };
    let grid_scale = if tier == 2 {
        if alt_km < 220.0 { 16.0 } else { 4.0 }
    } else {
        0.5
    };
    let key = (
        tier,
        (lat_deg * grid_scale).round() as i32,
        (lon_deg * grid_scale).round() as i32,
    );

    let need_regional = {
        let Ok(mut g) = state.lock() else { return };
        if g.regional_weather_key == Some(key) {
            false
        } else {
            g.regional_weather_key = Some(key);
            true
        }
    };

    // Tier 3: Pinpoint best-aggregation right at camera crosshair when zoomed all the way in (< 320 km)
    let need_pinpoint = if alt_km < 320.0 {
        let pkey = ((lat_deg * 35.0).round() as i32, (lon_deg * 35.0).round() as i32);
        if let Ok(mut g) = state.lock() {
            if g.pinpoint_weather_key == Some(pkey) {
                false
            } else {
                g.pinpoint_weather_key = Some(pkey);
                true
            }
        } else {
            false
        }
    } else {
        false
    };

    if !need_regional && !need_pinpoint {
        return;
    }

    let visible_cities = weather::select_visible_cities(lat_deg, lon_deg, alt_km, 22);

    #[cfg(not(target_arch = "wasm32"))]
    {
        let st_clone = state.clone();
        std::thread::Builder::new()
            .name("terra-regional-wx".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let Ok(client) = reqwest::Client::builder()
                        .user_agent("TERRA-MCTL/0.2 (+https://github.com/DraxCodes/terra-mctl)")
                        .timeout(std::time::Duration::from_secs(9))
                        .gzip(true)
                        .build()
                    else {
                        return;
                    };

                    let mut targets: Vec<(String, f64, f64)> = Vec::new();
                    let mut center_place_name: Option<String> = None;

                    if tier == 2 {
                        // Discover local districts/suburbs/towns around camera using 5-point Photon cross
                        let step = (alt_km / 1_400.0).clamp(0.035, 0.45);
                        let cos_lat = lat_deg.to_radians().cos().abs().max(0.25);
                        let probes = [
                            (lat_deg, lon_deg),
                            (lat_deg + step, lon_deg),
                            (lat_deg - step, lon_deg),
                            (lat_deg, lon_deg + step / cos_lat),
                            (lat_deg, lon_deg - step / cos_lat),
                        ];
                        let futs = probes.iter().map(|&(la, lo)| {
                            let c = client.clone();
                            let url = events::photon_reverse_url(la, lo, relay_url.as_deref());
                            async move {
                                match c
                                    .get(&url)
                                    .timeout(std::time::Duration::from_millis(2200))
                                    .send()
                                    .await
                                {
                                    Ok(r) if r.status().is_success() => r.text().await.ok(),
                                    _ => None,
                                }
                            }
                        });
                        let bodies = futures_util::future::join_all(futs).await;
                        for (idx, body_opt) in bodies.into_iter().enumerate() {
                            if let Some(body) = body_opt {
                                let places = weather::parse_photon_local_places(&body);
                                if idx == 0 && center_place_name.is_none() {
                                    if let Some((first_name, _, _)) = places.first() {
                                        center_place_name = Some(first_name.clone());
                                    }
                                }
                                for (name, la, lo) in places {
                                    if !targets.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&name)) {
                                        targets.push((name, la, lo));
                                    }
                                }
                            }
                        }
                    }

                    // Fill remaining slots with visible cities
                    for (name, la, lo) in visible_cities {
                        if targets.len() >= 24 {
                            break;
                        }
                        if !targets.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&name)) {
                            targets.push((name, la, lo));
                        }
                    }

                    if need_regional && !targets.is_empty() {
                        let wx_fut = client.get(weather::open_meteo_batch_url(&targets)).send();
                        let aq_fut = client.get(weather::open_meteo_aq_batch_url(&targets)).send();
                        let (wx_r, aq_r) = tokio::join!(wx_fut, aq_fut);
                        if let Ok(r) = wx_r {
                            if r.status().is_success() {
                                if let Ok(wx_txt) = r.text().await {
                                    let aq_txt = match aq_r {
                                        Ok(ar) if ar.status().is_success() => ar.text().await.ok(),
                                        _ => None,
                                    };
                                    let pts = weather::parse_open_meteo_batch(
                                        &targets,
                                        tier,
                                        &wx_txt,
                                        aq_txt.as_deref(),
                                    );
                                    if !pts.is_empty() {
                                        if let Ok(mut g) = st_clone.lock() {
                                            g.regional_weather = pts;
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if need_pinpoint {
                        let lbl = center_place_name.unwrap_or_else(|| {
                            format!("{:.2}°, {:.2}°", lat_deg, lon_deg)
                        });
                        request_aggregated_weather(
                            st_clone,
                            lbl,
                            lat_deg,
                            lon_deg,
                            WeatherTargetSlot::Pinpoint,
                        );
                    }
                });
            })
            .ok();
    }

    #[cfg(target_arch = "wasm32")]
    {
        let st_clone = state.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let mut targets: Vec<(String, f64, f64)> = Vec::new();
            let mut center_place_name: Option<String> = None;

            if tier == 2 {
                let url = events::photon_reverse_url(lat_deg, lon_deg, relay_url.as_deref());
                if let Ok(body) = wasm_fetch_text(&url, &[]).await {
                    let places = weather::parse_photon_local_places(&body);
                    if let Some((first_name, _, _)) = places.first() {
                        center_place_name = Some(first_name.clone());
                    }
                    for p in places {
                        if !targets.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&p.0)) {
                            targets.push(p);
                        }
                    }
                }
            }
            for c in visible_cities {
                if targets.len() >= 20 {
                    break;
                }
                if !targets.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&c.0)) {
                    targets.push(c);
                }
            }
            if need_regional && !targets.is_empty() {
                if let Ok(wx_txt) = wasm_fetch_text(&weather::open_meteo_batch_url(&targets), &[]).await {
                    let aq_txt = wasm_fetch_text(&weather::open_meteo_aq_batch_url(&targets), &[]).await.ok();
                    let pts = weather::parse_open_meteo_batch(&targets, tier, &wx_txt, aq_txt.as_deref());
                    if !pts.is_empty() {
                        if let Ok(mut g) = st_clone.lock() {
                            g.regional_weather = pts;
                        }
                    }
                }
            }
            if need_pinpoint {
                let lbl = center_place_name.unwrap_or_else(|| format!("{:.2}°, {:.2}°", lat_deg, lon_deg));
                request_aggregated_weather(
                    st_clone,
                    lbl,
                    lat_deg,
                    lon_deg,
                    WeatherTargetSlot::Pinpoint,
                );
            }
        });
    }
}

/// On-demand zoom-adaptive `7x7` (49-point) regional Open-Meteo wind grid when `weather_wind`
/// is enabled and camera altitude drops below `2,500 km`. Tile-cached so panning stays polite.
pub fn request_regional_wind(state: SharedTelemetry, lat_deg: f64, lon_deg: f64, alt_km: f64) {
    if alt_km >= 2_500.0 {
        return;
    }
    let tier: u8 = if alt_km < 600.0 { 2 } else { 1 };
    let scale = if tier == 2 { 2.0 } else { 0.45 };
    let key = (
        tier,
        (lat_deg * scale).round() as i32,
        (lon_deg * scale).round() as i32,
    );
    {
        let Ok(mut g) = state.lock() else { return };
        if g.regional_wind_key == Some(key) {
            return;
        }
        g.regional_wind_key = Some(key);
    }

    let (min_lat, max_lat, min_lon, max_lon, lats, lons) =
        weather::RegionalWindGrid::build_grid_coords(lat_deg, lon_deg, alt_km);
    let url = weather::open_meteo_regional_wind_url(&lats, &lons);

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::Builder::new()
            .name("terra-regional-wind".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let Ok(client) = reqwest::Client::builder()
                        .user_agent("TERRA-MCTL/0.2 (+https://github.com/DraxCodes/terra-mctl)")
                        .timeout(std::time::Duration::from_secs(9))
                        .gzip(true)
                        .build()
                    else {
                        return;
                    };
                    if let Ok(r) = client.get(&url).send().await {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                if let Some(grid) = weather::parse_open_meteo_regional_wind(
                                    &body, min_lat, max_lat, min_lon, max_lon,
                                ) {
                                    if let Ok(mut g) = state.lock() {
                                        g.regional_wind = grid;
                                    }
                                }
                            }
                        }
                    }
                });
            })
            .ok();
    }

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(body) = wasm_fetch_text(&url, &[]).await {
                if let Some(grid) = weather::parse_open_meteo_regional_wind(
                    &body, min_lat, max_lat, min_lon, max_lon,
                ) {
                    if let Ok(mut g) = state.lock() {
                        g.regional_wind = grid;
                    }
                }
            }
        });
    }
}
