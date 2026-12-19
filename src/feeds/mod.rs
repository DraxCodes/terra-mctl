//! Unified real-time planetary telemetry state and cross-platform live feed runner:
//! - Space: CelesTrak GP/OMM (SGP4 60FPS), NOAA SWPC OVATION Aurora + Kp, NASA Deep Space Network
//! - Aviation: OpenSky Network + ADSB.lol (ADS-B)
//! - Maritime: Digitraffic Finland AIS + Open Waters AIS anonymous/keyed WebSocket + legacy AISStream
//! - Ocean Science: NOAA NDBC 810 Weather Buoys + 38 DART Tsunami Buoys + Argovis Robotic Floats + IOOS Gliders
//! - Earth & Disasters: USGS Earthquakes + USGS Volcanoes + NASA EONET + GDACS + NOAA NWS Severe Polygons + Blitzortung Lightning
//! - Internet & EW: TeleGeography Cables + Georgia Tech IODA Outages + GPSJam GNSS Interference + optional NASA FIRMS / ACLED

pub mod aircraft;
pub mod events;
pub mod ocean;
pub mod satellites;
pub mod ships;
pub mod space_weather;

use chrono::{DateTime, Utc};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use crate::config::AppConfig;
use crate::feeds::aircraft::Aircraft;
use crate::feeds::events::{
    DisasterKind, Earthquake, GlobalEvent, GpsJamZone, InternetOutage, WeatherWarning,
};
use crate::feeds::ocean::{ArgoFloat, OceanBuoy, OceanGlider};
use crate::feeds::satellites::{
    load_fallback_satellites, merge_satellites, TrackedSatellite, ISS_NORAD_ID,
};
use crate::feeds::ships::Ship;
use crate::feeds::space_weather::{AuroraGrid, DsnLink, LightningStrike};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectedTarget {
    Satellite(u64),
    Aircraft(String),
    Ship(u64),
    Station(usize),
    Buoy(String),
    ArgoFloat(String),
    Glider(String),
    Earthquake(String),
    GlobalEvent(String),
    WeatherWarning(String),
    InternetOutage(String),
    DsnDish(String),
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

pub struct TelemetryState {
    // Space
    pub satellites: Vec<TrackedSatellite>,
    pub sat_meta: FeedMeta,
    pub aurora: AuroraGrid,
    pub aurora_meta: FeedMeta,
    pub dsn_links: Vec<DsnLink>,
    pub dsn_meta: FeedMeta,
    // Aviation & Maritime
    pub aircraft: Vec<Aircraft>,
    pub air_meta: FeedMeta,
    pub ships: HashMap<u64, Ship>,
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
    pub global_events: Vec<GlobalEvent>,
    pub events_meta: FeedMeta,
    pub internet_outages: Vec<InternetOutage>,
    pub outage_meta: FeedMeta,
    pub gps_jam_zones: Vec<GpsJamZone>,
    pub gpsjam_meta: FeedMeta,
    // Interactive state & monotonic clock
    pub selected: Option<SelectedTarget>,
    pub track_iss: bool,
    pub elapsed_sec: f32,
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
            dsn_links: Vec::new(),
            dsn_meta: FeedMeta::default(),
            aircraft: Vec::new(),
            air_meta: FeedMeta::default(),
            ships: HashMap::new(),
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
            global_events: Vec::new(),
            events_meta: FeedMeta::default(),
            internet_outages: Vec::new(),
            outage_meta: FeedMeta::default(),
            gps_jam_zones: Vec::new(),
            gpsjam_meta: FeedMeta::default(),
            selected: Some(SelectedTarget::Satellite(ISS_NORAD_ID)),
            track_iss: false,
            elapsed_sec: 0.0,
        }
    }

    pub fn propagate_satellites(&mut self, utc: DateTime<Utc>) {
        for sat in &mut self.satellites {
            sat.propagate(utc);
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

    /// Build a prioritized list of active alerts for the bottom mission-control ticker.
    pub fn build_ticker_alerts(&self) -> Vec<TickerAlert> {
        let mut alerts = Vec::with_capacity(16);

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
                time_utc: w.sent_utc.unwrap_or_else(Utc::now),
                target: SelectedTarget::WeatherWarning(w.id.clone()),
                lat_deg: w.lat_deg,
                lon_deg: w.lon_deg,
            });
        }

        // 3. Conflicts / Explosions / Elevated Volcanoes / Red-Orange Disasters
        for ev in self.global_events.iter().take(12) {
            let rank = match ev.category {
                DisasterKind::Explosion | DisasterKind::Conflict => 92,
                DisasterKind::Volcano => 78,
                DisasterKind::Cyclone => 82,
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

        // 5. Active Deep Space Network links (quiet mission-control pulse if otherwise calm)
        if let Some(dsn) = self.dsn_links.first() {
            alerts.push(TickerAlert {
                severity_rank: 40,
                badge: "DSN LINK".to_string(),
                headline: format!("{} ↔ {}", dsn.station_name, dsn.spacecraft),
                detail: format!("{} {}", dsn.dish_name, dsn.activity),
                source: "NASA-DSN".to_string(),
                time_utc: Utc::now(),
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
        alerts.truncate(12);
        alerts
    }
}

impl Default for TelemetryState {
    fn default() -> Self {
        Self::new()
    }
}

pub type SharedTelemetry = Arc<Mutex<TelemetryState>>;

/// Launch live background API tasks on Native Desktop (tokio multi-thread runtime).
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_feeds(state: SharedTelemetry, config: &AppConfig) {
    let cfg = config.clone();
    std::thread::Builder::new()
        .name("terra-telemetry".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(3)
                .enable_all()
                .build()
                .expect("tokio telemetry runtime");
            rt.block_on(native_feed_supervisor(state, cfg));
        })
        .expect("spawn telemetry thread");
}

#[cfg(not(target_arch = "wasm32"))]
async fn native_feed_supervisor(state: SharedTelemetry, cfg: AppConfig) {
    let client = reqwest::Client::builder()
        .user_agent("TERRA-MCTL/0.2 (Real-Time Planetary Observatory; contact=terra-mctl)")
        .timeout(std::time::Duration::from_secs(18))
        .gzip(true)
        .build()
        .expect("reqwest client");

    let relay_url = cfg.relay_url.clone();

    // 1. Satellites (CelesTrak OMM/GP -> SGP4)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        tokio::spawn(async move {
            loop {
                for &(group, cat) in satellites::CELESTRAK_GROUPS {
                    let url = satellites::celestrak_url(group, relay.as_deref());
                    if let Ok(resp) = client.get(&url).send().await {
                        if resp.status().is_success() {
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
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                }
                tokio::time::sleep(std::time::Duration::from_secs(1800)).await;
            }
        });
    }

    // 2. NOAA SWPC OVATION Live Aurora (360x181) + Planetary Kp Index
    {
        let client = client.clone();
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                let mut kp = 1.0f32;
                if let Ok(resp) = client.get(space_weather::kp_index_url()).send().await {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            if let Some(v) = space_weather::parse_kp_index(&body) {
                                kp = v;
                            }
                        }
                    }
                }
                if let Ok(resp) = client.get(space_weather::ovation_aurora_url()).send().await {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let prev_v = state.lock().map(|g| g.aurora.version).unwrap_or(0);
                            if let Some(grid) =
                                space_weather::parse_ovation_aurora(&body, prev_v, kp)
                            {
                                if let Ok(mut g) = state.lock() {
                                    g.aurora = grid;
                                    g.aurora_meta.status = FeedStatus::Live;
                                    g.aurora_meta.source = "NOAA-OVATION".to_string();
                                    g.aurora_meta.last_updated = Some(Utc::now());
                                    g.aurora_meta.last_error = None;
                                }
                            }
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(300)).await;
            }
        });
    }

    // 3. NASA Deep Space Network Now (dsn.xml every 15s)
    {
        let client = client.clone();
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                if let Ok(resp) = client.get(space_weather::nasa_dsn_url()).send().await {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let links = space_weather::parse_nasa_dsn_xml(&body);
                            if let Ok(mut g) = state.lock() {
                                g.dsn_links = links;
                                g.dsn_meta.status = FeedStatus::Live;
                                g.dsn_meta.source = "NASA-DSN-NOW".to_string();
                                g.dsn_meta.last_updated = Some(Utc::now());
                            }
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            }
        });
    }

    // 4. Aircraft ADS-B (OpenSky + ADSB.lol)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        tokio::spawn(async move {
            let hubs: &[(f64, f64)] = &[
                (51.47, -0.45),
                (40.64, -73.78),
                (33.94, -118.40),
                (35.55, 139.78),
                (25.25, 55.36),
                (1.36, 103.99),
            ];
            let mut hub_idx = 0usize;
            loop {
                let mut combined: HashMap<String, Aircraft> = HashMap::new();
                let mut source_label = String::new();
                let mut got_opensky = false;

                if let Ok(resp) = client.get(aircraft::opensky_url(relay.as_deref())).send().await {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let parsed = aircraft::parse_opensky_states(&body);
                            if !parsed.is_empty() {
                                got_opensky = true;
                                source_label = "OPENSKY".to_string();
                                for ac in parsed {
                                    combined.insert(ac.icao24.clone(), ac);
                                }
                            }
                        }
                    }
                }

                let adsb_urls = if got_opensky {
                    vec![(aircraft::adsblol_mil_url(relay.as_deref()), "ADSB.LOL-MIL")]
                } else {
                    let (hlat, hlon) = hubs[hub_idx % hubs.len()];
                    let (hlat2, hlon2) = hubs[(hub_idx + 1) % hubs.len()];
                    hub_idx = hub_idx.wrapping_add(2);
                    vec![
                        (aircraft::adsblol_ladd_url(relay.as_deref()), "ADSB.LOL"),
                        (aircraft::adsblol_mil_url(relay.as_deref()), "ADSB.LOL-MIL"),
                        (aircraft::adsblol_point_url(hlat, hlon, 250, relay.as_deref()), "ADSB.LOL"),
                        (aircraft::adsblol_point_url(hlat2, hlon2, 250, relay.as_deref()), "ADSB.LOL"),
                    ]
                };

                for (u, tag) in adsb_urls {
                    if let Ok(resp) = client.get(&u).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                for ac in aircraft::parse_adsblol_v2(&body, tag) {
                                    combined.entry(ac.icao24.clone()).or_insert(ac);
                                }
                                if source_label.is_empty() {
                                    source_label = "ADSB.LOL".to_string();
                                } else if !source_label.contains("ADSB.LOL") {
                                    source_label.push_str("+ADSB.LOL");
                                }
                            }
                        }
                    }
                }

                if let Ok(mut g) = state.lock() {
                    if !combined.is_empty() {
                        if !got_opensky {
                            let cutoff = Utc::now() - chrono::Duration::seconds(90);
                            for old in g.aircraft.drain(..) {
                                if old.updated_utc > cutoff {
                                    combined.entry(old.icao24.clone()).or_insert(old);
                                }
                            }
                        }
                        g.aircraft = combined.into_values().collect();
                        g.air_meta.status = FeedStatus::Live;
                        g.air_meta.source = source_label;
                        g.air_meta.last_updated = Some(Utc::now());
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            }
        });
    }

    // 5a. Ships AIS (Digitraffic Finland zero-key REST)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        tokio::spawn(async move {
            loop {
                let url = ships::digitraffic_url(relay.as_deref());
                if let Ok(resp) = client
                    .get(&url)
                    .header("Digitraffic-User", "TERRA-MCTL/0.2")
                    .header("Accept", "application/json")
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let parsed = ships::parse_digitraffic_ais(&body);
                            if !parsed.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    for s in parsed {
                                        g.ships.insert(s.mmsi, s);
                                    }
                                    g.ship_meta.status = FeedStatus::Live;
                                    if !g.ship_meta.source.contains("OPENWATERS") {
                                        g.ship_meta.source = "DIGITRAFFIC-AIS".to_string();
                                    }
                                    g.ship_meta.last_updated = Some(Utc::now());
                                }
                            }
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            }
        });
    }

    // 5b. Ships AIS (Open Waters AIS WebSocket — works anonymously with zero key, or upgraded with token!)
    {
        let state = state.clone();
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

            loop {
                if let Ok((mut ws, _)) = tokio_tungstenite::connect_async(&ws_url).await {
                    let sub = ocean::openwaters_subscribe_json(ow_key.is_some());
                    if ws.send(Message::Text(sub.into())).await.is_ok() {
                        while let Some(Ok(msg)) = ws.next().await {
                            let txt = match msg {
                                Message::Text(t) => Some(t.to_string()),
                                Message::Binary(b) => String::from_utf8(b.to_vec()).ok(),
                                _ => None,
                            };
                            if let Some(s) = txt {
                                if let Some(ship) = ocean::parse_openwaters_ais_message(&s) {
                                    if let Ok(mut g) = state.lock() {
                                        if g.ships.len() > 15_000 {
                                            let cutoff = Utc::now() - chrono::Duration::minutes(20);
                                            g.ships.retain(|_, v| v.updated_utc > cutoff);
                                        }
                                        g.ships.insert(ship.mmsi, ship);
                                        g.ship_meta.status = FeedStatus::Live;
                                        g.ship_meta.source = "OPENWATERS+DIGITRAFFIC".to_string();
                                        g.ship_meta.last_updated = Some(Utc::now());
                                    }
                                }
                            }
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            }
        });
    }

    // 6. Ocean Science Fleet (NOAA NDBC 810 Buoys + 38 DART Tsunami Stations + Argovis Robotic Floats + IOOS Gliders)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let argo_key = cfg
            .argovis_api_key
            .clone()
            .or_else(|| std::env::var("ARGOVIS_API_KEY").ok())
            .filter(|s| !s.trim().is_empty());
        tokio::spawn(async move {
            loop {
                // NDBC active stations + latest obs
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
                if let Ok(resp) = client
                    .get(ocean::ndbc_obs_url(relay.as_deref()))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(txt) = resp.text().await {
                            obs = ocean::parse_ndbc_latest_obs(&txt);
                        }
                    }
                }
                let merged = ocean::merge_buoys(obs, stations);
                if !merged.is_empty() {
                    if let Ok(mut g) = state.lock() {
                        g.buoys = merged;
                        g.buoy_meta.status = FeedStatus::Live;
                        g.buoy_meta.source = "NOAA-NDBC+DART".to_string();
                        g.buoy_meta.last_updated = Some(Utc::now());
                    }
                }

                // Argovis robotic ocean floats (24h rolling)
                let mut argo_req = client.get(ocean::argovis_url(Utc::now()));
                if let Some(ref k) = argo_key {
                    argo_req = argo_req.header("x-argokey", k);
                }
                if let Ok(resp) = argo_req.send().await {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let floats = ocean::parse_argovis_minimal(&body);
                            if !floats.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    g.argo_floats = floats;
                                    g.argo_meta.status = FeedStatus::Live;
                                    g.argo_meta.source = "ARGOVIS-ARGO".to_string();
                                    g.argo_meta.last_updated = Some(Utc::now());
                                }
                            }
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

    // 7. Earth Events, Seismic, Severe Weather, Internet Outages & GPS Jamming
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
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
            loop {
                // USGS Earthquakes (24h)
                if let Ok(resp) = client.get(events::usgs_quakes_url()).send().await {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let quakes = events::parse_usgs_earthquakes(&body);
                            if let Ok(mut g) = state.lock() {
                                g.earthquakes = quakes;
                                g.quake_meta.status = FeedStatus::Live;
                                g.quake_meta.source = "USGS-24H".to_string();
                                g.quake_meta.last_updated = Some(Utc::now());
                            }
                        }
                    }
                }

                // NOAA NWS Extreme/Severe Alerts (with polygons)
                if let Ok(resp) = client
                    .get(events::nws_alerts_url())
                    .header("Accept", "application/geo+json")
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let warnings = events::parse_nws_alerts(&body);
                            if let Ok(mut g) = state.lock() {
                                g.weather_warnings = warnings;
                                g.weather_meta.status = FeedStatus::Live;
                                g.weather_meta.source = "NOAA-NWS".to_string();
                                g.weather_meta.last_updated = Some(Utc::now());
                            }
                        }
                    }
                }

                // Global Disasters: NASA EONET + USGS Volcanoes + GDACS + optional FIRMS/ACLED (every 5 min)
                if cycle % 3 == 0 {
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
                    if let Ok(resp) = client.get(events::gdacs_url()).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                all_events.extend(events::parse_gdacs_geojson(&body));
                            }
                        }
                    }
                    if let Some(ref fk) = firms_key {
                        if let Ok(resp) = client.get(events::nasa_firms_url(fk)).send().await {
                            if resp.status().is_success() {
                                if let Ok(body) = resp.text().await {
                                    all_events.extend(events::parse_nasa_firms_csv(&body));
                                }
                            }
                        }
                    }
                    if let (Some(ref ak), Some(ref em)) = (&acled_key, &acled_email) {
                        if let Ok(resp) = client.get(events::acled_url(ak, em)).send().await {
                            if resp.status().is_success() {
                                if let Ok(body) = resp.text().await {
                                    all_events.extend(events::parse_acled_json(&body));
                                }
                            }
                        }
                    }
                    if !all_events.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            g.global_events = all_events;
                            g.events_meta.status = FeedStatus::Live;
                            g.events_meta.source = "EONET+GDACS+USGS".to_string();
                            g.events_meta.last_updated = Some(Utc::now());
                        }
                    }

                    // Georgia Tech IODA Internet Outages
                    if let Ok(resp) = client
                        .get(events::ioda_outages_url(Utc::now()))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                let outages = events::parse_ioda_outages(&body);
                                if let Ok(mut g) = state.lock() {
                                    g.internet_outages = outages;
                                    g.outage_meta.status = FeedStatus::Live;
                                    g.outage_meta.source = "IODA-GATECH".to_string();
                                    g.outage_meta.last_updated = Some(Utc::now());
                                }
                            }
                        }
                    }
                }

                // GPSJam GNSS Electronic Warfare Interference (hourly)
                if cycle % 30 == 0 {
                    if let Ok(resp) = client
                        .get(events::gpsjam_manifest_url(relay.as_deref()))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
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
                                                    g.gpsjam_meta.status = FeedStatus::Live;
                                                    g.gpsjam_meta.source =
                                                        format!("GPSJAM-{latest_date}");
                                                    g.gpsjam_meta.last_updated = Some(Utc::now());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                cycle = cycle.wrapping_add(1);
                tokio::time::sleep(std::time::Duration::from_secs(90)).await;
            }
        });
    }

    // 8. Real-Time Lightning (Blitzortung LZW WebSocket)
    {
        let state = state.clone();
        tokio::spawn(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;

            loop {
                if let Ok((mut ws, _)) =
                    tokio_tungstenite::connect_async("wss://ws1.blitzortung.org/").await
                {
                    if ws.send(Message::Text("{\"a\":111}".into())).await.is_ok() {
                        if let Ok(mut g) = state.lock() {
                            g.lightning_meta.status = FeedStatus::Live;
                            g.lightning_meta.source = "BLITZORTUNG-WS".to_string();
                        }
                        while let Some(Ok(msg)) = ws.next().await {
                            if let Message::Text(encoded) = msg {
                                let decoded = space_weather::decompress_blitzortung_lzw(&encoded);
                                let now_sec = state.lock().map(|g| g.elapsed_sec).unwrap_or(0.0);
                                if let Some(strike) =
                                    space_weather::parse_blitzortung_json(&decoded, now_sec)
                                {
                                    if let Ok(mut g) = state.lock() {
                                        g.lightning.push_back(strike);
                                        while g.lightning.len() > 220 {
                                            g.lightning.pop_front();
                                        }
                                        g.lightning_meta.status = FeedStatus::Live;
                                        g.lightning_meta.last_updated = Some(Utc::now());
                                    }
                                }
                            }
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(12)).await;
            }
        });
    }

    futures_util::future::pending::<()>().await;
}

