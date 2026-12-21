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
#[cfg(not(target_arch = "wasm32"))]
pub mod gfs_grib;
pub mod global_intel;
pub mod health;
pub mod news;
pub mod ocean;
pub mod research_alpha;
pub mod research_beta;
pub mod satellites;
pub mod ships;
pub mod space_weather;
pub mod streets;
pub mod satellite_tiles;
pub mod trains;
pub mod vector_tiles;
pub mod wave2_enrichment;
pub mod wave2_osint_transit;
pub mod wave2_science;
pub mod wave2_state;
pub mod weather;

use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::config::AppConfig;
use crate::feeds::aircraft::{Aircraft, AircraftEnrichment};
use crate::feeds::events::{
    DisasterKind, Earthquake, GlobalEvent, GpsJamZone, InternetOutage, NewsItem, StreetLabel,
    WeatherWarning,
};
use crate::feeds::global_intel::{
    load_global_financial_hubs, load_global_power_plants, AirQualityStation, DatacenterHub,
    FinancialHub, GlobalMacroSnapshot, NearEarthObject, PowerPlant, RadiationSensor,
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
    AggregatedWeather, GlobalRadarGrid, GlobalSatWeatherGrid, GlobalWeatherGrid, LocalRadarPatch,
    RadarFrameMeta, RegionalWeatherPoint, RegionalWindGrid, WeatherStation,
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
    PowerPlant(String),
    RadiationSensor(String),
    FinancialHub(String),
    Datacenter(String),
    NearEarthObject(String),
    Train(String),
    RailStatus(String),
    WeatherBalloon(String),
    AirportDelay(String),
    TideGauge(String),
    Chokepoint(String),
    RiverFlood(String),
    GridNode(String),
    DeepSpaceEvent(String),
    Humanitarian(String),
    GroundActivity(String),
    BioSighting(String),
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
    pub airport_cache: HashMap<String, aircraft::CachedAirport>,
    pub air_meta: FeedMeta,
    pub ships: HashMap<u64, Ship>,
    pub ship_meta_cache: HashMap<u64, ShipStaticMeta>,
    pub ship_meta: FeedMeta,
    // Global Rail & Transit (Phase 1)
    pub trains: Vec<trains::Train>,
    pub trains_meta: FeedMeta,
    pub rail_statuses: Vec<trains::RailLineStatus>,
    pub rail_status_meta: FeedMeta,
    // Phases 2–4 Extended Live Telemetry (SondeHub, FAA NAS, IOC Tide Gauges, IMF PortWatch, EMSC, Smithsonian, Sensor.Community, Open-Meteo Flood)
    pub weather_balloons: Vec<research_alpha::WeatherBalloon>,
    pub sondehub_meta: FeedMeta,
    pub airport_delays: Vec<research_alpha::AirportDelay>,
    pub faa_nas_meta: FeedMeta,
    pub tide_gauges: Vec<research_alpha::TideGauge>,
    pub ioc_meta: FeedMeta,
    pub chokepoints: Vec<research_alpha::MaritimeChokepoint>,
    pub portwatch_meta: FeedMeta,
    pub river_floods: Vec<research_alpha::RiverFloodGauge>,
    pub flood_meta: FeedMeta,
    pub emsc_meta: FeedMeta,
    pub smithsonian_meta: FeedMeta,
    pub sensor_comm_meta: FeedMeta,
    // Phases 5–8 Extended Live Telemetry (Grid/Gas/BGP, Deep Space, Climate/Humanitarian/Ref, Ground Mobility & Biosphere)
    pub grid_nodes: Vec<research_beta::GridMonitorNode>,
    pub energinet_meta: FeedMeta,
    pub ukpn_meta: FeedMeta,
    pub entsog_meta: FeedMeta,
    pub ripe_ris_meta: FeedMeta,
    pub deep_space_events: Vec<research_beta::DeepSpaceEvent>,
    pub fireball_meta: FeedMeta,
    pub sentry_meta: FeedMeta,
    pub gw_meta: FeedMeta,
    pub fink_meta: FeedMeta,
    pub climate_baseline: research_beta::ClimateBaseline,
    pub climate_meta: FeedMeta,
    pub humanitarian_alerts: Vec<research_beta::HumanitarianAlert>,
    pub ifrc_meta: FeedMeta,
    pub who_meta: FeedMeta,
    pub country_refs: Vec<research_beta::CountryReference>,
    pub unhcr_wb_meta: FeedMeta,
    pub ground_activities: Vec<research_beta::GroundActivityPoint>,
    pub cbp_meta: FeedMeta,
    pub gbfs_meta: FeedMeta,
    pub fuel_ev_meta: FeedMeta,
    pub city_activity_meta: FeedMeta,
    pub bio_sightings: Vec<research_beta::BioSighting>,
    pub biosphere_meta: FeedMeta,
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
    pub global_sat_weather: GlobalSatWeatherGrid,
    pub sat_weather_meta: FeedMeta,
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
    pub regional_weather_cache: HashMap<(u8, i32, i32), (DateTime<Utc>, Vec<RegionalWeatherPoint>)>,
    pub regional_weather_gen: u64,
    pub pinpoint_weather_gen: u64,
    pub local_radar_key: Option<(u32, u32, u32, i64)>,
    pub pinpoint_weather_key: Option<(i32, i32)>,
    pub metar_bbox_key: Option<(i32, i32, u8)>,
    pub viewport_aircraft_key: Option<(i32, i32)>,
    pub viewport_aircraft_ts: Option<DateTime<Utc>>,
    /// Shared Open-Meteo 429 cooldown deadline so zoom-in callers never hammer a rate-limited IP
    #[cfg(not(target_arch = "wasm32"))]
    pub open_meteo_cooldown_until: Option<std::time::Instant>,
    pub global_events: Vec<GlobalEvent>,
    pub events_meta: FeedMeta,
    pub internet_outages: Vec<InternetOutage>,
    pub outage_meta: FeedMeta,
    pub gps_jam_zones: Vec<GpsJamZone>,
    pub gpsjam_meta: FeedMeta,
    pub news_items: Vec<NewsItem>,
    pub news_meta: FeedMeta,
    // Global Energy, Nuclear, Radiation, Finance, Datacenters, Air Quality & NEOs
    pub power_plants: Vec<PowerPlant>,
    pub energy_meta: FeedMeta,
    pub radiation_sensors: Vec<RadiationSensor>,
    pub radiation_meta: FeedMeta,
    pub financial_hubs: Vec<FinancialHub>,
    pub macro_snapshot: GlobalMacroSnapshot,
    pub finance_meta: FeedMeta,
    pub datacenters: Vec<DatacenterHub>,
    pub datacenters_meta: FeedMeta,
    pub near_earth_objects: Vec<NearEarthObject>,
    pub neo_meta: FeedMeta,
    pub air_quality_stations: Vec<AirQualityStation>,
    pub openaq_meta: FeedMeta,
    /// Wave 2 live feeds (Phases 11–16) & TimescaleDB historical graphs state (Phase 17)
    pub wave2: wave2_state::Wave2State,
    pub street_labels: Vec<StreetLabel>,
    pub last_street_tile: Option<(i32, i32)>,
    pub street_patch: streets::StreetMapPatch,
    pub street_tile_cache: HashMap<(u32, u32, u32), Vec<u8>>,
    pub street_patch_key: Option<(u32, u32, u32)>,
    pub street_patch_gen: u64,
    // Native GPU Vector Map (MVT / PMTiles) viewport scene + true RAM LRU + inflight deduplication
    pub vector_scene: vector_tiles::VectorMapScene,
    pub vector_tile_cache: vector_tiles::VectorTileRamCache,
    pub vector_tiles_inflight: HashSet<(u32, u32, u32)>,
    pub vector_scene_key: Option<(u32, i32, i32, u16)>,
    pub vector_scene_gen: u64,
    pub openfreemap_tile_template: Option<String>,
    // Multi-zoom satellite imagery tile queue (NASA GIBS Blue Marble + EOX Sentinel-2 + open ortho)
    pub sat_tiles: satellite_tiles::SatelliteTileQueue,
    /// Isolated in-RAM LRU tile cache for the right-panel & dossier Live Nadir "VIEW BELOW" optical sensor
    pub nadir_tiles: satellite_tiles::NadirTileCache,
    // Cached alert ticker (rebuilt only when feeds update!)
    pub ticker_alerts: Vec<TickerAlert>,
    pub ticker_dirty: bool,
    // Interactive state & monotonic clock
    pub selected: Option<SelectedTarget>,
    pub dossier_open: bool,
    pub track_iss: bool,
    pub elapsed_sec: f32,
    // Monotonic generation counter to cancel superseded background feed supervisors cleanly
    pub feed_generation: Arc<AtomicU64>,
    /// Active configured `terra-relay` URL shared across all on-demand & background helpers
    pub active_relay_url: Option<String>,
    /// Lock-independent endpoint health registry (never blocks HUD draws on `TelemetryState`)
    pub health: health::SharedHealthRegistry,
    /// Latest snapshot from `terra-relay` `/api/system/status` (or legacy `/health` fallback)
    pub backend_status: Option<health::BackendStatusSnapshot>,
    /// True when the active preset focuses on global news (expands ticker news slots to 12)
    pub news_preset_active: bool,
    /// Shared active News Desk filter synced across HUD ribbon, GPU pins, and picking
    pub active_news_filter: news::NewsFilter,
}

impl TelemetryState {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let (init_sats, sat_src) = {
            if let Some((bytes, _age)) = crate::config::read_cache_file("satellites_gp.json", 48 * 3600) {
                if let Ok(txt) = String::from_utf8(bytes) {
                    let cached = satellites::parse_cached_satellites_json(&txt);
                    if cached.len() >= 25 {
                        (cached, "ORBITAL-DISK-CACHE".to_string())
                    } else {
                        (load_fallback_satellites(), "CELESTRAK-CACHE".to_string())
                    }
                } else {
                    (load_fallback_satellites(), "CELESTRAK-CACHE".to_string())
                }
            } else {
                (load_fallback_satellites(), "CELESTRAK-CACHE".to_string())
            }
        };
        #[cfg(target_arch = "wasm32")]
        let (init_sats, sat_src) = (load_fallback_satellites(), "CELESTRAK-CACHE".to_string());

        #[cfg(not(target_arch = "wasm32"))]
        let (init_global_wx, init_global_wx_meta) = {
            if let Some((gfs_b, age)) =
                crate::config::read_cache_file("noaa_gfs_global_grid.bin.gz", 6 * 3600)
            {
                if let Some(grid) = weather::decode_gfs_grid_wire(&gfs_b, 0) {
                    let meta = FeedMeta {
                        status: FeedStatus::Cached,
                        source: format!("{} ({}m)", grid.source_tag, age / 60),
                        last_updated: Some(Utc::now() - chrono::Duration::seconds(age as i64)),
                        last_error: None,
                    };
                    (grid, meta)
                } else {
                    (GlobalWeatherGrid::empty(), FeedMeta::default())
                }
            } else if let Some((wx_b, age)) =
                crate::config::read_cache_file("open_meteo_global_wx.json", 6 * 3600)
            {
                let aq_s = crate::config::read_cache_file("open_meteo_global_aq.json", 6 * 3600)
                    .and_then(|(b, _)| String::from_utf8(b).ok());
                if let Ok(wx_s) = String::from_utf8(wx_b) {
                    if let Some(grid) =
                        weather::parse_open_meteo_global_grid(&wx_s, aq_s.as_deref(), 0)
                    {
                        let meta = FeedMeta {
                            status: FeedStatus::Cached,
                            source: format!("OPEN-METEO-CACHE ({}m)", age / 60),
                            last_updated: Some(Utc::now() - chrono::Duration::seconds(age as i64)),
                            last_error: None,
                        };
                        (grid, meta)
                    } else {
                        (GlobalWeatherGrid::empty(), FeedMeta::default())
                    }
                } else {
                    (GlobalWeatherGrid::empty(), FeedMeta::default())
                }
            } else {
                (GlobalWeatherGrid::empty(), FeedMeta::default())
            }
        };
        #[cfg(target_arch = "wasm32")]
        let (init_global_wx, init_global_wx_meta) = (GlobalWeatherGrid::empty(), FeedMeta::default());

        #[cfg(not(target_arch = "wasm32"))]
        let (init_sat_wx, init_sat_wx_meta) = {
            let mut sg = GlobalSatWeatherGrid::empty();
            let mut meta = FeedMeta::default();
            if let Some((imerg_b, age)) = crate::config::read_cache_file("gibs_imerg_global.bin", 3 * 3600) {
                if imerg_b.len() == weather::GLOBAL_SAT_W * weather::GLOBAL_SAT_H {
                    sg.apply_imerg_channel(&imerg_b);
                    meta = FeedMeta {
                        status: FeedStatus::Cached,
                        source: format!("GIBS-IMERG-CACHE ({}m)", age / 60),
                        last_updated: Some(Utc::now() - chrono::Duration::seconds(age as i64)),
                        last_error: None,
                    };
                }
            }
            if let Some((ir_b, _)) = crate::config::read_cache_file("gibs_ir_global.bin", 3 * 3600) {
                if ir_b.len() == weather::GLOBAL_SAT_W * weather::GLOBAL_SAT_H {
                    sg.apply_sat_clouds_channel(&ir_b, false);
                }
            }
            (sg, meta)
        };
        #[cfg(target_arch = "wasm32")]
        let (init_sat_wx, init_sat_wx_meta) = (GlobalSatWeatherGrid::empty(), FeedMeta::default());

