//! Unified client telemetry container for Wave 2 feeds (Phases 11–16) and
//! TimescaleDB historical chart data (Phase 17).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::wave2_enrichment::{
    AirportDatis, AstronautInSpace, DockingEventItem, DrapBlackoutPoint, FaaTfrZone,
    FocalMechanismInfo, IonosondeStation, IssNewsUpdate, PlaneAlertRecord, SatnogsStation,
    SigmetZone, SpecialAircraftTag, SwpcParticleSummary, WsprArc,
};
use super::wave2_osint_transit::{
    BitnodesCluster, CyberNode, FerryTerminalStatus, GdeltEvent, LightningHub,
};
use super::wave2_science::{
    AntarcticIceberg, FranceGridSnapshot, GammaRayBurst, GeomagObservatory, Hp30Sample,
    IcelandSwarmQuake, MeteorStreak, NeutrinoAlert, OrbitalDecayCandidate, PopulationAnchor,
    RiverStreamGauge, UkFloodWarning,
};
use super::FeedMeta;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryKeyInfo {
    pub key: String,
    pub unit: String,
    pub samples: i64,
    pub min: f64,
    pub max: f64,
    pub latest: f64,
    pub first_unix: i64,
    pub last_unix: i64,
}

#[derive(Debug, Clone)]
pub struct HistoryChartState {
    pub open: bool,
    pub selected_key: String,
    pub range_hours: i64,
    pub available_keys: Vec<HistoryKeyInfo>,
    /// `(unix_secs, avg_val, min_val, max_val)`
    pub points: Vec<(i64, f64, f64, f64)>,
    pub resolution: String,
    pub loading: bool,
    pub dirty: bool,
    pub last_error: Option<String>,
}

impl Default for HistoryChartState {
    fn default() -> Self {
        Self {
            open: false,
            selected_key: "counts.trains".to_string(),
            range_hours: 24,
            available_keys: Vec::new(),
            points: Vec::new(),
            resolution: "raw".to_string(),
            loading: false,
            dirty: true,
            last_error: None,
        }
    }
}

#[derive(Default)]
pub struct Wave2State {
    // Phase 11: Existing Layer Enrichment
    pub special_aircraft: Vec<SpecialAircraftTag>,
    pub plane_alert_db: HashMap<String, PlaneAlertRecord>,
    pub faa_tfrs: Vec<FaaTfrZone>,
    pub sigmets: Vec<SigmetZone>,
    pub airport_datis: HashMap<String, Vec<AirportDatis>>,
    pub satnogs_stations: Vec<SatnogsStation>,
    pub astronauts: Vec<AstronautInSpace>,
    pub dockings: Vec<DockingEventItem>,
    pub iss_updates: Vec<IssNewsUpdate>,
    pub focal_mechanisms: Vec<FocalMechanismInfo>,
    pub enrichment_meta: FeedMeta,

    // Phase 12: Ionosphere, HF RF & SWPC+
    pub wspr_arcs: Vec<WsprArc>,
    pub ionosondes: Vec<IonosondeStation>,
    pub drap_points: Vec<DrapBlackoutPoint>,
    pub swpc_particles: SwpcParticleSummary,
    pub rf_meta: FeedMeta,

    // Phase 13: Frontier Space — Debris, Orbital Decay, Shooting Stars & Neutrinos
    pub decay_watchlist: Vec<OrbitalDecayCandidate>,
    pub meteor_streaks: Vec<MeteorStreak>,
    pub neutrino_alerts: Vec<NeutrinoAlert>,
    pub grb_catalog: Vec<GammaRayBurst>,
    pub frontier_space_meta: FeedMeta,

    // Phase 14: Deep Earth, Geomag, Cryosphere, Floods, France Grid & Population
    pub hp30_samples: Vec<Hp30Sample>,
    pub geomag_obs: Vec<GeomagObservatory>,
    pub vedur_quakes: Vec<IcelandSwarmQuake>,
    pub icebergs: Vec<AntarcticIceberg>,
    pub uk_floods: Vec<UkFloodWarning>,
    pub river_gauges: Vec<RiverStreamGauge>,
    pub france_grid: Option<FranceGridSnapshot>,
    pub pop_anchors: Vec<PopulationAnchor>,
    pub deep_earth_meta: FeedMeta,

    // Phase 15 & 16: Global OSINT, Cyber, Decentralized Infra & Ferries
    pub gdelt_events: Vec<GdeltEvent>,
    pub cyber_nodes: Vec<CyberNode>,
    pub bitnodes_total: u64,
    pub bitnodes_clusters: Vec<BitnodesCluster>,
    pub lightning_hubs: Vec<LightningHub>,
    pub bc_ferries: Vec<FerryTerminalStatus>,
    pub osint_meta: FeedMeta,

    // Phase 17: Historical Analytics & Graphs
    pub history: HistoryChartState,
}

impl Wave2State {
    pub fn latest_hp30(&self) -> Option<f32> {
        self.hp30_samples.last().map(|s| s.hp30)
    }

    pub fn lookup_plane_alert(&self, icao_hex: &str) -> Option<&PlaneAlertRecord> {
        self.plane_alert_db.get(&icao_hex.trim().to_ascii_lowercase())
    }

    pub fn lookup_special_aircraft(&self, icao_hex: &str) -> Option<&SpecialAircraftTag> {
        let needle = icao_hex.trim().to_ascii_lowercase();
        self.special_aircraft.iter().find(|t| t.icao_hex == needle)
    }

    pub fn lookup_decay(&self, norad_id: u64) -> Option<&OrbitalDecayCandidate> {
        self.decay_watchlist.iter().find(|d| d.norad_id == norad_id)
    }

    pub fn estimate_pop_50km(&self, lat_deg: f64, lon_deg: f64) -> u64 {
        super::wave2_science::estimate_population_within_km(&self.pop_anchors, lat_deg, lon_deg, 50.0)
    }
}