/// WASM Browser & Wallpaper Engine Web live feed launcher (uses CORS-native feeds + optional terra-relay).
#[cfg(target_arch = "wasm32")]
pub fn spawn_feeds(state: SharedTelemetry, config: &AppConfig) {
    use wasm_bindgen_futures::spawn_local;

    let relay_url = config.relay_url.clone();

    // 1. Satellites (CelesTrak CORS *)
    {
        let state = state.clone();
        let relay = relay_url.clone();
        spawn_local(async move {
            loop {
                for &(group, cat) in satellites::CELESTRAK_GROUPS {
                    let url = satellites::celestrak_url(group, relay.as_deref());
                    if let Ok(text) = wasm_fetch_text(&url).await {
                        let parsed = satellites::parse_celestrak_json(&text, cat);
                        if !parsed.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                merge_satellites(&mut g.satellites, parsed);
                                g.sat_meta.status = FeedStatus::Propagated;
                                g.sat_meta.source = "CELESTRAK+SGP4".to_string();
                                g.sat_meta.last_updated = Some(Utc::now());
                            }
                        }
                    }
                    gloo_timers::future::TimeoutFuture::new(300).await;
                }
                gloo_timers::future::TimeoutFuture::new(1_800_000).await;
            }
        });
    }

    // 2. NOAA OVATION Aurora + Kp + NASA DSN (all CORS *!)
    {
        let state = state.clone();
        spawn_local(async move {
            loop {
                let mut kp = 1.0f32;
                if let Ok(txt) = wasm_fetch_text(&space_weather::kp_index_url()).await {
                    if let Some(v) = space_weather::parse_kp_index(&txt) {
                        kp = v;
                    }
                }
                if let Ok(txt) = wasm_fetch_text(&space_weather::ovation_aurora_url()).await {
                    let prev_v = state.lock().map(|g| g.aurora.version).unwrap_or(0);
                    if let Some(grid) = space_weather::parse_ovation_aurora(&txt, prev_v, kp) {
                        if let Ok(mut g) = state.lock() {
                            g.aurora = grid;
                            g.aurora_meta.status = FeedStatus::Live;
                            g.aurora_meta.source = "NOAA-OVATION".to_string();
                            g.aurora_meta.last_updated = Some(Utc::now());
                        }
                    }
                }
                if let Ok(xml) = wasm_fetch_text(&space_weather::nasa_dsn_url()).await {
                    let links = space_weather::parse_nasa_dsn_xml(&xml);
                    if let Ok(mut g) = state.lock() {
                        g.dsn_links = links;
                        g.dsn_meta.status = FeedStatus::Live;
                        g.dsn_meta.source = "NASA-DSN-NOW".to_string();
                        g.dsn_meta.last_updated = Some(Utc::now());
                    }
                }
                gloo_timers::future::TimeoutFuture::new(60_000).await;
            }
        });
    }

    // 3. Earth, Ocean & Outage CORS-* feeds (USGS, EONET, GDACS, NWS, Argovis, IOOS Gliders, IODA)
    {
        let state = state.clone();
        let relay = relay_url.clone();
        spawn_local(async move {
            loop {
                if let Ok(txt) = wasm_fetch_text(&events::usgs_quakes_url()).await {
                    let quakes = events::parse_usgs_earthquakes(&txt);
                    if let Ok(mut g) = state.lock() {
                        g.earthquakes = quakes;
                        g.quake_meta.status = FeedStatus::Live;
                        g.quake_meta.source = "USGS-24H".to_string();
                        g.quake_meta.last_updated = Some(Utc::now());
                    }
                }
                if let Ok(txt) = wasm_fetch_text(&ocean::argovis_url(Utc::now())).await {
                    let floats = ocean::parse_argovis_minimal(&txt);
                    if !floats.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            g.argo_floats = floats;
                            g.argo_meta.status = FeedStatus::Live;
                            g.argo_meta.source = "ARGOVIS-ARGO".to_string();
                            g.argo_meta.last_updated = Some(Utc::now());
                        }
                    }
                }
                if let Ok(txt) = wasm_fetch_text(&ocean::ioos_gliders_url(Utc::now())).await {
                    let gliders = ocean::parse_ioos_gliders_json(&txt);
                    if !gliders.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            g.gliders = gliders;
                        }
                    }
                }
                let mut evs = Vec::new();
                if let Ok(txt) = wasm_fetch_text(&events::usgs_volcanoes_url()).await {
                    evs.extend(events::parse_usgs_volcanoes(&txt));
                }
                if let Ok(txt) = wasm_fetch_text(&events::nasa_eonet_url()).await {
                    evs.extend(events::parse_nasa_eonet(&txt));
                }
                if let Ok(txt) = wasm_fetch_text(&events::gdacs_url()).await {
                    evs.extend(events::parse_gdacs_geojson(&txt));
                }
                if !evs.is_empty() {
                    if let Ok(mut g) = state.lock() {
                        g.global_events = evs;
                        g.events_meta.status = FeedStatus::Live;
                        g.events_meta.source = "EONET+GDACS+USGS".to_string();
                        g.events_meta.last_updated = Some(Utc::now());
                    }
                }
                if let Ok(txt) = wasm_fetch_text(&events::ioda_outages_url(Utc::now())).await {
                    let outages = events::parse_ioda_outages(&txt);
                    if let Ok(mut g) = state.lock() {
                        g.internet_outages = outages;
                        g.outage_meta.status = FeedStatus::Live;
                        g.outage_meta.source = "IODA-GATECH".to_string();
                        g.outage_meta.last_updated = Some(Utc::now());
                    }
                }
                if let Some(ref r) = relay {
                    if let Ok(obs_txt) = wasm_fetch_text(&ocean::ndbc_obs_url(Some(r))).await {
                        let obs = ocean::parse_ndbc_latest_obs(&obs_txt);
                        let st = if let Ok(xml) =
                            wasm_fetch_text(&ocean::ndbc_stations_url(Some(r))).await
                        {
                            ocean::parse_ndbc_activestations_xml(&xml)
                        } else {
                            Vec::new()
                        };
                        let merged = ocean::merge_buoys(obs, st);
                        if !merged.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.buoys = merged;
                                g.buoy_meta.status = FeedStatus::Live;
                                g.buoy_meta.source = "NOAA-NDBC+DART".to_string();
                                g.buoy_meta.last_updated = Some(Utc::now());
                            }
                        }
                    }
                    if let Ok(ac_txt) = wasm_fetch_text(&aircraft::opensky_url(Some(r))).await {
                        let acs = aircraft::parse_opensky_states(&ac_txt);
                        if !acs.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.aircraft = acs;
                                g.air_meta.status = FeedStatus::Live;
                                g.air_meta.source = "OPENSKY".to_string();
                                g.air_meta.last_updated = Some(Utc::now());
                            }
                        }
                    }
                    if let Ok(ship_txt) = wasm_fetch_text(&ships::digitraffic_url(Some(r))).await {
                        let ships = ships::parse_digitraffic_ais(&ship_txt);
                        if !ships.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                for s in ships {
                                    g.ships.insert(s.mmsi, s);
                                }
                                g.ship_meta.status = FeedStatus::Live;
                                g.ship_meta.source = "DIGITRAFFIC-AIS".to_string();
                                g.ship_meta.last_updated = Some(Utc::now());
                            }
                        }
                    }
                }
                gloo_timers::future::TimeoutFuture::new(120_000).await;
            }
        });
    }
}

#[cfg(target_arch = "wasm32")]
async fn wasm_fetch_text(url: &str) -> Result<String, String> {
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
    let text_promise = resp.text().map_err(|e| format!("{e:?}"))?;
    let text_val = JsFuture::from(text_promise)
        .await
        .map_err(|e| format!("{e:?}"))?;
    text_val
        .as_string()
        .ok_or_else(|| "non-string response".to_string())
}