        #[cfg(not(target_arch = "wasm32"))]
        let (init_air_enrich, init_airports, init_aircraft, init_air_meta) = {
            let enrich: HashMap<String, AircraftEnrichment> =
                crate::config::read_cache_file("aircraft_enrichment.json", 30 * 24 * 3600)
                    .and_then(|(b, _)| serde_json::from_slice(&b).ok())
                    .unwrap_or_default();
            let airports: HashMap<String, aircraft::CachedAirport> =
                crate::config::read_cache_file("airport_cache.json", 90 * 24 * 3600)
                    .and_then(|(b, _)| serde_json::from_slice(&b).ok())
                    .unwrap_or_default();
            let mut acs = Vec::new();
            let mut meta = FeedMeta::default();
            if let Some((bytes, age)) =
                crate::config::read_cache_file("aircraft_snapshot.json", 180)
            {
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    if let Some((src, parsed)) = aircraft::parse_relay_global_aircraft(text) {
                        if !parsed.is_empty() {
                            acs = parsed;
                            meta = FeedMeta {
                                status: FeedStatus::Cached,
                                source: format!("CACHE/{src}"),
                                last_updated: Some(
                                    Utc::now() - chrono::Duration::seconds(age as i64),
                                ),
                                last_error: None,
                            };
                        }
                    }
                }
            }
            (enrich, airports, acs, meta)
        };
        #[cfg(target_arch = "wasm32")]
        let (init_air_enrich, init_airports, init_aircraft, init_air_meta) = (
            HashMap::new(),
            HashMap::new(),
            Vec::new(),
            FeedMeta::default(),
        );

        Self {
            satellites: init_sats,
            sat_meta: FeedMeta {
                status: FeedStatus::Cached,
                source: sat_src,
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
            aircraft: init_aircraft,
            aircraft_enrichment: init_air_enrich,
            airport_cache: init_airports,
            air_meta: init_air_meta,
            ships: HashMap::new(),
            ship_meta_cache: HashMap::new(),
            ship_meta: FeedMeta::default(),
            trains: Vec::new(),
            trains_meta: FeedMeta::default(),
            rail_statuses: Vec::new(),
            rail_status_meta: FeedMeta::default(),
            weather_balloons: Vec::new(),
            sondehub_meta: FeedMeta::default(),
            airport_delays: Vec::new(),
            faa_nas_meta: FeedMeta::default(),
            tide_gauges: Vec::new(),
            ioc_meta: FeedMeta::default(),
            chokepoints: Vec::new(),
            portwatch_meta: FeedMeta::default(),
            river_floods: Vec::new(),
            flood_meta: FeedMeta::default(),
            emsc_meta: FeedMeta::default(),
            smithsonian_meta: FeedMeta::default(),
            sensor_comm_meta: FeedMeta::default(),
            grid_nodes: Vec::new(),
            energinet_meta: FeedMeta::default(),
            ukpn_meta: FeedMeta::default(),
            entsog_meta: FeedMeta::default(),
            ripe_ris_meta: FeedMeta::default(),
            deep_space_events: Vec::new(),
            fireball_meta: FeedMeta::default(),
            sentry_meta: FeedMeta::default(),
            gw_meta: FeedMeta::default(),
            fink_meta: FeedMeta::default(),
            climate_baseline: research_beta::ClimateBaseline::default(),
            climate_meta: FeedMeta::default(),
            humanitarian_alerts: Vec::new(),
            ifrc_meta: FeedMeta::default(),
            who_meta: FeedMeta::default(),
            country_refs: Vec::new(),
            unhcr_wb_meta: FeedMeta::default(),
            ground_activities: Vec::new(),
            cbp_meta: FeedMeta::default(),
            gbfs_meta: FeedMeta::default(),
            fuel_ev_meta: FeedMeta::default(),
            city_activity_meta: FeedMeta::default(),
            bio_sightings: Vec::new(),
            biosphere_meta: FeedMeta::default(),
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
            global_weather: init_global_wx,
            global_weather_meta: init_global_wx_meta,
            global_sat_weather: init_sat_wx,
            sat_weather_meta: init_sat_wx_meta,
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
            regional_weather_cache: HashMap::new(),
            regional_weather_gen: 0,
            pinpoint_weather_gen: 0,
            local_radar_key: None,
            pinpoint_weather_key: None,
            metar_bbox_key: None,
            viewport_aircraft_key: None,
            viewport_aircraft_ts: None,
            #[cfg(not(target_arch = "wasm32"))]
            open_meteo_cooldown_until: None,
            global_events: Vec::new(),
            events_meta: FeedMeta::default(),
            internet_outages: Vec::new(),
            outage_meta: FeedMeta::default(),
            gps_jam_zones: Vec::new(),
            gpsjam_meta: FeedMeta::default(),
            news_items: Vec::new(),
            news_meta: FeedMeta::default(),
            power_plants: load_global_power_plants(),
            energy_meta: FeedMeta {
                status: FeedStatus::Cached,
                source: "IAEA-PRIS+WRI".to_string(),
                last_updated: Some(Utc::now()),
                last_error: None,
            },
            radiation_sensors: Vec::new(),
            radiation_meta: FeedMeta::default(),
            financial_hubs: load_global_financial_hubs(),
            macro_snapshot: GlobalMacroSnapshot::default(),
            finance_meta: FeedMeta::default(),
            datacenters: Vec::new(),
            datacenters_meta: FeedMeta::default(),
            near_earth_objects: Vec::new(),
            neo_meta: FeedMeta::default(),
            air_quality_stations: Vec::new(),
            openaq_meta: FeedMeta::default(),
            wave2: wave2_state::Wave2State::default(),
            street_labels: Vec::new(),
            last_street_tile: None,
            street_patch: streets::StreetMapPatch::empty(),
            street_tile_cache: HashMap::new(),
            street_patch_key: None,
            street_patch_gen: 0,
            vector_scene: vector_tiles::VectorMapScene::empty(),
            vector_tile_cache: vector_tiles::VectorTileRamCache::new(
                vector_tiles::DEFAULT_RAM_VTILE_CAPACITY,
            ),
            vector_tiles_inflight: HashSet::new(),
            vector_scene_key: None,
            vector_scene_gen: 0,
            openfreemap_tile_template: None,
            sat_tiles: satellite_tiles::SatelliteTileQueue::default(),
            nadir_tiles: satellite_tiles::NadirTileCache::new(),
            ticker_alerts: Vec::new(),
            ticker_dirty: true,
            selected: Some(SelectedTarget::Satellite(ISS_NORAD_ID)),
            dossier_open: false,
            track_iss: false,
            elapsed_sec: 0.0,
            feed_generation: Arc::new(AtomicU64::new(0)),
            active_relay_url: None,
            health: health::HealthRegistry::shared(),
            backend_status: None,
            news_preset_active: false,
            active_news_filter: news::NewsFilter::All,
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

        // 6b. Geolocated World & Military News (6 slots normally, 12 when news preset active, rotating across regions)
        let news_budget = if self.news_preset_active { 12usize } else { 6usize };
        let mut by_region: Vec<(&str, Vec<&NewsItem>)> = Vec::new();
        for item in &self.news_items {
            let reg = if item.macro_region.is_empty() {
                "GLOBAL"
            } else {
                item.macro_region.as_str()
            };
            if let Some((_, list)) = by_region.iter_mut().find(|(r, _)| *r == reg) {
                list.push(item);
            } else {
                by_region.push((reg, vec![item]));
            }
        }
        let mut picked_news: Vec<&NewsItem> = Vec::with_capacity(news_budget);
        let mut round = 0usize;
        while picked_news.len() < news_budget {
            let mut added_any = false;
            for (_, list) in &by_region {
                if picked_news.len() >= news_budget {
                    break;
                }
                if let Some(item) = list.get(round) {
                    picked_news.push(*item);
                    added_any = true;
                }
            }
            if !added_any {
                break;
            }
            round += 1;
        }
        for item in picked_news {
            let rank = if self.news_preset_active {
                if item.is_military_related { 88 } else { 80 }
            } else if item.is_military_related {
                76
            } else {
                52
            };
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
        alerts.truncate(if self.news_preset_active { 24 } else { 18 });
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

#[cfg(not(target_arch = "wasm32"))]
static FEEDS_PAUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(target_arch = "wasm32"))]
fn feeds_pause_notify() -> &'static tokio::sync::Notify {
    static NOTIFY: std::sync::OnceLock<tokio::sync::Notify> = std::sync::OnceLock::new();
    NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// Pause or resume background network/WebSocket feed polling (used by live wallpaper auto-pause).
/// While paused, feed loops park cleanly on a `tokio::sync::Notify` (0% CPU, 0 network traffic),
/// and active WebSockets disconnect immediately; unpausing wakes all tasks so live telemetry resumes.
#[cfg(not(target_arch = "wasm32"))]
pub fn set_feeds_paused(paused: bool) {
    let prev = FEEDS_PAUSED.swap(paused, Ordering::SeqCst);
    if prev != paused {
        feeds_pause_notify().notify_waiters();
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn is_feeds_paused() -> bool {
    FEEDS_PAUSED.load(Ordering::Relaxed)
}

#[cfg(not(target_arch = "wasm32"))]
async fn wait_while_feeds_paused() {
    while FEEDS_PAUSED.load(Ordering::Acquire) {
        let notified = feeds_pause_notify().notified();
        if !FEEDS_PAUSED.load(Ordering::Acquire) {
            break;
        }
        notified.await;
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn wait_until_feeds_paused() {
    while !FEEDS_PAUSED.load(Ordering::Acquire) {
        let notified = feeds_pause_notify().notified();
        if FEEDS_PAUSED.load(Ordering::Acquire) {
            break;
        }
        notified.await;
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn feed_sleep(dur: std::time::Duration) {
    tokio::time::sleep(dur).await;
    wait_while_feeds_paused().await;
}

#[allow(dead_code)]
fn shared_health(state: &SharedTelemetry) -> health::SharedHealthRegistry {
    state
        .lock()
        .map(|g| Arc::clone(&g.health))
        .unwrap_or_else(|_| health::HealthRegistry::shared())
}

#[cfg(not(target_arch = "wasm32"))]
fn response_cache_tag(resp: &reqwest::Response) -> String {
    resp.headers()
        .get("x-terra-cache")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string()
}

#[cfg(not(target_arch = "wasm32"))]
fn transport_for_relay(relay: &Option<String>) -> health::TransportKind {
    if relay.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        health::TransportKind::Relay
    } else {
        health::TransportKind::Direct
    }
}

fn prune_stale_ships(ships: &mut HashMap<u64, Ship>) {
    let cutoff = Utc::now() - chrono::Duration::minutes(25);
    ships.retain(|_, v| v.updated_utc > cutoff);
}

/// Route through self-hosted `terra-relay` when configured, falling back transparently to `direct`.
#[allow(dead_code)]
fn relay_or(relay: Option<&str>, path: &str, direct: impl Into<String>) -> String {
    if let Some(base) = relay.filter(|s| !s.trim().is_empty()) {
        format!("{}{path}", base.trim_end_matches('/'))
    } else {
        direct.into()
    }
}

fn percent_encode_param(input: &str) -> String {
    input
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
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
            let workers = if cfg.wallpaper_mode { 2 } else { 3 };
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(workers)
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
    let health_reg = shared_health(&state);
    if let Ok(mut g) = state.lock() {
        g.active_relay_url = relay_url.clone();
    }
    // Configure optional-key health states honestly at boot
    if let Ok(mut hr) = health_reg.write() {
        let has_firms = cfg.nasa_firms_key.as_deref().is_some_and(|s| !s.trim().is_empty())
            || std::env::var("NASA_FIRMS_KEY").ok().is_some_and(|s| !s.trim().is_empty());
        let has_acled = cfg.acled_api_key.as_deref().is_some_and(|s| !s.trim().is_empty())
            || std::env::var("ACLED_KEY").ok().is_some_and(|s| !s.trim().is_empty());
        let has_ais = cfg.aisstream_api_key.as_deref().is_some_and(|s| !s.trim().is_empty())
            || std::env::var("AISSTREAM_API_KEY").ok().is_some_and(|s| !s.trim().is_empty());
        let has_openaq = cfg.openaq_api_key.as_deref().is_some_and(|s| !s.trim().is_empty())
            || std::env::var("OPENAQ_API_KEY").ok().is_some_and(|s| !s.trim().is_empty());
        if !has_firms {
            hr.set_state("hazards.firms", health::EndpointState::NeedsKey);
        }
        if !has_acled {
            hr.set_state("hazards.acled", health::EndpointState::NeedsKey);
        }
        if !has_ais {
            hr.set_state("maritime.aisstream", health::EndpointState::NeedsKey);
        }
        if !has_openaq {
            hr.set_state("intel.openaq", health::EndpointState::NeedsKey);
        }
        if relay_url.is_none() {
            hr.set_state("relay.status", health::EndpointState::Disabled);
        }
    }

    // 0a. Relay status poller (`/api/system/status` with graceful fallback to legacy `/health`)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let health_reg = Arc::clone(&health_reg);
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            while is_active_gen(&gen_arc, my_gen) {
                if let Ok(mut hr) = health_reg.write() {
                    hr.recompute_states(Utc::now());
                }
                if let Some(ref rbase) = relay {
                    let base = rbase.trim_end_matches('/');
                    let t0 = std::time::Instant::now();
                    let status_url = format!("{base}/api/system/status");
                    let mut got_snap: Option<health::BackendStatusSnapshot> = None;
                    let mut last_http: Option<u16> = None;
                    let mut last_err: Option<String> = None;
                    match client
                        .get(&status_url)
                        .timeout(std::time::Duration::from_secs(6))
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => {
                            let rtt = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            last_http = Some(resp.status().as_u16());
                            if let Ok(txt) = resp.text().await {
                                got_snap = health::BackendStatusSnapshot::from_status_json(&txt, rtt);
                            }
                        }
                        Ok(resp) if resp.status().as_u16() == 404 => {
                            // Legacy terra-relay fallback: poll `/health` and mark `legacy_relay = true`
                            let h_url = format!("{base}/health");
                            let t1 = std::time::Instant::now();
                            match client
                                .get(&h_url)
                                .timeout(std::time::Duration::from_secs(6))
                                .send()
                                .await
                            {
                                Ok(hr_resp) if hr_resp.status().is_success() => {
                                    let rtt = t1.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                    last_http = Some(hr_resp.status().as_u16());
                                    if let Ok(txt) = hr_resp.text().await {
                                        got_snap = health::BackendStatusSnapshot::from_legacy_health_json(&txt, rtt);
                                    }
                                }
                                Ok(hr_resp) => {
                                    last_http = Some(hr_resp.status().as_u16());
                                    last_err = Some(format!("relay /health HTTP {}", hr_resp.status().as_u16()));
                                }
                                Err(e) => {
                                    last_err = Some(format!("relay /health: {e}"));
                                }
                            }
                        }
                        Ok(resp) => {
                            last_http = Some(resp.status().as_u16());
                            last_err = Some(format!("relay /api/system/status HTTP {}", resp.status().as_u16()));
                        }
                        Err(e) => {
                            last_err = Some(format!("relay status: {e}"));
                        }
                    }

                    if let Some(snap) = got_snap {
                        let rtt = snap.rtt_ms;
                        let ver = snap.version.clone();
                        if let Ok(mut hr) = health_reg.write() {
                            hr.relay_version = Some(ver);
                            hr.record_ok(
                                "relay.status",
                                snap.feeds.len(),
                                health::TransportKind::Relay,
                                Some(rtt),
                                last_http,
                                if snap.legacy_relay { "LEGACY" } else { "LIVE" },
                                Utc::now(),
                            );
                        }
                        if let Ok(mut g) = state.lock() {
                            g.backend_status = Some(snap);
                        }
                    } else {
                        health::record_error_shared(
                            &health_reg,
                            "relay.status",
                            last_http,
                            last_err.as_deref().unwrap_or("relay status unreachable"),
                            health::TransportKind::Relay,
                            false,
                        );
                        if let Ok(mut g) = state.lock() {
                            if let Some(ref mut prev) = g.backend_status {
                                prev.connected = false;
                            }
                        }
                    }
                }
                feed_sleep(std::time::Duration::from_secs(15)).await;
            }
        });
    }

    // 0. Deferred 512 MiB local SSD vector-tile LRU sweeper (runs once 12s after startup, off-thread)
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(12)).await;
        let _ = tokio::task::spawn_blocking(|| {
            if let Some(root) = vector_tiles::disk_vcache_root() {
                let (removed, remaining) = vector_tiles::enforce_disk_vcache_budget_at(
                    &root,
                    vector_tiles::DEFAULT_DISK_VCACHE_MAX_BYTES,
                    vector_tiles::DEFAULT_DISK_VCACHE_TRIM_BYTES,
                );
                if removed > 0 {
                    log::info!(
                        "Vector SSD LRU trimmed {removed} old tiles (now {:.1} MiB / {:.0} MiB cap)",
                        remaining as f64 / (1024.0 * 1024.0),
                        vector_tiles::DEFAULT_DISK_VCACHE_MAX_BYTES as f64 / (1024.0 * 1024.0),
                    );
                }
            }
        })
        .await;
    });

    // 1. Satellites (CelesTrak GP/OMM + SatNOGS DB & IvanStanojevic live TLE fallbacks + 4h disk cache!)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let mut first_pass = true;
            while is_active_gen(&gen_arc, my_gen) {
                // Skip hammering upstream on quick restarts if we already loaded a fresh (<3h) rich disk cache
                let cache_fresh = first_pass
                    && crate::config::read_cache_file("satellites_gp.json", 3 * 3600).is_some()
                    && state.lock().map(|g| g.satellites.len() >= 120).unwrap_or(false);
                first_pass = false;

                let mut fetched_live_count = 0usize;
                let mut rate_limited = false;

                if !cache_fresh {
                    // Fast path: when self-hosted `terra-relay` is configured, grab the entire
                    // pre-merged SGP4 orbital catalog in ONE tiny request instead of 10 upstream hits!
                    let mut relay_ok = false;
                    if let Some(ref rbase) = relay {
                        let url = format!("{}/api/satellites/all", rbase.trim_end_matches('/'));
                        if let Ok(resp) = client
                            .get(&url)
                            .timeout(std::time::Duration::from_secs(8))
                            .send()
                            .await
                        {
                            if resp.status().is_success() {
                                if let Ok(body) = resp.text().await {
                                    let parsed = satellites::parse_cached_satellites_json(&body);
                                    if parsed.len() >= 25 {
                                        fetched_live_count += parsed.len();
                                        relay_ok = true;
                                        if let Ok(mut g) = state.lock() {
                                            merge_satellites(&mut g.satellites, parsed);
                                            g.sat_meta.status = FeedStatus::Propagated;
                                            g.sat_meta.source = "TERRA-RELAY+SGP4".to_string();
                                            g.sat_meta.last_updated = Some(Utc::now());
                                            g.sat_meta.last_error = None;
                                        }
                                        crate::config::write_cache_file(
                                            "satellites_gp.json",
                                            body.as_bytes(),
                                        );
                                    }
                                }
                            }
                        }
                    }

                    if !relay_ok {
                    // Fetch fast live TLE mirrors (SatNOGS DB + Ivan Stanojevic) IMMEDIATELY in parallel
                    // with CelesTrak so 500+ categorized SGP4 satellites appear within ~2 seconds even
                    // when CelesTrak is slow or rate-limiting!
                    let iv1 = client
                        .get(satellites::ivanstanojevic_tle_url(1, 100))
                        .timeout(std::time::Duration::from_secs(8))
                        .send();
                    let iv2 = client
                        .get(satellites::ivanstanojevic_tle_url(2, 100))
                        .timeout(std::time::Duration::from_secs(8))
                        .send();
                    let sn = client
                        .get(satellites::satnogs_tle_url())
                        .timeout(std::time::Duration::from_secs(10))
                        .send();
                    let ct_probe = client
                        .get(satellites::celestrak_url("stations", relay.as_deref()))
                        .header("Accept", "application/json")
                        .timeout(std::time::Duration::from_secs(4))
                        .send();

                    let (iv1_r, iv2_r, sn_r, ct_probe_r) = tokio::join!(iv1, iv2, sn, ct_probe);
                    let mut initial_live = Vec::new();
                    for r in [iv1_r, iv2_r] {
                        if let Ok(resp) = r {
                            if resp.status().is_success() {
                                if let Ok(body) = resp.text().await {
                                    initial_live
                                        .extend(satellites::parse_ivanstanojevic_tle_json(&body));
                                }
                            }
                        }
                    }
                    if let Ok(resp) = sn_r {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                initial_live.extend(satellites::parse_satnogs_tle_json(&body, 500));
                            }
                        }
                    }
                    let mut celestrak_reachable = false;
                    if let Ok(resp) = ct_probe_r {
                        if resp.status().is_success() {
                            celestrak_reachable = true;
                            if let Ok(body) = resp.text().await {
                                initial_live.extend(satellites::parse_celestrak_json(
                                    &body,
                                    satellites::SatelliteCategory::SpaceStation,
                                ));
                            }
                        } else if matches!(resp.status().as_u16(), 403 | 429) {
                            rate_limited = true;
                        }
                    }

                    if !initial_live.is_empty() {
                        fetched_live_count += initial_live.len();
                        let source_tag = if celestrak_reachable {
                            "CELESTRAK+SATNOGS".to_string()
                        } else {
                            "SATNOGS+TLE+SGP4".to_string()
                        };
                        if let Ok(mut g) = state.lock() {
                            merge_satellites(&mut g.satellites, initial_live);
                            g.sat_meta.status = FeedStatus::Propagated;
                            g.sat_meta.source = source_tag.clone();
                            g.sat_meta.last_updated = Some(Utc::now());
                            g.sat_meta.last_error = None;
                        }
                    }

                    // If CelesTrak responded cleanly to the probe, enrich with the remaining CelesTrak groups
                    if celestrak_reachable {
                        for &(group, cat) in satellites::CELESTRAK_GROUPS.iter().skip(1) {
                            if !is_active_gen(&gen_arc, my_gen) {
                                return;
                            }
                            let url = satellites::celestrak_url(group, relay.as_deref());
                            match client
                                .get(&url)
                                .header("Accept", "application/json")
                                .timeout(std::time::Duration::from_secs(5))
                                .send()
                                .await
                            {
                                Ok(resp) if resp.status().is_success() => {
                                    if let Ok(body) = resp.text().await {
                                        let parsed = satellites::parse_celestrak_json(&body, cat);
                                        if !parsed.is_empty() {
                                            fetched_live_count += parsed.len();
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
                                Ok(resp) if matches!(resp.status().as_u16(), 403 | 429) => {
                                    rate_limited = true;
                                    break;
                                }
                                _ => break,
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                        }
                    }

                    // Persist catalog to disk cache so future launches start instantaneously with 500+ satellites!
                    if fetched_live_count > 0 {
                        let cached_json = state
                            .lock()
                            .ok()
                            .and_then(|g| satellites::serialize_satellites_cache(&g.satellites));
                        if let Some(json) = cached_json {
                            crate::config::write_cache_file("satellites_gp.json", json.as_bytes());
                        }
                    }
                    }
                } else if let Ok(mut g) = state.lock() {
                    g.sat_meta.status = FeedStatus::Propagated;
                }

                let wait_secs = if rate_limited && fetched_live_count == 0 {
                    1800
                } else {
                    7200
                };
                feed_sleep(std::time::Duration::from_secs(wait_secs)).await;
            }
        });
    }

    // 2. NOAA SWPC Space Weather Suite (Solar Wind, IMF Mag, GOES X-Ray, R/S/G Scales, OVATION Aurora, Kp, Alerts)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let mut cycle = 0u64;
            while is_active_gen(&gen_arc, my_gen) {
                let r_opt = relay.as_deref();
                // Fast tiny telemetry every 3 min: Solar Wind, IMF Bz, GOES X-Ray, NOAA Scales
                let wind_speed = match client
                    .get(relay_or(r_opt, "/api/space/solar-wind-speed", space_weather::solar_wind_speed_url()))
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() => r
                        .text()
                        .await
                        .ok()
                        .and_then(|b| space_weather::parse_solar_wind_speed(&b)),
                    _ => None,
                };
                let wind_mag = match client
                    .get(relay_or(r_opt, "/api/space/solar-wind-mag", space_weather::solar_wind_mag_url()))
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() => r
                        .text()
                        .await
                        .ok()
                        .and_then(|b| space_weather::parse_solar_wind_mag(&b)),
                    _ => None,
                };
                let xray = match client
                    .get(relay_or(r_opt, "/api/space/xray", space_weather::xray_flares_url()))
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() => r
                        .text()
                        .await
                        .ok()
                        .and_then(|b| space_weather::parse_xray_flares_latest(&b)),
                    _ => None,
                };
                let scales = match client
                    .get(relay_or(r_opt, "/api/space/scales", space_weather::noaa_scales_url()))
                    .send()
                    .await
                {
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
                let health_reg = shared_health(&state);
                let tr = transport_for_relay(&relay);
                if cycle % 2 == 0 {
                    let mut kp = state.lock().map(|g| g.aurora.kp_index).unwrap_or(1.0);
                    if let Ok(resp) = client
                        .get(relay_or(r_opt, "/api/space/kp", space_weather::kp_index_url()))
                        .send()
                        .await
                    {
                        let code = resp.status().as_u16();
                        let ctag = response_cache_tag(&resp);
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                if let Some(v) = space_weather::parse_kp_index(&body) {
                                    kp = v;
                                    health::record_ok_shared(&health_reg, "space.kp", 1, tr, None, Some(code), &ctag);
                                }
                            }
                        } else {
                            health::record_error_shared(&health_reg, "space.kp", Some(code), &format!("SWPC Kp HTTP {code}"), tr, false);
                        }
                    }
                    match client
                        .get(relay_or(r_opt, "/api/space/aurora", space_weather::ovation_aurora_url()))
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => {
                            let code = resp.status().as_u16();
                            let ctag = response_cache_tag(&resp);
                            if let Ok(body) = resp.text().await {
                                let prev_v = state.lock().map(|g| g.aurora.version).unwrap_or(0);
                                if let Some(grid) =
                                    space_weather::parse_ovation_aurora(&body, prev_v, kp)
                                {
                                    health::record_ok_shared(&health_reg, "space.aurora", 1, tr, None, Some(code), &ctag);
                                    if let Ok(mut g) = state.lock() {
                                        g.aurora = grid;
                                        g.aurora_meta.mark_live("NOAA-OVATION");
                                    }
                                }
                            }
                        }
                        Ok(resp) => {
                            let code = resp.status().as_u16();
                            health::record_error_shared(&health_reg, "space.aurora", Some(code), &format!("NOAA-OVATION HTTP {code}"), tr, false);
                            if let Ok(mut g) = state.lock() {
                                g.aurora_meta.mark_http_error(code, "NOAA-OVATION");
                            }
                        }
                        Err(e) => {
                            health::record_error_shared(&health_reg, "space.aurora", None, &format!("NOAA-OVATION: {e}"), tr, false);
                            if let Ok(mut g) = state.lock() {
                                g.aurora_meta.mark_net_error(format!("NOAA-OVATION: {e}"));
                            }
                        }
                    }

                    if let Ok(resp) = client
                        .get(relay_or(r_opt, "/api/space/alerts", space_weather::swpc_alerts_url()))
                        .send()
                        .await
                    {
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
                feed_sleep(std::time::Duration::from_secs(180)).await;
            }
        });
    }

    // 3. NASA Deep Space Network Now (dsn.xml every 15s)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let health_reg = shared_health(&state);
            let tr = transport_for_relay(&relay);
            while is_active_gen(&gen_arc, my_gen) {
                let t0 = std::time::Instant::now();
                match client
                    .get(relay_or(relay.as_deref(), "/api/space/dsn", space_weather::nasa_dsn_url()))
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        let code = resp.status().as_u16();
                        let ctag = response_cache_tag(&resp);
                        let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                        if let Ok(body) = resp.text().await {
                            let links = space_weather::parse_nasa_dsn_xml(&body);
                            health::record_ok_shared(&health_reg, "space.dsn", links.len(), tr, Some(lat), Some(code), &ctag);
                            if let Ok(mut g) = state.lock() {
                                g.dsn_links = links;
                                g.dsn_meta.mark_live("NASA-DSN-NOW");
                                g.ticker_dirty = true;
                            }
                        }
                    }
                    Ok(resp) => {
                        let code = resp.status().as_u16();
                        health::record_error_shared(&health_reg, "space.dsn", Some(code), &format!("NASA-DSN HTTP {code}"), tr, false);
                        if let Ok(mut g) = state.lock() {
                            g.dsn_meta.mark_http_error(code, "NASA-DSN");
                        }
                    }
                    Err(e) => {
                        health::record_error_shared(&health_reg, "space.dsn", None, &format!("NASA-DSN: {e}"), tr, false);
                        if let Ok(mut g) = state.lock() {
                            g.dsn_meta.mark_net_error(format!("NASA-DSN: {e}"));
                        }
                    }
                }
                feed_sleep(std::time::Duration::from_secs(15)).await;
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
            let health_reg = shared_health(&state);
            let tr = transport_for_relay(&relay);
            while is_active_gen(&gen_arc, my_gen) {
                let url = space_weather::launches_upcoming_url(relay.as_deref());
                let mut wait_secs = 1800u64;
                let t0 = std::time::Instant::now();
                match client.get(&url).header("Accept", "application/json").send().await {
                    Ok(resp) if resp.status().is_success() => {
                        let code = resp.status().as_u16();
                        let ctag = response_cache_tag(&resp);
                        let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                        if let Ok(body) = resp.text().await {
                            let launches = space_weather::parse_launch_library_upcoming(&body);
                            health::record_ok_shared(&health_reg, "space.launches", launches.len(), tr, Some(lat), Some(code), &ctag);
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
                        health::record_error_shared(&health_reg, "space.launches", Some(code), &format!("LaunchLib2 HTTP {code}"), tr, false);
                        if let Ok(mut g) = state.lock() {
                            g.launch_meta.mark_http_error(code, "LaunchLib2");
                        }
                    }
                    Err(e) => {
                        health::record_error_shared(&health_reg, "space.launches", None, &format!("LaunchLib2: {e}"), tr, false);
                        if let Ok(mut g) = state.lock() {
                            g.launch_meta.mark_net_error(format!("LaunchLib2: {e}"));
                        }
                    }
                }
                feed_sleep(std::time::Duration::from_secs(wait_secs)).await;
            }
        });
    }

    // 4. Aircraft ADS-B (OpenSky 45s polite + 5-min 429 cooldown, 20 global hubs incl. Scotland/Norway/Sweden + per-hub adsb.fi fallback)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            // 20 globally balanced ADS-B hubs covering EVERY inhabited continent, Scotland, Norway, Sweden & major air corridors
            let hubs: &[(f64, f64)] = &[
                (50.85, 2.80),    // Western Europe (London/Paris/AMS/FRA)
                (56.40, -4.10),   // Scotland & Northern UK (EDI/GLA/ABZ/INV/BFS)
                (60.45, 5.80),    // Western Norway & North Sea (BGO/SVG/OSL/TRD)
                (59.65, 17.92),   // Sweden / Finland / Baltic (ARN/HEL/GOT)
                (55.80, 10.50),   // Denmark / Skagerrak / N. Germany (CPH/HAM/BLL)
                (67.30, 15.50),   // Northern Norway / Lapland (BOO/TOS/KRN/RVN)
                (47.80, 12.20),   // Central Europe (Munich/Zurich/Milan/Vienna)
                (40.47, -3.57),   // Iberia / W. Med (MAD/BCN/LIS)
                (40.64, -73.78),  // US East Coast (NYC/BOS/DC)
                (33.94, -118.40), // US West Coast (LAX/SFO/LAS)
                (41.98, -87.90),  // US Midwest / Canada (ORD/YYZ)
                (35.55, 139.78),  // Japan / Korea (HND/NRT/ICN)
                (25.25, 55.36),   // Middle East (DXB/DOH/AUH)
                (1.36, 103.99),   // SE Asia (SIN/KUL/BKK)
                (-33.95, 151.18), // Australia (SYD/MEL)
                (-23.43, -46.47), // South America East (GRU/GIG)
                (-34.82, -58.54), // South America South (EZE/SCL)
                (-26.14, 28.25),  // Southern Africa (JNB)
                (30.12, 31.41),   // North Africa / East Med (CAI/TLV/IST)
                (19.09, 72.87),   // India / South Asia (BOM/DEL)
            ];
            let mut hub_idx = 0usize;
            let mut opensky_cooldown_until = std::time::Instant::now();
            let mut last_opensky_fetch: Option<std::time::Instant> = None;

            while is_active_gen(&gen_arc, my_gen) {
                // Fast path: when self-hosted `terra-relay` is configured, download the entire
                // pre-merged global airspace (20 hubs + OpenSky + military) in ONE single request!
                // Eliminates all client-side 429s and cuts bandwidth by 10x.
                if let Some(ref rbase) = relay {
                    let url = aircraft::relay_global_aircraft_url(rbase);
                    if let Ok(resp) = client
                        .get(&url)
                        .timeout(std::time::Duration::from_secs(8))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                if let Some((src, parsed)) =
                                    aircraft::parse_relay_global_aircraft(&body)
                                {
                                    if !parsed.is_empty() {
                                        let mut cache_bytes: Option<Vec<u8>> = None;
                                        if let Ok(mut g) = state.lock() {
                                            let now_utc = Utc::now();
                                            let cutoff =
                                                now_utc - chrono::Duration::seconds(240);
                                            let gnd_cutoff =
                                                now_utc - chrono::Duration::seconds(75);
                                            let mut by_id: HashMap<String, Aircraft> = g
                                                .aircraft
                                                .drain(..)
                                                .filter(|old| {
                                                    let min_ts = if old.on_ground || old.alt_m < 600.0 {
                                                        gnd_cutoff
                                                    } else {
                                                        cutoff
                                                    };
                                                    old.updated_utc > min_ts
                                                })
                                                .map(|a| (a.icao24.clone(), a))
                                                .collect();
                                            for ac in parsed {
                                                aircraft::merge_aircraft_into(&mut by_id, ac);
                                            }
                                            g.aircraft = by_id.into_values().collect();
                                            g.air_meta.mark_live(format!("RELAY/{src}"));
                                            cache_bytes = Some(body.into_bytes());
                                        }
                                        if let Some(b) = cache_bytes {
                                            crate::config::write_cache_file(
                                                "aircraft_snapshot.json",
                                                &b,
                                            );
                                        }
                                        tokio::time::sleep(std::time::Duration::from_secs(15))
                                            .await;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                }

                let mut combined: HashMap<String, Aircraft> = HashMap::new();
                let mut source_label = String::new();
                let now_inst = std::time::Instant::now();

                let should_poll_opensky = now_inst >= opensky_cooldown_until
                    && last_opensky_fetch.map_or(true, |t| t.elapsed().as_secs() >= 45);

                // Query OpenSky AND ADSB.lol military + 4 rotating global hubs IN PARALLEL,
                // tracking which hubs failed/429'd so opendata.adsb.fi covers EVERY missed hub!
                let batch_hubs = [
                    hubs[hub_idx % hubs.len()],
                    hubs[(hub_idx + 1) % hubs.len()],
                    hubs[(hub_idx + 2) % hubs.len()],
                    hubs[(hub_idx + 3) % hubs.len()],
                ];
                hub_idx = hub_idx.wrapping_add(4);

                let opensky_fut = async {
                    if !should_poll_opensky {
                        return (None, false);
                    }
                    let req = client
                        .get(aircraft::opensky_url(relay.as_deref()))
                        .timeout(std::time::Duration::from_secs(12));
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

                let mut adsb_reqs: Vec<(String, &'static str, Option<(f64, f64)>)> = vec![
                    (aircraft::adsblol_mil_url(relay.as_deref()), "ADSB.LOL-MIL", None),
                    (aircraft::adsblol_ladd_url(relay.as_deref()), "ADSB.LOL", None),
                    (aircraft::adsblol_pia_url(relay.as_deref()), "ADSB.LOL", None),
                ];
                // Distribute the 4 rotating hubs across airplanes.live, adsb.fi v3, adsb.one, and adsb.lol
                // so every provider stays well under 1 req/s while we merge all 4 volunteer meshes!
                for (i, &(hlat, hlon)) in batch_hubs.iter().enumerate() {
                    let (url, tag) = match (hub_idx + i) % 4 {
                        0 => (aircraft::airplanes_live_point_url(hlat, hlon, 250), "AIRPLANES.LIVE"),
                        1 => (aircraft::adsbfi_point_url(hlat, hlon, 250), "ADSB.FI"),
                        2 => (aircraft::adsbone_point_url(hlat, hlon, 250), "ADSB.ONE"),
                        _ => (aircraft::adsblol_point_url(hlat, hlon, 250, relay.as_deref()), "ADSB.LOL"),
                    };
                    adsb_reqs.push((url, tag, Some((hlat, hlon))));
                }
                let adsb_fut = futures_util::future::join_all(adsb_reqs.into_iter().map(
                    |(u, tag, hub_coord)| {
                        let c = client.clone();
                        async move {
                            let body = match c
                                .get(&u)
                                .timeout(std::time::Duration::from_secs(6))
                                .send()
                                .await
                            {
                                Ok(resp) if resp.status().is_success() => resp.text().await.ok(),
                                _ => None,
                            };
                            (tag, hub_coord, body)
                        }
                    },
                ));

                let ((opensky_body, opensky_429), adsb_results) =
                    tokio::join!(opensky_fut, adsb_fut);

                if opensky_429 {
                    opensky_cooldown_until = now_inst + std::time::Duration::from_secs(300);
                    if let Ok(mut g) = state.lock() {
                        g.air_meta.last_error =
                            Some("OpenSky HTTP 429; using airplanes.live+ADSB.fi+ADSB.one+ADSB.lol hubs for 5m".to_string());
                    }
                }
                if let Some(body) = opensky_body {
                    let parsed = aircraft::parse_opensky_states(&body);
                    if !parsed.is_empty() {
                        source_label = "OPENSKY".to_string();
                        for ac in parsed {
                            aircraft::merge_aircraft_into(&mut combined, ac);
                        }
                    }
                }

                let mut missed_hubs: Vec<(f64, f64)> = Vec::new();
                for (tag, hub_coord, body_opt) in adsb_results {
                    let mut parsed_any = false;
                    if let Some(body) = body_opt {
                        let parsed = aircraft::parse_adsblol_v2(&body, tag);
                        parsed_any = !parsed.is_empty();
                        for ac in parsed {
                            aircraft::merge_aircraft_into(&mut combined, ac);
                        }
                        if parsed_any {
                            let short_tag = tag.strip_suffix("-MIL").unwrap_or(tag);
                            if source_label.is_empty() {
                                source_label = short_tag.to_string();
                            } else if !source_label.contains(short_tag) {
                                source_label.push('+');
                                source_label.push_str(short_tag);
                            }
                        }
                    }
                    if !parsed_any {
                        if let Some(hc) = hub_coord {
                            missed_hubs.push(hc);
                        }
                    }
                }

                // Per-hub polite fallback to opendata.adsb.fi v3 / airplanes.live (1.05s spacing) for ANY missed hub!
                if !missed_hubs.is_empty() {
                    for (fi_idx, (hlat, hlon)) in missed_hubs.into_iter().take(4).enumerate() {
                        if fi_idx > 0 {
                            tokio::time::sleep(std::time::Duration::from_millis(1080)).await;
                        }
                        let (u, tag) = if fi_idx % 2 == 0 {
                            (aircraft::adsbfi_point_url(hlat, hlon, 250), "ADSB.FI")
                        } else {
                            (aircraft::airplanes_live_point_url(hlat, hlon, 250), "AIRPLANES.LIVE")
                        };
                        if let Ok(resp) = client
                            .get(&u)
                            .timeout(std::time::Duration::from_secs(6))
                            .send()
                            .await
                        {
                            if resp.status().is_success() {
                                if let Ok(body) = resp.text().await {
                                    for ac in aircraft::parse_adsblol_v2(&body, tag) {
                                        aircraft::merge_aircraft_into(&mut combined, ac);
                                    }
                                    if source_label.is_empty() {
                                        source_label = tag.to_string();
                                    } else if !source_label.contains(tag) {
                                        source_label.push('+');
                                        source_label.push_str(tag);
                                    }
                                }
                            }
                        }
                    }
                }

                let mut snap_cache_bytes: Option<Vec<u8>> = None;
                if let Ok(mut g) = state.lock() {
                    if !combined.is_empty() {
                        // 240s retention preserves cruise tracks across 20-hub rotation,
                        // while landed/low-altitude tracks expire after 75s so shut-down transponders clear cleanly.
                        let now_utc = Utc::now();
                        let cutoff = now_utc - chrono::Duration::seconds(240);
                        let gnd_cutoff = now_utc - chrono::Duration::seconds(75);
                        let mut merged: HashMap<String, Aircraft> = g
                            .aircraft
                            .drain(..)
                            .filter(|old| {
                                let min_ts = if old.on_ground || old.alt_m < 600.0 {
                                    gnd_cutoff
                                } else {
                                    cutoff
                                };
                                old.updated_utc > min_ts
                            })
                            .map(|a| (a.icao24.clone(), a))
                            .collect();
                        for (_, ac) in combined.drain() {
                            aircraft::merge_aircraft_into(&mut merged, ac);
                        }
                        g.aircraft = merged.into_values().collect();
                        g.air_meta.mark_live(source_label.clone());
                        let snap = aircraft::RelayGlobalAircraftResponse {
                            updated_unix: now_utc.timestamp(),
                            source: source_label,
                            aircraft: g.aircraft.iter().map(Aircraft::to_wire).collect(),
                        };
                        snap_cache_bytes = serde_json::to_vec(&snap).ok();
                    }
                }
                if let Some(b) = snap_cache_bytes {
                    crate::config::write_cache_file("aircraft_snapshot.json", &b);
                }
                feed_sleep(std::time::Duration::from_secs(16)).await;
            }
        });
    }

    // 5a. Ships AIS (Fast unified `terra-relay` `/api/ships/global` when configured, else Digitraffic Finland REST)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let mut cycle = 0u64;
            while is_active_gen(&gen_arc, my_gen) {
                if let Some(ref rbase) = relay {
                    let gurl = ships::relay_global_ships_url(rbase);
                    if let Ok(resp) = client
                        .get(&gurl)
                        .timeout(std::time::Duration::from_secs(10))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                if let Some((src, parsed)) = ships::parse_relay_global_ships(&body) {
                                    if !parsed.is_empty() {
                                        if let Ok(mut g) = state.lock() {
                                            prune_stale_ships(&mut g.ships);
                                            for s in parsed {
                                                g.ships.insert(s.mmsi, s);
                                            }
                                            g.ship_meta.mark_live(format!("RELAY/{src}"));
                                        }
                                        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                }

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
                feed_sleep(std::time::Duration::from_secs(60)).await;
            }
        });
    }

    // 5b. Ships AIS (Open Waters AIS WebSocket — skipped when `terra-relay` already collects it 24/7!)
    if relay_url.is_none() {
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
            let mut chokepoint_idx = 0usize;

            while is_active_gen(&gen_arc, my_gen) {
                wait_while_feeds_paused().await;
                if !is_active_gen(&gen_arc, my_gen) {
                    return;
                }
                if let Ok((mut ws, _)) = tokio_tungstenite::connect_async(&ws_url).await {
                    let sub = ocean::openwaters_subscribe_json_idx(ow_key.is_some(), chokepoint_idx);
                    let mut last_rotate = std::time::Instant::now();
                    if ws.send(Message::Text(sub.into())).await.is_ok() {
                        backoff_secs = 5;
                        while is_active_gen(&gen_arc, my_gen) && !is_feeds_paused() {
                            // In anonymous mode, rotate across 8 major global maritime chokepoints every 55s
                            // so worldwide sea lanes populate cleanly even without an API key!
                            if ow_key.is_none() && last_rotate.elapsed().as_secs() >= 55 {
                                chokepoint_idx = chokepoint_idx.wrapping_add(1);
                                let next_sub = ocean::openwaters_subscribe_json_idx(false, chokepoint_idx);
                                if ws.send(Message::Text(next_sub.into())).await.is_err() {
                                    break;
                                }
                                last_rotate = std::time::Instant::now();
                            }
                            let next_msg = tokio::select! {
                                _ = wait_until_feeds_paused() => break,
                                res = tokio::time::timeout(
                                    std::time::Duration::from_secs(20),
                                    ws.next(),
                                ) => res,
                            };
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
                                        if let Some(mut ship) = ocean::parse_openwaters_ais_message(&s) {
                                            if let Ok(mut g) = state.lock() {
                                                if g.ships.len() > 15_000 {
                                                    prune_stale_ships(&mut g.ships);
                                                }
                                                // Preserve static ship metadata (name, Military/Fishing class, destination)
                                                if let Some(meta) = g.ship_meta_cache.get(&ship.mmsi) {
                                                    ship.apply_static_meta(meta);
                                                } else if let Some(prev) = g.ships.get(&ship.mmsi) {
                                                    if ship.name.is_empty() {
                                                        ship.name = prev.name.clone();
                                                    }
                                                    if ship.category == crate::feeds::ships::ShipCategory::Other {
                                                        ship.category = prev.category;
                                                    }
                                                    if ship.ship_type == 0 {
                                                        ship.ship_type = prev.ship_type;
                                                    }
                                                    if ship.destination.is_empty() {
                                                        ship.destination = prev.destination.clone();
                                                    }
                                                    if ship.length_m.is_none() {
                                                        ship.length_m = prev.length_m;
                                                    }
                                                }
                                                g.ships.insert(ship.mmsi, ship);
                                                let src = if ow_key.is_some() {
                                                    "OPENWATERS-GLOBAL".to_string()
                                                } else if g.ship_meta.source.contains("AISSTREAM") {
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
                                    // Idle timeout: verify generation and rotate chokepoint if anonymous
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
                wait_while_feeds_paused().await;
                if !is_active_gen(&gen_arc, my_gen) {
                    return;
                }
                match tokio_tungstenite::connect_async(ws_url).await {
                    Ok((mut ws, _)) => {
                        if ws.send(Message::Text(sub_payload.clone().into())).await.is_ok() {
                            backoff_secs = 5;
                            while is_active_gen(&gen_arc, my_gen) && !is_feeds_paused() {
                                let next_msg = tokio::select! {
                                    _ = wait_until_feeds_paused() => break,
                                    res = tokio::time::timeout(
                                        std::time::Duration::from_secs(45),
                                        ws.next(),
                                    ) => res,
                                };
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
                let mut argo_req = client.get(relay_or(
                    relay.as_deref(),
                    "/api/ocean/argovis",
                    ocean::argovis_url(Utc::now()),
                ));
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
                if let Ok(resp) = client
                    .get(relay_or(
                        relay.as_deref(),
                        "/api/ocean/gliders",
                        ocean::ioos_gliders_url(Utc::now()),
                    ))
                    .send()
                    .await
                {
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

                feed_sleep(std::time::Duration::from_secs(600)).await;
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
            let health_reg = shared_health(&state);
            let tr = transport_for_relay(&relay);
            let mut cycle = 0u64;
            while is_active_gen(&gen_arc, my_gen) {
                // USGS Earthquakes (every 60s)
                let t0 = std::time::Instant::now();
                match client
                    .get(relay_or(relay.as_deref(), "/api/events/quakes", events::usgs_quakes_url()))
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        let code = resp.status().as_u16();
                        let ctag = response_cache_tag(&resp);
                        let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                        if let Ok(body) = resp.text().await {
                            let quakes = events::parse_usgs_earthquakes(&body);
                            health::record_ok_shared(&health_reg, "hazards.quakes", quakes.len(), tr, Some(lat), Some(code), &ctag);
                            if let Ok(mut g) = state.lock() {
                                g.earthquakes = quakes;
                                g.quake_meta.mark_live("USGS-24H");
                                g.ticker_dirty = true;
                            }
                        }
                    }
                    Ok(resp) => {
                        let code = resp.status().as_u16();
                        health::record_error_shared(&health_reg, "hazards.quakes", Some(code), &format!("USGS HTTP {code}"), tr, false);
                        if let Ok(mut g) = state.lock() {
                            g.quake_meta.mark_http_error(code, "USGS");
                        }
                    }
                    Err(e) => {
                        health::record_error_shared(&health_reg, "hazards.quakes", None, &format!("USGS: {e}"), tr, false);
                        if let Ok(mut g) = state.lock() {
                            g.quake_meta.mark_net_error(format!("USGS: {e}"));
                        }
                    }
                }

                // NOAA NWS Extreme/Severe Alerts (every 2 min)
                if cycle % 2 == 0 {
                    let t1 = std::time::Instant::now();
                    match client
                        .get(relay_or(relay.as_deref(), "/api/events/nws", events::nws_alerts_url()))
                        .header("Accept", "application/geo+json")
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => {
                            let code = resp.status().as_u16();
                            let ctag = response_cache_tag(&resp);
                            let lat = t1.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(body) = resp.text().await {
                                let warnings = events::parse_nws_alerts(&body);
                                health::record_ok_shared(&health_reg, "weather.nws", warnings.len(), tr, Some(lat), Some(code), &ctag);
                                if let Ok(mut g) = state.lock() {
                                    g.weather_warnings = warnings;
                                    g.weather_meta.mark_live("NOAA-NWS");
                                    g.ticker_dirty = true;
                                }
                            }
                        }
                        Ok(resp) => {
                            let code = resp.status().as_u16();
                            health::record_error_shared(&health_reg, "weather.nws", Some(code), &format!("NOAA-NWS HTTP {code}"), tr, false);
                            if let Ok(mut g) = state.lock() {
                                g.weather_meta.mark_http_error(code, "NOAA-NWS");
                            }
                        }
                        Err(e) => {
                            health::record_error_shared(&health_reg, "weather.nws", None, &format!("NOAA-NWS: {e}"), tr, false);
                            if let Ok(mut g) = state.lock() {
                                g.weather_meta.mark_net_error(format!("NOAA-NWS: {e}"));
                            }
                        }
                    }
                }

                // Global Disasters: USGS Volcanoes + NASA EONET + GDACS + NOAA NHC Cyclones + NOAA Tsunamis + Global METARs + FIRMS/ACLED (every 5 min)
                if cycle % 5 == 0 {
                    // Global Live Surface Weather Stations: single-file AWC bulk cache (~5,500+ stations in 280 KB!)
                    // + keyless Environment Canada SWOB-ML stations, falling back to JSON ID list if needed.
                    let mut bulk_stations: Vec<WeatherStation> = Vec::new();
                    let mut bulk_src = "AVWX-BULK";
                    if let Ok(resp) = client
                        .get(weather::avwx_metar_cache_url(relay.as_deref()))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(bytes) = resp.bytes().await {
                                bulk_stations = weather::parse_avwx_metars_csv_gz(&bytes);
                            }
                        }
                    }
                    if bulk_stations.is_empty() {
                        bulk_src = "AVWX-METAR";
                        match client
                            .get(weather::avwx_metar_url(relay.as_deref()))
                            .header("Accept", "application/json")
                            .send()
                            .await
                        {
                            Ok(resp) if resp.status().is_success() => {
                                if let Ok(body) = resp.text().await {
                                    bulk_stations = weather::parse_avwx_metars(&body);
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
                    }
                    // Also merge Environment Canada MSC GeoMet SWOB-ML realtime stations (keyless)
                    if let Ok(resp) = client
                        .get("https://api.weather.gc.ca/collections/swob-realtime/items?f=json&limit=250")
                        .header("Accept", "application/json")
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(txt) = resp.text().await {
                                let ca_sts = weather::parse_canada_swob_geojson(&txt);
                                if !ca_sts.is_empty() {
                                    bulk_stations.extend(ca_sts);
                                    bulk_src = "AVWX-BULK+SWOB";
                                }
                            }
                        }
                    }
                    if !bulk_stations.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            let mut by_id: HashMap<String, WeatherStation> = g
                                .weather_stations
                                .drain(..)
                                .map(|s| (s.icao_id.clone(), s))
                                .collect();
                            for s in bulk_stations {
                                by_id.insert(s.icao_id.clone(), s);
                            }
                            g.weather_stations = by_id.into_values().collect();
                            g.weather_stations_meta.mark_live(bulk_src);
                        }
                    }

                    let mut all_events = Vec::new();
                    if let Ok(resp) = client
                        .get(relay_or(relay.as_deref(), "/api/events/volcanoes", events::usgs_volcanoes_url()))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                all_events.extend(events::parse_usgs_volcanoes(&body));
                            }
                        }
                    }
                    if let Ok(resp) = client
                        .get(relay_or(relay.as_deref(), "/api/events/eonet", events::nasa_eonet_url()))
                        .send()
                        .await
                    {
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
                    let t_io = std::time::Instant::now();
                    match client
                        .get(events::ioda_outages_url(Utc::now(), relay.as_deref()))
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => {
                            let code = resp.status().as_u16();
                            let ctag = response_cache_tag(&resp);
                            let lat = t_io.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(body) = resp.text().await {
                                let outages = events::parse_ioda_outages(&body);
                                health::record_ok_shared(&health_reg, "hazards.ioda", outages.len(), tr, Some(lat), Some(code), &ctag);
                                if let Ok(mut g) = state.lock() {
                                    g.internet_outages = outages;
                                    g.outage_meta.mark_live("IODA-GATECH");
                                    g.ticker_dirty = true;
                                }
                            }
                        }
                        Ok(resp) => {
                            let code = resp.status().as_u16();
                            health::record_error_shared(&health_reg, "hazards.ioda", Some(code), &format!("IODA HTTP {code}"), tr, false);
                            if let Ok(mut g) = state.lock() {
                                g.outage_meta.mark_http_error(code, "IODA");
                            }
                        }
                        Err(e) => {
                            health::record_error_shared(&health_reg, "hazards.ioda", None, &format!("IODA: {e}"), tr, false);
                            if let Ok(mut g) = state.lock() {
                                g.outage_meta.mark_net_error(format!("IODA: {e}"));
                            }
                        }
                    }

                    // Global Zero-Key News Engine (relay `/api/news/bundle` first, bounded concurrency-8 direct fallback)
                    let now_news = Utc::now();
                    let mut incoming_news: Vec<NewsItem> = Vec::new();
                    let mut news_transport = health::TransportKind::Direct;
                    let mut news_cache_tag = String::new();
                    let mut news_http_code: Option<u16> = None;
                    let t_news = std::time::Instant::now();
                    let mut bundle_ok = false;

                    if let Some(ref rbase) = relay {
                        let bundle_url = format!("{}/api/news/bundle", rbase.trim_end_matches('/'));
                        match client
                            .get(&bundle_url)
                            .timeout(std::time::Duration::from_secs(12))
                            .send()
                            .await
                        {
                            Ok(resp) if resp.status().is_success() => {
                                news_http_code = Some(resp.status().as_u16());
                                news_cache_tag = response_cache_tag(&resp);
                                news_transport = health::TransportKind::Relay;
                                if let Ok(body) = resp.text().await {
                                    let parsed = news::parse_news_bundle_json(&body, now_news);
                                    if !parsed.is_empty() {
                                        incoming_news = parsed;
                                        bundle_ok = true;
                                    }
                                }
                            }
                            Ok(resp) => {
                                news_http_code = Some(resp.status().as_u16());
                            }
                            Err(_) => {}
                        }
                    }

                    if !bundle_ok {
                        use futures_util::stream::{self, StreamExt};
                        news_transport = health::TransportKind::Direct;
                        news_cache_tag = "DIRECT".to_string();
                        let fetched_batches: Vec<Vec<NewsItem>> =
                            stream::iter(news::NEWS_SOURCES.iter().copied().map(|src| {
                                let c = client.clone();
                                async move {
                                    let Ok(resp) = c
                                        .get(src.url)
                                        .timeout(std::time::Duration::from_secs(7))
                                        .send()
                                        .await
                                    else {
                                        return Vec::new();
                                    };
                                    if !resp.status().is_success() {
                                        return Vec::new();
                                    }
                                    let Ok(body) = resp.text().await else {
                                        return Vec::new();
                                    };
                                    match src.format {
                                        news::NewsFormat::Rss => news::parse_news_source_xml(&body, &src, now_news),
                                        news::NewsFormat::SpaceflightJson => {
                                            news::parse_spaceflight_json(&body, &src, now_news)
                                        }
                                    }
                                }
                            }))
                            .buffer_unordered(8)
                            .collect()
                            .await;
                        for batch in fetched_batches {
                            incoming_news.extend(batch);
                        }
                    }

                    let news_lat = t_news.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    if !incoming_news.is_empty() {
                        let merged = {
                            let existing = state.lock().map(|g| g.news_items.clone()).unwrap_or_default();
                            news::merge_and_balance_news(&existing, incoming_news)
                        };
                        let count = merged.len();
                        let tag = if bundle_ok { "NEWS-BUNDLE" } else { "GLOBAL-NEWS-DIRECT" };
                        health::record_ok_shared(
                            &health_reg,
                            "news.bundle",
                            count,
                            news_transport,
                            Some(news_lat),
                            news_http_code,
                            &news_cache_tag,
                        );
                        if let Ok(mut g) = state.lock() {
                            g.news_items = merged;
                            g.news_meta.mark_live(tag);
                            g.ticker_dirty = true;
                        }
                    } else {
                        health::record_error_shared(
                            &health_reg,
                            "news.bundle",
                            news_http_code,
                            "all news sources returned empty",
                            news_transport,
                            false,
                        );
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
                feed_sleep(std::time::Duration::from_secs(60)).await;
            }
        });
    }

    // 8. Real-Time Lightning (Blitzortung LZW WebSocket with ws1/ws8 failover & backoff)
    {
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        let health_reg = shared_health(&state);
        tokio::spawn(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;

            const WS_URLS: &[&str] = &[
                "wss://ws1.blitzortung.org/",
                "wss://ws8.blitzortung.org/",
            ];
            let mut url_idx = 0usize;
            let mut backoff_secs = 5u64;

            while is_active_gen(&gen_arc, my_gen) {
                wait_while_feeds_paused().await;
                if !is_active_gen(&gen_arc, my_gen) {
                    return;
                }
                let ws_url = WS_URLS[url_idx % WS_URLS.len()];
                if let Ok((mut ws, _)) = tokio_tungstenite::connect_async(ws_url).await {
                    if ws.send(Message::Text("{\"a\":111}".into())).await.is_ok() {
                        backoff_secs = 5;
                        health::record_ok_shared(
                            &health_reg,
                            "weather.lightning",
                            0,
                            health::TransportKind::Direct,
                            None,
                            None,
                            "WS-LIVE",
                        );
                        if let Ok(mut g) = state.lock() {
                            g.lightning_meta.mark_live("BLITZORTUNG-WS");
                        }
                        while is_active_gen(&gen_arc, my_gen) && !is_feeds_paused() {
                            let next_msg = tokio::select! {
                                _ = wait_until_feeds_paused() => break,
                                res = tokio::time::timeout(
                                    std::time::Duration::from_secs(30),
                                    ws.next(),
                                ) => res,
                            };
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

    // 9. Global Atmospheric Grid (Primary: NOAA GFS 0.25°->1.0° AWS GRIB2 via relay or direct — 0 Open-Meteo wx quota!
    //    AQI overlay refreshed every 3h; legacy 24x12 Open-Meteo used ONLY as fallback if AWS GFS fails)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let mut cycle: u64 = 0;
            let mut cached_aqi: Option<Vec<f32>> =
                crate::config::read_cache_file("open_meteo_global_aq.json", 6 * 3600)
                    .and_then(|(b, _)| String::from_utf8(b).ok())
                    .and_then(|s| weather::parse_open_meteo_aqi_24x12(&s));
            while is_active_gen(&gen_arc, my_gen) {
                let mut got_high_res = false;
                let prev_v = state.lock().map(|g| g.global_weather.version).unwrap_or(0);

                // A. Relay mode: fetch pre-decoded 360×180 NOAA GFS 0.25° wire bundle (~180 KiB gzipped)
                if let Some(ref rbase) = relay {
                    if let Ok(resp) = client
                        .get(weather::relay_gfs_grid_url(rbase))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(bytes) = resp.bytes().await {
                                if let Some(grid) = weather::decode_gfs_grid_wire(&bytes, prev_v) {
                                    crate::config::write_cache_file(
                                        "noaa_gfs_global_grid.bin.gz",
                                        &bytes,
                                    );
                                    let src_tag = grid.source_tag.clone();
                                    if let Ok(mut g) = state.lock() {
                                        g.global_weather = grid;
                                        g.open_meteo_cooldown_until = None;
                                        g.global_weather_meta.mark_live(src_tag);
                                    }
                                    got_high_res = true;
                                }
                            }
                        }
                    }
                } else {
                    // B. Direct Desktop mode: fetch NOAA GFS 0.25° AWS Open Data GRIB2 directly (0 Open-Meteo calls!)
                    // Skip re-downloading on quick restart if cached GFS file is < 45 min old
                    let fresh_disk = cycle == 0
                        && crate::config::read_cache_file("noaa_gfs_global_grid.bin.gz", 2_700)
                            .is_some();
                    if fresh_disk {
                        got_high_res = true;
                    } else if let Ok(mut grid) =
                        gfs_grib::fetch_latest_gfs_global_grid(&client, prev_v).await
                    {
                        // Refresh global AQI only every 3 hours (CAMS updates 12-hourly)
                        if cycle % 3 == 0 || cached_aqi.is_none() {
                            let in_cd = state
                                .lock()
                                .ok()
                                .and_then(|g| g.open_meteo_cooldown_until)
                                .is_some_and(|until| std::time::Instant::now() < until);
                            if !in_cd {
                                if let Ok(r) = client
                                    .get(weather::open_meteo_global_aq_grid_url())
                                    .send()
                                    .await
                                {
                                    if r.status().is_success() {
                                        if let Ok(aq_txt) = r.text().await {
                                            crate::config::write_cache_file(
                                                "open_meteo_global_aq.json",
                                                aq_txt.as_bytes(),
                                            );
                                            cached_aqi =
                                                weather::parse_open_meteo_aqi_24x12(&aq_txt);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(ref aqi) = cached_aqi {
                            grid.apply_aqi_overlay(aqi);
                        }
                        if let Some(wire) = weather::encode_gfs_grid_wire(&grid) {
                            crate::config::write_cache_file(
                                "noaa_gfs_global_grid.bin.gz",
                                &wire,
                            );
                        }
                        let src_tag = grid.source_tag.clone();
                        if let Ok(mut g) = state.lock() {
                            g.global_weather = grid;
                            g.open_meteo_cooldown_until = None;
                            g.global_weather_meta.mark_live(src_tag);
                        }
                        got_high_res = true;
                    }
                }

                // C. Fallback to legacy 24x12 Open-Meteo ONLY if NOAA GFS 0.25° failed (polite 4h direct cadence)
                let mut next_sleep_secs = 3_600u64;
                if !got_high_res {
                    let cooldown_wait = if relay.is_none() {
                        state
                            .lock()
                            .ok()
                            .and_then(|g| g.open_meteo_cooldown_until)
                            .and_then(|t| t.checked_duration_since(std::time::Instant::now()))
                    } else {
                        None
                    };
                    if let Some(wait) = cooldown_wait {
                        tokio::time::sleep(wait.min(std::time::Duration::from_secs(600))).await;
                        continue;
                    }
                    let wx_r = client
                        .get(weather::open_meteo_global_grid_url_with_relay(relay.as_deref()))
                        .send()
                        .await;
                    let wx_body = match wx_r {
                        Ok(r) if r.status().is_success() => r.text().await.ok(),
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let retry_secs = if code == 429 { 900 } else { 180 };
                            if let Ok(mut g) = state.lock() {
                                if code == 429 {
                                    g.open_meteo_cooldown_until = Some(
                                        std::time::Instant::now()
                                            + std::time::Duration::from_secs(retry_secs),
                                    );
                                }
                                g.global_weather_meta.mark_http_error(code, "Open-Meteo Grid");
                            }
                            next_sleep_secs = retry_secs;
                            None
                        }
                        Err(e) => {
                            if let Ok(mut g) = state.lock() {
                                g.global_weather_meta
                                    .mark_net_error(format!("Global Weather: {e}"));
                            }
                            next_sleep_secs = 180;
                            None
                        }
                    };
                    if let Some(wx_txt) = wx_body {
                        let aq_s = crate::config::read_cache_file("open_meteo_global_aq.json", 12 * 3600)
                            .and_then(|(b, _)| String::from_utf8(b).ok());
                        if let Some(grid) = weather::parse_open_meteo_global_grid(
                            &wx_txt,
                            aq_s.as_deref(),
                            prev_v,
                        ) {
                            crate::config::write_cache_file(
                                "open_meteo_global_wx.json",
                                wx_txt.as_bytes(),
                            );
                            if let Ok(mut g) = state.lock() {
                                g.global_weather = grid;
                                g.global_weather_meta.mark_live("OPEN-METEO-FALLBACK");
                            }
                            next_sleep_secs = if relay.is_some() { 1_800 } else { 14_400 };
                        }
                    }
                }
                cycle = cycle.wrapping_add(1);
                feed_sleep(std::time::Duration::from_secs(next_sleep_secs)).await;
            }
        });
    }

    // 10. Global Live Doppler Precipitation Radar (RainViewer z=2 4x4 512px tiles + NVMe relay cache)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            async fn fetch_tile_512_or_256(
                client: &reqwest::Client,
                host: &str,
                path: &str,
                z: u32,
                tx: u32,
                ty: u32,
                relay: Option<&str>,
            ) -> Option<Vec<u8>> {
                let url512 =
                    weather::rainviewer_tile_url_sized_with_relay(host, path, 512, z, tx, ty, relay);
                if let Ok(resp) = client.get(&url512).send().await {
                    if resp.status().is_success() {
                        if let Ok(bytes) = resp.bytes().await {
                            if !bytes.is_empty() {
                                return Some(bytes.to_vec());
                            }
                        }
                    }
                }
                let url256 =
                    weather::rainviewer_tile_url_sized_with_relay(host, path, 256, z, tx, ty, relay);
                match client.get(&url256).send().await {
                    Ok(resp) if resp.status().is_success() => {
                        resp.bytes().await.ok().map(|b| b.to_vec())
                    }
                    _ => None,
                }
            }

            while is_active_gen(&gen_arc, my_gen) {
                match client
                    .get(weather::rainviewer_maps_url_with_relay(relay.as_deref()))
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() => {
                        if let Ok(body) = r.text().await {
                            if let Some((host, frames)) =
                                weather::parse_rainviewer_radar_timeline(&body)
                            {
                                let latest_idx = frames
                                    .iter()
                                    .rposition(|f| !f.is_nowcast)
                                    .unwrap_or(frames.len().saturating_sub(1));

                                // Order: latest frame FIRST for instant startup, then 3 recent history frames
                                // (preserves RainViewer rate-limit headroom for snappy z=5..7 zoom-in tiles!)
                                let mut fetch_order: Vec<usize> = Vec::with_capacity(4);
                                fetch_order.push(latest_idx);
                                for i in (0..frames.len()).rev() {
                                    if i != latest_idx && fetch_order.len() < 4 {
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
                                            let r_opt = relay.clone();
                                            futs.push(async move {
                                                let bytes = fetch_tile_512_or_256(
                                                    &c,
                                                    &h,
                                                    &p,
                                                    2,
                                                    tx,
                                                    ty,
                                                    r_opt.as_deref(),
                                                )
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
                                            g.radar_meta.mark_live("RAINVIEWER+GIBS");
                                        }
                                    }
                                    if step_i > 0 {
                                        tokio::time::sleep(std::time::Duration::from_millis(650))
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
                feed_sleep(std::time::Duration::from_secs(600)).await;
            }
        });
    }

    // 11. Global Satellite Precipitation & Clouds (NASA GIBS IMERG 30m + GOES/Himawari IR — ZERO KEY!
    //     + Optional OpenWeatherMap global clouds_new & precipitation_new when API key is provided!)
    {
        let client = client.clone();
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        let owm_key = cfg
            .openweather_api_key
            .clone()
            .or_else(|| std::env::var("OPENWEATHER_API_KEY").ok())
            .filter(|s| !s.trim().is_empty());
        let relay = relay_url.clone();
        tokio::spawn(async move {
            while is_active_gen(&gen_arc, my_gen) {
                // 11a. NASA GIBS IMERG_Precipitation_Rate_30min (Level 1: 3x2 = 6 tiles, NVMe-cached via relay!)
                let mut imerg_futs = Vec::with_capacity(6);
                for row in 0..2u32 {
                    for col in 0..3u32 {
                        let c = client.clone();
                        let u = weather::gibs_2km_tile_url_with_relay(
                            "IMERG_Precipitation_Rate_30min",
                            1,
                            row,
                            col,
                            relay.as_deref(),
                        );
                        imerg_futs.push(async move {
                            let b = match c
                                .get(&u)
                                .timeout(std::time::Duration::from_secs(10))
                                .send()
                                .await
                            {
                                Ok(r) if r.status().is_success() => {
                                    r.bytes().await.ok().map(|v| v.to_vec())
                                }
                                _ => None,
                            };
                            (row, col, b)
                        });
                    }
                }
                let imerg_tiles: Vec<(u32, u32, Vec<u8>)> =
                    futures_util::future::join_all(imerg_futs)
                        .await
                        .into_iter()
                        .filter_map(|(r, c, b)| b.map(|v| (r, c, v)))
                        .collect();
                if !imerg_tiles.is_empty() {
                    let imerg_r = weather::reproject_gibs_level1_scalar(
                        &imerg_tiles,
                        weather::decode_gibs_imerg_pixel,
                    );
                    crate::config::write_cache_file("gibs_imerg_global.bin", &imerg_r);
                    if let Ok(mut g) = state.lock() {
                        g.global_sat_weather.apply_imerg_channel(&imerg_r);
                        g.sat_weather_meta.mark_live("NASA-GIBS-IMERG");
                    }
                }

                // 11b. Optional OpenWeatherMap global clouds_new + precipitation_new (100% global crisp raster!)
                let mut got_owm = false;
                if let Some(ref key) = owm_key {
                    let mut cld_futs = Vec::with_capacity(16);
                    let mut prc_futs = Vec::with_capacity(16);
                    for ty in 0..4u32 {
                        for tx in 0..4u32 {
                            let c1 = client.clone();
                            let u1 = weather::owm_tile_url("clouds_new", 2, tx, ty, key);
                            cld_futs.push(async move {
                                let b = match c1
                                    .get(&u1)
                                    .timeout(std::time::Duration::from_secs(9))
                                    .send()
                                    .await
                                {
                                    Ok(r) if r.status().is_success() => {
                                        r.bytes().await.ok().map(|v| v.to_vec())
                                    }
                                    _ => None,
                                };
                                (tx, ty, b)
                            });
                            let c2 = client.clone();
                            let u2 = weather::owm_tile_url("precipitation_new", 2, tx, ty, key);
                            prc_futs.push(async move {
                                let b = match c2
                                    .get(&u2)
                                    .timeout(std::time::Duration::from_secs(9))
                                    .send()
                                    .await
                                {
                                    Ok(r) if r.status().is_success() => {
                                        r.bytes().await.ok().map(|v| v.to_vec())
                                    }
                                    _ => None,
                                };
                                (tx, ty, b)
                            });
                        }
                    }
                    let (cld_res, prc_res) = tokio::join!(
                        futures_util::future::join_all(cld_futs),
                        futures_util::future::join_all(prc_futs),
                    );
                    let cld_tiles: Vec<(u32, u32, Vec<u8>)> = cld_res
                        .into_iter()
                        .filter_map(|(x, y, b)| b.map(|v| (x, y, v)))
                        .collect();
                    let prc_tiles: Vec<(u32, u32, Vec<u8>)> = prc_res
                        .into_iter()
                        .filter_map(|(x, y, b)| b.map(|v| (x, y, v)))
                        .collect();
                    if !cld_tiles.is_empty() || !prc_tiles.is_empty() {
                        got_owm = true;
                        if let Ok(mut g) = state.lock() {
                            if !cld_tiles.is_empty() {
                                let cbuf = weather::reproject_owm_z2_scalar(&cld_tiles, true);
                                g.global_sat_weather.apply_sat_clouds_channel(&cbuf, true);
                            }
                            if !prc_tiles.is_empty() {
                                let pbuf = weather::reproject_owm_z2_scalar(&prc_tiles, false);
                                g.global_sat_weather.apply_owm_precip_channel(&pbuf);
                            }
                            g.sat_weather_meta.mark_live("OWM+GIBS-GLOBAL");
                        }
                    }
                }

                // 11c. Geostationary Band 13 IR Cloud composite (GOES-East + GOES-West + Himawari, zero key!)
                if !got_owm {
                    let geo_layers: &[(&str, &[(u32, u32)])] = &[
                        ("GOES-East_ABI_Band13_Clean_Infrared", &[(0, 0), (0, 1), (1, 0), (1, 1)]),
                        ("GOES-West_ABI_Band13_Clean_Infrared", &[(0, 0), (1, 0)]),
                        ("Himawari_AHI_Band13_Clean_Infrared", &[(0, 1), (0, 2), (1, 1), (1, 2)]),
                    ];
                    let mut merged_ir = vec![0u8; weather::GLOBAL_SAT_W * weather::GLOBAL_SAT_H];
                    let mut any_ir = false;
                    for &(layer, coords) in geo_layers {
                        let futs = coords.iter().map(|&(row, col)| {
                            let c = client.clone();
                            let u = weather::gibs_2km_tile_url_with_relay(
                                layer,
                                1,
                                row,
                                col,
                                relay.as_deref(),
                            );
                            async move {
                                let b = match c
                                    .get(&u)
                                    .timeout(std::time::Duration::from_secs(9))
                                    .send()
                                    .await
                                {
                                    Ok(r) if r.status().is_success() => {
                                        r.bytes().await.ok().map(|v| v.to_vec())
                                    }
                                    _ => None,
                                };
                                (row, col, b)
                            }
                        });
                        let tiles: Vec<(u32, u32, Vec<u8>)> =
                            futures_util::future::join_all(futs)
                                .await
                                .into_iter()
                                .filter_map(|(r, c, b)| b.map(|v| (r, c, v)))
                                .collect();
                        if !tiles.is_empty() {
                            any_ir = true;
                            let layer_ir = weather::reproject_gibs_level1_scalar(
                                &tiles,
                                weather::decode_gibs_ir_cloud_pixel,
                            );
                            for (dst, src) in merged_ir.iter_mut().zip(layer_ir.iter()) {
                                *dst = (*dst).max(*src);
                            }
                        }
                    }
                    if any_ir {
                        crate::config::write_cache_file("gibs_ir_global.bin", &merged_ir);
                        if let Ok(mut g) = state.lock() {
                            g.global_sat_weather.apply_sat_clouds_channel(&merged_ir, false);
                        }
                    }
                }

                feed_sleep(std::time::Duration::from_secs(1_200)).await;
            }
        });
    }

    // 12. Global Energy, Radiation, Finance/Macro, PeeringDB Datacenters, NASA NeoWs, OpenAQ & Cloudflare Radar
    {
        let client = client.clone();
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        let nasa_key = cfg
            .nasa_api_key
            .clone()
            .or_else(|| std::env::var("NASA_API_KEY").ok())
            .filter(|s| !s.trim().is_empty());
        let openaq_key = cfg
            .openaq_api_key
            .clone()
            .or_else(|| std::env::var("OPENAQ_API_KEY").ok())
            .filter(|s| !s.trim().is_empty());
        let cf_token = cfg
            .cloudflare_radar_token
            .clone()
            .or_else(|| std::env::var("CLOUDFLARE_RADAR_TOKEN").ok())
            .filter(|s| !s.trim().is_empty());
        let fred_key = cfg
            .fred_api_key
            .clone()
            .or_else(|| std::env::var("FRED_API_KEY").ok())
            .filter(|s| !s.trim().is_empty());

        let relay = relay_url.clone();
        tokio::spawn(async move {
            let mut cycle = 0u64;
            while is_active_gen(&gen_arc, my_gen) {
                let r_opt = relay.as_deref();
                // 12a. Global Finance & Macro: Frankfurter FX + CoinGecko (BTC/ETH/Gold) + US Treasury Debt + optional FRED
                let fx_f = client
                    .get(relay_or(r_opt, "/api/intel/fx", global_intel::frankfurter_fx_url()))
                    .timeout(std::time::Duration::from_secs(8))
                    .send();
                let cg_f = client
                    .get(relay_or(r_opt, "/api/intel/crypto", global_intel::coingecko_macro_url()))
                    .timeout(std::time::Duration::from_secs(8))
                    .send();
                let debt_f = client
                    .get(relay_or(r_opt, "/api/intel/debt", global_intel::us_treasury_debt_url()))
                    .timeout(std::time::Duration::from_secs(8))
                    .send();
                let (fx_r, cg_r, debt_r) = tokio::join!(fx_f, cg_f, debt_f);

                let mut snap = state
                    .lock()
                    .map(|g| g.macro_snapshot.clone())
                    .unwrap_or_default();
                let mut fin_ok = false;
                if let Ok(r) = fx_r {
                    if r.status().is_success() {
                        if let Ok(body) = r.text().await {
                            fin_ok |= global_intel::parse_frankfurter_fx(&body, &mut snap);
                        }
                    }
                }
                if let Ok(r) = cg_r {
                    if r.status().is_success() {
                        if let Ok(body) = r.text().await {
                            fin_ok |= global_intel::parse_coingecko_macro(&body, &mut snap);
                        }
                    }
                }
                if let Ok(r) = debt_r {
                    if r.status().is_success() {
                        if let Ok(body) = r.text().await {
                            if let Some(tril) = global_intel::parse_us_treasury_debt(&body) {
                                snap.us_national_debt_trillions = Some(tril);
                                fin_ok = true;
                            }
                        }
                    }
                }
                if let Some(ref fk) = fred_key {
                    let brent_f = client
                        .get(global_intel::fred_series_latest_url("DCOILBRENTEU", fk))
                        .timeout(std::time::Duration::from_secs(8))
                        .send();
                    let dgs10_f = client
                        .get(global_intel::fred_series_latest_url("DGS10", fk))
                        .timeout(std::time::Duration::from_secs(8))
                        .send();
                    let (br_r, y_r) = tokio::join!(brent_f, dgs10_f);
                    if let Ok(r) = br_r {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                snap.brent_oil_usd = global_intel::parse_fred_latest_value(&body);
                            }
                        }
                    }
                    if let Ok(r) = y_r {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                snap.us_10y_yield_pct = global_intel::parse_fred_latest_value(&body);
                            }
                        }
                    }
                }
                if fin_ok {
                    if let Ok(mut g) = state.lock() {
                        for hub in &mut g.financial_hubs {
                            if let Some(&rate) = snap.fx_rates_vs_usd.get(&hub.currency) {
                                hub.fx_per_usd = Some(rate);
                            }
                        }
                        g.macro_snapshot = snap;
                        g.finance_meta.mark_live(if fred_key.is_some() {
                            "FX+CRYPTO+FRED"
                        } else {
                            "FRANKFURTER+TREASURY"
                        });
                    }
                }

                // 12b. Energy-Charts live European Grid Renewable Share (%) (every cycle = 15m)
                let eu_grids: &[(&str, &str)] = &[
                    ("de", "Germany"),
                    ("fr", "France"),
                    ("es", "Spain"),
                    ("ch", "Switzerland"),
                    ("se", "Sweden"),
                    ("fi", "Finland"),
                    ("nl", "Netherlands"),
                    ("be", "Belgium"),
                    ("cz", "Czechia"),
                    ("hu", "Hungary"),
                    ("ro", "Romania"),
                    ("bg", "Bulgaria"),
                    ("no", "Norway"),
                ];
                let ec_futs = eu_grids.iter().map(|&(code, cname)| {
                    let c = client.clone();
                    let u = relay_or(
                        r_opt,
                        &format!("/api/intel/energy-charts?country={code}"),
                        global_intel::energy_charts_signal_url(code),
                    );
                    async move {
                        let res = match c.get(&u).timeout(std::time::Duration::from_secs(7)).send().await {
                            Ok(r) if r.status().is_success() => {
                                r.text().await.ok().and_then(|b| global_intel::parse_energy_charts_signal(&b))
                            }
                            _ => None,
                        };
                        (cname, res)
                    }
                });
                let mut eu_live_any = false;
                let ec_results = futures_util::future::join_all(ec_futs).await;
                if let Ok(mut g) = state.lock() {
                    for (cname, val_opt) in ec_results {
                        if let Some((pct, _sig)) = val_opt {
                            eu_live_any = true;
                            for p in &mut g.power_plants {
                                if p.country.eq_ignore_ascii_case(cname) {
                                    p.live_renewable_pct = Some(pct);
                                    if p.live_source_tag.is_none() {
                                        p.live_source_tag = Some("Energy-Charts".to_string());
                                    }
                                }
                            }
                        }
                    }
                    if eu_live_any {
                        g.energy_meta.mark_live("IAEA+WRI+ENERGYCHARTS");
                    }
                }

                // 12b2. Worldwide Free/Zero-Key Live Power Telemetry (UK Elexon + UK Carbon +
                // Canada IESO + EU Public Power + US NRC when reachable)
                let mut global_live_sources: Vec<&'static str> = Vec::new();
                // UK Elexon BMRS live generation outturn by fuel
                if let Ok(resp) = client
                    .get(relay_or(r_opt, "/api/energy/elexon-uk", global_intel::uk_elexon_outturn_url()))
                    .timeout(std::time::Duration::from_secs(8))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            if let Some(mix) = global_intel::parse_uk_elexon_outturn(&body) {
                                global_live_sources.push("ELEXON-UK");
                                if let Ok(mut g) = state.lock() {
                                    for p in &mut g.power_plants {
                                        if matches!(p.country.to_ascii_uppercase().as_str(), "UK" | "UNITED KINGDOM" | "GREAT BRITAIN") {
                                            if let Some(ren) = mix.renewable_pct {
                                                p.live_renewable_pct = Some(ren);
                                            }
                                            if p.kind == global_intel::PowerPlantKind::Nuclear {
                                                if let Some(nuc_mw) = mix.nuclear_mw {
                                                    p.live_output_mw = Some(nuc_mw);
                                                    p.live_source_tag = Some("UK Grid Nuclear · Elexon".to_string());
                                                }
                                            } else if p.kind == global_intel::PowerPlantKind::Wind {
                                                if let Some(w_mw) = mix.wind_mw {
                                                    p.live_output_mw = Some(w_mw);
                                                    p.live_source_tag = Some("UK Grid Wind · Elexon".to_string());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // UK Carbon Intensity (NESO)
                if let Ok(resp) = client
                    .get(relay_or(r_opt, "/api/energy/carbon-uk", global_intel::uk_carbon_intensity_url()))
                    .timeout(std::time::Duration::from_secs(7))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            if let Some((gco2, low_carbon_pct)) = global_intel::parse_uk_carbon_intensity(&body) {
                                global_live_sources.push("NESO-CO2");
                                if let Ok(mut g) = state.lock() {
                                    for p in &mut g.power_plants {
                                        if matches!(p.country.to_ascii_uppercase().as_str(), "UK" | "UNITED KINGDOM" | "GREAT BRITAIN") {
                                            if gco2 > 0.0 {
                                                p.live_grid_carbon_gco2 = Some(gco2);
                                            }
                                            if low_carbon_pct > 0.0 && p.live_renewable_pct.is_none() {
                                                p.live_renewable_pct = Some(low_carbon_pct);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Canada IESO Ontario live hourly fuel mix (Bruce, Darlington, Pickering)
                if let Ok(resp) = client
                    .get(relay_or(r_opt, "/api/energy/ieso-ca", global_intel::ieso_fuel_hourly_xml_url()))
                    .timeout(std::time::Duration::from_secs(10))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            if let Some(mix) = global_intel::parse_ieso_fuel_hourly_xml(&body) {
                                global_live_sources.push("IESO-CA");
                                if let Ok(mut g) = state.lock() {
                                    for p in &mut g.power_plants {
                                        if p.country.eq_ignore_ascii_case("Canada") {
                                            if let Some(ren) = mix.renewable_pct {
                                                p.live_renewable_pct = Some(ren);
                                            }
                                            if p.kind == global_intel::PowerPlantKind::Nuclear {
                                                if let Some(nuc_mw) = mix.nuclear_mw {
                                                    p.live_output_mw = Some(nuc_mw);
                                                    p.live_source_tag = Some("Ontario Nuclear · IESO".to_string());
                                                }
                                            } else if p.kind == global_intel::PowerPlantKind::Hydro {
                                                if let Some(h_mw) = mix.hydro_mw {
                                                    p.live_output_mw = Some(h_mw);
                                                    p.live_source_tag = Some("Ontario Hydro · IESO".to_string());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Europe Energy-Charts /public_power (France, Germany, Sweden, Finland, Spain, Czechia)
                for &(cc, cname) in &[
                    ("fr", "France"),
                    ("de", "Germany"),
                    ("se", "Sweden"),
                    ("fi", "Finland"),
                    ("es", "Spain"),
                    ("cz", "Czechia"),
                ] {
                    let u = relay_or(
                        r_opt,
                        &format!("/api/energy/public-power/{cc}"),
                        global_intel::energy_charts_public_power_url(cc),
                    );
                    if let Ok(resp) = client.get(&u).timeout(std::time::Duration::from_secs(7)).send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                if let Some(mix) = global_intel::parse_energy_charts_public_power(&body) {
                                    if !global_live_sources.contains(&"EU-GRID") {
                                        global_live_sources.push("EU-GRID");
                                    }
                                    if let Ok(mut g) = state.lock() {
                                        for p in &mut g.power_plants {
                                            if p.country.eq_ignore_ascii_case(cname) {
                                                if let Some(ren) = mix.renewable_pct {
                                                    p.live_renewable_pct = Some(ren);
                                                }
                                                let fuel_mw = match p.kind {
                                                    global_intel::PowerPlantKind::Nuclear => mix.nuclear_mw,
                                                    global_intel::PowerPlantKind::Hydro => mix.hydro_mw,
                                                    global_intel::PowerPlantKind::Wind => mix.wind_mw,
                                                    global_intel::PowerPlantKind::Solar => mix.solar_mw,
                                                    _ => None,
                                                };
                                                if let Some(mw) = fuel_mw {
                                                    p.live_output_mw = Some(mw);
                                                    p.live_source_tag = Some(format!("{} Grid · Energy-Charts", cc.to_ascii_uppercase()));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // US NRC Daily Reactor Power Status (when reachable)
                if let Ok(resp) = client
                    .get(relay_or(r_opt, "/api/energy/nrc-us", global_intel::us_nrc_reactor_status_url()))
                    .timeout(std::time::Duration::from_secs(8))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let statuses = global_intel::parse_us_nrc_reactor_status(&body);
                            if !statuses.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    if global_intel::apply_us_nrc_status(&mut g.power_plants, &statuses) > 0 {
                                        global_live_sources.push("US-NRC");
                                    }
                                }
                            }
                        }
                    }
                }
                if !global_live_sources.is_empty() {
                    if let Ok(mut g) = state.lock() {
                        g.energy_meta.mark_live(format!("IAEA+{}", global_live_sources.join("+")));
                    }
                }

                // 12c. Safecast Global Live Radiation Monitors (zero key, CC0)
                match client
                    .get(relay_or(r_opt, "/api/intel/safecast", global_intel::safecast_measurements_url()))
                    .timeout(std::time::Duration::from_secs(10))
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() => {
                        if let Ok(body) = r.text().await {
                            let sensors = global_intel::parse_safecast_json(&body);
                            if !sensors.is_empty() {
                                if let Ok(mut g) = state.lock() {
                                    g.radiation_sensors = sensors;
                                    g.radiation_meta.mark_live("SAFECAST-CC0");
                                }
                            }
                        }
                    }
                    Ok(r) => {
                        if let Ok(mut g) = state.lock() {
                            g.radiation_meta.mark_http_error(r.status().as_u16(), "Safecast");
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = state.lock() {
                            g.radiation_meta.mark_net_error(format!("Safecast: {e}"));
                        }
                    }
                }

                // 12d. PeeringDB Global Tier-1 Datacenters (disk-cached 24h, zero key!)
                if cycle == 0 || cycle % 48 == 0 {
                    let pdb_body = if let Some((b, _)) =
                        crate::config::read_cache_file("peeringdb_fac.json", 24 * 3600)
                    {
                        String::from_utf8(b).ok()
                    } else {
                        match client
                            .get(relay_or(r_opt, "/api/intel/peeringdb", global_intel::peeringdb_top_facilities_url()))
                            .timeout(std::time::Duration::from_secs(12))
                            .send()
                            .await
                        {
                            Ok(r) if r.status().is_success() => {
                                if let Ok(txt) = r.text().await {
                                    crate::config::write_cache_file(
                                        "peeringdb_fac.json",
                                        txt.as_bytes(),
                                    );
                                    Some(txt)
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        }
                    };
                    if let Some(txt) = pdb_body {
                        let facs = global_intel::parse_peeringdb_facilities(&txt);
                        if !facs.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.datacenters = facs;
                                g.datacenters_meta.mark_live("PEERINGDB");
                            }
                        }
                    }
                }

                // 12e. NASA NeoWs Near-Earth Asteroids (disk-cached 3h; works w/ DEMO_KEY or user NASA key!)
                if cycle == 0 || cycle % 12 == 0 {
                    let neo_body = if nasa_key.is_none() {
                        if let Some((b, _)) =
                            crate::config::read_cache_file("nasa_neows_today.json", 3 * 3600)
                        {
                            String::from_utf8(b).ok()
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let neo_txt = match neo_body {
                        Some(s) => Some(s),
                        None => {
                            let neo_url = if let Some(base) = r_opt {
                                if let Some(ref k) = nasa_key {
                                    format!("{}/api/intel/neows?key={k}", base.trim_end_matches('/'))
                                } else {
                                    format!("{}/api/intel/neows", base.trim_end_matches('/'))
                                }
                            } else {
                                global_intel::nasa_neows_today_url(nasa_key.as_deref())
                            };
                            match client
                                .get(neo_url)
                                .timeout(std::time::Duration::from_secs(10))
                                .send()
                                .await
                            {
                            Ok(r) if r.status().is_success() => {
                                if let Ok(txt) = r.text().await {
                                    crate::config::write_cache_file(
                                        "nasa_neows_today.json",
                                        txt.as_bytes(),
                                    );
                                    Some(txt)
                                } else {
                                    None
                                }
                            }
                            _ => None,
                            }
                        }
                    };
                    if let Some(txt) = neo_txt {
                        let neos = global_intel::parse_nasa_neows_json(&txt);
                        if !neos.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.near_earth_objects = neos;
                                g.neo_meta.mark_live("NASA-NEOWS");
                            }
                        }
                    }
                }

                // 12f. Optional OpenAQ v3 Live Global Air Quality Stations (when user supplies free OpenAQ key)
                if let Some(ref aq_k) = openaq_key {
                    if let Ok(r) = client
                        .get(global_intel::openaq_v3_locations_url())
                        .header("X-API-Key", aq_k)
                        .timeout(std::time::Duration::from_secs(10))
                        .send()
                        .await
                    {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                let sts = global_intel::parse_openaq_v3_locations(&body);
                                if !sts.is_empty() {
                                    if let Ok(mut g) = state.lock() {
                                        g.air_quality_stations = sts;
                                        g.openaq_meta.mark_live("OPENAQ-V3");
                                    }
                                }
                            }
                        }
                    }
                }

                // 12g. Optional Cloudflare Radar Live Global Outages (when user supplies free CF token)
                if let Some(ref tok) = cf_token {
                    if let Ok(r) = client
                        .get(global_intel::cloudflare_radar_outages_url())
                        .bearer_auth(tok)
                        .timeout(std::time::Duration::from_secs(10))
                        .send()
                        .await
                    {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                if let Ok(root) = serde_json::from_str::<serde_json::Value>(&body) {
                                    if let Some(anns) = root
                                        .get("result")
                                        .and_then(|res| res.get("annotations"))
                                        .and_then(|v| v.as_array())
                                    {
                                        if let Ok(mut g) = state.lock() {
                                            for ann in anns.iter().take(15) {
                                                let id = ann
                                                    .get("id")
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("cf");
                                                let desc = ann
                                                    .get("description")
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("Cloudflare Radar Outage");
                                                if let Some(loc) = ann
                                                    .get("locationsDetails")
                                                    .and_then(|v| v.as_array())
                                                    .and_then(|a| a.first())
                                                {
                                                    let code = loc
                                                        .get("code")
                                                        .and_then(|v| v.as_str())
                                                        .unwrap_or("XX");
                                                    let name = loc
                                                        .get("name")
                                                        .and_then(|v| v.as_str())
                                                        .unwrap_or(code);
                                                    let lat = loc
                                                        .get("latitude")
                                                        .and_then(|v| v.as_str())
                                                        .and_then(|s| s.parse::<f64>().ok());
                                                    let lon = loc
                                                        .get("longitude")
                                                        .and_then(|v| v.as_str())
                                                        .and_then(|s| s.parse::<f64>().ok());
                                                    if let (Some(la), Some(lo)) = (lat, lon) {
                                                        let full_id = format!("cf_{id}");
                                                        if !g.internet_outages.iter().any(|o| o.id == full_id) {
                                                            g.internet_outages.push(InternetOutage {
                                                                id: full_id,
                                                                entity_code: code.to_string(),
                                                                entity_name: name.to_string(),
                                                                entity_type: "country".to_string(),
                                                                lat_deg: la,
                                                                lon_deg: lo,
                                                                level: "critical".to_string(),
                                                                datasource: format!("CF-RADAR: {}", desc.chars().take(48).collect::<String>()),
                                                                time_utc: Utc::now(),
                                                                drop_pct: None,
                                                            });
                                                            g.outage_meta.mark_live("IODA+CF-RADAR");
                                                            g.ticker_dirty = true;
                                                        }
                                                    }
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
                feed_sleep(std::time::Duration::from_secs(900)).await;
            }
        });
    }

    // 14. Global Live Rail Collector (Digitraffic FI + Entur NO + MBTA US + Irish Rail + Amtrak +
    // TfL UK Live + UK National Rail RDM + VBB DE + SEPTA + Global GTFS-RT/PID/SBB)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let health_reg = Arc::clone(&health_reg);
        let gen_arc = gen_arc.clone();
        let uk_rail_key = cfg
            .uk_rail_api_key
            .clone()
            .or_else(|| std::env::var("UK_RAIL_API_KEY").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        tokio::spawn(async move {
            let mut cycle: u64 = 0;
            let mut tfl_stops: HashMap<String, (f64, f64)> = HashMap::new();
            let mut cached_uk_rdm: Vec<trains::Train> = Vec::new();
            let mut cached_global_gtfs: Vec<trains::Train> = Vec::new();
            while is_active_gen(&gen_arc, my_gen) {
                let now = Utc::now();
                let mut used_relay = false;
                if let Some(ref rbase) = relay {
                    let url = format!("{}/api/trains/global", rbase.trim_end_matches('/'));
                    let t0 = std::time::Instant::now();
                    match client.get(&url).send().await {
                        Ok(resp) if resp.status().is_success() => {
                            let tag = response_cache_tag(&resp);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(text) = resp.text().await {
                                if let Ok(bundle) = serde_json::from_str::<trains::RelayTrainsBundle>(&text) {
                                    let t_cnt = bundle.trains.len();
                                    let s_cnt = bundle.line_statuses.len();
                                    if let Ok(mut g) = state.lock() {
                                        let mut next_trains = bundle.trains;
                                        trains::infer_headings_from_previous(&g.trains, &mut next_trains);
                                        g.trains = next_trains;
                                        g.trains_meta.mark_live(bundle.source.clone());
                                        if !bundle.line_statuses.is_empty() {
                                            g.rail_statuses = bundle.line_statuses;
                                            g.rail_status_meta.mark_live("TfL-RELAY");
                                        }
                                        g.ticker_dirty = true;
                                    }
                                    health::record_ok_shared(&health_reg, "trains.global", t_cnt, health::TransportKind::Relay, Some(lat), Some(200), &tag);
                                    let mut gtfs_total = 0usize;
                                    for (prov, pcnt) in &bundle.provider_counts {
                                        let eid = match prov.as_str() {
                                            "FI" | "digitraffic" => Some("trains.digitraffic"),
                                            "NO" | "entur" | "entur-siri-vm" => Some("trains.entur"),
                                            "MBTA" | "mbta" | "mbta-gtfs-rt" => Some("trains.mbta"),
                                            "IE" | "irishrail" | "irish-rail" => Some("trains.irishrail"),
                                            "AMTRAK" | "amtrak" | "amtraker" => Some("trains.amtrak"),
                                            "UK" | "TFL-LIVE" | "tfl-arrivals" => Some("trains.tfl_live"),
                                            "DE" | "VBB" | "vbb-radar" => Some("trains.vbb"),
                                            "SEPTA" | "septa" => Some("trains.septa"),
                                            "nl-ovapi" | "us-mta" | "au-translink" | "ca-ttc"
                                            | "us-kcm" | "us-rtd" | "us-mn" | "ca-calgary" => {
                                                gtfs_total += *pcnt;
                                                None
                                            }
                                            _ => None,
                                        };
                                        if let Some(id) = eid {
                                            health::record_ok_shared(&health_reg, id, *pcnt, health::TransportKind::Relay, Some(lat), Some(200), &tag);
                                        }
                                    }
                                    if gtfs_total > 0 {
                                        health::record_ok_shared(&health_reg, "trains.global_gtfs", gtfs_total, health::TransportKind::Relay, Some(lat), Some(200), &tag);
                                    }
                                    if s_cnt > 0 {
                                        health::record_ok_shared(&health_reg, "trains.tfl", s_cnt, health::TransportKind::Relay, Some(lat), Some(200), &tag);
                                    }
                                    used_relay = true;
                                }
                            }
                        }
                        Ok(resp) => {
                            let code = resp.status().as_u16();
                            let msg = format!("Relay /api/trains/global HTTP {code}");
                            health::record_error_shared(&health_reg, "trains.global", Some(code), &msg, health::TransportKind::Relay, true);
                        }
                        Err(e) => {
                            let msg = format!("Relay /api/trains/global: {e}");
                            health::record_error_shared(&health_reg, "trains.global", None, &msg, health::TransportKind::Relay, true);
                        }
                    }
                }

                if !used_relay {
                    let mut combined: Vec<trains::Train> = Vec::new();
                    let mut sources: Vec<&'static str> = Vec::new();

                    // 1. Digitraffic Finland (CC BY 4.0)
                    let t0 = std::time::Instant::now();
                    match client
                        .get("https://rata.digitraffic.fi/api/v1/train-locations/latest/")
                        .header("Digitraffic-User", "terra-mctl/0.3")
                        .header("Accept", "application/json, application/geo+json")
                        .send()
                        .await
                    {
                        Ok(r) if r.status().is_success() => {
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = trains::parse_digitraffic_trains(&txt, now);
                                health::record_ok_shared(&health_reg, "trains.digitraffic", pts.len(), health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                                if !pts.is_empty() {
                                    sources.push("FI");
                                    combined.extend(pts);
                                }
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("Digitraffic HTTP {code}");
                            health::record_error_shared(&health_reg, "trains.digitraffic", Some(code), &msg, health::TransportKind::Direct, true);
                        }
                        Err(e) => {
                            let msg = format!("Digitraffic: {e}");
                            health::record_error_shared(&health_reg, "trains.digitraffic", None, &msg, health::TransportKind::Direct, true);
                        }
                    }

                    // 2. Entur Norway SIRI-VM (VYG + GOA + SJN)
                    let t0 = std::time::Instant::now();
                    let mut no_cnt = 0usize;
                    let mut no_err: Option<(Option<u16>, String)> = None;
                    for ds in ["VYG", "GOA", "SJN"] {
                        let u = format!("https://api.entur.io/realtime/v1/rest/vm?datasetId={ds}");
                        match client.get(&u).header("ET-Client-Name", "terra-mctl-observatory").send().await {
                            Ok(r) if r.status().is_success() => {
                                if let Ok(txt) = r.text().await {
                                    let pts = trains::parse_entur_siri_vm(&txt, now);
                                    no_cnt += pts.len();
                                    combined.extend(pts);
                                }
                            }
                            Ok(r) => no_err = Some((Some(r.status().as_u16()), format!("Entur {ds} HTTP {}", r.status().as_u16()))),
                            Err(e) => no_err = Some((None, format!("Entur {ds}: {e}"))),
                        }
                    }
                    let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    if no_cnt > 0 || no_err.is_none() {
                        health::record_ok_shared(&health_reg, "trains.entur", no_cnt, health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                        if no_cnt > 0 { sources.push("NO"); }
                    } else if let Some((code, msg)) = no_err {
                        health::record_error_shared(&health_reg, "trains.entur", code, &msg, health::TransportKind::Direct, true);
                    }

                    // 3. Boston MBTA GTFS-RT Rail
                    let t0 = std::time::Instant::now();
                    match client.get("https://cdn.mbta.com/realtime/VehiclePositions.json").send().await {
                        Ok(r) if r.status().is_success() => {
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = trains::parse_mbta_rail(&txt, now);
                                health::record_ok_shared(&health_reg, "trains.mbta", pts.len(), health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                                if !pts.is_empty() {
                                    sources.push("MBTA");
                                    combined.extend(pts);
                                }
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("MBTA HTTP {code}");
                            health::record_error_shared(&health_reg, "trains.mbta", Some(code), &msg, health::TransportKind::Direct, true);
                        }
                        Err(e) => {
                            let msg = format!("MBTA: {e}");
                            health::record_error_shared(&health_reg, "trains.mbta", None, &msg, health::TransportKind::Direct, true);
                        }
                    }

                    // 4. Irish Rail (Iarnród Éireann)
                    let t0 = std::time::Instant::now();
                    match client.get("https://api.irishrail.ie/realtime/realtime.asmx/getCurrentTrainsXML").send().await {
                        Ok(r) if r.status().is_success() => {
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = trains::parse_irish_rail_xml(&txt, now);
                                health::record_ok_shared(&health_reg, "trains.irishrail", pts.len(), health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                                if !pts.is_empty() {
                                    sources.push("IE");
                                    combined.extend(pts);
                                }
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("IrishRail HTTP {code}");
                            health::record_error_shared(&health_reg, "trains.irishrail", Some(code), &msg, health::TransportKind::Direct, true);
                        }
                        Err(e) => {
                            let msg = format!("IrishRail: {e}");
                            health::record_error_shared(&health_reg, "trains.irishrail", None, &msg, health::TransportKind::Direct, true);
                        }
                    }

                    // 5. Amtrak & VIA Rail (Amtraker v3 — every 2nd cycle = 60s polite cadence)
                    if cycle % 2 == 0 {
                        let t0 = std::time::Instant::now();
                        match client.get("https://api-v3.amtraker.com/v3/trains").send().await {
                            Ok(r) if r.status().is_success() => {
                                let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                if let Ok(txt) = r.text().await {
                                    let pts = trains::parse_amtraker_trains(&txt, now);
                                    health::record_ok_shared(&health_reg, "trains.amtrak", pts.len(), health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                                    if !pts.is_empty() {
                                        sources.push("AMTRAK");
                                        combined.extend(pts);
                                    }
                                }
                            }
                            Ok(r) => {
                                let code = r.status().as_u16();
                                let msg = format!("Amtraker HTTP {code}");
                                health::record_error_shared(&health_reg, "trains.amtrak", Some(code), &msg, health::TransportKind::Direct, true);
                            }
                            Err(e) => {
                                let msg = format!("Amtraker: {e}");
                                health::record_error_shared(&health_reg, "trains.amtrak", None, &msg, health::TransportKind::Direct, true);
                            }
                        }
                    } else if let Ok(g) = state.lock() {
                        // Preserve recent Amtrak/VIA trains between 60s polls
                        for t in &g.trains {
                            if t.id.starts_with("us-amtrak:") || t.id.starts_with("ca-via:") {
                                combined.push(t.clone());
                            }
                        }
                    }

                    // 6. TfL London Rail/Tube Line Status (every 2nd cycle = 60s)
                    if cycle % 2 == 0 {
                        let t0 = std::time::Instant::now();
                        match client.get("https://api.tfl.gov.uk/Line/Mode/tube,elizabeth-line,overground,dlr,national-rail/Status").send().await {
                            Ok(r) if r.status().is_success() => {
                                let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                if let Ok(txt) = r.text().await {
                                    let statuses = trains::parse_tfl_line_status(&txt, now);
                                    let sc = statuses.len();
                                    if let Ok(mut g) = state.lock() {
                                        g.rail_statuses = statuses;
                                        g.rail_status_meta.mark_live("TfL-OPEN-DATA");
                                    }
                                    health::record_ok_shared(&health_reg, "trains.tfl", sc, health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                                }
                            }
                            Ok(r) => {
                                let code = r.status().as_u16();
                                let msg = format!("TfL HTTP {code}");
                                if let Ok(mut g) = state.lock() { g.rail_status_meta.mark_http_error(code, "TfL"); }
                                health::record_error_shared(&health_reg, "trains.tfl", Some(code), &msg, health::TransportKind::Direct, true);
                            }
                            Err(e) => {
                                let msg = format!("TfL: {e}");
                                if let Ok(mut g) = state.lock() { g.rail_status_meta.mark_net_error(&msg); }
                                health::record_error_shared(&health_reg, "trains.tfl", None, &msg, health::TransportKind::Direct, true);
                            }
                        }
                    }

                    // 6b. VBB Germany Live Rail Radar (ICE/RE/RB/S-Bahn/U-Bahn)
                    let t0 = std::time::Instant::now();
                    match client
                        .get("https://v6.vbb.transport.rest/radar?north=53.6&west=11.2&south=51.1&east=15.0&results=250&suburban=true&subway=true&tram=false&bus=false&ferry=false&express=true&regional=true")
                        .send()
                        .await
                    {
                        Ok(r) if r.status().is_success() => {
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = trains::parse_vbb_radar_trains(&txt, now);
                                health::record_ok_shared(&health_reg, "trains.vbb", pts.len(), health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                                if !pts.is_empty() {
                                    sources.push("DE");
                                    combined.extend(pts);
                                }
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            health::record_error_shared(&health_reg, "trains.vbb", Some(code), &format!("VBB HTTP {code}"), health::TransportKind::Direct, true);
                        }
                        Err(e) => {
                            health::record_error_shared(&health_reg, "trains.vbb", None, &format!("VBB: {e}"), health::TransportKind::Direct, true);
                        }
                    }

                    // 6c. SEPTA Philadelphia Regional Rail
                    let t0 = std::time::Instant::now();
                    match client.get("https://www3.septa.org/api/TrainView/index.php").send().await {
                        Ok(r) if r.status().is_success() => {
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = trains::parse_septa_trainview_json(&txt, now);
                                health::record_ok_shared(&health_reg, "trains.septa", pts.len(), health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                                if !pts.is_empty() {
                                    sources.push("SEPTA");
                                    combined.extend(pts);
                                }
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            health::record_error_shared(&health_reg, "trains.septa", Some(code), &format!("SEPTA HTTP {code}"), health::TransportKind::Direct, true);
                        }
                        Err(e) => {
                            health::record_error_shared(&health_reg, "trains.septa", None, &format!("SEPTA: {e}"), health::TransportKind::Direct, true);
                        }
                    }

                    // 6d. UK Transport for London Live Running Trains (Tube, Elizabeth Line, DLR, Overground)
                    if tfl_stops.is_empty() {
                        for group in [
                            "bakerloo,central,circle,district,hammersmith-city,jubilee,metropolitan,northern,piccadilly,victoria,waterloo-city,elizabeth,dlr",
                            "liberty,lioness,mildmay,suffragette,weaver,windrush",
                        ] {
                            let url = format!("https://api.tfl.gov.uk/Line/{group}/StopPoints");
                            if let Ok(r) = client.get(&url).send().await {
                                if r.status().is_success() {
                                    if let Ok(txt) = r.text().await {
                                        tfl_stops.extend(trains::parse_tfl_stop_points_json(&txt));
                                    }
                                }
                            }
                        }
                    }
                    if !tfl_stops.is_empty() {
                        let t0 = std::time::Instant::now();
                        let mut tfl_pts = Vec::new();
                        for group in [
                            "bakerloo,central,circle,district,hammersmith-city,jubilee,metropolitan,northern,piccadilly,victoria,waterloo-city,elizabeth,dlr",
                            "liberty,lioness,mildmay,suffragette,weaver,windrush",
                        ] {
                            let url = format!("https://api.tfl.gov.uk/Line/{group}/Arrivals");
                            if let Ok(r) = client.get(&url).send().await {
                                if r.status().is_success() {
                                    if let Ok(txt) = r.text().await {
                                        tfl_pts.extend(trains::parse_tfl_arrivals_trains(&txt, &tfl_stops, now));
                                    }
                                }
                            }
                        }
                        let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                        if !tfl_pts.is_empty() {
                            health::record_ok_shared(&health_reg, "trains.tfl_live", tfl_pts.len(), health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                            sources.push("UK-TFL");
                            combined.extend(tfl_pts);
                        }
                    }

                    // 6e. UK National Rail Great Britain Mainline (Sheffield SHF + 18 hubs via free Rail Data Marketplace key)
                    if let Some(ref key) = uk_rail_key {
                        if cycle % 2 == 0 {
                            let mut uk_pts = Vec::new();
                            let batch_start = (((cycle / 2) as usize) * 6) % trains::UK_RDM_HUB_CRS.len();
                            for offset in 0..6 {
                                let crs = trains::UK_RDM_HUB_CRS[(batch_start + offset) % trains::UK_RDM_HUB_CRS.len()];
                                let url = format!(
                                    "https://api1.raildata.org.uk/1010-live-departure-board-dep1_2/LDBWS/api/20220120/GetDepBoardWithDetails/{crs}?numRows=20"
                                );
                                if let Ok(r) = client
                                    .get(&url)
                                    .header("x-apikey", key.as_str())
                                    .header("Accept", "application/json")
                                    .send()
                                    .await
                                {
                                    if r.status().is_success() {
                                        if let Ok(txt) = r.text().await {
                                            uk_pts.extend(trains::parse_uk_rdm_ldbws_trains(crs, &txt, now));
                                        }
                                    }
                                }
                            }
                            if !uk_pts.is_empty() {
                                cached_uk_rdm = uk_pts;
                            }
                        }
                        if !cached_uk_rdm.is_empty() {
                            sources.push("UK-NR");
                            combined.extend(cached_uk_rdm.iter().cloned());
                        }
                    }

                    // 6f. Global Keyless GTFS-RT + JSON Rail (NL OVapi, ES Renfe, CZ PID, CH SBB, FI HSL,
                    // NYC MTA+LIRR+MNR, Atlanta MARTA, AU Translink, Seattle, Denver, Twin Cities, Calgary, Halifax, Toronto TTC)
                    if cycle % 2 == 0 {
                        let t0 = std::time::Instant::now();
                        let mut gtfs_pts = Vec::new();
                        let pb_feeds: &[(&str, &str, &str, &str, &str, &str, usize)] = &[
                            ("https://gtfs.ovapi.nl/nl/vehiclePositions.pb", "NL", "OVapi Netherlands", "nl-ovapi", "OVapi NL (CC0)", "nl-ovapi", 360),
                            ("https://gtfsrt.renfe.com/vehicle_positions.pb", "ES", "Renfe Spain", "es-renfe", "Renfe Open Data (CC BY 4.0)", "es-renfe", 320),
                            ("https://realtime.hsl.fi/realtime/vehicle-positions/v2/hsl", "FI", "HSL Helsinki", "fi-hsl", "HSL Digitransit", "fi-hsl", 140),
                            ("https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs", "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-123456", 110),
                            ("https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs-ace", "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-ace", 100),
                            ("https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs-bdfm", "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-bdfm", 100),
                            ("https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs-nqrw", "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-nqrw", 100),
                            ("https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/lirr%2Fgtfs-lirr", "US", "MTA LIRR", "us-lirr", "MTA LIRR Open Data", "us-lirr", 120),
                            ("https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/mnr%2Fgtfs-mnr", "US", "MTA Metro-North", "us-mnr", "MTA Metro-North Open Data", "us-mnr", 120),
                            ("https://gtfs-rt.itsmarta.com/TMGTFSRealTimeWebService/vehicle/vehiclepositions.pb", "US", "MARTA Atlanta", "us-marta", "MARTA Open Data", "us-marta", 90),
                            ("https://gtfsrt.api.translink.com.au/api/realtime/SEQ/VehiclePositions", "AU", "Translink QLD", "au-translink", "Translink Queensland (CC BY 4.0)", "au-seq", 280),
                            ("https://s3.amazonaws.com/kcm-alerts-realtime-prod/vehiclepositions.pb", "US", "King County Metro", "us-kcm", "King County Metro", "us-kcm", 140),
                            ("https://open-data.rtd-denver.com/files/gtfs-rt/rtd/VehiclePosition.pb", "US", "RTD Denver", "us-rtd", "RTD Denver Open Data", "us-rtd", 120),
                            ("https://svc.metrotransit.org/mtgtfs/vehiclepositions.pb", "US", "Metro Transit MN", "us-mn", "Metro Transit Twin Cities", "us-mn", 120),
                            ("https://data.calgary.ca/download/am7c-qe3u/application/octet-stream", "CA", "Calgary Transit", "ca-calgary", "City of Calgary Open Data", "ca-yyc", 100),
                            ("https://gtfs.halifax.ca/realtime/Vehicle/VehiclePositions.pb", "CA", "Halifax Transit", "ca-halifax", "Halifax Open Data", "ca-yhz", 70),
                        ];
                        for &(url, country, op, src, attr, pfx, cap) in pb_feeds {
                            if let Ok(r) = client.get(url).send().await {
                                if r.status().is_success() {
                                    if let Ok(bytes) = r.bytes().await {
                                        gtfs_pts.extend(wave2_osint_transit::decode_gtfs_rt_vehicle_positions(
                                            &bytes, country, op, src, attr, pfx, now, cap,
                                        ));
                                    }
                                }
                            }
                        }
                        if let Ok(r) = client.get("https://webservices.umoiq.com/service/publicJSONFeed?command=vehicleLocations&a=ttc&t=0").send().await {
                            if r.status().is_success() {
                                if let Ok(txt) = r.text().await {
                                    gtfs_pts.extend(wave2_osint_transit::parse_ttc_umoiq_json(&txt, now, 200));
                                }
                            }
                        }
                        if let Ok(r) = client.get("https://mapa.pid.cz/getData.php").send().await {
                            if r.status().is_success() {
                                if let Ok(txt) = r.text().await {
                                    gtfs_pts.extend(trains::parse_pid_cz_trains(&txt, now, 240));
                                }
                            }
                        }
                        let sbb_idx = ((cycle / 2) as usize) % trains::SWISS_SBB_HUBS.len();
                        for offset in 0..2 {
                            let hub = trains::SWISS_SBB_HUBS[(sbb_idx + offset) % trains::SWISS_SBB_HUBS.len()];
                            let url = format!(
                                "https://transport.opendata.ch/v1/stationboard?station={}&limit=20",
                                hub.replace(' ', "+").replace('ü', "%C3%BC").replace('è', "%C3%A8")
                            );
                            if let Ok(r) = client.get(&url).send().await {
                                if r.status().is_success() {
                                    if let Ok(txt) = r.text().await {
                                        gtfs_pts.extend(trains::parse_swiss_sbb_stationboard(&txt, now));
                                    }
                                }
                            }
                        }
                        let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                        if !gtfs_pts.is_empty() {
                            health::record_ok_shared(&health_reg, "trains.global_gtfs", gtfs_pts.len(), health::TransportKind::Direct, Some(lat), Some(200), "DIRECT");
                            cached_global_gtfs = gtfs_pts;
                        }
                    }
                    if !cached_global_gtfs.is_empty() {
                        sources.push("GLOBAL");
                        combined.extend(cached_global_gtfs.iter().cloned());
                    }

                    if !combined.is_empty() {
                        let src_lbl = if sources.is_empty() {
                            "GLOBAL-RAIL".to_string()
                        } else {
                            format!("RAIL:{}", sources.join("+"))
                        };
                        let cnt = combined.len();
                        if let Ok(mut g) = state.lock() {
                            trains::infer_headings_from_previous(&g.trains, &mut combined);
                            g.trains = combined;
                            g.trains_meta.mark_live(src_lbl);
                            g.ticker_dirty = true;
                        }
                        health::record_ok_shared(&health_reg, "trains.global", cnt, health::TransportKind::Direct, None, Some(200), "DIRECT");
                    } else if let Ok(mut g) = state.lock() {
                        g.trains_meta.mark_net_error("No live rail providers responded");
                        health::record_error_shared(&health_reg, "trains.global", None, "No live rail providers responded", health::TransportKind::Direct, true);
                    }
                }

                cycle = cycle.wrapping_add(1);
                // Relay serves cached RAM JSON cheaply -> poll every 10s for crisp live motion; direct mode stays polite at 25s
                let sleep_secs = if used_relay { 10 } else { 25 };
                feed_sleep(std::time::Duration::from_secs(sleep_secs)).await;
            }
        });
    }

    // 15. Phases 2–4 Live Research Feeds (SondeHub, FAA NAS, IOC Sea-Level, IMF PortWatch, EMSC, Smithsonian Volcanoes, Sensor.Community, Open-Meteo Flood)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let health_reg = Arc::clone(&health_reg);
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let mut cycle: u64 = 0;
            let trp = transport_for_relay(&relay);
            while is_active_gen(&gen_arc, my_gen) {
                let now = Utc::now();

                // --- Phase 2: SondeHub Weather Balloons (every 2m) ---
                {
                    let url = match relay.as_deref() {
                        Some(r) => format!("{}/api/atmosphere/sondehub", r.trim_end_matches('/')),
                        None => "https://api.v2.sondehub.org/sondes?lat=30&lon=0&distance=20000000".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let items = research_alpha::parse_sondehub_json(&txt, now);
                                let cnt = items.len();
                                if let Ok(mut g) = state.lock() {
                                    g.weather_balloons = items;
                                    g.sondehub_meta.mark_live("SONDEHUB-V2");
                                }
                                health::record_ok_shared(&health_reg, "atmosphere.sondehub", cnt, trp, Some(lat), Some(200), &tag);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("SondeHub HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.sondehub_meta.mark_http_error(code, "SondeHub"); }
                            health::record_error_shared(&health_reg, "atmosphere.sondehub", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("SondeHub: {e}");
                            if let Ok(mut g) = state.lock() { g.sondehub_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "atmosphere.sondehub", None, &msg, trp, true);
                        }
                    }
                }

                // --- Phase 2: FAA NAS Airport Delays (every 2m) ---
                {
                    let url = match relay.as_deref() {
                        Some(r) => format!("{}/api/aviation/faa-nas", r.trim_end_matches('/')),
                        None => "https://nasstatus.faa.gov/api/airport-status-information".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let items = research_alpha::parse_faa_nas_xml(&txt, now);
                                let cnt = items.len();
                                if let Ok(mut g) = state.lock() {
                                    g.airport_delays = items;
                                    g.faa_nas_meta.mark_live("FAA-NAS-XML");
                                }
                                health::record_ok_shared(&health_reg, "aviation.faa_nas", cnt, trp, Some(lat), Some(200), &tag);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("FAA NAS HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.faa_nas_meta.mark_http_error(code, "FAA NAS"); }
                            health::record_error_shared(&health_reg, "aviation.faa_nas", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("FAA NAS: {e}");
                            if let Ok(mut g) = state.lock() { g.faa_nas_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "aviation.faa_nas", None, &msg, trp, true);
                        }
                    }
                }

                // --- Phase 4: EMSC Rapid Seismic (every 2m, deduplicated into USGS) ---
                {
                    let url = match relay.as_deref() {
                        Some(r) => format!("{}/api/hazards/emsc", r.trim_end_matches('/')),
                        None => "https://www.seismicportal.eu/fdsnws/event/1/query?format=json&limit=100".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let emsc = research_alpha::parse_emsc_geojson(&txt);
                                let cnt = emsc.len();
                                if let Ok(mut g) = state.lock() {
                                    research_alpha::merge_emsc_into_usgs(&mut g.earthquakes, emsc);
                                    g.emsc_meta.mark_live("EMSC-FDSN");
                                    g.ticker_dirty = true;
                                }
                                health::record_ok_shared(&health_reg, "hazards.emsc", cnt, trp, Some(lat), Some(200), &tag);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("EMSC HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.emsc_meta.mark_http_error(code, "EMSC"); }
                            health::record_error_shared(&health_reg, "hazards.emsc", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("EMSC: {e}");
                            if let Ok(mut g) = state.lock() { g.emsc_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "hazards.emsc", None, &msg, trp, true);
                        }
                    }
                }

                // --- Phase 3 & 4 slower-cadence feeds (every 15m = cycle % 8 == 0) ---
                if cycle % 8 == 0 {
                    // Sensor.Community PM2.5 spatial-binned QC
                    let url = match relay.as_deref() {
                        Some(r) => format!("{}/api/air/sensor-community", r.trim_end_matches('/')),
                        None => "https://data.sensor.community/static/v2/data.1h.json".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let binned = research_alpha::parse_sensor_community_binned(&txt, now);
                                let cnt = binned.len();
                                if let Ok(mut g) = state.lock() {
                                    g.air_quality_stations.retain(|s| !s.id.starts_with("sc:"));
                                    g.air_quality_stations.extend(binned);
                                    g.sensor_comm_meta.mark_live("SENSOR.COMMUNITY");
                                }
                                health::record_ok_shared(&health_reg, "weather.sensor_community", cnt, trp, Some(lat), Some(200), &tag);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("Sensor.Community HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.sensor_comm_meta.mark_http_error(code, "Sensor.Community"); }
                            health::record_error_shared(&health_reg, "weather.sensor_community", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("Sensor.Community: {e}");
                            if let Ok(mut g) = state.lock() { g.sensor_comm_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "weather.sensor_community", None, &msg, trp, true);
                        }
                    }
                }

                // --- Phase 3: IOC Sea-Level & IMF PortWatch + Phase 4: Smithsonian Volcanoes (every 30m = cycle % 15 == 0) ---
                if cycle % 15 == 0 {
                    // IOC Sea-Level Stations (v1)
                    let url = match relay.as_deref() {
                        Some(r) => format!("{}/api/ocean/ioc-stations", r.trim_end_matches('/')),
                        None => "https://www.ioc-sealevelmonitoring.org/service.php?query=stationlist&format=json".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let gauges = research_alpha::parse_ioc_station_list(&txt, now);
                                let cnt = gauges.len();
                                if let Ok(mut g) = state.lock() {
                                    g.tide_gauges = gauges;
                                    g.ioc_meta.mark_live("UNESCO-IOC-V1");
                                }
                                health::record_ok_shared(&health_reg, "ocean.ioc_sealevel", cnt, trp, Some(lat), Some(200), &tag);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("IOC Sea-Level HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.ioc_meta.mark_http_error(code, "IOC Sea-Level"); }
                            health::record_error_shared(&health_reg, "ocean.ioc_sealevel", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("IOC Sea-Level: {e}");
                            if let Ok(mut g) = state.lock() { g.ioc_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "ocean.ioc_sealevel", None, &msg, trp, true);
                        }
                    }

                    // IMF PortWatch Chokepoints
                    let url = match relay.as_deref() {
                        Some(r) => format!("{}/api/maritime/portwatch", r.trim_end_matches('/')),
                        None => "https://services9.arcgis.com/weJ1QsnbMYJlCHdG/arcgis/rest/services/Daily_Chokepoints_Data/FeatureServer/0/query?where=1%3D1&outFields=*&orderByFields=date%20DESC&resultRecordCount=300&f=json".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let cps = research_alpha::parse_imf_portwatch_json(&txt);
                                let cnt = cps.len();
                                if let Ok(mut g) = state.lock() {
                                    g.chokepoints = cps;
                                    g.portwatch_meta.mark_live("IMF-PORTWATCH");
                                }
                                health::record_ok_shared(&health_reg, "maritime.portwatch", cnt, trp, Some(lat), Some(200), &tag);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("IMF PortWatch HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.portwatch_meta.mark_http_error(code, "IMF PortWatch"); }
                            health::record_error_shared(&health_reg, "maritime.portwatch", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("IMF PortWatch: {e}");
                            if let Ok(mut g) = state.lock() { g.portwatch_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "maritime.portwatch", None, &msg, trp, true);
                        }
                    }

                    // Smithsonian Weekly Volcano Report RSS
                    let url = match relay.as_deref() {
                        Some(r) => format!("{}/api/hazards/smithsonian-volcanoes", r.trim_end_matches('/')),
                        None => "https://volcano.si.edu/news/WeeklyVolcanoRSS.xml".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let vols = research_alpha::parse_smithsonian_volcano_rss(&txt, now);
                                let cnt = vols.len();
                                if let Ok(mut g) = state.lock() {
                                    g.global_events.retain(|e| !e.id.starts_with("gvp:"));
                                    g.global_events.extend(vols);
                                    g.smithsonian_meta.mark_live("SMITHSONIAN-GVP");
                                    g.ticker_dirty = true;
                                }
                                health::record_ok_shared(&health_reg, "hazards.smithsonian", cnt, trp, Some(lat), Some(200), &tag);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("Smithsonian GVP HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.smithsonian_meta.mark_http_error(code, "Smithsonian GVP"); }
                            health::record_error_shared(&health_reg, "hazards.smithsonian", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("Smithsonian GVP: {e}");
                            if let Ok(mut g) = state.lock() { g.smithsonian_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "hazards.smithsonian", None, &msg, trp, true);
                        }
                    }
                }

                // --- Phase 4: Open-Meteo Flood 32 Major River Basins (every 6h = cycle % 180 == 0, 4 calls/day!) ---
                if cycle % 180 == 0 {
                    let url = match relay.as_deref() {
                        Some(r) => format!("{}/api/earth/floods", r.trim_end_matches('/')),
                        None => research_alpha::open_meteo_flood_batch_url(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let floods = research_alpha::parse_open_meteo_flood_batch(&txt);
                                let cnt = floods.len();
                                if let Ok(mut g) = state.lock() {
                                    g.river_floods = floods;
                                    g.flood_meta.mark_live("OPEN-METEO-GLOFAS");
                                }
                                health::record_ok_shared(&health_reg, "hazards.openmeteo_flood", cnt, trp, Some(lat), Some(200), &tag);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("Open-Meteo Flood HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.flood_meta.mark_http_error(code, "Open-Meteo Flood"); }
                            health::record_error_shared(&health_reg, "hazards.openmeteo_flood", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("Open-Meteo Flood: {e}");
                            if let Ok(mut g) = state.lock() { g.flood_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "hazards.openmeteo_flood", None, &msg, trp, true);
                        }
                    }
                }

                cycle = cycle.wrapping_add(1);
                feed_sleep(std::time::Duration::from_secs(120)).await;
            }
        });
    }

    // 16. Phases 5–8 Live Research Feeds (Grid/Gas/BGP, Deep Space, Climate/Humanitarian/Ref, Ground Mobility & Biosphere)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let health_reg = Arc::clone(&health_reg);
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let mut cycle: u64 = 0;
            let trp = transport_for_relay(&relay);
            while is_active_gen(&gen_arc, my_gen) {
                let now = Utc::now();

                // === Phase 5: Energinet DK, UKPN Faults, ENTSOG Gas & RIPE RIS BGP (every 5m) ===
                {
                    let mut next_nodes: Vec<research_beta::GridMonitorNode> = Vec::new();
                    // 5a. Energinet Denmark
                    let u = match relay.as_deref() {
                        Some(r) => format!("{}/api/energy/energinet", r.trim_end_matches('/')),
                        None => "https://api.energidataservice.dk/dataset/PowerSystemRightNow?limit=5".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&u).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_energinet_json(&txt, now);
                                health::record_ok_shared(&health_reg, "energy.energinet", pts.len(), trp, Some(lat), Some(200), &tag);
                                if let Ok(mut g) = state.lock() { g.energinet_meta.mark_live("ENERGINET-DK"); }
                                next_nodes.extend(pts);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("Energinet HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.energinet_meta.mark_http_error(code, "Energinet"); }
                            health::record_error_shared(&health_reg, "energy.energinet", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("Energinet: {e}");
                            if let Ok(mut g) = state.lock() { g.energinet_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "energy.energinet", None, &msg, trp, true);
                        }
                    }

                    // 5b. UK Power Networks Live Faults
                    let u = match relay.as_deref() {
                        Some(r) => format!("{}/api/energy/ukpn-faults", r.trim_end_matches('/')),
                        None => "https://ukpowernetworks.opendatasoft.com/api/explore/v2.1/catalog/datasets/ukpn-live-faults/records?limit=60".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&u).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_ukpn_faults_json(&txt, now);
                                health::record_ok_shared(&health_reg, "energy.ukpn", pts.len(), trp, Some(lat), Some(200), &tag);
                                if let Ok(mut g) = state.lock() { g.ukpn_meta.mark_live("UKPN-LIVE"); }
                                next_nodes.extend(pts);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("UKPN HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.ukpn_meta.mark_http_error(code, "UKPN"); }
                            health::record_error_shared(&health_reg, "energy.ukpn", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("UKPN: {e}");
                            if let Ok(mut g) = state.lock() { g.ukpn_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "energy.ukpn", None, &msg, trp, true);
                        }
                    }

                    // 5c. ENTSOG European Gas Transmission (every 30m = cycle % 6 == 0)
                    if cycle % 6 == 0 {
                        let u = match relay.as_deref() {
                            Some(r) => format!("{}/api/energy/entsog", r.trim_end_matches('/')),
                            None => "https://transparency.entsog.eu/api/v1/operationaldata.json?indicator=Physical%20Flow&periodType=day&limit=80".to_string(),
                        };
                        let t0 = std::time::Instant::now();
                        match client.get(&u).send().await {
                            Ok(r) if r.status().is_success() => {
                                let tag = response_cache_tag(&r);
                                let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                if let Ok(txt) = r.text().await {
                                    let pts = research_beta::parse_entsog_json(&txt, now);
                                    health::record_ok_shared(&health_reg, "energy.entsog", pts.len(), trp, Some(lat), Some(200), &tag);
                                    if let Ok(mut g) = state.lock() { g.entsog_meta.mark_live("ENTSOG-GAS"); }
                                    next_nodes.extend(pts);
                                }
                            }
                            Ok(r) => {
                                let code = r.status().as_u16();
                                let msg = format!("ENTSOG HTTP {code}");
                                if let Ok(mut g) = state.lock() { g.entsog_meta.mark_http_error(code, "ENTSOG"); }
                                health::record_error_shared(&health_reg, "energy.entsog", Some(code), &msg, trp, true);
                            }
                            Err(e) => {
                                let msg = format!("ENTSOG: {e}");
                                if let Ok(mut g) = state.lock() { g.entsog_meta.mark_net_error(&msg); }
                                health::record_error_shared(&health_reg, "energy.entsog", None, &msg, trp, true);
                            }
                        }
                    } else if let Ok(g) = state.lock() {
                        for n in &g.grid_nodes {
                            if n.kind == research_beta::GridNodeKind::EntsogGas {
                                next_nodes.push(n.clone());
                            }
                        }
                    }

                    // 5d. RIPE RIS Live BGP Churn (relay-filtered only!)
                    if let Some(ref rbase) = relay {
                        let u = format!("{}/api/intel/ripe-ris", rbase.trim_end_matches('/'));
                        let t0 = std::time::Instant::now();
                        match client.get(&u).send().await {
                            Ok(r) if r.status().is_success() => {
                                let tag = response_cache_tag(&r);
                                let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                if let Ok(txt) = r.text().await {
                                    let pts = research_beta::parse_ripe_ris_summary_json(&txt, now);
                                    health::record_ok_shared(&health_reg, "intel.ripe_ris", pts.len(), health::TransportKind::Relay, Some(lat), Some(200), &tag);
                                    if let Ok(mut g) = state.lock() { g.ripe_ris_meta.mark_live("RIPE-RIS-RELAY"); }
                                    next_nodes.extend(pts);
                                }
                            }
                            Ok(r) => {
                                let code = r.status().as_u16();
                                let msg = format!("RIPE RIS relay HTTP {code}");
                                if let Ok(mut g) = state.lock() { g.ripe_ris_meta.mark_http_error(code, "RIPE RIS"); }
                                health::record_error_shared(&health_reg, "intel.ripe_ris", Some(code), &msg, health::TransportKind::Relay, true);
                            }
                            Err(e) => {
                                let msg = format!("RIPE RIS relay: {e}");
                                if let Ok(mut g) = state.lock() { g.ripe_ris_meta.mark_net_error(&msg); }
                                health::record_error_shared(&health_reg, "intel.ripe_ris", None, &msg, health::TransportKind::Relay, true);
                            }
                        }
                    } else {
                        if let Ok(mut g) = state.lock() {
                            g.ripe_ris_meta.status = FeedStatus::Connecting;
                            g.ripe_ris_meta.source = "RELAY-REQUIRED".to_string();
                            g.ripe_ris_meta.last_updated = None;
                            g.ripe_ris_meta.last_error = None;
                        }
                        if let Ok(mut hr) = health_reg.write() {
                            hr.set_state("intel.ripe_ris", health::EndpointState::Disabled);
                        }
                    }

                    if !next_nodes.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            g.grid_nodes = next_nodes;
                        }
                    }
                }

                // === Phase 6: Deep Space — GraceDB & Fink every 30m, Fireballs every 6h, Sentry & GWOSC every 12h ===
                if cycle % 6 == 0 {
                    let mut ds_all: Vec<research_beta::DeepSpaceEvent> = Vec::new();
                    // 6a. JPL Fireballs (every 6h = cycle % 72 == 0; preserve cached between cycles)
                    if cycle % 72 == 0 {
                        let u = match relay.as_deref() {
                            Some(r) => format!("{}/api/space/jpl-fireballs", r.trim_end_matches('/')),
                            None => "https://ssd-api.jpl.nasa.gov/fireball.api?limit=50".to_string(),
                        };
                        let t0 = std::time::Instant::now();
                        match client.get(&u).send().await {
                            Ok(r) if r.status().is_success() => {
                                let tag = response_cache_tag(&r);
                                let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                if let Ok(txt) = r.text().await {
                                    let pts = research_beta::parse_jpl_fireballs_json(&txt);
                                    health::record_ok_shared(&health_reg, "space.jpl_fireballs", pts.len(), trp, Some(lat), Some(200), &tag);
                                    if let Ok(mut g) = state.lock() { g.fireball_meta.mark_live("NASA-JPL-CNEOS"); }
                                    ds_all.extend(pts);
                                }
                            }
                            Ok(r) => {
                                let code = r.status().as_u16();
                                let msg = format!("JPL Fireballs HTTP {code}");
                                if let Ok(mut g) = state.lock() { g.fireball_meta.mark_http_error(code, "JPL Fireballs"); }
                                health::record_error_shared(&health_reg, "space.jpl_fireballs", Some(code), &msg, trp, true);
                            }
                            Err(e) => {
                                let msg = format!("JPL Fireballs: {e}");
                                if let Ok(mut g) = state.lock() { g.fireball_meta.mark_net_error(&msg); }
                                health::record_error_shared(&health_reg, "space.jpl_fireballs", None, &msg, trp, true);
                            }
                        }
                    } else if let Ok(g) = state.lock() {
                        ds_all.extend(g.deep_space_events.iter().filter(|e| e.kind == research_beta::DeepSpaceKind::JplFireball).cloned());
                    }

                    // 6b. JPL Sentry (every 12h = cycle % 144 == 0; preserve cached between cycles)
                    if cycle % 144 == 0 {
                        let u = match relay.as_deref() {
                            Some(r) => format!("{}/api/space/jpl-sentry", r.trim_end_matches('/')),
                            None => "https://ssd-api.jpl.nasa.gov/sentry.api?removed=0".to_string(),
                        };
                        let t0 = std::time::Instant::now();
                        match client.get(&u).send().await {
                            Ok(r) if r.status().is_success() => {
                                let tag = response_cache_tag(&r);
                                let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                if let Ok(txt) = r.text().await {
                                    let pts = research_beta::parse_jpl_sentry_json(&txt);
                                    health::record_ok_shared(&health_reg, "space.jpl_sentry", pts.len(), trp, Some(lat), Some(200), &tag);
                                    if let Ok(mut g) = state.lock() { g.sentry_meta.mark_live("NASA-JPL-SENTRY"); }
                                    ds_all.extend(pts);
                                }
                            }
                            Ok(r) => {
                                let code = r.status().as_u16();
                                let msg = format!("JPL Sentry HTTP {code}");
                                if let Ok(mut g) = state.lock() { g.sentry_meta.mark_http_error(code, "JPL Sentry"); }
                                health::record_error_shared(&health_reg, "space.jpl_sentry", Some(code), &msg, trp, true);
                            }
                            Err(e) => {
                                let msg = format!("JPL Sentry: {e}");
                                if let Ok(mut g) = state.lock() { g.sentry_meta.mark_net_error(&msg); }
                                health::record_error_shared(&health_reg, "space.jpl_sentry", None, &msg, trp, true);
                            }
                        }
                    } else if let Ok(g) = state.lock() {
                        ds_all.extend(g.deep_space_events.iter().filter(|e| e.kind == research_beta::DeepSpaceKind::JplSentry).cloned());
                    }

                    // 6c. GraceDB (every 30m) + GWOSC catalog (every 12h = cycle % 144 == 0)
                    let mut gw_cnt = 0usize;
                    let u_gdb = match relay.as_deref() {
                        Some(r) => format!("{}/api/space/gracedb", r.trim_end_matches('/')),
                        None => "https://gracedb.ligo.org/api/superevents/?format=json&count=25".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&u_gdb).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_gracedb_json(&txt);
                                gw_cnt += pts.len();
                                ds_all.extend(pts);
                                health::record_ok_shared(&health_reg, "space.gracedb_gwosc", gw_cnt, trp, Some(lat), Some(200), &tag);
                                if let Ok(mut g) = state.lock() { g.gw_meta.mark_live("LVK-GRACEDB+GWOSC"); }
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("GraceDB HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.gw_meta.mark_http_error(code, "GraceDB"); }
                            health::record_error_shared(&health_reg, "space.gracedb_gwosc", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("GraceDB: {e}");
                            if let Ok(mut g) = state.lock() { g.gw_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "space.gracedb_gwosc", None, &msg, trp, true);
                        }
                    }
                    if cycle % 144 == 0 {
                        let u_gw = match relay.as_deref() {
                            Some(r) => format!("{}/api/space/gwosc", r.trim_end_matches('/')),
                            None => "https://gwosc.org/eventapi/jsonfull/GWTC-3-confident/".to_string(),
                        };
                        if let Ok(r) = client.get(&u_gw).send().await {
                            if r.status().is_success() {
                                let tag = response_cache_tag(&r);
                                if let Ok(txt) = r.text().await {
                                    let pts = research_beta::parse_gwosc_json(&txt);
                                    gw_cnt += pts.len();
                                    ds_all.extend(pts);
                                    if gw_cnt > 0 {
                                        if let Ok(mut g) = state.lock() { g.gw_meta.mark_live("LVK-GRACEDB+GWOSC"); }
                                        health::record_ok_shared(&health_reg, "space.gracedb_gwosc", gw_cnt, trp, None, Some(200), &tag);
                                    }
                                }
                            }
                        }
                    } else if let Ok(g) = state.lock() {
                        ds_all.extend(g.deep_space_events.iter().filter(|e| e.id.starts_with("gwosc-")).cloned());
                    }

                    // 6d. Fink Astronomical Broker
                    let u_fink = match relay.as_deref() {
                        Some(r) => format!("{}/api/space/fink", r.trim_end_matches('/')),
                        None => "https://api.ztf.fink-portal.org/api/v1/latests?class=Early%20SN%20Ia%20candidate&n=20".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&u_fink).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_fink_json(&txt);
                                health::record_ok_shared(&health_reg, "space.fink", pts.len(), trp, Some(lat), Some(200), &tag);
                                if let Ok(mut g) = state.lock() { g.fink_meta.mark_live("FINK-ZTF"); }
                                ds_all.extend(pts);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("Fink HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.fink_meta.mark_http_error(code, "Fink"); }
                            health::record_error_shared(&health_reg, "space.fink", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("Fink: {e}");
                            if let Ok(mut g) = state.lock() { g.fink_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "space.fink", None, &msg, trp, true);
                        }
                    }

                    if !ds_all.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            g.deep_space_events = ds_all;
                        }
                    }
                }

                // === Phase 7: Climate Baselines, IFRC GO, WHO DON, UNHCR & World Bank (every 30m = cycle % 6 == 0) ===
                if cycle % 6 == 0 {
                    // 7a. Humanitarian: IFRC GO + WHO DON
                    let mut hum_all: Vec<research_beta::HumanitarianAlert> = Vec::new();
                    let u_ifrc = match relay.as_deref() {
                        Some(r) => format!("{}/api/humanitarian/ifrc", r.trim_end_matches('/')),
                        None => "https://goadmin.ifrc.org/api/v2/event/?limit=40&ordering=-disaster_start_date".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&u_ifrc).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_ifrc_go_json(&txt);
                                health::record_ok_shared(&health_reg, "hazards.ifrc_go", pts.len(), trp, Some(lat), Some(200), &tag);
                                if let Ok(mut g) = state.lock() { g.ifrc_meta.mark_live("IFRC-GO-V2"); }
                                hum_all.extend(pts);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("IFRC GO HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.ifrc_meta.mark_http_error(code, "IFRC GO"); }
                            health::record_error_shared(&health_reg, "hazards.ifrc_go", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("IFRC GO: {e}");
                            if let Ok(mut g) = state.lock() { g.ifrc_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "hazards.ifrc_go", None, &msg, trp, true);
                        }
                    }

                    let u_who = match relay.as_deref() {
                        Some(r) => format!("{}/api/humanitarian/who-don", r.trim_end_matches('/')),
                        None => "https://www.who.int/api/news/diseaseoutbreaknews?$top=20&$orderby=PublicationDate%20desc".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&u_who).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_who_don_json(&txt);
                                health::record_ok_shared(&health_reg, "hazards.who_don", pts.len(), trp, Some(lat), Some(200), &tag);
                                if let Ok(mut g) = state.lock() { g.who_meta.mark_live("WHO-DON"); }
                                hum_all.extend(pts);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("WHO DON HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.who_meta.mark_http_error(code, "WHO DON"); }
                            health::record_error_shared(&health_reg, "hazards.who_don", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("WHO DON: {e}");
                            if let Ok(mut g) = state.lock() { g.who_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "hazards.who_don", None, &msg, trp, true);
                        }
                    }
                    if !hum_all.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            g.humanitarian_alerts = hum_all;
                        }
                    }
                }

                // 7b. Slow Climate & Demographic Reference (every 12h = cycle % 144 == 0)
                if cycle % 144 == 0 {
                    let mut cb = research_beta::ClimateBaseline::default();
                    let mut got_climate = 0usize;
                    let u_n = match relay.as_deref() {
                        Some(r) => format!("{}/api/climate/nsidc-north", r.trim_end_matches('/')),
                        None => "https://noaadata.apps.nsidc.org/NOAA/G02135/north/daily/data/N_seaice_extent_daily_v4.0.csv".to_string(),
                    };
                    if let Ok(r) = client.get(&u_n).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                let (v, d, h) = research_beta::parse_nsidc_sea_ice_csv(&txt);
                                if v.is_some() { got_climate += 1; }
                                cb.arctic_ice_mkm2 = v; cb.arctic_date = d; cb.arctic_history = h;
                            }
                        }
                    }
                    let u_s = match relay.as_deref() {
                        Some(r) => format!("{}/api/climate/nsidc-south", r.trim_end_matches('/')),
                        None => "https://noaadata.apps.nsidc.org/NOAA/G02135/south/daily/data/S_seaice_extent_daily_v4.0.csv".to_string(),
                    };
                    if let Ok(r) = client.get(&u_s).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                let (v, d, h) = research_beta::parse_nsidc_sea_ice_csv(&txt);
                                if v.is_some() { got_climate += 1; }
                                cb.antarctic_ice_mkm2 = v; cb.antarctic_date = d; cb.antarctic_history = h;
                            }
                        }
                    }
                    let u_co2 = match relay.as_deref() {
                        Some(r) => format!("{}/api/climate/noaa-co2", r.trim_end_matches('/')),
                        None => "https://gml.noaa.gov/webdata/ccgg/trends/co2/co2_weekly_mlo.csv".to_string(),
                    };
                    if let Ok(r) = client.get(&u_co2).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                let (v, d, h) = research_beta::parse_noaa_gml_csv(&txt);
                                if v.is_some() { got_climate += 1; }
                                cb.co2_ppm = v; cb.co2_date = d; cb.co2_history = h;
                            }
                        }
                    }
                    let u_ch4 = match relay.as_deref() {
                        Some(r) => format!("{}/api/climate/noaa-ch4", r.trim_end_matches('/')),
                        None => "https://gml.noaa.gov/webdata/ccgg/trends/ch4/ch4_mm_gl.csv".to_string(),
                    };
                    if let Ok(r) = client.get(&u_ch4).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                let (v, d, h) = research_beta::parse_noaa_gml_csv(&txt);
                                if v.is_some() { got_climate += 1; }
                                cb.ch4_ppb = v; cb.ch4_date = d; cb.ch4_history = h;
                            }
                        }
                    }
                    if got_climate > 0 {
                        if let Ok(mut g) = state.lock() {
                            g.climate_baseline = cb;
                            g.climate_meta.mark_live("NSIDC+NOAA-GML");
                        }
                        health::record_ok_shared(&health_reg, "climate.nsidc_noaa", got_climate, trp, None, Some(200), "OK");
                    } else {
                        if let Ok(mut g) = state.lock() { g.climate_meta.mark_net_error("NSIDC/NOAA climate unavailable"); }
                        health::record_error_shared(&health_reg, "climate.nsidc_noaa", None, "NSIDC/NOAA climate unavailable", trp, true);
                    }

                    // UNHCR + World Bank country context
                    let mut refs: Vec<research_beta::CountryReference> = Vec::new();
                    let u_unhcr = match relay.as_deref() {
                        Some(r) => format!("{}/api/humanitarian/unhcr", r.trim_end_matches('/')),
                        None => "https://api.unhcr.org/population/v1/population/?limit=40&yearFrom=2023&coo_all=true".to_string(),
                    };
                    if let Ok(r) = client.get(&u_unhcr).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                refs.extend(research_beta::parse_unhcr_population_json(&txt));
                            }
                        }
                    }
                    let u_wb = match relay.as_deref() {
                        Some(r) => format!("{}/api/intel/worldbank", r.trim_end_matches('/')),
                        None => "https://api.worldbank.org/v2/country/USA;CHN;GBR;DEU;JPN;IND;FRA;BRA/indicator/NY.GDP.MKTP.CD?format=json&mrv=1&per_page=20".to_string(),
                    };
                    if let Ok(r) = client.get(&u_wb).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                for (iso, name, gdp_bn, yr) in research_beta::parse_worldbank_indicator_all(&txt) {
                                    if let Some(existing) = refs.iter_mut().find(|c| c.iso3.eq_ignore_ascii_case(&iso)) {
                                        existing.gdp_usd_bn = Some(gdp_bn);
                                        existing.wb_year = Some(yr);
                                    } else {
                                        refs.push(research_beta::CountryReference {
                                            iso3: iso,
                                            name,
                                            refugees_displaced: None,
                                            unhcr_year: None,
                                            gdp_usd_bn: Some(gdp_bn),
                                            wb_year: Some(yr),
                                            attribution: "World Bank Open Data (CC BY 4.0)".to_string(),
                                        });
                                    }
                                }
                            }
                        }
                    }
                    if !refs.is_empty() {
                        let cnt = refs.len();
                        if let Ok(mut g) = state.lock() {
                            g.country_refs = refs;
                            g.unhcr_wb_meta.mark_live("UNHCR+WORLDBANK");
                        }
                        health::record_ok_shared(&health_reg, "intel.unhcr_worldbank", cnt, trp, None, Some(200), "OK");
                    } else {
                        if let Ok(mut g) = state.lock() { g.unhcr_wb_meta.mark_net_error("UNHCR/World Bank unavailable"); }
                        health::record_error_shared(&health_reg, "intel.unhcr_worldbank", None, "UNHCR/World Bank unavailable", trp, true);
                    }
                }

                // === Phase 8: Borders, GBFS, Fuel/EV, City Activity & Biosphere (every 10m = cycle % 2 == 0) ===
                if cycle % 2 == 0 {
                    let mut mob_all: Vec<research_beta::GroundActivityPoint> = Vec::new();
                    // 8a. US CBP Border Wait Times
                    let u = match relay.as_deref() {
                        Some(r) => format!("{}/api/mobility/cbp-borders", r.trim_end_matches('/')),
                        None => "https://bwt.cbp.gov/xml/bwt.xml".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&u).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_cbp_bwt_xml(&txt);
                                health::record_ok_shared(&health_reg, "mobility.cbp_borders", pts.len(), trp, Some(lat), Some(200), &tag);
                                if let Ok(mut g) = state.lock() { g.cbp_meta.mark_live("US-CBP-BWT"); }
                                mob_all.extend(pts);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("CBP BWT HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.cbp_meta.mark_http_error(code, "CBP BWT"); }
                            health::record_error_shared(&health_reg, "mobility.cbp_borders", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("CBP BWT: {e}");
                            if let Ok(mut g) = state.lock() { g.cbp_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "mobility.cbp_borders", None, &msg, trp, true);
                        }
                    }

                    // 8b. GBFS Global Shared Mobility Systems (every 6h = cycle % 72 == 0)
                    if cycle % 72 == 0 {
                        let u = match relay.as_deref() {
                            Some(r) => format!("{}/api/mobility/gbfs-systems", r.trim_end_matches('/')),
                            None => "https://raw.githubusercontent.com/MobilityData/gbfs/master/systems.csv".to_string(),
                        };
                        let t0 = std::time::Instant::now();
                        match client.get(&u).send().await {
                            Ok(r) if r.status().is_success() => {
                                let tag = response_cache_tag(&r);
                                let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                if let Ok(txt) = r.text().await {
                                    let pts = research_beta::parse_gbfs_systems_csv(&txt);
                                    health::record_ok_shared(&health_reg, "mobility.gbfs", pts.len(), trp, Some(lat), Some(200), &tag);
                                    if let Ok(mut g) = state.lock() { g.gbfs_meta.mark_live("MOBILITYDATA-GBFS"); }
                                    mob_all.extend(pts);
                                }
                            }
                            Ok(r) => {
                                let code = r.status().as_u16();
                                let msg = format!("GBFS HTTP {code}");
                                if let Ok(mut g) = state.lock() { g.gbfs_meta.mark_http_error(code, "GBFS"); }
                                health::record_error_shared(&health_reg, "mobility.gbfs", Some(code), &msg, trp, true);
                            }
                            Err(e) => {
                                let msg = format!("GBFS: {e}");
                                if let Ok(mut g) = state.lock() { g.gbfs_meta.mark_net_error(&msg); }
                                health::record_error_shared(&health_reg, "mobility.gbfs", None, &msg, trp, true);
                            }
                        }
                    } else if let Ok(g) = state.lock() {
                        for p in &g.ground_activities {
                            if p.kind == research_beta::GroundActivityKind::GbfsHub {
                                mob_all.push(p.clone());
                            }
                        }
                    }

                    // 8c. French Live Fuel + Dutch NDW EV Summary
                    let u_fr = match relay.as_deref() {
                        Some(r) => format!("{}/api/mobility/french-fuel", r.trim_end_matches('/')),
                        None => "https://data.economie.gouv.fr/api/explore/v2.1/catalog/datasets/prix-des-carburants-en-france-flux-instantane-v2/records?limit=60".to_string(),
                    };
                    let t0 = std::time::Instant::now();
                    match client.get(&u_fr).send().await {
                        Ok(r) if r.status().is_success() => {
                            let tag = response_cache_tag(&r);
                            let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_french_fuel_json(&txt);
                                health::record_ok_shared(&health_reg, "mobility.fuel_ev", pts.len(), trp, Some(lat), Some(200), &tag);
                                if let Ok(mut g) = state.lock() { g.fuel_ev_meta.mark_live("FR-FUEL-ETALAB"); }
                                mob_all.extend(pts);
                            }
                        }
                        Ok(r) => {
                            let code = r.status().as_u16();
                            let msg = format!("French Fuel HTTP {code}");
                            if let Ok(mut g) = state.lock() { g.fuel_ev_meta.mark_http_error(code, "French Fuel"); }
                            health::record_error_shared(&health_reg, "mobility.fuel_ev", Some(code), &msg, trp, true);
                        }
                        Err(e) => {
                            let msg = format!("French Fuel: {e}");
                            if let Ok(mut g) = state.lock() { g.fuel_ev_meta.mark_net_error(&msg); }
                            health::record_error_shared(&health_reg, "mobility.fuel_ev", None, &msg, trp, true);
                        }
                    }

                    // 8d. City Activity: Melbourne Pedestrians + Seattle 911 Fire Dispatch
                    let mut city_cnt = 0usize;
                    let u_sea = match relay.as_deref() {
                        Some(r) => format!("{}/api/mobility/seattle-911", r.trim_end_matches('/')),
                        None => "https://data.seattle.gov/resource/kzjm-xkqj.json?$limit=35".to_string(),
                    };
                    if let Ok(r) = client.get(&u_sea).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_seattle_fire_json(&txt);
                                city_cnt += pts.len();
                                mob_all.extend(pts);
                            }
                        }
                    }
                    let u_mel = match relay.as_deref() {
                        Some(r) => format!("{}/api/mobility/melbourne-ped", r.trim_end_matches('/')),
                        None => "https://data.melbourne.vic.gov.au/api/explore/v2.1/catalog/datasets/pedestrian-counting-system-past-hour-counts-per-minute/records?limit=40".to_string(),
                    };
                    if let Ok(r) = client.get(&u_mel).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                let pts = research_beta::parse_melbourne_ped_json(&txt);
                                city_cnt += pts.len();
                                mob_all.extend(pts);
                            }
                        }
                    }
                    if city_cnt > 0 {
                        if let Ok(mut g) = state.lock() { g.city_activity_meta.mark_live("SEATTLE911+MELB"); }
                        health::record_ok_shared(&health_reg, "mobility.city_activity", city_cnt, trp, None, Some(200), "OK");
                    } else {
                        if let Ok(mut g) = state.lock() { g.city_activity_meta.mark_net_error("City feeds unavailable"); }
                        health::record_error_shared(&health_reg, "mobility.city_activity", None, "City feeds unavailable", trp, true);
                    }

                    if !mob_all.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            g.ground_activities = mob_all;
                        }
                    }
                }

                // 8e. Biosphere (iNaturalist + GBIF + OBIS + BirdWeather — every 20m = cycle % 4 == 0)
                if cycle % 4 == 0 {
                    let mut bio_all: Vec<research_beta::BioSighting> = Vec::new();
                    for (sub_path, direct_url, parser_kind) in [
                        ("/api/bio/inaturalist", "https://api.inaturalist.org/v1/observations?per_page=40&geo=true&order_by=observed_on", 0u8),
                        ("/api/bio/gbif", "https://api.gbif.org/v1/occurrence/search?limit=40&hasCoordinate=true&hasGeospatialIssue=false", 1u8),
                        ("/api/bio/obis", "https://api.obis.org/v3/occurrence?size=40", 2u8),
                    ] {
                        let u = match relay.as_deref() {
                            Some(r) => format!("{}{sub_path}", r.trim_end_matches('/')),
                            None => direct_url.to_string(),
                        };
                        if let Ok(r) = client.get(&u).send().await {
                            if r.status().is_success() {
                                if let Ok(txt) = r.text().await {
                                    let pts = match parser_kind {
                                        0 => research_beta::parse_inaturalist_json(&txt),
                                        1 => research_beta::parse_gbif_json(&txt),
                                        _ => research_beta::parse_obis_json(&txt),
                                    };
                                    bio_all.extend(pts);
                                }
                            }
                        }
                    }
                    // BirdWeather GraphQL (via relay GET/POST or direct POST)
                    let bw_resp = if let Some(ref rbase) = relay {
                        client.get(format!("{}/api/bio/birdweather", rbase.trim_end_matches('/'))).send().await
                    } else {
                        client
                            .post("https://app.birdweather.com/graphql")
                            .json(&serde_json::json!({"query": "{ detections(first: 25) { nodes { id timestamp coords { lat lon } species { commonName scientificName } } } }"}))
                            .send()
                            .await
                    };
                    if let Ok(r) = bw_resp {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                bio_all.extend(research_beta::parse_birdweather_graphql_json(&txt));
                            }
                        }
                    }
                    if !bio_all.is_empty() {
                        let cnt = bio_all.len();
                        if let Ok(mut g) = state.lock() {
                            g.bio_sightings = bio_all;
                            g.biosphere_meta.mark_live("iNAT+GBIF+OBIS+BW");
                        }
                        health::record_ok_shared(&health_reg, "biosphere.observations", cnt, trp, None, Some(200), "OK");
                    } else {
                        if let Ok(mut g) = state.lock() { g.biosphere_meta.mark_net_error("Biosphere feeds unavailable"); }
                        health::record_error_shared(&health_reg, "biosphere.observations", None, "Biosphere feeds unavailable", trp, true);
                    }
                }

                cycle = cycle.wrapping_add(1);
                feed_sleep(std::time::Duration::from_secs(300)).await;
            }
        });
    }

    // 17. Wave 2 Live Feeds (Phases 11–16: Aviation Enrichment, WSPR/Ionosphere, Frontier Space, Deep Earth, Population & Cyber OSINT)
    {
        let client = client.clone();
        let state = state.clone();
        let relay = relay_url.clone();
        let health_reg = Arc::clone(&health_reg);
        let gen_arc = gen_arc.clone();
        tokio::spawn(async move {
            let mut cycle: u64 = 0;
            let trp = transport_for_relay(&relay);
            while is_active_gen(&gen_arc, my_gen) {
                let rb = relay.as_deref().map(|r| r.trim_end_matches('/'));

                // --- Phase 11a: Aviation Enrichment (SIGMETs, FAA TFRs, adsb.lol mil/sqk7700, plane-alert-db) ---
                {
                    let mut special = Vec::new();
                    let mut tfrs = Vec::new();
                    let mut sigmets = Vec::new();
                    let mut focal = Vec::new();
                    let t0 = std::time::Instant::now();

                    let sig_url = rb.map(|b| format!("{b}/api/aviation/isigmet"))
                        .unwrap_or_else(|| "https://aviationweather.gov/api/data/isigmet?format=json".into());
                    if let Ok(r) = client.get(&sig_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                sigmets = wave2_enrichment::parse_isigmet_json(&txt);
                            }
                        }
                    }
                    let tfr_url = rb.map(|b| format!("{b}/api/aviation/tfr"))
                        .unwrap_or_else(|| "https://tfr.faa.gov/tfrapi/exportTfrList".into());
                    if let Ok(r) = client.get(&tfr_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                tfrs = wave2_enrichment::parse_faa_tfr_json(&txt);
                            }
                        }
                    }
                    for (route, direct, tag) in [
                        ("/api/aviation/mil", "https://api.adsb.lol/v2/mil", "MIL"),
                        ("/api/aviation/squawk7700", "https://api.adsb.lol/v2/sqk/7700", "SQK7700"),
                    ] {
                        let u = rb.map(|b| format!("{b}{route}")).unwrap_or_else(|| direct.into());
                        if let Ok(r) = client.get(&u).send().await {
                            if r.status().is_success() {
                                if let Ok(txt) = r.text().await {
                                    special.extend(wave2_enrichment::parse_adsblol_special_json(&txt, tag));
                                }
                            }
                        }
                    }
                    if cycle % 4 == 0 {
                        let padb_url = rb.map(|b| format!("{b}/api/aviation/plane-alert-db"))
                            .unwrap_or_else(|| "https://raw.githubusercontent.com/sdr-enthusiasts/plane-alert-db/main/plane-alert-db.csv".into());
                        if let Ok(r) = client.get(&padb_url).send().await {
                            if r.status().is_success() {
                                if let Ok(txt) = r.text().await {
                                    let map = wave2_enrichment::parse_plane_alert_db_csv(&txt);
                                    if !map.is_empty() {
                                        if let Ok(mut g) = state.lock() {
                                            g.wave2.plane_alert_db = map;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let fm_url = rb.map(|b| format!("{b}/api/hazards/usgs-focal"))
                        .unwrap_or_else(|| "https://earthquake.usgs.gov/fdsnws/event/1/query?format=geojson&limit=30&producttype=focal-mechanism".into());
                    if let Ok(r) = client.get(&fm_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                focal = wave2_enrichment::parse_usgs_focal_mechanisms_json(&txt);
                            }
                        }
                    }

                    let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    let cnt = sigmets.len() + tfrs.len() + special.len() + focal.len();
                    if cnt > 0 {
                        if let Ok(mut g) = state.lock() {
                            if !sigmets.is_empty() { g.wave2.sigmets = sigmets; }
                            if !tfrs.is_empty() { g.wave2.faa_tfrs = tfrs; }
                            if !special.is_empty() { g.wave2.special_aircraft = special; }
                            if !focal.is_empty() { g.wave2.focal_mechanisms = focal; }
                            g.wave2.enrichment_meta.mark_live("SIGMET+TFR+ADSB");
                        }
                        health::record_ok_shared(&health_reg, "wave2.aviation_enrichment", cnt, trp, Some(lat), Some(200), "OK");
                    }
                }

                // --- Phase 11b: SatNOGS Ground Stations & LL2 Astronauts / Dockings ---
                if cycle % 3 == 0 {
                    let t0 = std::time::Instant::now();
                    let mut stns = Vec::new();
                    let mut astros = Vec::new();
                    let mut docks = Vec::new();
                    let s_url = rb.map(|b| format!("{b}/api/space/satnogs-stations"))
                        .unwrap_or_else(|| "https://network.satnogs.org/api/stations/?status=online&format=json&page_size=100".into());
                    if let Ok(r) = client.get(&s_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                stns = wave2_enrichment::parse_satnogs_stations_json(&txt);
                            }
                        }
                    }
                    let a_url = rb.map(|b| format!("{b}/api/space/astronauts"))
                        .unwrap_or_else(|| "https://ll.thespacedevs.com/2.2.0/astronaut/?in_space=true&limit=25".into());
                    if let Ok(r) = client.get(&a_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                astros = wave2_enrichment::parse_ll2_astronauts_json(&txt);
                            }
                        }
                    }
                    let d_url = rb.map(|b| format!("{b}/api/space/dockings"))
                        .unwrap_or_else(|| "https://ll.thespacedevs.com/2.2.0/docking_event/?limit=15&ordering=-docking".into());
                    if let Ok(r) = client.get(&d_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                docks = wave2_enrichment::parse_ll2_dockings_json(&txt);
                            }
                        }
                    }
                    let mut iss_updates = Vec::new();
                    let blog_url = rb.map(|b| format!("{b}/api/space/iss-blog"))
                        .unwrap_or_else(|| "https://blogs.nasa.gov/spacestation/feed/".into());
                    if let Ok(r) = client.get(&blog_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                iss_updates.extend(wave2_enrichment::parse_nasa_iss_blog_rss(&txt, 8));
                            }
                        }
                    }
                    let news_url = rb.map(|b| format!("{b}/api/space/iss-news"))
                        .unwrap_or_else(|| "https://api.spaceflightnewsapi.net/v4/articles/?search=International%20Space%20Station&limit=10".into());
                    if let Ok(r) = client.get(&news_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                iss_updates.extend(wave2_enrichment::parse_spaceflight_iss_news_json(&txt, 8));
                            }
                        }
                    }
                    let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    let cnt = stns.len() + astros.len() + docks.len() + iss_updates.len();
                    if cnt > 0 {
                        if let Ok(mut g) = state.lock() {
                            if !stns.is_empty() { g.wave2.satnogs_stations = stns; }
                            if !astros.is_empty() { g.wave2.astronauts = astros; }
                            if !docks.is_empty() { g.wave2.dockings = docks; }
                            if !iss_updates.is_empty() { g.wave2.iss_updates = iss_updates; }
                        }
                        health::record_ok_shared(&health_reg, "wave2.satnogs_crew", cnt, trp, Some(lat), Some(200), "OK");
                    }
                }

                // --- Phase 12: WSPR.live Global HF Arcs, KC2G Ionosonde, NOAA D-RAP & GOES Particles ---
                {
                    let t0 = std::time::Instant::now();
                    let mut arcs = Vec::new();
                    let mut iono = Vec::new();
                    let mut drap = Vec::new();
                    let mut p_txt = String::new();
                    let mut e_txt = String::new();
                    let mut f_txt = String::new();

                    let w_url = rb.map(|b| format!("{b}/api/space/wspr"))
                        .unwrap_or_else(|| "https://db1.wspr.live/?query=SELECT+tx_sign,rx_sign,tx_lat,tx_lon,rx_lat,rx_lon,band,snr,distance,frequency+FROM+wspr.rx+WHERE+time+%3E+now()-INTERVAL+15+MINUTE+AND+distance+%3E+1500+ORDER+BY+distance+DESC+LIMIT+800+FORMAT+JSON".into());
                    if let Ok(r) = client.get(&w_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                arcs = wave2_enrichment::parse_wspr_live_json(&txt);
                            }
                        }
                    }
                    let i_url = rb.map(|b| format!("{b}/api/space/ionosonde"))
                        .unwrap_or_else(|| "https://prop.kc2g.com/api/stations.json".into());
                    if let Ok(r) = client.get(&i_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                iono = wave2_enrichment::parse_kc2g_ionosonde_json(&txt);
                            }
                        }
                    }
                    let dr_url = rb.map(|b| format!("{b}/api/space/drap"))
                        .unwrap_or_else(|| "https://services.swpc.noaa.gov/text/drap_global_frequencies.txt".into());
                    if let Ok(r) = client.get(&dr_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                drap = wave2_enrichment::parse_swpc_drap_text(&txt);
                            }
                        }
                    }
                    for (route, direct, dst) in [
                        ("/api/space/goes-protons", "https://services.swpc.noaa.gov/json/goes/primary/integral-protons-1-day.json", &mut p_txt),
                        ("/api/space/goes-electrons", "https://services.swpc.noaa.gov/json/goes/primary/integral-electrons-1-day.json", &mut e_txt),
                        ("/api/space/f107", "https://services.swpc.noaa.gov/json/f107_cm_flux.json", &mut f_txt),
                    ] {
                        let u = rb.map(|b| format!("{b}{route}")).unwrap_or_else(|| direct.into());
                        if let Ok(r) = client.get(&u).send().await {
                            if r.status().is_success() {
                                if let Ok(txt) = r.text().await {
                                    *dst = txt;
                                }
                            }
                        }
                    }
                    let particles = wave2_enrichment::parse_swpc_particles(&p_txt, &e_txt, &f_txt);
                    let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    let cnt = arcs.len() + iono.len() + drap.len();
                    if cnt > 0 || particles.f107_sfu > 0.0 {
                        if let Ok(mut g) = state.lock() {
                            if !arcs.is_empty() { g.wave2.wspr_arcs = arcs; }
                            if !iono.is_empty() { g.wave2.ionosondes = iono; }
                            g.wave2.drap_points = drap;
                            g.wave2.swpc_particles = particles;
                            g.wave2.rf_meta.mark_live("WSPR+KC2G+DRAP");
                        }
                        health::record_ok_shared(&health_reg, "wave2.wspr_ionosphere", cnt, trp, Some(lat), Some(200), "OK");
                    }
                }

                // --- Phase 13: Frontier Space (Orbital Decay Watchlist, GMN 3D Meteors, IceCube Neutrinos, GRBweb) ---
                if cycle % 2 == 0 {
                    let t0 = std::time::Instant::now();
                    let mut meteors = Vec::new();
                    let mut neutrinos = Vec::new();
                    let mut grbs = Vec::new();
                    let mut decay = Vec::new();

                    // Compute keyless orbital decay watchlist from cached GP JSON on relay
                    if let Some(b) = rb {
                        if let Ok(r) = client.get(format!("{b}/api/satellites/gp")).send().await {
                            if r.status().is_success() {
                                if let Ok(txt) = r.text().await {
                                    decay = wave2_science::compute_decay_watchlist_from_gp_json(&txt, 310.0);
                                }
                            }
                        }
                    }
                    let gmn_url = rb.map(|b| format!("{b}/api/space/gmn-meteors"))
                        .unwrap_or_else(|| "https://globalmeteornetwork.org/data/traj_summary_data/daily/traj_summary_yesterday.txt".into());
                    if let Ok(r) = client.get(&gmn_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                meteors = wave2_science::parse_gmn_meteors_txt(&txt, 260);
                            }
                        }
                    }
                    let ic_url = rb.map(|b| format!("{b}/api/space/icecube-neutrinos"))
                        .unwrap_or_else(|| "https://gcn.gsfc.nasa.gov/amon_icecube_gold_bronze_events.html".into());
                    if let Ok(r) = client.get(&ic_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                neutrinos = wave2_science::parse_icecube_neutrinos_html(&txt, 80);
                            }
                        }
                    }
                    let grb_url = rb.map(|b| format!("{b}/api/space/grbweb"))
                        .unwrap_or_else(|| "https://user-web.icecube.wisc.edu/~grbweb_public/Summary_table.txt".into());
                    if let Ok(r) = client.get(&grb_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                grbs = wave2_science::parse_grbweb_summary_txt(&txt, 100);
                            }
                        }
                    }
                    let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    let cnt = meteors.len() + neutrinos.len() + grbs.len() + decay.len();
                    if cnt > 0 {
                        if let Ok(mut g) = state.lock() {
                            if !decay.is_empty() { g.wave2.decay_watchlist = decay; }
                            if !meteors.is_empty() { g.wave2.meteor_streaks = meteors; }
                            if !neutrinos.is_empty() { g.wave2.neutrino_alerts = neutrinos; }
                            if !grbs.is_empty() { g.wave2.grb_catalog = grbs; }
                            g.wave2.frontier_space_meta.mark_live("GMN+ICECUBE+GRB");
                        }
                        health::record_ok_shared(&health_reg, "wave2.frontier_space", cnt, trp, Some(lat), Some(200), "OK");
                    }
                }

                // --- Phase 14: Deep Earth (GFZ Hp30, USGS Geomag, Iceland Vedur, USNIC Icebergs, UK EA Floods, USGS Water, France Eco2mix, GeoNames Pop) ---
                if cycle % 2 == 0 {
                    let t0 = std::time::Instant::now();
                    let mut hp30 = Vec::new();
                    let mut geomag = Vec::new();
                    let mut vedur = Vec::new();
                    let mut bergs = Vec::new();
                    let mut ukf = Vec::new();
                    let mut water = Vec::new();
                    let mut fr_grid = None;
                    let mut pop = Vec::new();

                    let hp_url = rb.map(|b| format!("{b}/api/earth/gfz-hp30"))
                        .unwrap_or_else(|| {
                            let now = Utc::now();
                            let s = (now - chrono::Duration::hours(24)).format("%Y-%m-%dT%H:%M:%SZ");
                            let e = now.format("%Y-%m-%dT%H:%M:%SZ");
                            format!("https://kp.gfz.de/app/json/?start={s}&end={e}&index=Hp30")
                        });
                    if let Ok(r) = client.get(&hp_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                hp30 = wave2_science::parse_gfz_hp30_json(&txt);
                            }
                        }
                    }
                    let gm_url = rb.map(|b| format!("{b}/api/earth/geomag-obs"))
                        .unwrap_or_else(|| "https://geomag.usgs.gov/ws/observatories/".into());
                    if let Ok(r) = client.get(&gm_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                geomag = wave2_science::parse_usgs_geomag_observatories_json(&txt);
                            }
                        }
                    }
                    let vd_url = rb.map(|b| format!("{b}/api/earth/vedur-quakes"))
                        .unwrap_or_else(|| {
                            let now = Utc::now();
                            let s = (now - chrono::Duration::hours(48)).format("%Y-%m-%dT%H:%M:%SZ");
                            let e = now.format("%Y-%m-%dT%H:%M:%SZ");
                            format!("https://api.vedur.is/quakes/events?start_time={s}&end_time={e}&size_min=1.5")
                        });
                    if let Ok(r) = client.get(&vd_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                vedur = wave2_science::parse_vedur_quakes_json(&txt);
                            }
                        }
                    }
                    let ib_url = rb.map(|b| format!("{b}/api/earth/icebergs"))
                        .unwrap_or_else(|| "https://usicecenter.gov/pub/Iceberg_Tabular.csv".into());
                    if let Ok(r) = client.get(&ib_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                bergs = wave2_science::parse_usnic_icebergs_csv(&txt);
                            }
                        }
                    }
                    let ukf_url = rb.map(|b| format!("{b}/api/earth/uk-floods"))
                        .unwrap_or_else(|| "https://environment.data.gov.uk/flood-monitoring/id/floods".into());
                    if let Ok(r) = client.get(&ukf_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                ukf = wave2_science::parse_uk_ea_floods_json(&txt);
                            }
                        }
                    }
                    let uw_url = rb.map(|b| format!("{b}/api/earth/usgs-water"))
                        .unwrap_or_else(|| "https://api.waterdata.usgs.gov/ogcapi/v0/collections/latest-continuous/items?parameter_code=00060&limit=120&f=json".into());
                    if let Ok(r) = client.get(&uw_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                water = wave2_science::parse_usgs_water_ogc_json(&txt);
                            }
                        }
                    }
                    let fr_url = rb.map(|b| format!("{b}/api/energy/france-eco2mix"))
                        .unwrap_or_else(|| "https://odre.opendatasoft.com/api/explore/v2.1/catalog/datasets/eco2mix-national-tr/records?limit=5&order_by=date_heure%20desc".into());
                    if let Ok(r) = client.get(&fr_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                fr_grid = wave2_science::parse_france_odre_eco2mix_json(&txt);
                            }
                        }
                    }
                    if cycle % 8 == 0 {
                        if let Some(b) = rb {
                            if let Ok(r) = client.get(format!("{b}/api/earth/geonames-cities")).send().await {
                                if r.status().is_success() {
                                    if let Ok(txt) = r.text().await {
                                        pop = wave2_science::parse_geonames_cities_tsv(&txt, 25_000, 3_500);
                                    }
                                }
                            }
                        }
                    }
                    let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    let cnt = geomag.len() + vedur.len() + bergs.len() + ukf.len() + water.len() + pop.len();
                    if cnt > 0 || !hp30.is_empty() {
                        if let Ok(mut g) = state.lock() {
                            if !hp30.is_empty() { g.wave2.hp30_samples = hp30; }
                            if !geomag.is_empty() { g.wave2.geomag_obs = geomag; }
                            if !vedur.is_empty() { g.wave2.vedur_quakes = vedur; }
                            if !bergs.is_empty() { g.wave2.icebergs = bergs; }
                            if !ukf.is_empty() { g.wave2.uk_floods = ukf; }
                            if !water.is_empty() { g.wave2.river_gauges = water; }
                            if fr_grid.is_some() { g.wave2.france_grid = fr_grid; }
                            if !pop.is_empty() { g.wave2.pop_anchors = pop; }
                            g.wave2.deep_earth_meta.mark_live("GEOMAG+ICE+FLOOD+POP");
                        }
                        health::record_ok_shared(&health_reg, "wave2.deep_earth", cnt, trp, Some(lat), Some(200), "OK");
                    }
                }

                // --- Phase 15 & 16b: OSINT, Cyber, Decentralized Infra & BC Ferries ---
                if cycle % 2 == 0 {
                    let t0 = std::time::Instant::now();
                    let mut gdelt = Vec::new();
                    let mut cyber = Vec::new();
                    let mut bn_total = 0u64;
                    let mut bn_clusters = Vec::new();
                    let mut ln_hubs = Vec::new();
                    let mut ferries = Vec::new();

                    if let Some(b) = rb {
                        if let Ok(r) = client.get(format!("{b}/api/osint/gdelt")).send().await {
                            if r.status().is_success() {
                                if let Ok(txt) = r.text().await {
                                    gdelt = wave2_osint_transit::parse_gdelt_export_tsv(&txt, 160);
                                }
                            }
                        }
                    }
                    let tor_url = rb.map(|b| format!("{b}/api/osint/tor-exits"))
                        .unwrap_or_else(|| "https://onionoo.torproject.org/details?running=true&flag=Exit&fields=nickname,country,as,latitude,longitude,observed_bandwidth&limit=300".into());
                    if let Ok(r) = client.get(&tor_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                cyber.extend(wave2_osint_transit::parse_tor_onionoo_exits_json(&txt, 140));
                            }
                        }
                    }
                    let ripe_url = rb.map(|b| format!("{b}/api/osint/ripe-atlas"))
                        .unwrap_or_else(|| "https://atlas.ripe.net/api/v2/probes/?status=1&page_size=200".into());
                    if let Ok(r) = client.get(&ripe_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                cyber.extend(wave2_osint_transit::parse_ripe_atlas_probes_json(&txt, 140));
                            }
                        }
                    }
                    let ix_url = rb.map(|b| format!("{b}/api/osint/peeringdb-ix"))
                        .unwrap_or_else(|| "https://www.peeringdb.com/api/ix?limit=250".into());
                    if let Ok(r) = client.get(&ix_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                cyber.extend(wave2_osint_transit::parse_peeringdb_ix_json(&txt, 120));
                            }
                        }
                    }
                    let rw_url = rb.map(|b| format!("{b}/api/osint/ransomware"))
                        .unwrap_or_else(|| "https://api.ransomware.live/v2/recentvictims".into());
                    if let Ok(r) = client.get(&rw_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                cyber.extend(wave2_osint_transit::parse_ransomware_live_json(&txt, 80));
                            }
                        }
                    }
                    let feo_url = rb.map(|b| format!("{b}/api/osint/feodo"))
                        .unwrap_or_else(|| "https://feodotracker.abuse.ch/downloads/ipblocklist.json".into());
                    if let Ok(r) = client.get(&feo_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                cyber.extend(wave2_osint_transit::parse_feodo_botnet_json(&txt, 60));
                            }
                        }
                    }
                    let bn_url = rb.map(|b| format!("{b}/api/osint/bitnodes"))
                        .unwrap_or_else(|| "https://bitnodes.io/api/v1/snapshots/latest/".into());
                    if let Ok(r) = client.get(&bn_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                let (tot, cls) = wave2_osint_transit::parse_bitnodes_snapshot_json(&txt);
                                bn_total = tot;
                                bn_clusters = cls;
                            }
                        }
                    }
                    let ln_url = rb.map(|b| format!("{b}/api/osint/lightning-hubs"))
                        .unwrap_or_else(|| "https://mempool.space/api/v1/lightning/nodes/rankings/connectivity".into());
                    if let Ok(r) = client.get(&ln_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                ln_hubs = wave2_osint_transit::parse_mempool_lightning_json(&txt, 80);
                            }
                        }
                    }
                    let bc_url = rb.map(|b| format!("{b}/api/transit/bc-ferries"))
                        .unwrap_or_else(|| "https://www.bcferriesapi.ca/v2/capacity/".into());
                    if let Ok(r) = client.get(&bc_url).send().await {
                        if r.status().is_success() {
                            if let Ok(txt) = r.text().await {
                                ferries = wave2_osint_transit::parse_bc_ferries_capacity_json(&txt);
                            }
                        }
                    }
                    let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    let cnt = gdelt.len() + cyber.len() + bn_clusters.len() + ln_hubs.len() + ferries.len();
                    if cnt > 0 {
                        if let Ok(mut g) = state.lock() {
                            if !gdelt.is_empty() { g.wave2.gdelt_events = gdelt; }
                            if !cyber.is_empty() { g.wave2.cyber_nodes = cyber; }
                            if bn_total > 0 { g.wave2.bitnodes_total = bn_total; }
                            if !bn_clusters.is_empty() { g.wave2.bitnodes_clusters = bn_clusters; }
                            if !ln_hubs.is_empty() { g.wave2.lightning_hubs = ln_hubs; }
                            if !ferries.is_empty() { g.wave2.bc_ferries = ferries; }
                            g.wave2.osint_meta.mark_live("GDELT+TOR+BTC+CYBER");
                        }
                        health::record_ok_shared(&health_reg, "wave2.osint_cyber", cnt, trp, Some(lat), Some(200), "OK");
                    }
                }

                cycle = cycle.wrapping_add(1);
                feed_sleep(std::time::Duration::from_secs(180)).await;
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
                        let bundle_url = format!("{}/api/news/bundle", r.trim_end_matches('/'));
                        let mut incoming_news = if let Ok(json) = wasm_fetch_text(&bundle_url, &[]).await {
                            news::parse_news_bundle_json(&json, Utc::now())
                        } else {
                            Vec::new()
                        };
                        let mut news_tag = "NEWS-BUNDLE";
                        if incoming_news.is_empty() {
                            news_tag = "BBC+AJ-RSS";
                            if let Ok(xml) =
                                wasm_fetch_text(&events::bbc_world_rss_url(Some(r)), &[]).await
                            {
                                incoming_news.extend(events::parse_geolocated_news_rss(&xml, "BBC-WORLD"));
                            }
                            if let Ok(xml) =
                                wasm_fetch_text(&events::aljazeera_rss_url(Some(r)), &[]).await
                            {
                                incoming_news.extend(events::parse_geolocated_news_rss(&xml, "AL-JAZEERA"));
                            }
                        }
                        if !incoming_news.is_empty() {
                            let existing = state.lock().map(|g| g.news_items.clone()).unwrap_or_default();
                            let merged = news::merge_and_balance_news(&existing, incoming_news);
                            if let Ok(mut g) = state.lock() {
                                g.news_items = merged;
                                g.news_meta.mark_live(news_tag);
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

    if let Some(ref r) = relay_url {
        // Poll local relay's live Blitzortung lightning buffer every 2s
        let state = state.clone();
        let gen_arc = gen_arc.clone();
        let url = format!("{}/api/lightning/recent", r.trim_end_matches('/'));
        spawn_local(async move {
            let mut last_seen_id = 0u64;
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
    // 5. WASM Global Atmospheric Grid (Relay NOAA GFS 0.25°->1.0° binary first, Open-Meteo 4h fallback)
    {
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            while is_active_gen(&gen_arc, my_gen) {
                let mut got_gfs = false;
                if let Some(ref rbase) = relay {
                    if let Ok(bytes) = wasm_fetch_bytes(&weather::relay_gfs_grid_url(rbase)).await {
                        let prev_v = state.lock().map(|g| g.global_weather.version).unwrap_or(0);
                        if let Some(grid) = weather::decode_gfs_grid_wire(&bytes, prev_v) {
                            let tag = grid.source_tag.clone();
                            if let Ok(mut g) = state.lock() {
                                g.global_weather = grid;
                                g.global_weather_meta.mark_live(tag);
                            }
                            got_gfs = true;
                        }
                    }
                }
                if !got_gfs {
                    if let Ok(wx_txt) = wasm_fetch_text(&weather::open_meteo_global_grid_url_with_relay(relay.as_deref()), &[]).await {
                        let aq_txt = wasm_fetch_text(&weather::open_meteo_global_aq_grid_url_with_relay(relay.as_deref()), &[]).await.ok();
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
                }
                gloo_timers::future::TimeoutFuture::new(3_600_000).await;
            }
        });
    }

    // 5b. WASM Global Live Rail (via terra-relay /api/trains/global + CORS-friendly TfL/MBTA fallback)
    {
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            while is_active_gen(&gen_arc, my_gen) {
                let now = Utc::now();
                if let Some(ref rbase) = relay {
                    let url = format!("{}/api/trains/global", rbase.trim_end_matches('/'));
                    if let Ok(txt) = wasm_fetch_text(&url, &[]).await {
                        if let Ok(bundle) = serde_json::from_str::<trains::RelayTrainsBundle>(&txt) {
                            if let Ok(mut g) = state.lock() {
                                let mut next = bundle.trains;
                                trains::infer_headings_from_previous(&g.trains, &mut next);
                                g.trains = next;
                                g.trains_meta.mark_live(bundle.source);
                                if !bundle.line_statuses.is_empty() {
                                    g.rail_statuses = bundle.line_statuses;
                                    g.rail_status_meta.mark_live("TfL-RELAY");
                                }
                            }
                        }
                    }
                } else {
                    if let Ok(txt) = wasm_fetch_text("https://cdn.mbta.com/realtime/VehiclePositions.json", &[]).await {
                        let pts = trains::parse_mbta_rail(&txt, now);
                        if !pts.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.trains = pts;
                                g.trains_meta.mark_live("MBTA-RAIL");
                            }
                        }
                    }
                    if let Ok(txt) = wasm_fetch_text("https://api.tfl.gov.uk/Line/Mode/tube,elizabeth-line,overground,dlr,national-rail/Status", &[]).await {
                        let st = trains::parse_tfl_line_status(&txt, now);
                        if !st.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.rail_statuses = st;
                                g.rail_status_meta.mark_live("TfL-OPEN-DATA");
                            }
                        }
                    }
                }
                let wait_ms = if relay.is_some() { 10_000 } else { 25_000 };
                gloo_timers::future::TimeoutFuture::new(wait_ms).await;
            }
        });
    }

    // 5c. WASM Phases 2–4 (SondeHub, FAA NAS, IOC Sea-Level, IMF PortWatch, EMSC, Smithsonian, Sensor.Community, Open-Meteo Flood)
    {
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            let mut cycle: u64 = 0;
            while is_active_gen(&gen_arc, my_gen) {
                let now = Utc::now();
                let sh_url = match relay.as_deref() {
                    Some(r) => format!("{}/api/atmosphere/sondehub", r.trim_end_matches('/')),
                    None => "https://api.v2.sondehub.org/sondes?lat=30&lon=0&distance=20000000".to_string(),
                };
                if let Ok(txt) = wasm_fetch_text(&sh_url, &[]).await {
                    let items = research_alpha::parse_sondehub_json(&txt, now);
                    if let Ok(mut g) = state.lock() {
                        g.weather_balloons = items;
                        g.sondehub_meta.mark_live("SONDEHUB-V2");
                    }
                }
                let emsc_url = match relay.as_deref() {
                    Some(r) => format!("{}/api/hazards/emsc", r.trim_end_matches('/')),
                    None => "https://www.seismicportal.eu/fdsnws/event/1/query?format=json&limit=100".to_string(),
                };
                if let Ok(txt) = wasm_fetch_text(&emsc_url, &[]).await {
                    let emsc = research_alpha::parse_emsc_geojson(&txt);
                    if let Ok(mut g) = state.lock() {
                        research_alpha::merge_emsc_into_usgs(&mut g.earthquakes, emsc);
                        g.emsc_meta.mark_live("EMSC-FDSN");
                    }
                }
                if let Some(ref rbase) = relay {
                    let rb = rbase.trim_end_matches('/');
                    if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/aviation/faa-nas"), &[]).await {
                        let items = research_alpha::parse_faa_nas_xml(&txt, now);
                        if let Ok(mut g) = state.lock() {
                            g.airport_delays = items;
                            g.faa_nas_meta.mark_live("FAA-NAS-XML");
                        }
                    }
                    if cycle % 10 == 0 {
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/ocean/ioc-stations"), &[]).await {
                            let items = research_alpha::parse_ioc_station_list(&txt, now);
                            if let Ok(mut g) = state.lock() {
                                g.tide_gauges = items;
                                g.ioc_meta.mark_live("UNESCO-IOC-V1");
                            }
                        }
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/maritime/portwatch"), &[]).await {
                            let items = research_alpha::parse_imf_portwatch_json(&txt);
                            if let Ok(mut g) = state.lock() {
                                g.chokepoints = items;
                                g.portwatch_meta.mark_live("IMF-PORTWATCH");
                            }
                        }
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/hazards/smithsonian-volcanoes"), &[]).await {
                            let vols = research_alpha::parse_smithsonian_volcano_rss(&txt, now);
                            if let Ok(mut g) = state.lock() {
                                g.global_events.retain(|e| !e.id.starts_with("gvp:"));
                                g.global_events.extend(vols);
                                g.smithsonian_meta.mark_live("SMITHSONIAN-GVP");
                            }
                        }
                        if cycle % 180 == 0 {
                            if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/earth/floods"), &[]).await {
                                let items = research_alpha::parse_open_meteo_flood_batch(&txt);
                                if let Ok(mut g) = state.lock() {
                                    g.river_floods = items;
                                    g.flood_meta.mark_live("OPEN-METEO-GLOFAS");
                                }
                            }
                        }
                    }
                }
                cycle = cycle.wrapping_add(1);
                gloo_timers::future::TimeoutFuture::new(120_000).await;
            }
        });
    }

    // 5d. WASM Phases 5–8 (via terra-relay when configured, plus CORS-friendly fallbacks)
    {
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            let mut cycle: u64 = 0;
            while is_active_gen(&gen_arc, my_gen) {
                let now = Utc::now();
                if let Some(ref rbase) = relay {
                    let rb = rbase.trim_end_matches('/');
                    let mut nodes = Vec::new();
                    if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/energy/energinet"), &[]).await {
                        nodes.extend(research_beta::parse_energinet_json(&txt, now));
                        if let Ok(mut g) = state.lock() { g.energinet_meta.mark_live("ENERGINET-DK"); }
                    }
                    if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/energy/ukpn-faults"), &[]).await {
                        nodes.extend(research_beta::parse_ukpn_faults_json(&txt, now));
                        if let Ok(mut g) = state.lock() { g.ukpn_meta.mark_live("UKPN-LIVE"); }
                    }
                    if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/energy/entsog"), &[]).await {
                        nodes.extend(research_beta::parse_entsog_json(&txt, now));
                        if let Ok(mut g) = state.lock() { g.entsog_meta.mark_live("ENTSOG-GAS"); }
                    }
                    if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/intel/ripe-ris"), &[]).await {
                        nodes.extend(research_beta::parse_ripe_ris_summary_json(&txt, now));
                        if let Ok(mut g) = state.lock() { g.ripe_ris_meta.mark_live("RIPE-RIS-RELAY"); }
                    }
                    if !nodes.is_empty() {
                        if let Ok(mut g) = state.lock() { g.grid_nodes = nodes; }
                    }
                    if cycle % 3 == 0 {
                        let mut ds = Vec::new();
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/space/jpl-fireballs"), &[]).await {
                            ds.extend(research_beta::parse_jpl_fireballs_json(&txt));
                            if let Ok(mut g) = state.lock() { g.fireball_meta.mark_live("NASA-JPL-CNEOS"); }
                        }
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/space/jpl-sentry"), &[]).await {
                            ds.extend(research_beta::parse_jpl_sentry_json(&txt));
                            if let Ok(mut g) = state.lock() { g.sentry_meta.mark_live("NASA-JPL-SENTRY"); }
                        }
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/space/gracedb"), &[]).await {
                            ds.extend(research_beta::parse_gracedb_json(&txt));
                            if let Ok(mut g) = state.lock() { g.gw_meta.mark_live("LVK-GRACEDB"); }
                        }
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/space/fink"), &[]).await {
                            ds.extend(research_beta::parse_fink_json(&txt));
                            if let Ok(mut g) = state.lock() { g.fink_meta.mark_live("FINK-ZTF"); }
                        }
                        if !ds.is_empty() {
                            if let Ok(mut g) = state.lock() { g.deep_space_events = ds; }
                        }
                        let mut hum = Vec::new();
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/humanitarian/ifrc"), &[]).await {
                            hum.extend(research_beta::parse_ifrc_go_json(&txt));
                            if let Ok(mut g) = state.lock() { g.ifrc_meta.mark_live("IFRC-GO-V2"); }
                        }
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/humanitarian/who-don"), &[]).await {
                            hum.extend(research_beta::parse_who_don_json(&txt));
                            if let Ok(mut g) = state.lock() { g.who_meta.mark_live("WHO-DON"); }
                        }
                        if !hum.is_empty() {
                            if let Ok(mut g) = state.lock() { g.humanitarian_alerts = hum; }
                        }
                        let mut bio = Vec::new();
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/bio/inaturalist"), &[]).await {
                            bio.extend(research_beta::parse_inaturalist_json(&txt));
                        }
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/bio/gbif"), &[]).await {
                            bio.extend(research_beta::parse_gbif_json(&txt));
                        }
                        if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/bio/obis"), &[]).await {
                            bio.extend(research_beta::parse_obis_json(&txt));
                        }
                        if !bio.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.bio_sightings = bio;
                                g.biosphere_meta.mark_live("iNAT+GBIF+OBIS");
                            }
                        }
                    }
                }
                cycle = cycle.wrapping_add(1);
                gloo_timers::future::TimeoutFuture::new(300_000).await;
            }
        });
    }

    // 5e. WASM Wave 2 Feeds (via terra-relay when configured)
    {
        let state = state.clone();
        let relay = relay_url.clone();
        let gen_arc = gen_arc.clone();
        spawn_local(async move {
            while is_active_gen(&gen_arc, my_gen) {
                if let Some(ref rbase) = relay {
                    let rb = rbase.trim_end_matches('/');
                    if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/space/wspr"), &[]).await {
                        let arcs = wave2_enrichment::parse_wspr_live_json(&txt);
                        if !arcs.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.wave2.wspr_arcs = arcs;
                                g.wave2.rf_meta.mark_live("WSPR-RELAY");
                            }
                        }
                    }
                    if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/space/gmn-meteors"), &[]).await {
                        let m = wave2_science::parse_gmn_meteors_txt(&txt, 220);
                        if !m.is_empty() {
                            if let Ok(mut g) = state.lock() {
                                g.wave2.meteor_streaks = m;
                                g.wave2.frontier_space_meta.mark_live("GMN-RELAY");
                            }
                        }
                    }
                    if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/space/icecube-neutrinos"), &[]).await {
                        let n = wave2_science::parse_icecube_neutrinos_html(&txt, 80);
                        if !n.is_empty() {
                            if let Ok(mut g) = state.lock() { g.wave2.neutrino_alerts = n; }
                        }
                    }
                    if let Ok(txt) = wasm_fetch_text(&format!("{rb}/api/earth/icebergs"), &[]).await {
                        let ib = wave2_science::parse_usnic_icebergs_csv(&txt);
                        if !ib.is_empty() {
                            if let Ok(mut g) = state.lock() { g.wave2.icebergs = ib; }
                        }
                    }
                }
                gloo_timers::future::TimeoutFuture::new(240_000).await;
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
pub(crate) async fn wasm_fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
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
    use std::cell::Cell;
    use std::rc::Rc;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::spawn_local;

    let on_text = Rc::new(on_text);

    fn connect_once<F: Fn(String) + 'static>(
        url: String,
        subscribe_msg: String,
        gen_arc: Arc<AtomicU64>,
        my_gen: u64,
        on_text: Rc<F>,
        backoff_s: u32,
    ) {
        if !is_active_gen(&gen_arc, my_gen) {
            return;
        }
        let scheduled = Rc::new(Cell::new(false));
        let schedule_reconnect = move |next_backoff: u32,
                                       scheduled: Rc<Cell<bool>>,
                                       url: String,
                                       subscribe_msg: String,
                                       gen_arc: Arc<AtomicU64>,
                                       on_text: Rc<F>| {
            if scheduled.replace(true) || !is_active_gen(&gen_arc, my_gen) {
                return;
            }
            spawn_local(async move {
                gloo_timers::future::TimeoutFuture::new(next_backoff * 1_000).await;
                if is_active_gen(&gen_arc, my_gen) {
                    connect_once(url, subscribe_msg, gen_arc, my_gen, on_text, (next_backoff * 2).min(60));
                }
            });
        };

        let Ok(ws) = web_sys::WebSocket::new(&url) else {
            schedule_reconnect(backoff_s, scheduled, url, subscribe_msg, gen_arc, on_text);
            return;
        };

        let ws_open = ws.clone();
        let sub_clone = subscribe_msg.clone();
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
        let gen_msg = gen_arc.clone();
        let on_text_msg = Rc::clone(&on_text);
        let onmessage = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
            if !is_active_gen(&gen_msg, my_gen) {
                let _ = ws_msg.close();
                return;
            }
            if let Some(txt) = e.data().as_string() {
                on_text_msg(txt);
            }
        });
        ws.set_onmessage(Some(onmessage.as_ref().unchecked_ref()));
        onmessage.forget();

        let sched_err = Rc::clone(&scheduled);
        let url_err = url.clone();
        let sub_err = subscribe_msg.clone();
        let gen_err = gen_arc.clone();
        let on_text_err = Rc::clone(&on_text);
        let onerror = Closure::<dyn FnMut(web_sys::ErrorEvent)>::new(move |_| {
            schedule_reconnect(
                backoff_s,
                Rc::clone(&sched_err),
                url_err.clone(),
                sub_err.clone(),
                gen_err.clone(),
                Rc::clone(&on_text_err),
            );
        });
        ws.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        onerror.forget();

        let sched_cls = Rc::clone(&scheduled);
        let url_cls = url;
        let sub_cls = subscribe_msg;
        let gen_cls = gen_arc;
        let on_text_cls = on_text;
        let onclose = Closure::<dyn FnMut(web_sys::CloseEvent)>::new(move |_| {
            schedule_reconnect(
                backoff_s,
                Rc::clone(&sched_cls),
                url_cls.clone(),
                sub_cls.clone(),
                gen_cls.clone(),
                Rc::clone(&on_text_cls),
            );
        });
        ws.set_onclose(Some(onclose.as_ref().unchecked_ref()));
        onclose.forget();
    }

    connect_once(url, subscribe_msg, gen_arc, my_gen, on_text, 3);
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

