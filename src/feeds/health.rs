//! Honest endpoint health registry, backend status snapshot, and T3 FIX line formatter.
//!
//! Kept behind its own `Arc<RwLock<HealthRegistry>>` so HUD drawing and feed runners never
//! contend on the main `TelemetryState` mutex while reading or recording endpoint health.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EndpointDomain {
    Space,
    Aviation,
    Rail,
    Maritime,
    Ocean,
    Weather,
    Hazards,
    Intel,
    News,
    Tiles,
    Static,
}

impl EndpointDomain {
    pub fn label(self) -> &'static str {
        match self {
            Self::Space => "SPACE",
            Self::Aviation => "AVIATION",
            Self::Rail => "RAIL",
            Self::Maritime => "MARITIME",
            Self::Ocean => "OCEAN",
            Self::Weather => "WEATHER",
            Self::Hazards => "HAZARDS",
            Self::Intel => "INTEL",
            Self::News => "NEWS",
            Self::Tiles => "TILES",
            Self::Static => "STATIC",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EndpointState {
    Sync,
    Ok,
    Stale,
    Down,
    AuthError,
    RateLimited,
    NeedsKey,
    Disabled,
    OnDemand,
    Static,
}

impl EndpointState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sync => "SYNC",
            Self::Ok => "OK",
            Self::Stale => "STALE",
            Self::Down => "DOWN",
            Self::AuthError => "AUTH-ERR",
            Self::RateLimited => "RATE-LIM",
            Self::NeedsKey => "NEEDS-KEY",
            Self::Disabled => "DISABLED",
            Self::OnDemand => "ON-DEMAND",
            Self::Static => "STATIC",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransportKind {
    Relay,
    Direct,
    Local,
    Static,
}

impl TransportKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Relay => "relay",
            Self::Direct => "direct",
            Self::Local => "local",
            Self::Static => "static",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EndpointSpec {
    pub id: &'static str,
    pub domain: EndpointDomain,
    pub label: &'static str,
    pub relay_route: Option<&'static str>,
    pub upstream_host: &'static str,
    pub cadence_s: u64,
    pub stale_after_s: u64,
    pub optional_key: bool,
    pub owner_backend: &'static str,
    pub owner_client: &'static str,
}

#[derive(Debug, Clone)]
pub struct FeedHealth {
    pub last_attempt: Option<DateTime<Utc>>,
    pub last_ok: Option<DateTime<Utc>>,
    pub latency_ms: Option<u32>,
    pub http_code: Option<u16>,
    pub consecutive_failures: u32,
    pub items: usize,
    pub transport: TransportKind,
    pub cache_tag: String,
    pub last_error: Option<String>,
    pub state: EndpointState,
    /// True when the last response was served stale or `last_ok` age exceeds `stale_after_s`.
    pub is_stale: bool,
}

impl Default for FeedHealth {
    fn default() -> Self {
        Self {
            last_attempt: None,
            last_ok: None,
            latency_ms: None,
            http_code: None,
            consecutive_failures: 0,
            items: 0,
            transport: TransportKind::Direct,
            cache_tag: String::new(),
            last_error: None,
            state: EndpointState::Sync,
            is_stale: false,
        }
    }
}

impl FeedHealth {
    /// Returns `true` when this endpoint represents an active operational issue that requires
    /// attention. Excludes `NeedsKey`, `Disabled`, `OnDemand`, `Static`, `Sync`, `Ok`, and
    /// `RateLimited` while still within its freshness window.
    pub fn is_active_issue(&self) -> bool {
        match self.state {
            EndpointState::NeedsKey
            | EndpointState::Disabled
            | EndpointState::OnDemand
            | EndpointState::Static
            | EndpointState::Sync
            | EndpointState::Ok => false,
            EndpointState::RateLimited => self.is_stale || self.last_ok.is_none() && self.consecutive_failures >= 2,
            EndpointState::Stale | EndpointState::Down | EndpointState::AuthError => true,
        }
    }
}

/// Complete static catalog of consumed telemetry endpoints (~42 endpoints across all domains).
pub const ENDPOINT_SPECS: &[EndpointSpec] = &[
    // --- Space (9) ---
    EndpointSpec {
        id: "satellites.gp",
        domain: EndpointDomain::Space,
        label: "Satellites GP/TLE",
        relay_route: Some("/api/satellites/all"),
        upstream_host: "celestrak.org",
        cadence_s: 7200,
        stale_after_s: 21600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/satellites.rs",
    },
    EndpointSpec {
        id: "space.sw_speed",
        domain: EndpointDomain::Space,
        label: "SWPC Solar Wind Speed",
        relay_route: Some("/api/space/solar-wind-speed"),
        upstream_host: "services.swpc.noaa.gov",
        cadence_s: 120,
        stale_after_s: 600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    EndpointSpec {
        id: "space.sw_mag",
        domain: EndpointDomain::Space,
        label: "SWPC Solar Wind Mag",
        relay_route: Some("/api/space/solar-wind-mag"),
        upstream_host: "services.swpc.noaa.gov",
        cadence_s: 120,
        stale_after_s: 600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    EndpointSpec {
        id: "space.xray",
        domain: EndpointDomain::Space,
        label: "GOES X-Ray Flares",
        relay_route: Some("/api/space/xray"),
        upstream_host: "services.swpc.noaa.gov",
        cadence_s: 120,
        stale_after_s: 600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    EndpointSpec {
        id: "space.scales",
        domain: EndpointDomain::Space,
        label: "NOAA R/S/G Scales",
        relay_route: Some("/api/space/scales"),
        upstream_host: "services.swpc.noaa.gov",
        cadence_s: 120,
        stale_after_s: 600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    EndpointSpec {
        id: "space.kp",
        domain: EndpointDomain::Space,
        label: "Planetary Kp Index",
        relay_route: Some("/api/space/kp"),
        upstream_host: "services.swpc.noaa.gov",
        cadence_s: 180,
        stale_after_s: 900,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    EndpointSpec {
        id: "space.aurora",
        domain: EndpointDomain::Space,
        label: "OVATION Aurora Oval",
        relay_route: Some("/api/space/aurora"),
        upstream_host: "services.swpc.noaa.gov",
        cadence_s: 180,
        stale_after_s: 900,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    EndpointSpec {
        id: "space.alerts",
        domain: EndpointDomain::Space,
        label: "SWPC Alerts",
        relay_route: Some("/api/space/alerts"),
        upstream_host: "services.swpc.noaa.gov",
        cadence_s: 180,
        stale_after_s: 900,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    EndpointSpec {
        id: "space.dsn",
        domain: EndpointDomain::Space,
        label: "NASA DSN Now",
        relay_route: Some("/api/space/dsn"),
        upstream_host: "eyes.nasa.gov",
        cadence_s: 30,
        stale_after_s: 300,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    EndpointSpec {
        id: "space.launches",
        domain: EndpointDomain::Space,
        label: "Launch Library 2",
        relay_route: Some("/api/events/launches"),
        upstream_host: "ll.thespacedevs.com",
        cadence_s: 1800,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    EndpointSpec {
        id: "space.neows",
        domain: EndpointDomain::Space,
        label: "NASA NeoWs Asteroids",
        relay_route: Some("/api/intel/neows"),
        upstream_host: "api.nasa.gov",
        cadence_s: 3600,
        stale_after_s: 21600,
        optional_key: true,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/global_intel.rs",
    },
    // --- Aviation (5) ---
    EndpointSpec {
        id: "aviation.global",
        domain: EndpointDomain::Aviation,
        label: "Global ADS-B Collector",
        relay_route: Some("/api/aircraft/global"),
        upstream_host: "api.adsb.lol",
        cadence_s: 20,
        stale_after_s: 180,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/aircraft.rs",
    },
    EndpointSpec {
        id: "aviation.opensky",
        domain: EndpointDomain::Aviation,
        label: "OpenSky Network",
        relay_route: Some("/api/aircraft/opensky"),
        upstream_host: "opensky-network.org",
        cadence_s: 45,
        stale_after_s: 300,
        optional_key: true,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/aircraft.rs",
    },
    EndpointSpec {
        id: "aviation.point",
        domain: EndpointDomain::Aviation,
        label: "Viewport ADS-B Point",
        relay_route: Some("/api/aircraft/point"),
        upstream_host: "api.airplanes.live",
        cadence_s: 15,
        stale_after_s: 120,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/aircraft.rs",
    },
    EndpointSpec {
        id: "aviation.enrich",
        domain: EndpointDomain::Aviation,
        label: "Airframe & Route Enrich",
        relay_route: Some("/api/aircraft/enrich"),
        upstream_host: "api.adsb.lol",
        cadence_s: 0,
        stale_after_s: 86400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/aircraft.rs",
    },
    EndpointSpec {
        id: "aviation.photo",
        domain: EndpointDomain::Aviation,
        label: "Planespotters Photo",
        relay_route: Some("/api/aviation/photo/{hex}"),
        upstream_host: "api.planespotters.net",
        cadence_s: 0,
        stale_after_s: 604800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/aircraft.rs",
    },
    // --- Maritime (3) ---
    EndpointSpec {
        id: "maritime.global",
        domain: EndpointDomain::Maritime,
        label: "Global AIS Ships",
        relay_route: Some("/api/ships/global"),
        upstream_host: "meri.digitraffic.fi",
        cadence_s: 60,
        stale_after_s: 360,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/ships.rs",
    },
    EndpointSpec {
        id: "maritime.openwaters",
        domain: EndpointDomain::Maritime,
        label: "Open Waters AIS WS",
        relay_route: None,
        upstream_host: "stream.aisstream.io",
        cadence_s: 60,
        stale_after_s: 600,
        optional_key: true,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/ships.rs",
    },
    EndpointSpec {
        id: "maritime.aisstream",
        domain: EndpointDomain::Maritime,
        label: "AISStream.io WS",
        relay_route: None,
        upstream_host: "stream.aisstream.io",
        cadence_s: 60,
        stale_after_s: 600,
        optional_key: true,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/ships.rs",
    },
    // --- Ocean (3) ---
    EndpointSpec {
        id: "ocean.ndbc",
        domain: EndpointDomain::Ocean,
        label: "NOAA NDBC & DART Buoys",
        relay_route: Some("/api/ocean/ndbc-obs"),
        upstream_host: "www.ndbc.noaa.gov",
        cadence_s: 300,
        stale_after_s: 1200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/ocean.rs",
    },
    EndpointSpec {
        id: "ocean.argovis",
        domain: EndpointDomain::Ocean,
        label: "Argovis Argo Floats",
        relay_route: Some("/api/ocean/argovis"),
        upstream_host: "argovis-api.colorado.edu",
        cadence_s: 1800,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/ocean.rs",
    },
    EndpointSpec {
        id: "ocean.gliders",
        domain: EndpointDomain::Ocean,
        label: "IOOS Ocean Gliders",
        relay_route: Some("/api/ocean/gliders"),
        upstream_host: "gliders.ioos.us",
        cadence_s: 1800,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/ocean.rs",
    },
    // --- Weather (6) ---
    EndpointSpec {
        id: "weather.nws",
        domain: EndpointDomain::Weather,
        label: "NOAA NWS Alerts",
        relay_route: Some("/api/events/nws"),
        upstream_host: "api.weather.gov",
        cadence_s: 300,
        stale_after_s: 900,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "weather.metar",
        domain: EndpointDomain::Weather,
        label: "AviationWeather METAR",
        relay_route: Some("/api/weather/metar"),
        upstream_host: "aviationweather.gov",
        cadence_s: 300,
        stale_after_s: 1200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/weather.rs",
    },
    EndpointSpec {
        id: "weather.global_grid",
        domain: EndpointDomain::Weather,
        label: "Open-Meteo Global Grid",
        relay_route: Some("/api/weather/global-wx"),
        upstream_host: "api.open-meteo.com",
        cadence_s: 900,
        stale_after_s: 3600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/weather.rs",
    },
    EndpointSpec {
        id: "weather.radar",
        domain: EndpointDomain::Weather,
        label: "RainViewer Doppler",
        relay_route: Some("/api/weather/radar-maps"),
        upstream_host: "api.rainviewer.com",
        cadence_s: 600,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/weather.rs",
    },
    EndpointSpec {
        id: "weather.gibs_sat",
        domain: EndpointDomain::Weather,
        label: "NASA GIBS IMERG/IR",
        relay_route: None,
        upstream_host: "gibs.earthdata.nasa.gov",
        cadence_s: 1800,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/weather.rs",
    },
    EndpointSpec {
        id: "weather.lightning",
        domain: EndpointDomain::Weather,
        label: "Blitzortung Lightning",
        relay_route: Some("/api/lightning/recent"),
        upstream_host: "ws1.blitzortung.org",
        cadence_s: 2,
        stale_after_s: 180,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/space_weather.rs",
    },
    // --- Hazards / EW (9) ---
    EndpointSpec {
        id: "hazards.quakes",
        domain: EndpointDomain::Hazards,
        label: "USGS Earthquakes",
        relay_route: Some("/api/events/quakes"),
        upstream_host: "earthquake.usgs.gov",
        cadence_s: 120,
        stale_after_s: 600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "hazards.volcanoes",
        domain: EndpointDomain::Hazards,
        label: "USGS Volcanoes",
        relay_route: Some("/api/events/volcanoes"),
        upstream_host: "volcanoes.usgs.gov",
        cadence_s: 300,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "hazards.eonet",
        domain: EndpointDomain::Hazards,
        label: "NASA EONET Events",
        relay_route: Some("/api/events/eonet"),
        upstream_host: "eonet.gsfc.nasa.gov",
        cadence_s: 300,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "hazards.gdacs",
        domain: EndpointDomain::Hazards,
        label: "GDACS Alerts",
        relay_route: Some("/api/events/gdacs"),
        upstream_host: "www.gdacs.org",
        cadence_s: 300,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "hazards.nhc",
        domain: EndpointDomain::Hazards,
        label: "NOAA NHC Cyclones",
        relay_route: Some("/api/events/nhc"),
        upstream_host: "www.nhc.noaa.gov",
        cadence_s: 300,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "hazards.tsunami",
        domain: EndpointDomain::Hazards,
        label: "NOAA NTWC/PTWC Tsunami",
        relay_route: Some("/api/events/tsunami-ntwc"),
        upstream_host: "www.tsunami.gov",
        cadence_s: 180,
        stale_after_s: 900,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "hazards.ioda",
        domain: EndpointDomain::Hazards,
        label: "IODA Internet Outages",
        relay_route: Some("/api/ew/ioda"),
        upstream_host: "api.ioda.inetintel.cc.gatech.edu",
        cadence_s: 300,
        stale_after_s: 1200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "hazards.gpsjam",
        domain: EndpointDomain::Hazards,
        label: "GPSJam GNSS EW",
        relay_route: Some("/api/ew/gpsjam-manifest"),
        upstream_host: "gpsjam.org",
        cadence_s: 3600,
        stale_after_s: 86400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "hazards.firms",
        domain: EndpointDomain::Hazards,
        label: "NASA FIRMS Thermal",
        relay_route: Some("/api/events/firms"),
        upstream_host: "firms.modaps.eosdis.nasa.gov",
        cadence_s: 600,
        stale_after_s: 3600,
        optional_key: true,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    EndpointSpec {
        id: "hazards.acled",
        domain: EndpointDomain::Hazards,
        label: "ACLED Conflict",
        relay_route: Some("/api/events/acled"),
        upstream_host: "api.acleddata.com",
        cadence_s: 600,
        stale_after_s: 3600,
        optional_key: true,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/events.rs",
    },
    // --- Intel (5) ---
    EndpointSpec {
        id: "intel.finance",
        domain: EndpointDomain::Intel,
        label: "Global Macro & FX",
        relay_route: Some("/api/intel/fx"),
        upstream_host: "api.frankfurter.dev",
        cadence_s: 900,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/global_intel.rs",
    },
    EndpointSpec {
        id: "intel.energy",
        domain: EndpointDomain::Intel,
        label: "Energy Mix & Reactors",
        relay_route: Some("/api/energy/carbon-uk"),
        upstream_host: "api.energy-charts.info",
        cadence_s: 900,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/global_intel.rs",
    },
    EndpointSpec {
        id: "intel.radiation",
        domain: EndpointDomain::Intel,
        label: "Safecast Radiation",
        relay_route: Some("/api/intel/safecast"),
        upstream_host: "api.safecast.org",
        cadence_s: 900,
        stale_after_s: 3600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/global_intel.rs",
    },
    EndpointSpec {
        id: "intel.datacenters",
        domain: EndpointDomain::Intel,
        label: "PeeringDB Datacenters",
        relay_route: Some("/api/intel/peeringdb"),
        upstream_host: "www.peeringdb.com",
        cadence_s: 86400,
        stale_after_s: 172800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/global_intel.rs",
    },
    EndpointSpec {
        id: "intel.openaq",
        domain: EndpointDomain::Intel,
        label: "OpenAQ v3 Air Quality",
        relay_route: Some("/api/intel/openaq"),
        upstream_host: "api.openaq.org",
        cadence_s: 900,
        stale_after_s: 7200,
        optional_key: true,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/global_intel.rs",
    },
    // --- News (2) ---
    EndpointSpec {
        id: "news.bundle",
        domain: EndpointDomain::News,
        label: "Global News Bundle",
        relay_route: Some("/api/news/bundle"),
        upstream_host: "multi-rss",
        cadence_s: 300,
        stale_after_s: 1200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/news.rs",
    },
    EndpointSpec {
        id: "news.article",
        domain: EndpointDomain::News,
        label: "Article Reader Proxy",
        relay_route: Some("/api/news/article"),
        upstream_host: "allowlist-rss",
        cadence_s: 0,
        stale_after_s: 86400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/news.rs",
    },
    // --- Tiles & Relay Status (2) ---
    EndpointSpec {
        id: "tiles.vector",
        domain: EndpointDomain::Tiles,
        label: "Vector Map Tiles",
        relay_route: Some("/api/tiles/{z}/{x}/{y}.pbf"),
        upstream_host: "tiles.openfreemap.org",
        cadence_s: 0,
        stale_after_s: 86400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/vector_tiles.rs",
    },
    EndpointSpec {
        id: "relay.status",
        domain: EndpointDomain::Tiles,
        label: "terra-relay Status",
        relay_route: Some("/api/system/status"),
        upstream_host: "terra-relay",
        cadence_s: 15,
        stale_after_s: 60,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/health.rs",
    },
    // --- Static Datasets (2) ---
    EndpointSpec {
        id: "static.power_plants",
        domain: EndpointDomain::Static,
        label: "WRI + IAEA Power Plants",
        relay_route: None,
        upstream_host: "embedded",
        cadence_s: 0,
        stale_after_s: u64::MAX,
        optional_key: false,
        owner_backend: "embedded",
        owner_client: "src/feeds/global_intel.rs",
    },
    EndpointSpec {
        id: "static.cables_hubs",
        domain: EndpointDomain::Static,
        label: "Subsea Cables & Hubs",
        relay_route: None,
        upstream_host: "embedded",
        cadence_s: 0,
        stale_after_s: u64::MAX,
        optional_key: false,
        owner_backend: "embedded",
        owner_client: "src/feeds/global_intel.rs",
    },
    EndpointSpec {
        id: "static.railways",
        domain: EndpointDomain::Static,
        label: "Natural Earth 10m Rail",
        relay_route: None,
        upstream_host: "embedded",
        cadence_s: 0,
        stale_after_s: u64::MAX,
        optional_key: false,
        owner_backend: "embedded",
        owner_client: "src/geo_data.rs",
    },
    // --- Phase 1: Global Live Rail (7) ---
    EndpointSpec {
        id: "trains.global",
        domain: EndpointDomain::Rail,
        label: "Global Live Trains",
        relay_route: Some("/api/trains/global"),
        upstream_host: "rata.digitraffic.fi",
        cadence_s: 30,
        stale_after_s: 180,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    EndpointSpec {
        id: "trains.digitraffic",
        domain: EndpointDomain::Rail,
        label: "Digitraffic Rail (FI)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "rata.digitraffic.fi",
        cadence_s: 30,
        stale_after_s: 180,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    EndpointSpec {
        id: "trains.entur",
        domain: EndpointDomain::Rail,
        label: "Entur SIRI-VM Rail (NO)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "api.entur.io",
        cadence_s: 30,
        stale_after_s: 300,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    EndpointSpec {
        id: "trains.mbta",
        domain: EndpointDomain::Rail,
        label: "Boston MBTA Rail (US)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "cdn.mbta.com",
        cadence_s: 30,
        stale_after_s: 300,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    EndpointSpec {
        id: "trains.irishrail",
        domain: EndpointDomain::Rail,
        label: "Irish Rail Live (IE)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "api.irishrail.ie",
        cadence_s: 30,
        stale_after_s: 300,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    EndpointSpec {
        id: "trains.amtrak",
        domain: EndpointDomain::Rail,
        label: "Amtrak / VIA (Amtraker)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "api-v3.amtraker.com",
        cadence_s: 60,
        stale_after_s: 600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    EndpointSpec {
        id: "trains.tfl",
        domain: EndpointDomain::Rail,
        label: "TfL Rail Status (UK)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "api.tfl.gov.uk",
        cadence_s: 45,
        stale_after_s: 600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    EndpointSpec {
        id: "trains.tfl_live",
        domain: EndpointDomain::Rail,
        label: "TfL Live Trains (UK)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "api.tfl.gov.uk",
        cadence_s: 15,
        stale_after_s: 180,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    EndpointSpec {
        id: "trains.vbb",
        domain: EndpointDomain::Rail,
        label: "VBB Live Rail Radar (DE)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "v6.vbb.transport.rest",
        cadence_s: 15,
        stale_after_s: 180,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    EndpointSpec {
        id: "trains.septa",
        domain: EndpointDomain::Rail,
        label: "SEPTA Regional Rail (US)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "www3.septa.org",
        cadence_s: 15,
        stale_after_s: 180,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/trains.rs",
    },
    // --- Phase 2: High-Altitude Atmosphere & Aviation Ops (2) ---
    EndpointSpec {
        id: "atmosphere.sondehub",
        domain: EndpointDomain::Aviation,
        label: "SondeHub Weather Balloons",
        relay_route: Some("/api/atmosphere/sondehub"),
        upstream_host: "api.v2.sondehub.org",
        cadence_s: 120,
        stale_after_s: 900,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_alpha.rs",
    },
    EndpointSpec {
        id: "aviation.faa_nas",
        domain: EndpointDomain::Aviation,
        label: "FAA NAS Airport Delays",
        relay_route: Some("/api/aviation/faa-nas"),
        upstream_host: "nasstatus.faa.gov",
        cadence_s: 180,
        stale_after_s: 900,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_alpha.rs",
    },
    // --- Phase 3: Coastal Sea-Level & Maritime Chokepoints (2) ---
    EndpointSpec {
        id: "ocean.ioc_sealevel",
        domain: EndpointDomain::Ocean,
        label: "IOC Sea-Level Stations",
        relay_route: Some("/api/ocean/ioc-stations"),
        upstream_host: "www.ioc-sealevelmonitoring.org",
        cadence_s: 1800,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_alpha.rs",
    },
    EndpointSpec {
        id: "maritime.portwatch",
        domain: EndpointDomain::Maritime,
        label: "IMF PortWatch Chokepoints",
        relay_route: Some("/api/maritime/portwatch"),
        upstream_host: "services9.arcgis.com",
        cadence_s: 3600,
        stale_after_s: 21600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_alpha.rs",
    },
    // --- Phase 4: Rapid Hazards, Volcanism, Community AQ & Floods (4) ---
    EndpointSpec {
        id: "hazards.emsc",
        domain: EndpointDomain::Hazards,
        label: "EMSC Rapid Earthquakes",
        relay_route: Some("/api/hazards/emsc"),
        upstream_host: "www.seismicportal.eu",
        cadence_s: 120,
        stale_after_s: 900,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_alpha.rs",
    },
    EndpointSpec {
        id: "hazards.smithsonian",
        domain: EndpointDomain::Hazards,
        label: "Smithsonian Weekly Volcano",
        relay_route: Some("/api/hazards/smithsonian-volcanoes"),
        upstream_host: "volcano.si.edu",
        cadence_s: 3600,
        stale_after_s: 21600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_alpha.rs",
    },
    EndpointSpec {
        id: "weather.sensor_community",
        domain: EndpointDomain::Weather,
        label: "Sensor.Community PM2.5",
        relay_route: Some("/api/air/sensor-community"),
        upstream_host: "data.sensor.community",
        cadence_s: 900,
        stale_after_s: 3600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_alpha.rs",
    },
    EndpointSpec {
        id: "hazards.openmeteo_flood",
        domain: EndpointDomain::Hazards,
        label: "Open-Meteo River Floods",
        relay_route: Some("/api/earth/floods"),
        upstream_host: "flood-api.open-meteo.com",
        cadence_s: 21600,
        stale_after_s: 86400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_alpha.rs",
    },
    // --- Phase 5: Regional Grids, Gas & BGP Routing (4) ---
    EndpointSpec {
        id: "energy.energinet",
        domain: EndpointDomain::Intel,
        label: "Energinet Denmark Grid",
        relay_route: Some("/api/energy/energinet"),
        upstream_host: "api.energidataservice.dk",
        cadence_s: 300,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "energy.ukpn",
        domain: EndpointDomain::Intel,
        label: "UK Power Networks Faults",
        relay_route: Some("/api/energy/ukpn-faults"),
        upstream_host: "ukpowernetworks.opendatasoft.com",
        cadence_s: 300,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "energy.entsog",
        domain: EndpointDomain::Intel,
        label: "ENTSOG EU Gas Flows",
        relay_route: Some("/api/energy/entsog"),
        upstream_host: "transparency.entsog.eu",
        cadence_s: 1800,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "intel.ripe_ris",
        domain: EndpointDomain::Intel,
        label: "RIPE RIS Live BGP Churn",
        relay_route: Some("/api/intel/ripe-ris"),
        upstream_host: "ris-live.ripe.net",
        cadence_s: 300,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    // --- Phase 6: Deep Space, Bolides & Multi-Messenger Astronomy (4) ---
    EndpointSpec {
        id: "space.jpl_fireballs",
        domain: EndpointDomain::Space,
        label: "NASA/JPL Bolide Fireballs",
        relay_route: Some("/api/space/jpl-fireballs"),
        upstream_host: "ssd-api.jpl.nasa.gov",
        cadence_s: 21600,
        stale_after_s: 86400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "space.jpl_sentry",
        domain: EndpointDomain::Space,
        label: "NASA/JPL Sentry Risk",
        relay_route: Some("/api/space/jpl-sentry"),
        upstream_host: "ssd-api.jpl.nasa.gov",
        cadence_s: 43200,
        stale_after_s: 172800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "space.gracedb_gwosc",
        domain: EndpointDomain::Space,
        label: "LIGO/Virgo GraceDB & GWOSC",
        relay_route: Some("/api/space/gracedb"),
        upstream_host: "gracedb.ligo.org",
        cadence_s: 1800,
        stale_after_s: 14400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "space.fink",
        domain: EndpointDomain::Space,
        label: "Fink Optical Transients",
        relay_route: Some("/api/space/fink"),
        upstream_host: "api.ztf.fink-portal.org",
        cadence_s: 1800,
        stale_after_s: 14400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    // --- Phase 7: Climate Baselines, Humanitarian & Reference (4) ---
    EndpointSpec {
        id: "climate.nsidc_noaa",
        domain: EndpointDomain::Weather,
        label: "NSIDC Sea Ice & NOAA GML",
        relay_route: Some("/api/climate/nsidc-north"),
        upstream_host: "noaadata.apps.nsidc.org",
        cadence_s: 43200,
        stale_after_s: 172800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "hazards.ifrc_go",
        domain: EndpointDomain::Hazards,
        label: "IFRC GO Emergencies",
        relay_route: Some("/api/humanitarian/ifrc"),
        upstream_host: "goadmin.ifrc.org",
        cadence_s: 1800,
        stale_after_s: 14400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "hazards.who_don",
        domain: EndpointDomain::Hazards,
        label: "WHO Disease Outbreak News",
        relay_route: Some("/api/humanitarian/who-don"),
        upstream_host: "www.who.int",
        cadence_s: 1800,
        stale_after_s: 14400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "intel.unhcr_worldbank",
        domain: EndpointDomain::Intel,
        label: "UNHCR & World Bank Context",
        relay_route: Some("/api/humanitarian/unhcr"),
        upstream_host: "api.unhcr.org",
        cadence_s: 86400,
        stale_after_s: 259200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    // --- Phase 8: Borders, GBFS, Fuel/EV, City Activity & Biosphere (5) ---
    EndpointSpec {
        id: "mobility.cbp_borders",
        domain: EndpointDomain::Intel,
        label: "US CBP Border Wait Times",
        relay_route: Some("/api/mobility/cbp-borders"),
        upstream_host: "bwt.cbp.gov",
        cadence_s: 600,
        stale_after_s: 3600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "mobility.gbfs",
        domain: EndpointDomain::Intel,
        label: "GBFS Shared Mobility",
        relay_route: Some("/api/mobility/gbfs-systems"),
        upstream_host: "raw.githubusercontent.com",
        cadence_s: 86400,
        stale_after_s: 259200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "mobility.fuel_ev",
        domain: EndpointDomain::Intel,
        label: "FR Live Fuel & NL EV",
        relay_route: Some("/api/mobility/french-fuel"),
        upstream_host: "data.economie.gouv.fr",
        cadence_s: 900,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "mobility.city_activity",
        domain: EndpointDomain::Hazards,
        label: "Seattle 911 & Melbourne Ped",
        relay_route: Some("/api/mobility/seattle-911"),
        upstream_host: "data.seattle.gov",
        cadence_s: 600,
        stale_after_s: 3600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    EndpointSpec {
        id: "biosphere.observations",
        domain: EndpointDomain::Ocean,
        label: "Biosphere (iNat/GBIF/OBIS/BW)",
        relay_route: Some("/api/bio/inaturalist"),
        upstream_host: "api.inaturalist.org",
        cadence_s: 1200,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/research_beta.rs",
    },
    // --- Wave 2 Phases 11–16: Enrichment, Ionosphere/RF, Frontier Space, Deep Earth, OSINT & Global Transit ---
    EndpointSpec {
        id: "wave2.aviation_enrichment",
        domain: EndpointDomain::Aviation,
        label: "Aviation TFRs, SIGMETs & Special",
        relay_route: Some("/api/aviation/isigmet"),
        upstream_host: "aviationweather.gov",
        cadence_s: 300,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/wave2_enrichment.rs",
    },
    EndpointSpec {
        id: "wave2.satnogs_crew",
        domain: EndpointDomain::Space,
        label: "SatNOGS Stations & ISS Crew/Dockings",
        relay_route: Some("/api/space/satnogs-stations"),
        upstream_host: "network.satnogs.org",
        cadence_s: 1800,
        stale_after_s: 7200,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/wave2_enrichment.rs",
    },
    EndpointSpec {
        id: "wave2.wspr_ionosphere",
        domain: EndpointDomain::Space,
        label: "WSPR HF Arcs, Ionosonde & D-RAP",
        relay_route: Some("/api/space/wspr"),
        upstream_host: "db1.wspr.live",
        cadence_s: 180,
        stale_after_s: 1800,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/wave2_enrichment.rs",
    },
    EndpointSpec {
        id: "wave2.frontier_space",
        domain: EndpointDomain::Space,
        label: "GMN Meteors, IceCube Neutrinos & GRBs",
        relay_route: Some("/api/space/gmn-meteors"),
        upstream_host: "globalmeteornetwork.org",
        cadence_s: 1800,
        stale_after_s: 14400,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/wave2_science.rs",
    },
    EndpointSpec {
        id: "wave2.deep_earth",
        domain: EndpointDomain::Hazards,
        label: "Geomag, Vedur, Icebergs, Floods & Pop",
        relay_route: Some("/api/earth/geomag-obs"),
        upstream_host: "geomag.usgs.gov",
        cadence_s: 600,
        stale_after_s: 3600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/wave2_science.rs",
    },
    EndpointSpec {
        id: "wave2.osint_cyber",
        domain: EndpointDomain::Hazards,
        label: "GDELT, Tor, Bitnodes, Ransomware & IXPs",
        relay_route: Some("/api/osint/gdelt"),
        upstream_host: "data.gdeltproject.org",
        cadence_s: 900,
        stale_after_s: 3600,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/wave2_osint_transit.rs",
    },
    EndpointSpec {
        id: "trains.global_gtfs",
        domain: EndpointDomain::Rail,
        label: "Global GTFS-RT (NL/NYC/AU/CA/US)",
        relay_route: Some("/api/trains/global"),
        upstream_host: "gtfs.ovapi.nl",
        cadence_s: 30,
        stale_after_s: 300,
        optional_key: false,
        owner_backend: "src/bin/terra_relay.rs",
        owner_client: "src/feeds/wave2_osint_transit.rs",
    },
];

pub type SharedHealthRegistry = Arc<RwLock<HealthRegistry>>;

#[derive(Debug, Default)]
pub struct HealthRegistry {
    entries: HashMap<&'static str, FeedHealth>,
    pub relay_version: Option<String>,
}

impl HealthRegistry {
    pub fn new() -> Self {
        let mut entries = HashMap::with_capacity(ENDPOINT_SPECS.len());
        for spec in ENDPOINT_SPECS {
            let (state, transport) = if spec.domain == EndpointDomain::Static {
                (EndpointState::Static, TransportKind::Static)
            } else if spec.cadence_s == 0 {
                (EndpointState::OnDemand, TransportKind::Direct)
            } else if spec.optional_key {
                (EndpointState::NeedsKey, TransportKind::Direct)
            } else {
                (EndpointState::Sync, TransportKind::Direct)
            };
            entries.insert(
                spec.id,
                FeedHealth {
                    state,
                    transport,
                    ..FeedHealth::default()
                },
            );
        }
        Self {
            entries,
            relay_version: None,
        }
    }

    pub fn shared() -> SharedHealthRegistry {
        Arc::new(RwLock::new(Self::new()))
    }

    pub fn spec(id: &str) -> Option<&'static EndpointSpec> {
        ENDPOINT_SPECS.iter().find(|s| s.id == id)
    }

    pub fn get(&self, id: &str) -> Option<&FeedHealth> {
        self.entries.get(id)
    }

    pub fn set_state(&mut self, id: &'static str, state: EndpointState) {
        let entry = self.entries.entry(id).or_default();
        entry.state = state;
        if matches!(
            state,
            EndpointState::NeedsKey | EndpointState::Disabled | EndpointState::OnDemand | EndpointState::Static
        ) {
            entry.is_stale = false;
        }
    }

    /// Record a successful fetch. Marks `Ok` ONLY if not served stale (`X-Terra-Cache: STALE`)
    /// and within `stale_after_s` relative to `now`.
    pub fn record_ok(
        &mut self,
        id: &'static str,
        items: usize,
        transport: TransportKind,
        latency_ms: Option<u32>,
        http_code: Option<u16>,
        cache_tag: &str,
        now: DateTime<Utc>,
    ) {
        let served_stale = cache_tag.eq_ignore_ascii_case("STALE");
        let entry = self.entries.entry(id).or_default();
        entry.last_attempt = Some(now);
        if !served_stale {
            entry.last_ok = Some(now);
            entry.consecutive_failures = 0;
            entry.last_error = None;
        }
        entry.latency_ms = latency_ms;
        entry.http_code = http_code;
        entry.items = items;
        entry.transport = transport;
        entry.cache_tag = cache_tag.to_string();
        entry.is_stale = served_stale;
        entry.state = if served_stale {
            EndpointState::Stale
        } else {
            EndpointState::Ok
        };
    }

    /// Record a failed fetch attempt.
    /// - 401 / 403 -> `AuthError` (when `key_configured` is true, else `NeedsKey` for optional-key specs)
    /// - 429 -> `RateLimited` (counts as active issue only once stale!)
    /// - `consecutive_failures >= 3` and stale (or never succeeded with `>= 2` fails) -> `Down`
    /// - otherwise `Stale` if previously ok and now stale, else keep honest state.
    pub fn record_error(
        &mut self,
        id: &'static str,
        http_code: Option<u16>,
        err: &str,
        transport: TransportKind,
        key_configured: bool,
        now: DateTime<Utc>,
    ) {
        let spec_opt = Self::spec(id);
        let stale_after_s = spec_opt.map(|s| s.stale_after_s).unwrap_or(600);
        let optional_key = spec_opt.map(|s| s.optional_key).unwrap_or(false);

        let entry = self.entries.entry(id).or_default();
        entry.last_attempt = Some(now);
        entry.http_code = http_code;
        entry.transport = transport;
        entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
        entry.last_error = Some(redact_sensitive(err));

        let age_stale = match entry.last_ok {
            Some(ok) => (now - ok).num_seconds().max(0) as u64 > stale_after_s,
            None => true,
        };
        entry.is_stale = age_stale;

        entry.state = match http_code {
            Some(401) | Some(403) => {
                if optional_key && !key_configured {
                    EndpointState::NeedsKey
                } else {
                    EndpointState::AuthError
                }
            }
            Some(429) => EndpointState::RateLimited,
            _ => {
                if (entry.consecutive_failures >= 3 && age_stale)
                    || (entry.last_ok.is_none() && entry.consecutive_failures >= 2)
                {
                    EndpointState::Down
                } else if entry.last_ok.is_some() && age_stale {
                    EndpointState::Stale
                } else if entry.last_ok.is_some() {
                    EndpointState::Ok
                } else {
                    EndpointState::Sync
                }
            }
        };
    }

    /// Recompute freshness-driven transitions across all endpoints for timestamp `now`.
    pub fn recompute_states(&mut self, now: DateTime<Utc>) {
        for spec in ENDPOINT_SPECS {
            let Some(entry) = self.entries.get_mut(spec.id) else {
                continue;
            };
            match entry.state {
                EndpointState::Static
                | EndpointState::Disabled
                | EndpointState::NeedsKey
                | EndpointState::OnDemand => continue,
                EndpointState::AuthError => {
                    entry.is_stale = true;
                    continue;
                }
                _ => {}
            }

            let age_stale = match entry.last_ok {
                Some(ok) => {
                    spec.stale_after_s != u64::MAX
                        && (now - ok).num_seconds().max(0) as u64 > spec.stale_after_s
                }
                None => entry.consecutive_failures > 0,
            };
            let served_stale = entry.cache_tag.eq_ignore_ascii_case("STALE");
            entry.is_stale = age_stale || served_stale;

            if entry.state == EndpointState::RateLimited {
                continue;
            }
            if (entry.consecutive_failures >= 3 && age_stale)
                || (entry.last_ok.is_none() && entry.consecutive_failures >= 2)
            {
                entry.state = EndpointState::Down;
            } else if entry.last_ok.is_some() && (age_stale || served_stale) {
                entry.state = EndpointState::Stale;
            } else if entry.last_ok.is_some() && !served_stale {
                entry.state = EndpointState::Ok;
            }
        }
    }

    pub fn snapshot_rows(&self) -> Vec<(&'static EndpointSpec, FeedHealth)> {
        ENDPOINT_SPECS
            .iter()
            .map(|spec| {
                let h = self.entries.get(spec.id).cloned().unwrap_or_default();
                (spec, h)
            })
            .collect()
    }

    pub fn active_issue_count(&self) -> usize {
        ENDPOINT_SPECS
            .iter()
            .filter(|spec| self.entries.get(spec.id).is_some_and(FeedHealth::is_active_issue))
            .count()
    }

    pub fn format_all_t3_fix_lines(&self, relay_version: Option<&str>, now: DateTime<Utc>) -> String {
        let mut lines = Vec::new();
        for spec in ENDPOINT_SPECS {
            if let Some(h) = self.entries.get(spec.id) {
                if h.is_active_issue() {
                    lines.push(format_t3_fix_line(spec, h, relay_version, now));
                }
            }
        }
        lines.join("\n")
    }
}

/// Convenience helper for recording a successful fetch into a shared registry without panicking.
pub fn record_ok_shared(
    reg: &SharedHealthRegistry,
    id: &'static str,
    items: usize,
    transport: TransportKind,
    latency_ms: Option<u32>,
    http_code: Option<u16>,
    cache_tag: &str,
) {
    if let Ok(mut g) = reg.write() {
        g.record_ok(id, items, transport, latency_ms, http_code, cache_tag, Utc::now());
    }
}

/// Convenience helper for recording a failed fetch into a shared registry without panicking.
pub fn record_error_shared(
    reg: &SharedHealthRegistry,
    id: &'static str,
    http_code: Option<u16>,
    err: &str,
    transport: TransportKind,
    key_configured: bool,
) {
    if let Ok(mut g) = reg.write() {
        g.record_error(id, http_code, err, transport, key_configured, Utc::now());
    }
}

/// Strip control chars and redact secrets, API keys, tokens, emails, and local file paths.
pub fn redact_sensitive(raw: &str) -> String {
    // 1. Strip control characters and collapse whitespace into single spaces.
    let mut cleaned = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch.is_control() {
            if !prev_space {
                cleaned.push(' ');
                prev_space = true;
            }
        } else if ch == ' ' || ch == '"' {
            let out_ch = if ch == '"' { '\'' } else { ' ' };
            if out_ch == ' ' {
                if !prev_space {
                    cleaned.push(' ');
                    prev_space = true;
                }
            } else {
                cleaned.push(out_ch);
                prev_space = false;
            }
        } else {
            cleaned.push(ch);
            prev_space = false;
        }
    }

    // 2. Redact sensitive query/key-value tokens, emails, bearer headers, and local paths.
    let tokens: Vec<&str> = cleaned.split(' ').filter(|s| !s.is_empty()).collect();
    let mut out_tokens: Vec<String> = Vec::with_capacity(tokens.len());
    let mut redact_next = false;

    for tok in tokens {
        if redact_next {
            out_tokens.push("[REDACTED]".to_string());
            redact_next = false;
            continue;
        }
        let low = tok.to_ascii_lowercase();
        if low == "bearer" || low == "basic" {
            out_tokens.push(tok.to_string());
            redact_next = true;
            continue;
        }
        if low.starts_with('/')
            || (tok.len() >= 3 && tok.as_bytes()[1] == b':' && (tok.as_bytes()[2] == b'\\' || tok.as_bytes()[2] == b'/'))
            || low.contains("/home/")
            || low.contains("/users/")
            || low.contains("/data/")
            || low.contains("c:\\")
        {
            out_tokens.push("[PATH]".to_string());
            continue;
        }
        if tok.contains('?') || tok.contains('&') || tok.contains('=') {
            out_tokens.push(redact_kv_and_query(tok));
            continue;
        }
        if is_email_like(tok) {
            out_tokens.push("[EMAIL]".to_string());
            continue;
        }
        out_tokens.push(tok.to_string());
    }

    let mut result = out_tokens.join(" ");
    if result.len() > 240 {
        result.truncate(240);
        while !result.is_char_boundary(result.len()) {
            result.pop();
        }
    }
    result
}

fn is_email_like(s: &str) -> bool {
    let trimmed = s.trim_matches(|c: char| matches!(c, ',' | ';' | '(' | ')' | '<' | '>' | '\'' | ':'));
    if let Some((local, domain)) = trimmed.split_once('@') {
        !local.is_empty() && domain.contains('.') && !domain.contains('/') && !domain.contains('@')
    } else {
        false
    }
}

fn redact_kv_and_query(tok: &str) -> String {
    const SENSITIVE_KEYS: &[&str] = &[
        "key",
        "api_key",
        "apikey",
        "map_key",
        "token",
        "access_token",
        "auth",
        "authorization",
        "secret",
        "password",
        "passwd",
        "email",
        "client_secret",
        "sig",
        "signature",
    ];
    let mut out = String::with_capacity(tok.len());
    let mut rest = tok;
    while !rest.is_empty() {
        let sep_pos = rest.find(|c| c == '?' || c == '&');
        let (segment, sep_ch, next) = match sep_pos {
            Some(i) => (&rest[..i], Some(rest[i..].chars().next().unwrap()), &rest[i + 1..]),
            None => (rest, None, ""),
        };
        if let Some((k, v)) = segment.split_once('=') {
            let k_low = k.to_ascii_lowercase();
            let k_clean = k_low
                .trim_start_matches(|c: char| matches!(c, '(' | '[' | '{' | '\'' | ',' | ';'));
            let is_secret = SENSITIVE_KEYS
                .iter()
                .any(|&sk| k_clean == sk || k_clean.ends_with(&format!("_{sk}")));
            if is_secret {
                out.push_str(k);
                out.push_str("=[REDACTED]");
            } else if is_email_like(v) {
                out.push_str(k);
                out.push_str("=[EMAIL]");
            } else {
                out.push_str(segment);
            }
        } else if is_email_like(segment) {
            out.push_str("[EMAIL]");
        } else {
            out.push_str(segment);
        }
        if let Some(ch) = sep_ch {
            out.push(ch);
        }
        rest = next;
    }
    out
}

fn format_age_compact(last_ok: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(ok) = last_ok else {
        return "never".to_string();
    };
    let secs = (now - ok).num_seconds().max(0);
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

/// Format a single-line, secret-redacted diagnostic prompt suitable for pasting into T3 Code.
pub fn format_t3_fix_line(
    spec: &EndpointSpec,
    health: &FeedHealth,
    relay_version: Option<&str>,
    now: DateTime<Utc>,
) -> String {
    let route = spec.relay_route.unwrap_or("direct");
    let raw_err = health
        .last_error
        .as_deref()
        .unwrap_or_else(|| health.state.label());
    let err = redact_sensitive(raw_err);
    let last_ok = format_age_compact(health.last_ok, now);
    let ver = relay_version.unwrap_or("none");
    let ver_clean = redact_sensitive(ver);
    format!(
        "T3 FIX [{}] route={} upstream={} error=\"{}\" fails={} last_ok={} transport={} relay={} owner={} client={} task=\"Reproduce, fix or replace endpoint, preserve fallback, add parser/route test.\"",
        spec.id,
        route,
        spec.upstream_host,
        err,
        health.consecutive_failures,
        last_ok,
        health.transport.label(),
        ver_clean,
        spec.owner_backend,
        spec.owner_client,
    )
}

// ============================================================================
// Backend Status Snapshot (deserialized from `/api/system/status`)
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HydrationStatus {
    #[serde(default)]
    pub warm: u32,
    #[serde(default)]
    pub total: u32,
    #[serde(default)]
    pub cold: u32,
    #[serde(default)]
    pub complete: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CacheStatus {
    #[serde(default)]
    pub entries: usize,
    #[serde(default)]
    pub ram_bytes: u64,
    #[serde(default)]
    pub disk_bytes: u64,
    #[serde(default)]
    pub hits: u64,
    #[serde(default)]
    pub misses: u64,
    #[serde(default)]
    pub stale_served: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CollectorStatus {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub last_ok_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RelayFeedStatus {
    #[serde(default)]
    pub route: String,
    #[serde(default)]
    pub fresh: bool,
    #[serde(default)]
    pub age_s: u64,
    #[serde(default)]
    pub hits: u64,
    #[serde(default)]
    pub stale_served: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryDbStatus {
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub pg_version: String,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub compressed_bytes: u64,
    #[serde(default)]
    pub compression_ratio: f32,
    #[serde(default)]
    pub total_rows: u64,
    #[serde(default)]
    pub metric_rows: u64,
    #[serde(default)]
    pub event_rows: u64,
    #[serde(default)]
    pub track_rows: u64,
    #[serde(default)]
    pub rollup_rows: u64,
    #[serde(default)]
    pub chunks_total: u32,
    #[serde(default)]
    pub chunks_compressed: u32,
    #[serde(default)]
    pub oldest_unix: i64,
    #[serde(default)]
    pub newest_unix: i64,
    #[serde(default)]
    pub nvme_free_bytes: u64,
    #[serde(default)]
    pub retention_summary: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BackendStatusSnapshot {
    #[serde(default)]
    pub schema: u32,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub uptime_s: u64,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub rtt_ms: u32,
    #[serde(default)]
    pub legacy_relay: bool,
    #[serde(default)]
    pub hydration: HydrationStatus,
    #[serde(default)]
    pub cache: CacheStatus,
    #[serde(default)]
    pub collectors: Vec<CollectorStatus>,
    #[serde(default)]
    pub feeds: Vec<RelayFeedStatus>,
    #[serde(default)]
    pub pmtiles_ready: bool,
    #[serde(default)]
    pub db_status: String,
    #[serde(default)]
    pub history: Option<HistoryDbStatus>,
}

impl BackendStatusSnapshot {
    /// Parse a `/api/system/status` response JSON and attach client-side connectivity metrics.
    pub fn from_status_json(json: &str, rtt_ms: u32) -> Option<Self> {
        let mut snap: Self = serde_json::from_str(json).ok()?;
        snap.connected = true;
        snap.rtt_ms = rtt_ms;
        snap.legacy_relay = false;
        Some(snap)
    }

    /// Graceful fallback parser for legacy `/health` responses (marks `legacy_relay = true`).
    pub fn from_legacy_health_json(json: &str, rtt_ms: u32) -> Option<Self> {
        let val: serde_json::Value = serde_json::from_str(json).ok()?;
        let version = val
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("legacy")
            .to_string();
        let uptime_s = val
            .get("uptime_secs")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let pmtiles_ready = val
            .get("pmtiles_ready")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let cache_entries = val
            .get("cache_entries")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let disk_mb = val
            .get("disk_cache_mb")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let air_count = val.get("aircraft_count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let sat_count = val.get("satellites_count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let ships_count = val.get("ships_count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let light_count = val.get("lightning_count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let air_src = val
            .get("aircraft_source")
            .and_then(|v| v.as_str())
            .unwrap_or("LEGACY")
            .to_string();
        Some(Self {
            schema: 0,
            version,
            uptime_s,
            connected: true,
            rtt_ms,
            legacy_relay: true,
            hydration: HydrationStatus::default(),
            cache: CacheStatus {
                entries: cache_entries,
                disk_bytes: disk_mb.saturating_mul(1024 * 1024),
                ..CacheStatus::default()
            },
            collectors: vec![
                CollectorStatus {
                    id: "aircraft".into(),
                    count: air_count,
                    source: air_src,
                    last_ok_unix: 0,
                },
                CollectorStatus {
                    id: "satellites".into(),
                    count: sat_count,
                    source: "LEGACY".into(),
                    last_ok_unix: 0,
                },
                CollectorStatus {
                    id: "ships".into(),
                    count: ships_count,
                    source: "LEGACY".into(),
                    last_ok_unix: 0,
                },
                CollectorStatus {
                    id: "lightning".into(),
                    count: light_count,
                    source: "LEGACY".into(),
                    last_ok_unix: 0,
                },
            ],
            feeds: Vec::new(),
            pmtiles_ready,
            db_status: "not_wired".into(),
            history: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn health_state_machine_transitions_honestly() {
        let mut reg = HealthRegistry::new();
        let t0 = Utc::now();

        assert!(ENDPOINT_SPECS.len() >= 40, "expected ~42 endpoints, got {}", ENDPOINT_SPECS.len());
        assert_eq!(reg.get("hazards.quakes").unwrap().state, EndpointState::Sync);
        assert!(!reg.get("hazards.quakes").unwrap().is_active_issue());

        // Sync -> Ok
        reg.record_ok(
            "hazards.quakes",
            42,
            TransportKind::Relay,
            Some(18),
            Some(200),
            "HIT",
            t0,
        );
        let h = reg.get("hazards.quakes").unwrap();
        assert_eq!(h.state, EndpointState::Ok);
        assert!(!h.is_active_issue());
        assert_eq!(h.items, 42);

        // Served STALE must NOT report Ok
        reg.record_ok(
            "hazards.quakes",
            42,
            TransportKind::Relay,
            Some(22),
            Some(200),
            "STALE",
            t0 + Duration::seconds(10),
        );
        let h = reg.get("hazards.quakes").unwrap();
        assert_eq!(h.state, EndpointState::Stale);
        assert!(h.is_active_issue());

        // Recover to Ok, then age past stale_after_s (600s) -> Stale
        reg.record_ok(
            "hazards.quakes",
            45,
            TransportKind::Relay,
            Some(15),
            Some(200),
            "MISS",
            t0 + Duration::seconds(20),
        );
        assert_eq!(reg.get("hazards.quakes").unwrap().state, EndpointState::Ok);
        reg.recompute_states(t0 + Duration::seconds(700));
        assert_eq!(reg.get("hazards.quakes").unwrap().state, EndpointState::Stale);
        assert!(reg.get("hazards.quakes").unwrap().is_active_issue());

        // 3 consecutive failures while stale -> Down
        reg.record_error(
            "hazards.quakes",
            Some(502),
            "Bad Gateway",
            TransportKind::Relay,
            false,
            t0 + Duration::seconds(710),
        );
        reg.record_error(
            "hazards.quakes",
            Some(502),
            "Bad Gateway",
            TransportKind::Relay,
            false,
            t0 + Duration::seconds(720),
        );
        reg.record_error(
            "hazards.quakes",
            Some(502),
            "Bad Gateway",
            TransportKind::Relay,
            false,
            t0 + Duration::seconds(730),
        );
        assert_eq!(reg.get("hazards.quakes").unwrap().state, EndpointState::Down);
        assert!(reg.get("hazards.quakes").unwrap().is_active_issue());

        // Recovery -> Ok
        reg.record_ok(
            "hazards.quakes",
            50,
            TransportKind::Relay,
            Some(12),
            Some(200),
            "MISS",
            t0 + Duration::seconds(740),
        );
        let h = reg.get("hazards.quakes").unwrap();
        assert_eq!(h.state, EndpointState::Ok);
        assert_eq!(h.consecutive_failures, 0);
        assert!(h.last_error.is_none());
        assert!(!h.is_active_issue());
    }

    #[test]
    fn rate_limited_only_counts_as_active_issue_once_stale() {
        let mut reg = HealthRegistry::new();
        let t0 = Utc::now();
        reg.record_ok("aviation.opensky", 100, TransportKind::Direct, Some(50), Some(200), "LIVE", t0);
        reg.record_error(
            "aviation.opensky",
            Some(429),
            "Too Many Requests",
            TransportKind::Direct,
            false,
            t0 + Duration::seconds(30),
        );
        let h = reg.get("aviation.opensky").unwrap();
        assert_eq!(h.state, EndpointState::RateLimited);
        assert!(!h.is_active_issue(), "fresh 429 must not count as active issue");

        reg.recompute_states(t0 + Duration::seconds(400));
        let h = reg.get("aviation.opensky").unwrap();
        assert_eq!(h.state, EndpointState::RateLimited);
        assert!(h.is_active_issue(), "stale 429 must count as active issue");

        // AuthError with key configured vs optional without key
        reg.record_error("hazards.acled", Some(401), "Unauthorized", TransportKind::Relay, true, t0);
        assert_eq!(reg.get("hazards.acled").unwrap().state, EndpointState::AuthError);
        assert!(reg.get("hazards.acled").unwrap().is_active_issue());

        reg.record_error("hazards.firms", Some(403), "Forbidden", TransportKind::Relay, false, t0);
        assert_eq!(reg.get("hazards.firms").unwrap().state, EndpointState::NeedsKey);
        assert!(!reg.get("hazards.firms").unwrap().is_active_issue());
    }

    #[test]
    fn format_t3_fix_line_redacts_secrets_emails_paths_and_control_chars() {
        let spec = HealthRegistry::spec("hazards.acled").unwrap();
        let now = Utc::now();
        let health = FeedHealth {
            last_attempt: Some(now),
            last_ok: Some(now - Duration::seconds(1800)),
            latency_ms: Some(120),
            http_code: Some(401),
            consecutive_failures: 4,
            items: 0,
            transport: TransportKind::Relay,
            cache_tag: "MISS".into(),
            last_error: Some(
                "GET https://api.acleddata.com/read?key=SECRET123&email=ops@example.com\n\tAuthorization: Bearer tok_xyz /data/cache/acled.json C:\\Users\\bob\\cfg"
                    .into(),
            ),
            state: EndpointState::AuthError,
            is_stale: true,
        };
        let line = format_t3_fix_line(spec, &health, Some("0.2.0-beta.2"), now);
        assert!(!line.contains('\n') && !line.contains('\r') && !line.contains('\t'));
        assert!(!line.contains("SECRET123"), "secret leaked: {line}");
        assert!(!line.contains("ops@example.com"), "email leaked: {line}");
        assert!(!line.contains("tok_xyz"), "bearer token leaked: {line}");
        assert!(!line.contains("/data/cache"), "unix path leaked: {line}");
        assert!(!line.contains("C:\\Users\\bob"), "windows path leaked: {line}");
        assert!(line.starts_with("T3 FIX [hazards.acled] route=/api/events/acled upstream=api.acleddata.com error=\""));
        assert!(line.contains("fails=4 last_ok=30m transport=relay relay=0.2.0-beta.2"));
        assert!(line.contains("owner=src/bin/terra_relay.rs client=src/feeds/events.rs"));
        assert!(line.contains("task=\"Reproduce, fix or replace endpoint, preserve fallback, add parser/route test.\""));
    }

    #[test]
    fn parses_legacy_health_as_legacy_relay() {
        let json = r#"{"status":"ok","version":"0.2.0","pmtiles_ready":true,"aircraft_count":120,"satellites_count":50,"ships_count":30,"lightning_count":4,"cache_entries":10,"disk_cache_mb":12,"uptime_secs":90}"#;
        let snap = BackendStatusSnapshot::from_legacy_health_json(json, 14).unwrap();
        assert!(snap.legacy_relay);
        assert!(snap.connected);
        assert!(snap.pmtiles_ready);
        assert_eq!(snap.rtt_ms, 14);
        assert_eq!(snap.cache.entries, 10);
        assert_eq!(snap.db_status, "not_wired");
    }
}