/// On-demand non-blocking public enrichment for a selected aircraft (local OpenSky/tar1090/OurAirports
/// via `terra-relay` `/api/aircraft/enrich`, or direct HexDB fallback), backed by smart split-TTL disk
/// caching (30d airframe spec / 12h per-callsign route / 90d airports) so multi-hour flights never
/// re-query upstream APIs on repeat clicks or app restarts!
pub fn request_aircraft_enrichment(
    state: SharedTelemetry,
    icao24: String,
    callsign: String,
    relay_url: Option<String>,
) {
    let key = icao24.trim().to_ascii_uppercase();
    if key.is_empty() {
        return;
    }
    let cs_norm = callsign.trim().to_ascii_uppercase();
    let now_unix = Utc::now().timestamp();

    let (mut base_enr, need_airframe, need_route, known_airports) = {
        let Ok(mut g) = state.lock() else { return };
        if let Some(existing) = g.aircraft_enrichment.get(&key) {
            if existing.loading {
                return;
            }
            let na = existing.needs_airframe_refresh(now_unix);
            let nr = existing.needs_route_refresh(&cs_norm, now_unix);
            if !na && !nr {
                // Smart cache HIT! Zero network calls needed for this flight!
                return;
            }
            let mut cloned = existing.clone();
            cloned.loading = true;
            g.aircraft_enrichment.insert(key.clone(), cloned.clone());
            (cloned, na, nr, g.airport_cache.clone())
        } else {
            let fresh = AircraftEnrichment {
                icao24: key.clone(),
                loading: true,
                ..Default::default()
            };
            g.aircraft_enrichment.insert(key.clone(), fresh.clone());
            (fresh, true, cs_norm.len() >= 3, g.airport_cache.clone())
        }
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            base_enr.loading = false;
            let mut new_airports: Vec<(String, aircraft::CachedAirport)> = Vec::new();
            let mut relay_satisfied = false;

            // Fast path: 1 single `<2 ms` GET to self-hosted `terra-relay` (OpenSky + tar1090-db +
            // OurAirports + shared 12h route cache — zero direct HexDB calls from the client!)
            if let Some(rbase) = relay_url.as_deref().filter(|s| !s.trim().is_empty()) {
                let u = aircraft::relay_aircraft_enrich_url(rbase, &key, &cs_norm);
                if let Ok(resp) = client
                    .get(&u)
                    .timeout(std::time::Duration::from_secs(7))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(mut enriched) = resp.json::<AircraftEnrichment>().await {
                            enriched.icao24 = key.clone();
                            enriched.loading = false;
                            if enriched.airframe_fetched_unix <= 0 {
                                enriched.airframe_fetched_unix = Utc::now().timestamp();
                            }
                            if cs_norm.len() >= 3 && enriched.route_callsign.is_empty() {
                                enriched.route_callsign = cs_norm.clone();
                                enriched.route_fetched_unix = Utc::now().timestamp();
                            }
                            if let (Some((la, lo)), false) =
                                (enriched.origin_lat_lon, enriched.origin_icao.is_empty())
                            {
                                new_airports.push((
                                    enriched.origin_icao.clone(),
                                    aircraft::CachedAirport {
                                        label: enriched.origin_name.clone(),
                                        lat_deg: la,
                                        lon_deg: lo,
                                    },
                                ));
                            }
                            if let (Some((la, lo)), false) =
                                (enriched.dest_lat_lon, enriched.dest_icao.is_empty())
                            {
                                new_airports.push((
                                    enriched.dest_icao.clone(),
                                    aircraft::CachedAirport {
                                        label: enriched.dest_name.clone(),
                                        lat_deg: la,
                                        lon_deg: lo,
                                    },
                                ));
                            }
                            base_enr = enriched;
                            relay_satisfied = true;
                        }
                    }
                }
            }

            if !relay_satisfied && (need_airframe || (need_route && cs_norm.len() >= 3)) {
                // Fast combined aircraft + route lookup from adsbdb.com (single HTTP call, keyless <512 req/min!)
                if let Ok(resp) = client
                    .get(aircraft::adsbdb_aircraft_url(&key, &cs_norm))
                    .timeout(std::time::Duration::from_secs(6))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            if aircraft::parse_adsbdb_enrichment(&body, &mut base_enr) {
                                let now_u = Utc::now().timestamp();
                                if !base_enr.registration.is_empty() || !base_enr.model.is_empty() {
                                    base_enr.airframe_fetched_unix = now_u;
                                }
                                if !base_enr.origin_icao.is_empty() {
                                    base_enr.route_callsign = cs_norm.clone();
                                    base_enr.route_fetched_unix = now_u;
                                    if let Some((la, lo)) = base_enr.origin_lat_lon {
                                        new_airports.push((
                                            base_enr.origin_icao.clone(),
                                            aircraft::CachedAirport {
                                                label: base_enr.origin_name.clone(),
                                                lat_deg: la,
                                                lon_deg: lo,
                                            },
                                        ));
                                    }
                                    if let Some((la, lo)) = base_enr.dest_lat_lon {
                                        new_airports.push((
                                            base_enr.dest_icao.clone(),
                                            aircraft::CachedAirport {
                                                label: base_enr.dest_name.clone(),
                                                lat_deg: la,
                                                lon_deg: lo,
                                            },
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if !relay_satisfied && need_airframe && base_enr.model.is_empty() {
                if let Ok(resp) = client
                    .get(aircraft::hexdb_aircraft_url(&key))
                    .timeout(std::time::Duration::from_secs(7))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            aircraft::parse_hexdb_aircraft(&body, &mut base_enr);
                        }
                    }
                }
                base_enr.airframe_fetched_unix = Utc::now().timestamp();
            }

            if !relay_satisfied && need_route && cs_norm.len() >= 3 && base_enr.origin_icao.is_empty() {
                if let Ok(resp) = client
                    .get(aircraft::hexdb_route_url(&cs_norm))
                    .timeout(std::time::Duration::from_secs(7))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            if let Some((orig, dest, route_str)) =
                                aircraft::parse_hexdb_route(&body)
                            {
                                base_enr.origin_icao = orig.clone();
                                base_enr.dest_icao = dest.clone();
                                base_enr.route_str = route_str;

                                if let Some(cached) = known_airports.get(&orig) {
                                    base_enr.origin_name = cached.label.clone();
                                    base_enr.origin_lat_lon =
                                        Some((cached.lat_deg, cached.lon_deg));
                                } else if let Ok(r1) = client
                                    .get(aircraft::hexdb_airport_url(&orig))
                                    .timeout(std::time::Duration::from_secs(6))
                                    .send()
                                    .await
                                {
                                    if r1.status().is_success() {
                                        if let Ok(b1) = r1.text().await {
                                            if let Some((lbl, la, lo)) =
                                                aircraft::parse_hexdb_airport(&b1)
                                            {
                                                base_enr.origin_name = lbl.clone();
                                                base_enr.origin_lat_lon = Some((la, lo));
                                                new_airports.push((
                                                    orig,
                                                    aircraft::CachedAirport {
                                                        label: lbl,
                                                        lat_deg: la,
                                                        lon_deg: lo,
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                }

                                if let Some(cached) = known_airports.get(&dest) {
                                    base_enr.dest_name = cached.label.clone();
                                    base_enr.dest_lat_lon =
                                        Some((cached.lat_deg, cached.lon_deg));
                                } else if let Ok(r2) = client
                                    .get(aircraft::hexdb_airport_url(&dest))
                                    .timeout(std::time::Duration::from_secs(6))
                                    .send()
                                    .await
                                {
                                    if r2.status().is_success() {
                                        if let Ok(b2) = r2.text().await {
                                            if let Some((lbl, la, lo)) =
                                                aircraft::parse_hexdb_airport(&b2)
                                            {
                                                base_enr.dest_name = lbl.clone();
                                                base_enr.dest_lat_lon = Some((la, lo));
                                                new_airports.push((
                                                    dest,
                                                    aircraft::CachedAirport {
                                                        label: lbl,
                                                        lat_deg: la,
                                                        lon_deg: lo,
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                base_enr.route_callsign = cs_norm.clone();
                base_enr.route_fetched_unix = Utc::now().timestamp();
            }

            // Secondary free route fallback via adsb.lol /api/0/routeset (if still unresolved)
            if cs_norm.len() >= 3 && base_enr.origin_icao.is_empty() {
                let routeset_url = match relay_url.as_deref().filter(|s| !s.trim().is_empty()) {
                    Some(rb) => format!("{}/api/aviation/routeset", rb.trim_end_matches('/')),
                    None => aircraft::adsblol_routeset_url().to_string(),
                };
                let payload = serde_json::json!({
                    "planes": [{ "callsign": cs_norm, "lat": 0.0, "lng": 0.0 }]
                });
                if let Ok(resp) = client
                    .post(&routeset_url)
                    .json(&payload)
                    .timeout(std::time::Duration::from_secs(6))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            if let Some((orig, dest, route_str)) =
                                aircraft::parse_adsblol_routeset_response(&body, &cs_norm)
                            {
                                base_enr.origin_icao = orig;
                                base_enr.dest_icao = dest;
                                base_enr.route_str = route_str;
                                base_enr.route_callsign = cs_norm.clone();
                                base_enr.route_fetched_unix = Utc::now().timestamp();
                            }
                        }
                    }
                }
            }

            // Free Planespotters.net airframe photo attribution & link (non-blocking best-effort)
            if base_enr.photo_url.is_empty() {
                let photo_url = match relay_url.as_deref().filter(|s| !s.trim().is_empty()) {
                    Some(rb) => format!("{}/api/aviation/photo/{}", rb.trim_end_matches('/'), key.to_ascii_lowercase()),
                    None => aircraft::planespotters_photo_url(&key),
                };
                if let Ok(resp) = client
                    .get(&photo_url)
                    .timeout(std::time::Duration::from_secs(5))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            if let Some((thumb, credit, link)) =
                                aircraft::parse_planespotters_photo_response(&body)
                            {
                                base_enr.photo_url = thumb;
                                base_enr.photo_credit = credit;
                                base_enr.photo_link = link;
                            }
                        }
                    }
                }
            }

            let (enrich_bytes, airport_bytes) = if let Ok(mut g) = state.lock() {
                g.aircraft_enrichment.insert(key, base_enr);
                if g.aircraft_enrichment.len() > 4_000 {
                    // Prune oldest quarter to bound disk cache cleanly
                    let mut entries: Vec<(String, i64)> = g
                        .aircraft_enrichment
                        .iter()
                        .map(|(k, v)| (k.clone(), v.airframe_fetched_unix.max(v.route_fetched_unix)))
                        .collect();
                    entries.sort_by_key(|(_, ts)| *ts);
                    for (old_k, _) in entries.into_iter().take(1_000) {
                        g.aircraft_enrichment.remove(&old_k);
                    }
                }
                let mut airports_changed = false;
                for (icao, ap) in new_airports {
                    g.airport_cache.insert(icao, ap);
                    airports_changed = true;
                }
                let eb = serde_json::to_vec(&g.aircraft_enrichment).ok();
                let ab = if airports_changed {
                    serde_json::to_vec(&g.airport_cache).ok()
                } else {
                    None
                };
                (eb, ab)
            } else {
                (None, None)
            };

            if let Some(b) = enrich_bytes {
                crate::config::write_cache_file("aircraft_enrichment.json", &b);
            }
            if let Some(b) = airport_bytes {
                crate::config::write_cache_file("airport_cache.json", &b);
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = known_airports;
        wasm_bindgen_futures::spawn_local(async move {
            base_enr.loading = false;
            let mut relay_ok = false;
            if let Some(rbase) = relay_url.as_deref().filter(|s| !s.trim().is_empty()) {
                let u = aircraft::relay_aircraft_enrich_url(rbase, &key, &cs_norm);
                if let Ok(body) = wasm_fetch_text(&u, &[]).await {
                    if let Ok(mut enriched) = serde_json::from_str::<AircraftEnrichment>(&body) {
                        enriched.icao24 = key.clone();
                        enriched.loading = false;
                        base_enr = enriched;
                        relay_ok = true;
                    }
                }
            }
            if !relay_ok && need_airframe {
                if let Ok(body) = wasm_fetch_text(&aircraft::hexdb_aircraft_url(&key), &[]).await {
                    aircraft::parse_hexdb_aircraft(&body, &mut base_enr);
                }
                base_enr.airframe_fetched_unix = Utc::now().timestamp();
            }
            if !relay_ok && need_route && cs_norm.len() >= 3 {
                if let Ok(body) = wasm_fetch_text(&aircraft::hexdb_route_url(&cs_norm), &[]).await {
                    if let Some((orig, dest, route_str)) = aircraft::parse_hexdb_route(&body) {
                        base_enr.origin_icao = orig.clone();
                        base_enr.dest_icao = dest.clone();
                        base_enr.route_str = route_str;
                        if let Ok(b1) =
                            wasm_fetch_text(&aircraft::hexdb_airport_url(&orig), &[]).await
                        {
                            if let Some((lbl, la, lo)) = aircraft::parse_hexdb_airport(&b1) {
                                base_enr.origin_name = lbl;
                                base_enr.origin_lat_lon = Some((la, lo));
                            }
                        }
                        if let Ok(b2) =
                            wasm_fetch_text(&aircraft::hexdb_airport_url(&dest), &[]).await
                        {
                            if let Some((lbl, la, lo)) = aircraft::parse_hexdb_airport(&b2) {
                                base_enr.dest_name = lbl;
                                base_enr.dest_lat_lon = Some((la, lo));
                            }
                        }
                    }
                }
                base_enr.route_callsign = cs_norm;
                base_enr.route_fetched_unix = Utc::now().timestamp();
            }

            // Free Planespotters.net airframe photo attribution & link via WASM fetch (best-effort)
            if base_enr.photo_url.is_empty() {
                let photo_url = match relay_url.as_deref().filter(|s| !s.trim().is_empty()) {
                    Some(rb) => format!("{}/api/aviation/photo/{}", rb.trim_end_matches('/'), key.to_ascii_lowercase()),
                    None => aircraft::planespotters_photo_url(&key),
                };
                if let Ok(body) = wasm_fetch_text(&photo_url, &[]).await {
                    if let Some((thumb, credit, link)) =
                        aircraft::parse_planespotters_photo_response(&body)
                    {
                        base_enr.photo_url = thumb;
                        base_enr.photo_credit = credit;
                        base_enr.photo_link = link;
                    }
                }
            }
            if let Ok(mut g) = state.lock() {
                g.aircraft_enrichment.insert(key, base_enr);
            }
        });
    }
}

/// Shared native Tokio runtime for on-demand zoom/pan telemetry tasks (zero per-pan OS thread churn!).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn shared_bg_runtime() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("terra-bg")
            .enable_all()
            .build()
            .expect("failed to build shared terra-bg tokio runtime")
    })
}

/// Shared native HTTP client with connection pooling + gzip for all on-demand zoom/tile/dossier queries.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn shared_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("TERRA-MCTL/0.2 (+https://github.com/DraxCodes/terra-mctl)")
            .timeout(std::time::Duration::from_secs(10))
            .gzip(true)
            .tcp_nodelay(true)
            .pool_max_idle_per_host(32)
            .build()
            .expect("failed to build shared HTTP client")
    })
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
    let (my_pin_gen, om_in_cooldown, active_relay) = {
        let Ok(mut g) = state.lock() else { return };
        g.pinpoint_weather_gen = g.pinpoint_weather_gen.wrapping_add(1);
        let pgen = g.pinpoint_weather_gen;
        let relay = g.active_relay_url.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let in_cd = relay.is_none()
            && g.open_meteo_cooldown_until
                .is_some_and(|until| std::time::Instant::now() < until);
        #[cfg(target_arch = "wasm32")]
        let in_cd = false;

        match slot {
            WeatherTargetSlot::Selected => {
                let placeholder =
                    AggregatedWeather::loading_placeholder(label.clone(), lat_deg, lon_deg);
                g.selected_weather = Some(placeholder);
            }
            WeatherTargetSlot::Pinpoint => {
                // Retain previous pinpoint reading smoothly while refreshing (zero blank Loading flash!)
                if g.pinpoint_weather.is_none() {
                    let placeholder =
                        AggregatedWeather::loading_placeholder(label.clone(), lat_deg, lon_deg);
                    g.pinpoint_weather = Some(placeholder);
                }
            }
        }

        let deg_dist_sq = |a_lat: f64, a_lon: f64| -> f64 {
            let dlat = a_lat - lat_deg;
            let dlon = (a_lon - lon_deg) * lat_deg.to_radians().cos().abs().max(0.2);
            dlat * dlat + dlon * dlon
        };

        // Up to 3 nearest live METAR/SWOB stations within 130 km with exact distance, age, and elevation for OI blending
        let now_utc = Utc::now();
        let mut nearby_sts: Vec<(f64, &WeatherStation)> = g
            .weather_stations
            .iter()
            .filter_map(|s| {
                let d_km = crate::geodesy::haversine_km(lat_deg, lon_deg, s.lat_deg, s.lon_deg);
                (d_km <= 130.0).then_some((d_km, s))
            })
            .collect();
        nearby_sts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for (d_km, st) in nearby_sts.into_iter().take(3) {
            let age_mins = ((now_utc - st.obs_utc).num_seconds().max(0) as f32) / 60.0;
            if age_mins > 90.0 {
                continue;
            }
            let rh_opt = st
                .temp_c
                .zip(st.dewpoint_c)
                .map(|(t, td)| weather::rh_from_temp_dewpoint(t, td));
            // Only blend QNH altimeter as MSLP when low elevation (< 400m) or true SLP is present
            let press_opt = if st.pressure_is_slp || st.elevation_m.unwrap_or(0.0) < 400.0 {
                st.pressure_hpa
            } else {
                None
            };
            local_samples.push(weather::ProviderSample {
                provider: format!("METAR {} ({:.0} km)", st.icao_id, d_km),
                is_local_obs: true,
                weight: 1.60,
                source_group: "obs_metar".to_string(),
                distance_km: Some(d_km as f32),
                age_mins: Some(age_mins),
                elevation_m: st.elevation_m,
                temp_c: st.temp_c,
                feels_like_c: None,
                dewpoint_c: st.dewpoint_c,
                humidity_pct: rh_opt,
                pressure_hpa: press_opt,
                wind_speed_mps: st.wind_speed_kt.map(|kt| kt * 0.514_444),
                wind_gust_mps: st.wind_gust_kt.map(|kt| kt * 0.514_444),
                wind_dir_deg: st.wind_dir_deg,
                cloud_cover_pct: st.cloud_cover_pct,
                precip_mm_h: st.precip_mm_h,
                precip_is_forecast: false,
                visibility_km: st.visibility_km,
                visibility_capped: st.visibility_capped,
                condition: if !st.wx_string.is_empty() {
                    format!("{} ({})", st.wx_string, st.flight_cat)
                } else {
                    st.flight_cat.clone()
                },
            });
        }

        // Nearest NOAA NDBC buoy within ~150 km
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
            let d_km = crate::geodesy::haversine_km(lat_deg, lon_deg, b.lat_deg, b.lon_deg);
            if b.air_temp_c.is_some() || b.wind_speed_mps.is_some() || b.pressure_hpa.is_some() {
                local_samples.push(weather::ProviderSample {
                    provider: format!("NOAA NDBC {} ({:.0} km)", b.id, d_km),
                    is_local_obs: true,
                    weight: 1.45,
                    source_group: "obs_buoy".to_string(),
                    distance_km: Some(d_km as f32),
                    age_mins: Some(20.0),
                    elevation_m: Some(4.0),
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
                    precip_is_forecast: false,
                    visibility_km: None,
                    visibility_capped: false,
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
        (pgen, in_cd, relay)
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            let r_opt = active_relay.as_deref();

            let mut samples = local_samples;
            let mut daily = Vec::new();
            let mut extra = weather::PointExtraTelemetry::default();
            let mut aq = weather::AirQualitySnapshot::default();
            let mut marine = buoy_marine.unwrap_or_default();

            let om_fut = async {
                if om_in_cooldown {
                    None
                } else {
                    client
                        .get(weather::open_meteo_ensemble_url_with_relay(lat_deg, lon_deg, r_opt))
                        .send()
                        .await
                        .ok()
                }
            };
            let aq_fut = async {
                if om_in_cooldown {
                    None
                } else {
                    client
                        .get(weather::open_meteo_aq_url_with_relay(lat_deg, lon_deg, r_opt))
                        .send()
                        .await
                        .ok()
                }
            };
            let mar_fut = async {
                if om_in_cooldown {
                    None
                } else {
                    client
                        .get(weather::open_meteo_marine_url_with_relay(lat_deg, lon_deg, r_opt))
                        .send()
                        .await
                        .ok()
                }
            };
            let met_fut = client
                .get(weather::met_norway_url_with_relay(lat_deg, lon_deg, r_opt))
                .send();

            let (om_r, aq_r, mar_r, met_r) = tokio::join!(om_fut, aq_fut, mar_fut, met_fut);

            if let Some(r) = om_r {
                if r.status().as_u16() == 429 {
                    let retry_secs = r
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(300)
                        .clamp(60, 1_800);
                    if let Ok(mut g) = state.lock() {
                        g.open_meteo_cooldown_until = Some(
                            std::time::Instant::now() + std::time::Duration::from_secs(retry_secs),
                        );
                    }
                } else if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                let (s, d, ex) = weather::parse_open_meteo_ensemble_full(&body, lat_deg, lon_deg);
                                samples.extend(s);
                                daily = d;
                                extra = ex;
                            }
                        }
                    }
                    if let Some(r) = aq_r {
                        if r.status().is_success() {
                            if let Ok(body) = r.text().await {
                                aq = weather::parse_open_meteo_aq(&body);
                            }
                        }
                    }
                    if let Some(r) = mar_r {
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
                        if let Ok(r) = client
                            .get(weather::brightsky_url_with_relay(lat_deg, lon_deg, r_opt))
                            .send()
                            .await
                        {
                            if r.status().is_success() {
                                if let Ok(body) = r.text().await {
                                    if let Some(s) = weather::parse_brightsky_dwd(&body) {
                                        samples.push(s);
                                    }
                                }
                            }
                        }
                    }

                    let report = weather::aggregate_weather_samples_with_extra(
                        label, lat_deg, lon_deg, samples, extra, aq, marine, daily,
                    );
                    if let Ok(mut g) = state.lock() {
                        match slot {
                            WeatherTargetSlot::Selected => g.selected_weather = Some(report),
                            WeatherTargetSlot::Pinpoint => {
                                if g.pinpoint_weather_gen == my_pin_gen {
                                    g.pinpoint_weather = Some(report);
                                }
                            }
                        }
                    }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = (my_pin_gen, om_in_cooldown);
        wasm_bindgen_futures::spawn_local(async move {
            let r_opt = active_relay.as_deref();
            let mut samples = local_samples;
            let mut daily = Vec::new();
            let mut extra = weather::PointExtraTelemetry::default();
            let mut aq = weather::AirQualitySnapshot::default();
            let marine = buoy_marine.unwrap_or_default();

            if let Ok(body) =
                wasm_fetch_text(&weather::met_norway_url_with_relay(lat_deg, lon_deg, r_opt), &[])
                    .await
            {
                if let Some(s) = weather::parse_met_norway(&body) {
                    samples.push(s);
                }
            }
            if let Ok(body) = wasm_fetch_text(
                &weather::open_meteo_ensemble_url_with_relay(lat_deg, lon_deg, r_opt),
                &[],
            )
            .await
            {
                let (s, d, ex) = weather::parse_open_meteo_ensemble_full(&body, lat_deg, lon_deg);
                samples.extend(s);
                daily = d;
                extra = ex;
            }
            if let Ok(body) =
                wasm_fetch_text(&weather::open_meteo_aq_url_with_relay(lat_deg, lon_deg, r_opt), &[])
                    .await
            {
                aq = weather::parse_open_meteo_aq(&body);
            }
            let report = weather::aggregate_weather_samples_with_extra(
                label, lat_deg, lon_deg, samples, extra, aq, marine, daily,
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

/// On-demand adaptive high-resolution `z=5..7` (`3x3` 512px -> `1536×1536` native) RainViewer
/// Doppler radar patch around `(lat, lon)`. Automatically falls back to high-res NASA GIBS
/// `IMERG_Precipitation_Rate_30min` (`z=3..4`) over oceans / Africa / Russia / South America / Asia
/// where ground Doppler radar doesn't exist — and never poisons the cache key on network errors!
pub fn request_local_radar(state: SharedTelemetry, lat_deg: f64, lon_deg: f64, alt_km: f64) {
    let z = weather::local_radar_zoom_for_altitude(alt_km);
    let n = 1u32 << z;
    let (fx, fy) = weather::lat_lon_to_mercator_tile_f(lat_deg, lon_deg, z);
    let center_tx = (fx.floor() as u32).min(n - 1);
    let center_ty = (fy.floor() as u32).min(n - 1);

    let (host, path, radar_time, prev_ver, key, active_relay) = {
        let Ok(mut g) = state.lock() else { return };
        let (path, rtime) = if let Some(frame) = g.active_radar_frame() {
            (frame.path.clone(), frame.time)
        } else if !g.global_radar.path.is_empty() {
            (g.global_radar.path.clone(), g.global_radar.radar_time)
        } else {
            // Allow GIBS IMERG local zoom even before RainViewer finishes loading!
            (String::new(), (Utc::now().timestamp() / 1_800) * 1_800)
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
        let relay = g.active_relay_url.clone();
        g.local_radar_key = Some(key);
        (g.global_radar.host.clone(), path, rtime, g.local_radar.version, key, relay)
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
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            let mut final_patch: Option<LocalRadarPatch> = None;

            // 1. Primary: RainViewer 512px ground Doppler tiles (NVMe-cached via relay when configured!)
            if !host.is_empty() && !path.is_empty() {
                let futs = tile_coords.into_iter().map(|(tx, ty)| {
                    let h = host.clone();
                    let p = path.clone();
                    let r_opt = active_relay.clone();
                    async move {
                        let url512 = weather::rainviewer_tile_url_sized_with_relay(
                            &h,
                            &p,
                            512,
                            z,
                            tx,
                            ty,
                            r_opt.as_deref(),
                        );
                        let mut bytes = match client.get(&url512).send().await {
                            Ok(r) if r.status().is_success() => {
                                r.bytes().await.ok().map(|b| b.to_vec())
                            }
                            _ => None,
                        };
                        if bytes.as_ref().is_none_or(|v| v.is_empty()) {
                            let url256 = weather::rainviewer_tile_url_sized_with_relay(
                                &h,
                                &p,
                                256,
                                z,
                                tx,
                                ty,
                                r_opt.as_deref(),
                            );
                            bytes = match client.get(&url256).send().await {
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
                    if patch.has_signal() {
                        final_patch = Some(patch);
                    }
                }
            }

            // 2. Global Fallback: NASA GIBS IMERG z=3..4 zoom-in precipitation tiles (NVMe-cached via relay!)
            if final_patch.is_none() {
                let gibs_z: u32 = if alt_km < 900.0 { 4 } else { 3 };
                let deg_per_tile = 288.0_f64 / (1u32 << gibs_z) as f64;
                let max_cols = ((360.0 / deg_per_tile).ceil() as u32).max(1);
                let max_rows = ((180.0 / deg_per_tile).ceil() as u32).max(1);
                let c_col = (((lon_deg + 180.0) / deg_per_tile).floor().max(0.0) as u32)
                    .min(max_cols - 1);
                let c_row = (((90.0 - lat_deg) / deg_per_tile).floor().max(0.0) as u32)
                    .min(max_rows - 1);
                let r0 = c_row.saturating_sub(1);
                let r1 = (c_row + 1).min(max_rows - 1);
                let c0 = c_col.saturating_sub(1);
                let c1 = (c_col + 1).min(max_cols - 1);
                let mut gfuts = Vec::new();
                for r in r0..=r1 {
                    for col in c0..=c1 {
                        let u = weather::gibs_2km_tile_url_with_relay(
                            "IMERG_Precipitation_Rate_30min",
                            gibs_z,
                            r,
                            col,
                            active_relay.as_deref(),
                        );
                        gfuts.push(async move {
                            let b = match client.get(&u).send().await {
                                Ok(resp) if resp.status().is_success() => {
                                    resp.bytes().await.ok().map(|v| v.to_vec())
                                }
                                _ => None,
                            };
                            (r, col, b)
                        });
                    }
                }
                let gtiles: Vec<(u32, u32, Vec<u8>)> = futures_util::future::join_all(gfuts)
                    .await
                    .into_iter()
                    .filter_map(|(r, c, b)| b.map(|v| (r, c, v)))
                    .collect();
                if !gtiles.is_empty() {
                    let gpatch = weather::reproject_gibs_imerg_local(
                        gibs_z, c_row, c_col, &gtiles, prev_ver,
                    );
                    if gpatch.valid {
                        final_patch = Some(gpatch);
                    }
                }
            }

            if let Ok(mut g) = state.lock() {
                if let Some(patch) = final_patch {
                    if g.radar_local_frames.len() >= 24 {
                        g.radar_local_frames.clear();
                    }
                    g.radar_local_frames.insert(key, patch.clone());
                    let cur_time = g
                        .active_radar_frame()
                        .map(|f| f.time)
                        .unwrap_or(g.global_radar.radar_time);
                    if cur_time == radar_time || !g.local_radar.valid || path.is_empty() {
                        g.local_radar = patch;
                    }
                } else if g.local_radar_key == Some(key) {
                    g.local_radar_key = None;
                }
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let mut tiles = Vec::with_capacity(9);
            if !host.is_empty() && !path.is_empty() {
                for (tx, ty) in tile_coords {
                    let url512 = weather::rainviewer_tile_url_sized_with_relay(
                        &host,
                        &path,
                        512,
                        z,
                        tx,
                        ty,
                        active_relay.as_deref(),
                    );
                    let bytes = match wasm_fetch_bytes(&url512).await {
                        Ok(b) if !b.is_empty() => Ok(b),
                        _ => {
                            let url256 = weather::rainviewer_tile_url_sized_with_relay(
                                &host,
                                &path,
                                256,
                                z,
                                tx,
                                ty,
                                active_relay.as_deref(),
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
                let patch = weather::reproject_rainviewer_local(
                    z,
                    center_tx,
                    center_ty,
                    &tiles,
                    radar_time,
                    prev_ver,
                );
                if let Ok(mut g) = state.lock() {
                    if g.radar_local_frames.len() >= 18 {
                        g.radar_local_frames.clear();
                    }
                    g.radar_local_frames.insert(key, patch.clone());
                    g.local_radar = patch;
                }
            } else if let Ok(mut g) = state.lock() {
                if g.local_radar_key == Some(key) {
                    g.local_radar_key = None;
                }
            }
        });
    }
}

/// Zoom-adaptive Regional / City / Local-Area / Pinpoint Weather engine:
/// - `alt_km > 7,500`: uses pre-computed global climatic zone averages (zero extra API calls)
/// - `1,200 .. 7,500 km` (Tier 1): batch-fetches Open-Meteo weather for visible cities (or synthesizes
///   instant fallback badges from live METAR stations + global grid if Open-Meteo is rate-limited!)
/// - `< 1,200 km` (Tier 2): discovers local places + nearby cities & METAR stations
/// - `< 320 km` (Tier 3): runs full Multi-Provider Consensus aggregation (Open-Meteo + MET Norway + DWD + METAR)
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
        if alt_km < 220.0 { 2.0 } else { 1.0 }
    } else {
        0.35
    };
    let key = (
        tier,
        (lat_deg * grid_scale).round() as i32,
        (lon_deg * grid_scale).round() as i32,
    );

    let (need_regional, _om_in_cooldown, my_reg_gen) = {
        let Ok(mut g) = state.lock() else { return };
        #[cfg(not(target_arch = "wasm32"))]
        let in_cd = g
            .open_meteo_cooldown_until
            .is_some_and(|until| std::time::Instant::now() < until);
        #[cfg(target_arch = "wasm32")]
        let in_cd = false;

        if g.regional_weather_key == Some(key) {
            (false, in_cd, g.regional_weather_gen)
        } else {
            g.regional_weather_key = Some(key);
            g.regional_weather_gen = g.regional_weather_gen.wrapping_add(1);
            let rgen = g.regional_weather_gen;

            // Instant hit from 15-minute spatial LRU cache (zero flicker & zero network wait!)
            let now_utc = Utc::now();
            if let Some((ts, cached)) = g.regional_weather_cache.get(&key) {
                if (now_utc - *ts).num_seconds() < 900 && !cached.is_empty() {
                    g.regional_weather = cached.clone();
                    (false, in_cd, rgen)
                } else {
                    let fallback = weather::synthesize_regional_badges_fallback(
                        lat_deg,
                        lon_deg,
                        alt_km,
                        &g.weather_stations,
                        &g.global_weather,
                    );
                    if !fallback.is_empty() {
                        g.regional_weather = fallback;
                    }
                    (!in_cd, in_cd, rgen)
                }
            } else {
                // Immediately seed smooth badges from live METARs + global grid so scrolling in NEVER blanks!
                let fallback = weather::synthesize_regional_badges_fallback(
                    lat_deg,
                    lon_deg,
                    alt_km,
                    &g.weather_stations,
                    &g.global_weather,
                );
                if !fallback.is_empty() {
                    g.regional_weather = fallback;
                }
                (!in_cd, in_cd, rgen)
            }
        }
    };

    // Tier 3: Pinpoint best-aggregation right at camera crosshair when zoomed all the way in (< 320 km)
    // Coarser 0.125° (~14 km) cell prevents spamming 5 requests on tiny pans!
    let need_pinpoint = if alt_km < 320.0 {
        let pkey = ((lat_deg * 8.0).round() as i32, (lon_deg * 8.0).round() as i32);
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

    let visible_cities = weather::select_visible_cities(lat_deg, lon_deg, alt_km, 16);

    #[cfg(not(target_arch = "wasm32"))]
    {
        let st_clone = state.clone();
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();

            // Run Open-Meteo batch for visible cities IN PARALLEL with Photon reverse geocode (kills 2.5s serial stall!)
            let photon_fut = async {
                if tier != 2 {
                    return None;
                }
                let url = events::photon_reverse_url(lat_deg, lon_deg, relay_url.as_deref());
                match client
                    .get(&url)
                    .timeout(std::time::Duration::from_millis(2000))
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() => r.text().await.ok(),
                    _ => None,
                }
            };

            let om_fut = async {
                if !need_regional || (_om_in_cooldown && relay_url.is_none()) || visible_cities.is_empty() {
                    return (None, None, false, 300u64);
                }
                let wx_f = client
                    .get(weather::open_meteo_batch_url_with_relay(
                        &visible_cities,
                        relay_url.as_deref(),
                    ))
                    .send();
                let aq_f = client
                    .get(weather::open_meteo_aq_batch_url_with_relay(
                        &visible_cities,
                        relay_url.as_deref(),
                    ))
                    .send();
                let (wx_r, aq_r) = tokio::join!(wx_f, aq_f);
                match wx_r {
                    Ok(r) if r.status().is_success() => {
                        let wx_txt = r.text().await.ok();
                        let aq_txt = match aq_r {
                            Ok(ar) if ar.status().is_success() => ar.text().await.ok(),
                            _ => None,
                        };
                        (wx_txt, aq_txt, false, 0)
                    }
                    Ok(r) if r.status().as_u16() == 429 => {
                        let retry_secs = r
                            .headers()
                            .get("retry-after")
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| s.parse::<u64>().ok())
                            .unwrap_or(300)
                            .clamp(60, 1_800);
                        (None, None, true, retry_secs)
                    }
                    _ => (None, None, false, 0),
                }
            };

            let (photon_body, (wx_opt, aq_opt, hit_429, retry_secs)) =
                tokio::join!(photon_fut, om_fut);

            let center_place_name = photon_body
                .as_deref()
                .and_then(|b| weather::parse_photon_local_places(b).into_iter().next())
                .map(|(n, _, _)| n);

            if hit_429 {
                if let Ok(mut g) = st_clone.lock() {
                    g.open_meteo_cooldown_until = Some(
                        std::time::Instant::now() + std::time::Duration::from_secs(retry_secs),
                    );
                }
            } else if let Some(wx_txt) = wx_opt {
                let pts = weather::parse_open_meteo_batch(
                    &visible_cities,
                    tier,
                    &wx_txt,
                    aq_opt.as_deref(),
                );
                if !pts.is_empty() {
                    if let Ok(mut g) = st_clone.lock() {
                        if g.regional_weather_cache.len() >= 64 {
                            g.regional_weather_cache.clear();
                        }
                        g.regional_weather_cache
                            .insert(key, (Utc::now(), pts.clone()));
                        if g.regional_weather_gen == my_reg_gen {
                            g.regional_weather = pts;
                        }
                    }
                }
            }

            if need_pinpoint {
                let lbl = center_place_name
                    .or_else(|| {
                        weather::select_visible_cities(lat_deg, lon_deg, 180.0, 1)
                            .into_iter()
                            .next()
                            .map(|(n, _, _)| n)
                    })
                    .unwrap_or_else(|| format!("{:.2}°, {:.2}°", lat_deg, lon_deg));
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

    #[cfg(target_arch = "wasm32")]
    {
        let _ = my_reg_gen;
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
                    for p in places.into_iter().take(6) {
                        if !targets.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&p.0)) {
                            targets.push(p);
                        }
                    }
                }
            }
            for c in visible_cities {
                if targets.len() >= 16 {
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
                } else if let Ok(mut g) = st_clone.lock() {
                    if g.regional_weather_key == Some(key) {
                        g.regional_weather_key = None;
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

/// On-demand zoom-adaptive `5x5` (25-point) regional Open-Meteo wind grid when `weather_wind`
/// is enabled and camera altitude drops below `2,500 km`. Respects 429 cooldown & un-poisons on failure.
pub fn request_regional_wind(state: SharedTelemetry, lat_deg: f64, lon_deg: f64, alt_km: f64) {
    if alt_km >= 2_500.0 {
        return;
    }
    let tier: u8 = if alt_km < 600.0 { 2 } else { 1 };
    let scale = if tier == 2 { 0.9 } else { 0.25 };
    let key = (
        tier,
        (lat_deg * scale).round() as i32,
        (lon_deg * scale).round() as i32,
    );
    let active_relay = {
        let Ok(mut g) = state.lock() else { return };
        let relay = g.active_relay_url.clone();
        #[cfg(not(target_arch = "wasm32"))]
        if relay.is_none()
            && g.open_meteo_cooldown_until
                .is_some_and(|until| std::time::Instant::now() < until)
        {
            return;
        }
        if g.regional_wind_key == Some(key) {
            return;
        }
        g.regional_wind_key = Some(key);
        relay
    };

    let (min_lat, max_lat, min_lon, max_lon, lats, lons) =
        weather::RegionalWindGrid::build_grid_coords(lat_deg, lon_deg, alt_km);
    let url = weather::open_meteo_regional_wind_url_with_relay(&lats, &lons, active_relay.as_deref());

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            let mut ok = false;
            match client.get(&url).send().await {
                Ok(r) if r.status().is_success() => {
                    if let Ok(body) = r.text().await {
                        if let Some(grid) = weather::parse_open_meteo_regional_wind(
                            &body, min_lat, max_lat, min_lon, max_lon,
                        ) {
                            ok = true;
                            if let Ok(mut g) = state.lock() {
                                g.regional_wind = grid;
                            }
                        }
                    }
                }
                Ok(r) if r.status().as_u16() == 429 => {
                    let retry_secs = r
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(300)
                        .clamp(60, 1_800);
                    if let Ok(mut g) = state.lock() {
                        g.open_meteo_cooldown_until = Some(
                            std::time::Instant::now() + std::time::Duration::from_secs(retry_secs),
                        );
                    }
                }
                _ => {}
            }
            if !ok {
                if let Ok(mut g) = state.lock() {
                    if g.regional_wind_key == Some(key) {
                        g.regional_wind_key = None;
                    }
                }
            }
        });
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
                    return;
                }
            }
            if let Ok(mut g) = state.lock() {
                if g.regional_wind_key == Some(key) {
                    g.regional_wind_key = None;
                }
            }
        });
    }
}

/// On-demand zoom-in live METAR station discovery via Aviation Weather Center bounding box
/// (`/api/data/metar?bbox=...`, FREE, zero API key, zero Open-Meteo quota!).
/// Populates dozens to hundreds of real ground-truth airport weather stations as you scroll in!
pub fn request_bbox_metars(state: SharedTelemetry, lat_deg: f64, lon_deg: f64, alt_km: f64) {
    if alt_km > 3_500.0 {
        return;
    }
    let tier: u8 = if alt_km < 900.0 { 2 } else { 1 };
    let scale = if tier == 2 { 0.5 } else { 0.2 };
    let key = (
        (lat_deg * scale).round() as i32,
        (lon_deg * scale).round() as i32,
        tier,
    );
    let active_relay = {
        let Ok(mut g) = state.lock() else { return };
        // Bulk global METAR cache already contains ~5,500+ stations worldwide; skip redundant bbox calls!
        if g.weather_stations.len() >= 1_200 {
            return;
        }
        if g.metar_bbox_key == Some(key) {
            return;
        }
        g.metar_bbox_key = Some(key);
        g.active_relay_url.clone()
    };

    let half_lat = (alt_km / 240.0).clamp(1.6, 12.0);
    let cos_c = lat_deg.to_radians().cos().abs().max(0.25);
    let half_lon = ((half_lat * 1.45) / cos_c).clamp(2.0, 20.0);
    let url = weather::avwx_metar_bbox_url_with_relay(
        lat_deg - half_lat,
        lon_deg - half_lon,
        lat_deg + half_lat,
        lon_deg + half_lon,
        active_relay.as_deref(),
    );

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            let mut ok = false;
            if let Ok(resp) = client
                .get(&url)
                .header("Accept", "application/json")
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.text().await {
                        let incoming = weather::parse_avwx_metars(&body);
                        if !incoming.is_empty() {
                            ok = true;
                            if let Ok(mut g) = state.lock() {
                                let mut by_id: HashMap<String, WeatherStation> = g
                                    .weather_stations
                                    .drain(..)
                                    .map(|s| (s.icao_id.clone(), s))
                                    .collect();
                                for st in incoming {
                                    by_id.insert(st.icao_id.clone(), st);
                                }
                                let mut merged: Vec<WeatherStation> =
                                    by_id.into_values().collect();
                                if merged.len() > 6_500 {
                                    merged.sort_by(|a, b| b.obs_utc.cmp(&a.obs_utc));
                                    merged.truncate(6_500);
                                }
                                g.weather_stations = merged;
                                g.weather_stations_meta.mark_live("AVWX-METAR+BBOX");
                            }
                        }
                    }
                }
            }
            if !ok {
                if let Ok(mut g) = state.lock() {
                    if g.metar_bbox_key == Some(key) {
                        g.metar_bbox_key = None;
                    }
                }
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = (url, state, key);
    }
}

/// On-demand camera-centered live ADS-B query (250 NM radius) when zoomed into ANY region on Earth
/// (Scotland, Norway, Sweden, Highlands, Tokyo, etc.) using `opendata.adsb.fi` with `adsb.lol` fallback.
/// Deduplicated per 2° cell with a 25-second refresh TTL so scrolling & panning never hammers upstreams.
pub fn request_viewport_aircraft(
    state: SharedTelemetry,
    lat_deg: f64,
    lon_deg: f64,
    alt_km: f64,
    relay_url: Option<String>,
) {
    if alt_km > 3_800.0 {
        return;
    }
    let key = (
        (lat_deg * 0.5).round() as i32,
        (lon_deg * 0.5).round() as i32,
    );
    let now_utc = Utc::now();
    // Tighter radius & faster refresh when zoomed into airports/cockpit/chase view (< 80 km)!
    #[allow(unused_variables)]
    let dist_nm: u32 = if alt_km < 80.0 { 80 } else { 250 };
    let ttl_secs = if alt_km < 80.0 {
        if relay_url.is_some() { 6 } else { 8 }
    } else {
        20
    };
    {
        let Ok(mut g) = state.lock() else { return };
        if g.viewport_aircraft_key == Some(key)
            && g.viewport_aircraft_ts
                .is_some_and(|ts| (now_utc - ts).num_seconds() < ttl_secs)
        {
            return;
        }
        g.viewport_aircraft_key = Some(key);
        g.viewport_aircraft_ts = Some(now_utc);
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            let mut parsed: Vec<Aircraft> = Vec::new();
            let mut src_tag = "RELAY";

            // When self-hosted relay is active, ALWAYS query relay's multi-source cached `/api/aircraft/point`
            // first so the client never directly hammers upstream ADS-B APIs!
            if let Some(ref rbase) = relay_url {
                let relay_pt = aircraft::adsblol_point_url(lat_deg, lon_deg, dist_nm, Some(rbase));
                if let Ok(resp) = client
                    .get(&relay_pt)
                    .timeout(std::time::Duration::from_secs(7))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            if let Some((_, list)) = aircraft::parse_relay_global_aircraft(&body) {
                                parsed = list;
                            } else {
                                parsed = aircraft::parse_adsblol_v2(&body, "TERRA-RELAY");
                            }
                            src_tag = "RELAY";
                        }
                    }
                }
            }

            if parsed.is_empty() && relay_url.is_none() {
                // Aggregate two complementary community networks in parallel (airplanes.live + adsb.fi v3)
                // with adsb.one fallback for maximum airport & regional accuracy!
                let al_url = aircraft::airplanes_live_point_url(lat_deg, lon_deg, dist_nm);
                let fi_url = aircraft::adsbfi_point_url(lat_deg, lon_deg, dist_nm);
                let (al_res, fi_res) = tokio::join!(
                    client.get(&al_url).timeout(std::time::Duration::from_secs(6)).send(),
                    client.get(&fi_url).timeout(std::time::Duration::from_secs(6)).send(),
                );
                let mut got_al = false;
                let mut got_fi = false;
                if let Ok(resp) = al_res {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let list = aircraft::parse_adsblol_v2(&body, "AIRPLANES.LIVE");
                            if !list.is_empty() {
                                got_al = true;
                                parsed.extend(list);
                            }
                        }
                    }
                }
                if let Ok(resp) = fi_res {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let list = aircraft::parse_adsblol_v2(&body, "ADSB.FI");
                            if !list.is_empty() {
                                got_fi = true;
                                parsed.extend(list);
                            }
                        }
                    }
                }
                src_tag = match (got_al, got_fi) {
                    (true, true) => "AIRPLANES.LIVE+ADSB.FI",
                    (true, false) => "AIRPLANES.LIVE",
                    (false, true) => "ADSB.FI",
                    (false, false) => "ADSB.ONE",
                };
                if parsed.is_empty() {
                    let one_url = aircraft::adsbone_point_url(lat_deg, lon_deg, dist_nm);
                    if let Ok(resp) = client
                        .get(&one_url)
                        .timeout(std::time::Duration::from_secs(6))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                parsed = aircraft::parse_adsblol_v2(&body, "ADSB.ONE");
                            }
                        }
                    }
                }
            }
            if !parsed.is_empty() {
                if let Ok(mut g) = state.lock() {
                    let mut by_id: HashMap<String, Aircraft> = g
                        .aircraft
                        .drain(..)
                        .map(|a| (a.icao24.clone(), a))
                        .collect();
                    for ac in parsed {
                        aircraft::merge_aircraft_into(&mut by_id, ac);
                    }
                    g.aircraft = by_id.into_values().collect();
                    g.air_meta.mark_live(format!("{src_tag}+VIEWPORT"));
                }
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = (lat_deg, lon_deg, relay_url);
    }
}

/// RAII cleanup guard ensuring every claimed in-flight vector tile key is ALWAYS released on drop
/// (even on cancellation/timeout/early exit), so no tile can ever get stuck permanently in-flight.
#[cfg(not(target_arch = "wasm32"))]
struct InflightTileGuard {
    state: SharedTelemetry,
    remaining: HashSet<(u32, u32, u32)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl InflightTileGuard {
    fn new(state: SharedTelemetry, keys: impl IntoIterator<Item = (u32, u32, u32)>) -> Self {
        Self {
            state,
            remaining: keys.into_iter().collect(),
        }
    }

    fn mark_done(&mut self, tk: (u32, u32, u32)) {
        self.remaining.remove(&tk);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for InflightTileGuard {
    fn drop(&mut self) {
        if !self.remaining.is_empty() {
            if let Ok(mut g) = self.state.lock() {
                for tk in self.remaining.drain() {
                    g.vector_tiles_inflight.remove(&tk);
                }
            }
        }
    }
}

/// Publishes a freshly composed `VectorMapScene` OFF-LOCK so the render thread never stalls!
#[cfg(not(target_arch = "wasm32"))]
fn publish_vector_scene_offlock(
    state: &SharedTelemetry,
    visible: &[(u32, u32, u32)],
    my_gen: u64,
) {
    let target_zoom = visible.first().map(|k| k.0).unwrap_or(0);
    let tiles = {
        let Ok(mut g) = state.lock() else { return };
        if g.vector_scene_gen != my_gen {
            return;
        }
        let (snap, _) = g.vector_tile_cache.snapshot_for_viewport(visible);
        snap
    };
    if tiles.is_empty() {
        return;
    }
    // Pure O(N) zero-sort bucket merge completely outside the TelemetryState mutex!
    let scene = vector_tiles::compose_vector_scene_from_tiles(&tiles, target_zoom, 0);
    if !scene.valid {
        return;
    }
    if let Ok(mut g) = state.lock() {
        if g.vector_scene_gen == my_gen {
            let mut s = scene;
            s.version = g.vector_scene.version.wrapping_add(1);
            g.vector_scene = s;
        }
    }
}

/// On-demand Native GPU Vector Map (MVT `.pbf` / self-hosted PMTiles) high-concurrency viewport loader
/// with true 640-tile RAM LRU, 512 MiB bounded gzipped SSD cache, seamless parent/child zoom fallback,
/// in-flight deduplication, parallel CPU decoding (`spawn_blocking`), and predictive ring/zoom preloading!
pub fn request_vector_map_tiles(
    state: SharedTelemetry,
    lat_deg: f64,
    lon_deg: f64,
    alt_km: f64,
    aspect: f64,
    pan_dlat: f64,
    pan_dlon: f64,
    relay_url: Option<String>,
) {
    if alt_km > 1_450.0 {
        return;
    }
    let visible = vector_tiles::visible_vector_tiles(lat_deg, lon_deg, alt_km, aspect);
    let Some(&(z, cx, cy)) = visible.first() else {
        return;
    };
    let key = (z, cx as i32, cy as i32, visible.len() as u16);

    let (
        init_tiles,
        missing_visible,
        missing_preload,
        my_gen,
        cached_template,
    ) = {
        let Ok(mut g) = state.lock() else { return };
        if g.vector_scene_key == Some(key) {
            return;
        }
        g.vector_scene_key = Some(key);
        g.vector_scene_gen = g.vector_scene_gen.wrapping_add(1);
        let vgen = g.vector_scene_gen;

        let (snap, exact_hits) = g.vector_tile_cache.snapshot_for_viewport(&visible);
        g.vector_tile_cache.ram_hits = g.vector_tile_cache.ram_hits.saturating_add(exact_hits as u64);

        let mut miss_vis = Vec::new();
        for &tk in &visible {
            if !g.vector_tile_cache.contains_key(&tk) && g.vector_tiles_inflight.insert(tk) {
                miss_vis.push(tk);
            }
        }

        let preload = vector_tiles::preload_vector_tiles(
            &visible, lat_deg, lon_deg, alt_km, aspect, pan_dlat, pan_dlon,
        );
        let mut miss_pre = Vec::new();
        for tk in preload {
            if !g.vector_tile_cache.contains_key(&tk) && g.vector_tiles_inflight.insert(tk) {
                miss_pre.push(tk);
            }
        }
        (
            snap,
            miss_vis,
            miss_pre,
            vgen,
            g.openfreemap_tile_template.clone(),
        )
    };

    // Instant off-lock scene publish from RAM hits + seamless parent/child zoom fallbacks (0 ms flash!)
    if !init_tiles.is_empty() {
        let scene = vector_tiles::compose_vector_scene_from_tiles(&init_tiles, z, 0);
        if scene.valid {
            if let Ok(mut g) = state.lock() {
                if g.vector_scene_gen == my_gen {
                    let mut s = scene;
                    s.version = g.vector_scene.version.wrapping_add(1);
                    g.vector_scene = s;
                }
            }
        }
    }

    if missing_visible.is_empty() && missing_preload.is_empty() {
        return;
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            use futures_util::stream::{self, StreamExt};

            let mut inflight_guard = InflightTileGuard::new(
                state.clone(),
                missing_visible
                    .iter()
                    .copied()
                    .chain(missing_preload.iter().copied()),
            );

            let client = shared_http_client();
            let ab_source = std::env::var("TERRA_TILE_SOURCE")
                .ok()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let use_disk = ab_source.is_none();

            // ------------------------------------------------------------------
            // STAGE 1: Parallel local SSD `.pbf` read + parallel MVT decode!
            // ------------------------------------------------------------------
            let mut to_fetch_visible: Vec<(u32, u32, u32)> = Vec::new();
            if !missing_visible.is_empty() {
                if use_disk {
                    let disk_results: Vec<((u32, u32, u32), Option<Arc<vector_tiles::DecodedVectorTile>>)> =
                        stream::iter(missing_visible.into_iter().map(|tk| async move {
                            let dec = tokio::task::spawn_blocking(move || {
                                let pbf = vector_tiles::load_disk_vtile(tk.0, tk.1, tk.2)?;
                                vector_tiles::decode_mvt_tile(tk.0, tk.1, tk.2, &pbf).map(Arc::new)
                            })
                            .await
                            .ok()
                            .flatten();
                            (tk, dec)
                        }))
                        .buffer_unordered(16)
                        .collect()
                        .await;

                    let mut disk_hits = 0usize;
                    if let Ok(mut g) = state.lock() {
                        for (tk, dec_opt) in disk_results {
                            if let Some(dec) = dec_opt {
                                g.vector_tile_cache.insert(tk, dec);
                                g.vector_tiles_inflight.remove(&tk);
                                inflight_guard.mark_done(tk);
                                disk_hits += 1;
                            } else {
                                to_fetch_visible.push(tk);
                            }
                        }
                        g.vector_tile_cache.disk_hits =
                            g.vector_tile_cache.disk_hits.saturating_add(disk_hits as u64);
                    }
                    if disk_hits > 0 {
                        publish_vector_scene_offlock(&state, &visible, my_gen);
                    }
                } else {
                    to_fetch_visible = missing_visible;
                }
            }

            // Resolve tile URL template once if we have any network fetches (visible or preload)
            let tile_template = if let Some(ref relay) = relay_url {
                let q = match ab_source.as_deref() {
                    Some(src) => format!("?source={src}"),
                    None => String::new(),
                };
                format!(
                    "{}/api/tiles/{{z}}/{{x}}/{{y}}.pbf{q}",
                    relay.trim_end_matches('/')
                )
            } else if let Some(tmpl) = cached_template {
                tmpl
            } else {
                let mut resolved: Option<String> = None;
                if let Ok(resp) = client
                    .get("https://tiles.openfreemap.org/planet")
                    .timeout(std::time::Duration::from_secs(6))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(val) = resp.json::<serde_json::Value>().await {
                            if let Some(u) = val
                                .get("tiles")
                                .and_then(|v| v.as_array())
                                .and_then(|a| a.first())
                                .and_then(|v| v.as_str())
                            {
                                resolved = Some(u.to_string());
                            }
                        }
                    }
                }
                if let Some(tmpl) = resolved {
                    if let Ok(mut g) = state.lock() {
                        g.openfreemap_tile_template = Some(tmpl.clone());
                    }
                    tmpl
                } else {
                    if let Ok(mut g) = state.lock() {
                        for tk in &to_fetch_visible {
                            g.vector_tiles_inflight.remove(tk);
                        }
                        for tk in &missing_preload {
                            g.vector_tiles_inflight.remove(tk);
                        }
                    }
                    return;
                }
            };

            let vis_concurrency = if relay_url.is_some() { 24 } else { 10 };
            let pre_concurrency = if relay_url.is_some() { 10 } else { 4 };

            // ------------------------------------------------------------------
            // STAGE 2: High-concurrency visible tile streaming (`buffer_unordered`)
            // + parallel `spawn_blocking` MVT decode + progressive off-lock publish!
            // ------------------------------------------------------------------
            if !to_fetch_visible.is_empty() {
                let mut stream_vis = stream::iter(to_fetch_visible.into_iter().map(|tk| {
                    let tmpl = tile_template.clone();
                    async move {
                        let (tz, tx, ty) = tk;
                        let url = tmpl
                            .replace("{z}", &tz.to_string())
                            .replace("{x}", &tx.to_string())
                            .replace("{y}", &ty.to_string());
                        let Ok(resp) = client
                            .get(&url)
                            .timeout(std::time::Duration::from_secs(7))
                            .send()
                            .await
                        else {
                            return (tk, None);
                        };
                        let code = resp.status().as_u16();
                        if code == 204 {
                            // Empty ocean tile: cache an empty decoded tile so we never re-fetch!
                            let dec = tokio::task::spawn_blocking(move || {
                                if use_disk {
                                    vector_tiles::save_disk_vtile(tz, tx, ty, b"");
                                }
                                vector_tiles::decode_mvt_tile(tz, tx, ty, b"").map(Arc::new)
                            })
                            .await
                            .ok()
                            .flatten();
                            return (tk, dec);
                        }
                        if !resp.status().is_success() {
                            return (tk, None);
                        }
                        let Ok(bytes) = resp.bytes().await else {
                            return (tk, None);
                        };
                        let dec = tokio::task::spawn_blocking(move || {
                            let decoded = vector_tiles::decode_mvt_tile(tz, tx, ty, &bytes)?;
                            if use_disk {
                                vector_tiles::save_disk_vtile(tz, tx, ty, &bytes);
                            }
                            Some(Arc::new(decoded))
                        })
                        .await
                        .ok()
                        .flatten();
                        (tk, dec)
                    }
                }))
                .buffer_unordered(vis_concurrency);

                let mut pending_publish = 0usize;
                let mut last_pub = std::time::Instant::now();
                while let Some((tk, dec_opt)) = stream_vis.next().await {
                    let mut still_current = true;
                    if let Ok(mut g) = state.lock() {
                        g.vector_tiles_inflight.remove(&tk);
                        inflight_guard.mark_done(tk);
                        if let Some(dec) = dec_opt {
                            // ALWAYS keep finished tiles in RAM LRU even if user already panned!
                            g.vector_tile_cache.insert(tk, dec);
                            g.vector_tile_cache.net_fetches =
                                g.vector_tile_cache.net_fetches.saturating_add(1);
                            pending_publish += 1;
                        }
                        still_current = g.vector_scene_gen == my_gen;
                    }
                    if !still_current {
                        // Yield immediately to the newer camera position (guard drops remaining inflight keys!)
                        return;
                    }
                    if pending_publish >= 5 || (pending_publish > 0 && last_pub.elapsed() >= std::time::Duration::from_millis(35)) {
                        publish_vector_scene_offlock(&state, &visible, my_gen);
                        pending_publish = 0;
                        last_pub = std::time::Instant::now();
                    }
                }
                if pending_publish > 0 {
                    publish_vector_scene_offlock(&state, &visible, my_gen);
                }
            }

            // ------------------------------------------------------------------
            // STAGE 3: Predictive Background Preload Wave (Perimeter Ring + z-1 + z+1)
            // Runs ONLY after visible tiles complete & yields immediately if user moves!
            // ------------------------------------------------------------------
            if missing_preload.is_empty() {
                return;
            }
            if let Ok(g) = state.lock() {
                if g.vector_scene_gen != my_gen {
                    return;
                }
            }

            let mut stream_pre = stream::iter(missing_preload.into_iter().map(|tk| {
                let tmpl = tile_template.clone();
                async move {
                    let (tz, tx, ty) = tk;
                    if use_disk {
                        let disk_dec = tokio::task::spawn_blocking(move || {
                            let pbf = vector_tiles::load_disk_vtile(tz, tx, ty)?;
                            vector_tiles::decode_mvt_tile(tz, tx, ty, &pbf).map(Arc::new)
                        })
                        .await
                        .ok()
                        .flatten();
                        if disk_dec.is_some() {
                            return (tk, disk_dec, true);
                        }
                    }

                    let url = tmpl
                        .replace("{z}", &tz.to_string())
                        .replace("{x}", &tx.to_string())
                        .replace("{y}", &ty.to_string());
                    let Ok(resp) = client
                        .get(&url)
                        .timeout(std::time::Duration::from_secs(7))
                        .send()
                        .await
                    else {
                        return (tk, None, false);
                    };
                    let code = resp.status().as_u16();
                    if code == 204 {
                        let dec = tokio::task::spawn_blocking(move || {
                            if use_disk {
                                vector_tiles::save_disk_vtile(tz, tx, ty, b"");
                            }
                            vector_tiles::decode_mvt_tile(tz, tx, ty, b"").map(Arc::new)
                        })
                        .await
                        .ok()
                        .flatten();
                        return (tk, dec, false);
                    }
                    if !resp.status().is_success() {
                        return (tk, None, false);
                    }
                    let Ok(bytes) = resp.bytes().await else {
                        return (tk, None, false);
                    };
                    let dec = tokio::task::spawn_blocking(move || {
                        let decoded = vector_tiles::decode_mvt_tile(tz, tx, ty, &bytes)?;
                        if use_disk {
                            vector_tiles::save_disk_vtile(tz, tx, ty, &bytes);
                        }
                        Some(Arc::new(decoded))
                    })
                    .await
                    .ok()
                    .flatten();
                    (tk, dec, false)
                }
            }))
            .buffer_unordered(pre_concurrency);

            while let Some((tk, dec_opt, from_disk)) = stream_pre.next().await {
                let still_current = if let Ok(mut g) = state.lock() {
                    g.vector_tiles_inflight.remove(&tk);
                    inflight_guard.mark_done(tk);
                    if let Some(dec) = dec_opt {
                        g.vector_tile_cache.insert(tk, dec);
                        g.vector_tile_cache.preloads_stored =
                            g.vector_tile_cache.preloads_stored.saturating_add(1);
                        if from_disk {
                            g.vector_tile_cache.disk_hits =
                                g.vector_tile_cache.disk_hits.saturating_add(1);
                        } else {
                            g.vector_tile_cache.net_fetches =
                                g.vector_tile_cache.net_fetches.saturating_add(1);
                        }
                    }
                    g.vector_scene_gen == my_gen
                } else {
                    false
                };
                if !still_current {
                    return;
                }
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = (missing_visible, missing_preload, my_gen, cached_template, relay_url);
    }
}

/// On-demand pixel-perfect Web Mercator 5x5 (1280x1280) street/road slippy-tile loader (z=8..16).
/// Serves instantly from RAM & local disk tile cache (`%LOCALAPPDATA%/terra-mctl/tiles/`) and fetches
/// missing tiles politely (max 4 concurrent) from OpenStreetMap with Esri World Street fallback.
pub fn request_street_tiles(state: SharedTelemetry, lat_deg: f64, lon_deg: f64, alt_km: f64) {
    if alt_km > 1_400.0 {
        return;
    }
    let z = streets::select_street_zoom(alt_km);
    let (x0, y0) = streets::centered_tile_origin(lat_deg, lon_deg, z);
    let key = (z, x0, y0);

    let (missing, my_gen) = {
        let Ok(mut g) = state.lock() else { return };
        if g.street_patch_key == Some(key) {
            return;
        }
        g.street_patch_key = Some(key);
        g.street_patch_gen = g.street_patch_gen.wrapping_add(1);
        let sgen = g.street_patch_gen;

        let mut miss = Vec::new();
        for dy in 0..streets::STREET_GRID_N {
            for dx in 0..streets::STREET_GRID_N {
                let tk = (z, x0 + dx as u32, y0 + dy as u32);
                if !g.street_tile_cache.contains_key(&tk) {
                    miss.push(tk);
                }
            }
        }

        // Compose immediately if any tiles for this grid are already in RAM cache!
        if miss.len() < streets::STREET_GRID_N * streets::STREET_GRID_N {
            let next_ver = g.street_patch.version.wrapping_add(1);
            let patch = streets::compose_street_patch(z, x0, y0, &g.street_tile_cache, next_ver);
            if patch.valid {
                g.street_patch = patch;
            }
        }
        (miss, sgen)
    };

    if missing.is_empty() {
        return;
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            let mut from_disk: Vec<((u32, u32, u32), Vec<u8>)> = Vec::new();
            let mut to_fetch: Vec<(u32, u32, u32)> = Vec::new();

            // 1. Check fast 14-day local disk cache first (zero network latency!)
            for tk in missing {
                if let Some(rgba) = streets::load_disk_tile(tk.0, tk.1, tk.2, 14 * 86_400) {
                    from_disk.push((tk, rgba));
                } else {
                    to_fetch.push(tk);
                }
            }

            if !from_disk.is_empty() {
                if let Ok(mut g) = state.lock() {
                    if g.street_tile_cache.len() > 300 {
                        g.street_tile_cache.clear();
                    }
                    for (tk, rgba) in from_disk {
                        g.street_tile_cache.insert(tk, rgba);
                    }
                    if g.street_patch_gen == my_gen {
                        let next_ver = g.street_patch.version.wrapping_add(1);
                        let patch = streets::compose_street_patch(
                            z,
                            x0,
                            y0,
                            &g.street_tile_cache,
                            next_ver,
                        );
                        if patch.valid {
                            g.street_patch = patch;
                        }
                    }
                }
            }

            if to_fetch.is_empty() {
                return;
            }

            // Sort tiles center-outward so the focal street loads first!
            let cx = x0 as f64 + (streets::STREET_GRID_N as f64 * 0.5);
            let cy = y0 as f64 + (streets::STREET_GRID_N as f64 * 0.5);
            to_fetch.sort_by(|a, b| {
                let da = (a.1 as f64 - cx).powi(2) + (a.2 as f64 - cy).powi(2);
                let db = (b.1 as f64 - cx).powi(2) + (b.2 as f64 - cy).powi(2);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            });

            // 2. Fetch missing tiles in polite batches of 5 (center tiles first)
            for chunk in to_fetch.chunks(5) {
                // Abort cleanly if user already panned to a newer patch
                if let Ok(g) = state.lock() {
                    if g.street_patch_gen != my_gen {
                        return;
                    }
                }
                let futs = chunk.iter().copied().map(|(tz, tx, ty)| {
                    async move {
                        let primary = streets::osm_tile_url(tz, tx, ty);
                        let mut bytes_opt = match client
                            .get(&primary)
                            .timeout(std::time::Duration::from_secs(6))
                            .send()
                            .await
                        {
                            Ok(r) if r.status().is_success() => r.bytes().await.ok(),
                            _ => None,
                        };
                        if bytes_opt.is_none() {
                            let fallback = streets::esri_street_tile_url(tz, tx, ty);
                            bytes_opt = match client
                                .get(&fallback)
                                .timeout(std::time::Duration::from_secs(6))
                                .send()
                                .await
                            {
                                Ok(r) if r.status().is_success() => r.bytes().await.ok(),
                                _ => None,
                            };
                        }
                        if let Some(bytes) = bytes_opt {
                            if let Some(rgba) = streets::decode_tile_rgba256(&bytes) {
                                streets::save_disk_tile(tz, tx, ty, &bytes);
                                return Some(((tz, tx, ty), rgba));
                            }
                        }
                        None
                    }
                });
                let fetched = futures_util::future::join_all(futs).await;
                let mut any_new = false;
                if let Ok(mut g) = state.lock() {
                    if g.street_tile_cache.len() > 320 {
                        g.street_tile_cache.clear();
                    }
                    for item in fetched.into_iter().flatten() {
                        g.street_tile_cache.insert(item.0, item.1);
                        any_new = true;
                    }
                    if any_new && g.street_patch_gen == my_gen {
                        let next_ver = g.street_patch.version.wrapping_add(1);
                        let patch = streets::compose_street_patch(
                            z,
                            x0,
                            y0,
                            &g.street_tile_cache,
                            next_ver,
                        );
                        if patch.valid {
                            g.street_patch = patch;
                        }
                    }
                }
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = (missing, my_gen, z, x0, y0);
    }
}

/// Resolves exact street/landmark address metadata for a breaking news item via Photon search.
/// IMPORTANT: NEVER teleports a clicked pin across the map or collapses spread-out country/maritime
/// pins onto a shared centroid! Only enriches `street_address` (and only refines coordinates if a
/// verified Street/Landmark match exists within 80 km without colliding with another pin).
pub fn request_news_street_geocode(state: SharedTelemetry, news_id: String) {
    let (query, bias_lat, bias_lon, active_relay) = {
        let Ok(mut g) = state.lock() else { return };
        let r_opt = g.active_relay_url.clone();
        let Some(item) = g.news_items.iter_mut().find(|n| n.id == news_id) else {
            return;
        };
        if item.geocode_attempted {
            return;
        }
        item.geocode_attempted = true;
        // Never land-geocode maritime/subsea cable pins (would drag Baltic Sea / Red Sea pins onto random shores!)
        if events::is_maritime_region(&item.region_label) || item.source == "SUBTEL-CABLE" {
            return;
        }
        let q = events::extract_specific_location_query(&item.title, &item.summary, &item.region_label);
        // If no specific street/landmark phrase was found (query is just the generic country/region),
        // skip Photon so we never collapse spaced-out pins onto one country centroid!
        if q.eq_ignore_ascii_case(&item.region_label) {
            return;
        }
        (q, item.lat_deg, item.lon_deg, r_opt)
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            let url = if let Some(ref base) = active_relay {
                format!(
                    "{}/api/geo/search?q={}&lat={bias_lat:.2}&lon={bias_lon:.2}",
                    base.trim_end_matches('/'),
                    percent_encode_param(&query)
                )
            } else {
                events::photon_search_url(&query, Some(bias_lat), Some(bias_lon))
            };
            if let Ok(resp) = client
                .get(&url)
                .timeout(std::time::Duration::from_secs(6))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.text().await {
                        if let Some((la, lo, addr, prec)) = events::parse_photon_search_pin(&body) {
                            if matches!(
                                prec,
                                events::LocationPrecision::Street | events::LocationPrecision::Landmark
                            ) {
                                if let Ok(mut g) = state.lock() {
                                    // Keep map pin stable (no surprise teleporting); only store the resolved address!
                                    let _ = (la, lo);
                                    if let Some(item) = g.news_items.iter_mut().find(|n| n.id == news_id) {
                                        item.street_address = Some(addr);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = (query, bias_lat, bias_lon, active_relay);
    }
}

/// Fetches TimescaleDB recorded keys + selected series from `terra-relay` `/api/history/*`
/// to power the `[F9]` Historical Analytics & Graphs drawer on both Desktop & WASM.
pub fn request_history_series(state: SharedTelemetry, relay_override: Option<String>) {
    let (relay_base, selected_key, range_hours) = {
        let Ok(mut g) = state.lock() else { return };
        let Some(rb) = relay_override
            .filter(|s| !s.trim().is_empty())
            .or_else(|| g.active_relay_url.clone())
        else {
            g.wave2.history.dirty = false;
            g.wave2.history.last_error = Some("No terra-relay URL configured".into());
            return;
        };
        if g.wave2.history.loading {
            return;
        }
        g.wave2.history.loading = true;
        g.wave2.history.dirty = false;
        g.wave2.history.last_error = None;
        (
            rb.trim_end_matches('/').to_string(),
            g.wave2.history.selected_key.clone(),
            g.wave2.history.range_hours,
        )
    };

    let keys_url = format!("{relay_base}/api/history/keys");
    let series_url = format!(
        "{relay_base}/api/history/series?key={}&hours={range_hours}",
        percent_encode_param(&selected_key)
    );

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            let mut avail: Vec<wave2_state::HistoryKeyInfo> = Vec::new();
            if let Ok(r) = client.get(&keys_url).timeout(std::time::Duration::from_secs(8)).send().await {
                if r.status().is_success() {
                    if let Ok(val) = r.json::<serde_json::Value>().await {
                        if let Some(arr) = val.get("keys").and_then(|v| v.as_array()) {
                            for item in arr {
                                if let Ok(k) = serde_json::from_value::<wave2_state::HistoryKeyInfo>(item.clone()) {
                                    avail.push(k);
                                }
                            }
                        }
                    }
                }
            }
            let mut pts: Vec<(i64, f64, f64, f64)> = Vec::new();
            let mut res_str = "raw".to_string();
            let mut err_msg: Option<String> = None;
            match client.get(&series_url).timeout(std::time::Duration::from_secs(8)).send().await {
                Ok(r) if r.status().is_success() => {
                    if let Ok(val) = r.json::<serde_json::Value>().await {
                        if let Some(rs) = val.get("resolution").and_then(|v| v.as_str()) {
                            res_str = rs.to_string();
                        }
                        if let Some(arr) = val.get("points").and_then(|v| v.as_array()) {
                            for p in arr {
                                if let Some(a) = p.as_array() {
                                    if a.len() >= 4 {
                                        if let (Some(ts), Some(avg), Some(mn), Some(mx)) = (
                                            a[0].as_i64(),
                                            a[1].as_f64(),
                                            a[2].as_f64(),
                                            a[3].as_f64(),
                                        ) {
                                            pts.push((ts, avg, mn, mx));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Ok(r) => err_msg = Some(format!("History API HTTP {}", r.status().as_u16())),
                Err(e) => err_msg = Some(format!("History fetch error: {e}")),
            }
            if let Ok(mut g) = state.lock() {
                if !avail.is_empty() {
                    if !avail.iter().any(|k| k.key == g.wave2.history.selected_key) {
                        g.wave2.history.selected_key = avail[0].key.clone();
                        g.wave2.history.dirty = true;
                    }
                    g.wave2.history.available_keys = avail;
                }
                g.wave2.history.points = pts;
                g.wave2.history.resolution = res_str;
                g.wave2.history.last_error = err_msg;
                g.wave2.history.loading = false;
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let mut avail = Vec::new();
            if let Ok(txt) = wasm_fetch_text(&keys_url, &[]).await {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                    if let Some(arr) = val.get("keys").and_then(|v| v.as_array()) {
                        for item in arr {
                            if let Ok(k) = serde_json::from_value::<wave2_state::HistoryKeyInfo>(item.clone()) {
                                avail.push(k);
                            }
                        }
                    }
                }
            }
            let mut pts = Vec::new();
            if let Ok(txt) = wasm_fetch_text(&series_url, &[]).await {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                    if let Some(arr) = val.get("points").and_then(|v| v.as_array()) {
                        for p in arr {
                            if let Some(a) = p.as_array() {
                                if a.len() >= 4 {
                                    if let (Some(ts), Some(avg), Some(mn), Some(mx)) =
                                        (a[0].as_i64(), a[1].as_f64(), a[2].as_f64(), a[3].as_f64())
                                    {
                                        pts.push((ts, avg, mn, mx));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Ok(mut g) = state.lock() {
                if !avail.is_empty() {
                    g.wave2.history.available_keys = avail;
                }
                g.wave2.history.points = pts;
                g.wave2.history.loading = false;
            }
        });
    }
}

/// Fetches and parses the full editorial text of a news article natively in Rust
/// (via `terra-relay` `/api/news/article` cache when configured, or direct HTML fallback),
/// unlocking Full Article Reader on both Native Desktop AND WASM!
pub fn request_news_article_body(state: SharedTelemetry, news_id: String) {
    let (url, active_relay) = {
        let Ok(mut g) = state.lock() else { return };
        let relay = g.active_relay_url.clone();
        let Some(item) = g.news_items.iter_mut().find(|n| n.id == news_id) else {
            return;
        };
        if item.article_body.is_some() || item.article_fetching || item.url.is_empty() {
            return;
        }
        item.article_fetching = true;
        (item.url.clone(), relay)
    };

    let fetch_url = if let Some(ref base) = active_relay {
        format!(
            "{}/api/news/article?url={}",
            base.trim_end_matches('/'),
            percent_encode_param(&url)
        )
    } else {
        url.clone()
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        shared_bg_runtime().spawn(async move {
            let client = shared_http_client();
            let mut extracted = match client
                .get(&fetch_url)
                .header("Accept", "text/html,application/xhtml+xml")
                .timeout(std::time::Duration::from_secs(8))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => resp
                    .text()
                    .await
                    .ok()
                    .and_then(|html| events::extract_article_body_from_html(&html)),
                _ => None,
            };
            // Fallback to direct article URL if relay rejected non-allowlisted domain
            if extracted.is_none() && fetch_url != url {
                if let Ok(resp) = client
                    .get(&url)
                    .header("Accept", "text/html,application/xhtml+xml")
                    .timeout(std::time::Duration::from_secs(8))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        extracted = resp
                            .text()
                            .await
                            .ok()
                            .and_then(|html| events::extract_article_body_from_html(&html));
                    }
                }
            }
            if let Ok(mut g) = state.lock() {
                if let Some(item) = g.news_items.iter_mut().find(|n| n.id == news_id) {
                    item.article_fetching = false;
                    if let Some(body) = extracted {
                        item.article_body = Some(body);
                    }
                }
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let extracted = if active_relay.is_some() {
                wasm_fetch_text(&fetch_url, &[])
                    .await
                    .ok()
                    .and_then(|html| events::extract_article_body_from_html(&html))
            } else {
                None
            };
            if let Ok(mut g) = state.lock() {
                if let Some(item) = g.news_items.iter_mut().find(|n| n.id == news_id) {
                    item.article_fetching = false;
                    if let Some(body) = extracted {
                        item.article_body = Some(body);
                    }
                }
            }
        });
    }
}
