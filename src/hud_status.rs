//! System & Endpoint Health Monitor Drawer (`[F8]`) with Copyable T3 Fix Lines.
//!
//! Structured around a clean `HealthViewData` view model that currently populates from
//! `TelemetryState` + `AppConfig` and snaps cleanly onto `HealthRegistry` +
//! `BackendStatusSnapshot` during Phase 1 Integration.

use chrono::{DateTime, Utc};
use egui::{
    Align, Align2, Area, Button, Color32, Context, CornerRadius, FontId, Frame, Id, Key, Layout,
    Margin, Order, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use crate::config::AppConfig;
use crate::feeds::satellite_tiles::SAT_ATLAS_LAYERS;
use crate::feeds::vector_tiles::DEFAULT_RAM_VTILE_CAPACITY;
use crate::feeds::{FeedMeta, FeedStatus, TelemetryState};

use super::{
    draw_hsep, draw_provenance_badge, draw_vsep, format_commas_u64, paint_panel_chrome,
    panel_frame, truncate_label, HudPalette,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndpointDomain {
    Space,
    AviationSea,
    Weather,
    HazardsNews,
    InfraEnergy,
}

impl EndpointDomain {
    pub(crate) const ALL: [EndpointDomain; 5] = [
        Self::Space,
        Self::AviationSea,
        Self::Weather,
        Self::HazardsNews,
        Self::InfraEnergy,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Space => "SPACE",
            Self::AviationSea => "AIR·SEA",
            Self::Weather => "WEATHER",
            Self::HazardsNews => "OSINT",
            Self::InfraEnergy => "INFRA",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct EndpointHealthRow {
    pub id: &'static str,
    pub name: &'static str,
    pub domain: EndpointDomain,
    pub status: FeedStatus,
    pub source: String,
    pub transport: &'static str,
    pub item_count: usize,
    pub age_secs: Option<i64>,
    pub stale: bool,
    pub last_error: Option<String>,
    pub optional_key_missing: bool,
}

impl EndpointHealthRow {
    pub(crate) fn is_down(&self) -> bool {
        !self.optional_key_missing && self.status == FeedStatus::Offline
    }

    pub(crate) fn is_issue(&self) -> bool {
        if self.optional_key_missing && self.last_error.is_none() {
            return false;
        }
        self.status == FeedStatus::Offline
            || self.status == FeedStatus::RateLimited
            || self.stale
            || self.last_error.is_some()
    }

    pub(crate) fn is_ok(&self) -> bool {
        !self.is_issue()
            && matches!(
                self.status,
                FeedStatus::Live | FeedStatus::Propagated | FeedStatus::Cached
            )
    }

    pub(crate) fn root_cause_plain(&self) -> String {
        if let Some(ref err) = self.last_error {
            redact_secrets(err)
        } else if self.status == FeedStatus::RateLimited {
            "Upstream HTTP 429/403 rate limit active (cooldown backoff)".to_string()
        } else if self.status == FeedStatus::Offline {
            "Upstream unreachable or failed initial fetch".to_string()
        } else if self.stale {
            let mins = self.age_secs.unwrap_or(0) / 60;
            format!("Feed stale ({mins}m since last refresh)")
        } else {
            "Degraded".to_string()
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BackendStatusView {
    pub relay_enabled: bool,
    pub relay_connected: bool,
    pub legacy_relay: bool,
    pub relay_version: String,
    pub uptime_label: String,
    pub rtt_ms: Option<u32>,
    pub relay_url_masked: String,
    pub hydrated_feeds: usize,
    pub total_feeds: usize,
    pub hydration_complete: bool,
    pub cache_summary: String,
    pub pmtiles_ready: Option<bool>,
    pub db_status: String,
    pub db_connected: bool,
    pub history_span_label: String,
    pub history_rows_summary: String,
    pub history_storage_label: String,
    pub history_storage_frac: f32,
    pub history_retention_label: String,
    pub vector_source_summary: String,
    pub sat_cache_summary: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ClientStatusView {
    pub transport_label: &'static str,
    pub quality_preset_label: &'static str,
    pub fps: f32,
    pub vector_ram_tiles: usize,
    pub vector_ram_cap: usize,
    pub sat_atlas_tiles: usize,
    pub sat_atlas_cap: usize,
    pub local_radar_valid: bool,
    pub local_radar_zoom: u32,
    pub local_radar_cached_frames: usize,
    pub aircraft_count: usize,
    pub ship_count: usize,
    pub sat_count: usize,
}

/// Unified health view-model populated from `TelemetryState` + `AppConfig`.
/// Designed to snap cleanly onto `HealthRegistry` + `BackendStatusSnapshot` during Phase 1 Integration.
#[derive(Debug, Clone)]
pub(crate) struct HealthViewData {
    pub endpoints: Vec<EndpointHealthRow>,
    pub backend: BackendStatusView,
    pub client: ClientStatusView,
    pub ok_count: usize,
    pub warn_count: usize,
    pub down_count: usize,
}

impl HealthViewData {
    pub(crate) fn from_telemetry(
        ctx: &Context,
        telemetry: &TelemetryState,
        config: &AppConfig,
        now: DateTime<Utc>,
        fps: f32,
    ) -> Self {
        let relay_enabled = config
            .relay_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty());
        let transport: &'static str = if relay_enabled { "relay" } else { "direct" };

        let make_row = |id: &'static str,
                        name: &'static str,
                        domain: EndpointDomain,
                        meta: &FeedMeta,
                        item_count: usize,
                        stale_after_secs: i64,
                        optional_key_missing: bool|
         -> EndpointHealthRow {
            let age_secs = meta
                .last_updated
                .map(|t| (now - t).num_seconds().max(0));
            let stale = age_secs.is_some_and(|a| a > stale_after_secs);
            EndpointHealthRow {
                id,
                name,
                domain,
                status: meta.status,
                source: redact_secrets(&meta.source),
                transport,
                item_count,
                age_secs,
                stale,
                last_error: meta.last_error.as_ref().map(|e| redact_secrets(e)),
                optional_key_missing,
            }
        };

        let mut endpoints = vec![
            // SPACE
            make_row(
                "satellites",
                "CelesTrak GP/SGP4",
                EndpointDomain::Space,
                &telemetry.sat_meta,
                telemetry.satellites.len(),
                4 * 3600,
                false,
            ),
            make_row(
                "aurora",
                "NOAA OVATION Aurora",
                EndpointDomain::Space,
                &telemetry.aurora_meta,
                if telemetry.aurora.max_prob > 0 { 1 } else { 0 },
                3600,
                false,
            ),
            make_row(
                "swpc_space_wx",
                "NOAA SWPC Solar/X-Ray",
                EndpointDomain::Space,
                &telemetry.swpc_meta,
                telemetry.swpc_alerts.len(),
                3600,
                false,
            ),
            make_row(
                "nasa_dsn",
                "NASA Deep Space Network",
                EndpointDomain::Space,
                &telemetry.dsn_meta,
                telemetry.dsn_links.len(),
                1800,
                false,
            ),
            make_row(
                "orbital_launches",
                "Launch Library 2",
                EndpointDomain::Space,
                &telemetry.launch_meta,
                telemetry.launches.len(),
                4 * 3600,
                false,
            ),
            make_row(
                "nasa_neows",
                "NASA NeoWs Asteroids",
                EndpointDomain::Space,
                &telemetry.neo_meta,
                telemetry.near_earth_objects.len(),
                6 * 3600,
                false,
            ),
            // AVIATION & SEA
            make_row(
                "adsb_aircraft",
                "ADS-B Live Aircraft",
                EndpointDomain::AviationSea,
                &telemetry.air_meta,
                telemetry.aircraft.len(),
                600,
                false,
            ),
            make_row(
                "ais_ships",
                "Maritime AIS Vessels",
                EndpointDomain::AviationSea,
                &telemetry.ship_meta,
                telemetry.ships.len(),
                900,
                false,
            ),
            make_row(
                "trains.global",
                "Global Live Trains (UK/DE/FI/NO/IE/US)",
                EndpointDomain::AviationSea,
                &telemetry.trains_meta,
                telemetry.trains.len(),
                180,
                false,
            ),
            make_row(
                "trains.tfl",
                "TfL London Rail Status",
                EndpointDomain::AviationSea,
                &telemetry.rail_status_meta,
                telemetry.rail_statuses.len(),
                600,
                false,
            ),
            make_row(
                "atmosphere.sondehub",
                "SondeHub Weather Balloons",
                EndpointDomain::AviationSea,
                &telemetry.sondehub_meta,
                telemetry.weather_balloons.len(),
                900,
                false,
            ),
            make_row(
                "aviation.faa_nas",
                "FAA NAS Airport Delays",
                EndpointDomain::AviationSea,
                &telemetry.faa_nas_meta,
                telemetry.airport_delays.len(),
                900,
                false,
            ),
            make_row(
                "ocean.ioc_sealevel",
                "IOC Sea-Level Stations",
                EndpointDomain::AviationSea,
                &telemetry.ioc_meta,
                telemetry.tide_gauges.len(),
                7200,
                false,
            ),
            make_row(
                "maritime.portwatch",
                "IMF PortWatch Chokepoints",
                EndpointDomain::AviationSea,
                &telemetry.portwatch_meta,
                telemetry.chokepoints.len(),
                21600,
                false,
            ),
            make_row(
                "ndbc_buoys",
                "NOAA NDBC & DART Buoys",
                EndpointDomain::AviationSea,
                &telemetry.buoy_meta,
                telemetry.buoys.len(),
                3600,
                false,
            ),
            make_row(
                "argo_floats",
                "Argo Ocean Floats",
                EndpointDomain::AviationSea,
                &telemetry.argo_meta,
                telemetry.argo_floats.len(),
                6 * 3600,
                false,
            ),
            // WEATHER & SEISMIC
            make_row(
                "rainviewer_radar",
                "Doppler Rain Radar",
                EndpointDomain::Weather,
                &telemetry.radar_meta,
                telemetry.radar_frames.len(),
                1800,
                false,
            ),
            make_row(
                "open_meteo_global",
                "Open-Meteo Global Grid",
                EndpointDomain::Weather,
                &telemetry.global_weather_meta,
                telemetry.global_weather.zone_badges.len(),
                3 * 3600,
                false,
            ),
            make_row(
                "gibs_sat_weather",
                "NASA GIBS Sat Clouds/IR",
                EndpointDomain::Weather,
                &telemetry.sat_weather_meta,
                usize::from(telemetry.global_sat_weather.has_imerg)
                    + usize::from(telemetry.global_sat_weather.has_sat_clouds),
                3 * 3600,
                false,
            ),
            make_row(
                "awc_metar",
                "AWC Surface METAR",
                EndpointDomain::Weather,
                &telemetry.weather_stations_meta,
                telemetry.weather_stations.len(),
                3600,
                false,
            ),
            make_row(
                "nws_severe",
                "NOAA NWS Severe Alerts",
                EndpointDomain::Weather,
                &telemetry.weather_meta,
                telemetry.weather_warnings.len(),
                1800,
                false,
            ),
            make_row(
                "blitzortung_lightning",
                "Blitzortung Lightning WS",
                EndpointDomain::Weather,
                &telemetry.lightning_meta,
                telemetry.lightning.len(),
                900,
                false,
            ),
            make_row(
                "usgs_quakes",
                "USGS Earthquakes",
                EndpointDomain::Weather,
                &telemetry.quake_meta,
                telemetry.earthquakes.len(),
                1800,
                false,
            ),
            make_row(
                "hazards.emsc",
                "EMSC Rapid Earthquakes",
                EndpointDomain::Weather,
                &telemetry.emsc_meta,
                telemetry.earthquakes.iter().filter(|q| q.id.starts_with("emsc:")).count(),
                900,
                false,
            ),
            make_row(
                "hazards.smithsonian",
                "Smithsonian Weekly Volcano",
                EndpointDomain::HazardsNews,
                &telemetry.smithsonian_meta,
                telemetry.global_events.iter().filter(|e| e.id.starts_with("gvp:")).count(),
                21600,
                false,
            ),
            make_row(
                "weather.sensor_community",
                "Sensor.Community PM2.5",
                EndpointDomain::Weather,
                &telemetry.sensor_comm_meta,
                telemetry.air_quality_stations.iter().filter(|s| s.id.starts_with("sc:")).count(),
                3600,
                false,
            ),
            make_row(
                "hazards.openmeteo_flood",
                "Open-Meteo River Floods",
                EndpointDomain::Weather,
                &telemetry.flood_meta,
                telemetry.river_floods.len(),
                86400,
                false,
            ),
            // HAZARDS & OSINT
            make_row(
                "eonet_gdacs_events",
                "EONET / GDACS Hazards",
                EndpointDomain::HazardsNews,
                &telemetry.events_meta,
                telemetry.global_events.len(),
                3600,
                false,
            ),
            make_row(
                "world_news_rss",
                "Geolocated World News",
                EndpointDomain::HazardsNews,
                &telemetry.news_meta,
                telemetry.news_items.len(),
                3600,
                false,
            ),
            make_row(
                "ioda_outages",
                "IODA / CF Net Outages",
                EndpointDomain::HazardsNews,
                &telemetry.outage_meta,
                telemetry.internet_outages.len(),
                3600,
                false,
            ),
            make_row(
                "gpsjam_ew",
                "GPSJam GNSS EW Zones",
                EndpointDomain::HazardsNews,
                &telemetry.gpsjam_meta,
                telemetry.gps_jam_zones.len(),
                12 * 3600,
                false,
            ),
            // INFRASTRUCTURE, ENERGY & FINANCE
            make_row(
                "power_plants",
                "Nuclear & Power Grid",
                EndpointDomain::InfraEnergy,
                &telemetry.energy_meta,
                telemetry.power_plants.len(),
                24 * 3600,
                false,
            ),
            make_row(
                "safecast_radiation",
                "Safecast Radiation",
                EndpointDomain::InfraEnergy,
                &telemetry.radiation_meta,
                telemetry.radiation_sensors.len(),
                6 * 3600,
                false,
            ),
            make_row(
                "global_finance",
                "Global Finance & Macro",
                EndpointDomain::InfraEnergy,
                &telemetry.finance_meta,
                telemetry.financial_hubs.len(),
                3600,
                false,
            ),
            make_row(
                "peeringdb_datacenters",
                "PeeringDB Datacenters",
                EndpointDomain::InfraEnergy,
                &telemetry.datacenters_meta,
                telemetry.datacenters.len(),
                12 * 3600,
                false,
            ),
            make_row(
                "openaq_air",
                "OpenAQ v3 Air Sensors",
                EndpointDomain::InfraEnergy,
                &telemetry.openaq_meta,
                telemetry.air_quality_stations.len(),
                6 * 3600,
                config.openaq_api_key.is_none(),
            ),
            // PHASE 5: REGIONAL ENERGY GRIDS, GAS & BGP ROUTING
            make_row(
                "energy.energinet",
                "Energinet Denmark Grid",
                EndpointDomain::InfraEnergy,
                &telemetry.energinet_meta,
                telemetry
                    .grid_nodes
                    .iter()
                    .filter(|n| n.kind == crate::feeds::research_beta::GridNodeKind::EnerginetDk)
                    .count(),
                1800,
                false,
            ),
            make_row(
                "energy.ukpn",
                "UK Power Networks Faults",
                EndpointDomain::InfraEnergy,
                &telemetry.ukpn_meta,
                telemetry
                    .grid_nodes
                    .iter()
                    .filter(|n| n.kind == crate::feeds::research_beta::GridNodeKind::UkpnFault)
                    .count(),
                1800,
                false,
            ),
            make_row(
                "energy.entsog",
                "ENTSOG EU Gas Flows",
                EndpointDomain::InfraEnergy,
                &telemetry.entsog_meta,
                telemetry
                    .grid_nodes
                    .iter()
                    .filter(|n| n.kind == crate::feeds::research_beta::GridNodeKind::EntsogGas)
                    .count(),
                7200,
                false,
            ),
            make_row(
                "intel.ripe_ris",
                "RIPE RIS Live BGP Churn",
                EndpointDomain::InfraEnergy,
                &telemetry.ripe_ris_meta,
                telemetry
                    .grid_nodes
                    .iter()
                    .filter(|n| n.kind == crate::feeds::research_beta::GridNodeKind::RipeRisBgp)
                    .count(),
                1800,
                !relay_enabled,
            ),
            // PHASE 6: DEEP SPACE, FIREBALLS & MULTI-MESSENGER ASTRONOMY
            make_row(
                "space.jpl_fireballs",
                "NASA/JPL Bolide Fireballs",
                EndpointDomain::Space,
                &telemetry.fireball_meta,
                telemetry
                    .deep_space_events
                    .iter()
                    .filter(|e| e.kind == crate::feeds::research_beta::DeepSpaceKind::JplFireball)
                    .count(),
                86400,
                false,
            ),
            make_row(
                "space.jpl_sentry",
                "NASA/JPL Sentry Impact Risk",
                EndpointDomain::Space,
                &telemetry.sentry_meta,
                telemetry
                    .deep_space_events
                    .iter()
                    .filter(|e| e.kind == crate::feeds::research_beta::DeepSpaceKind::JplSentry)
                    .count(),
                172800,
                false,
            ),
            make_row(
                "space.gracedb_gwosc",
                "LIGO/Virgo GraceDB & GWOSC",
                EndpointDomain::Space,
                &telemetry.gw_meta,
                telemetry
                    .deep_space_events
                    .iter()
                    .filter(|e| e.kind == crate::feeds::research_beta::DeepSpaceKind::GravitationalWave)
                    .count(),
                14400,
                false,
            ),
            make_row(
                "space.fink",
                "Fink Optical Transients",
                EndpointDomain::Space,
                &telemetry.fink_meta,
                telemetry
                    .deep_space_events
                    .iter()
                    .filter(|e| e.kind == crate::feeds::research_beta::DeepSpaceKind::FinkTransient)
                    .count(),
                14400,
                false,
            ),
            // PHASE 7: CLIMATE BASELINES, HUMANITARIAN & DEMOGRAPHICS
            make_row(
                "climate.nsidc_noaa",
                "NSIDC Sea Ice & NOAA GML",
                EndpointDomain::Weather,
                &telemetry.climate_meta,
                usize::from(telemetry.climate_baseline.arctic_ice_mkm2.is_some())
                    + usize::from(telemetry.climate_baseline.antarctic_ice_mkm2.is_some())
                    + usize::from(telemetry.climate_baseline.co2_ppm.is_some())
                    + usize::from(telemetry.climate_baseline.ch4_ppb.is_some()),
                172800,
                false,
            ),
            make_row(
                "hazards.ifrc_go",
                "IFRC GO Emergencies",
                EndpointDomain::HazardsNews,
                &telemetry.ifrc_meta,
                telemetry
                    .humanitarian_alerts
                    .iter()
                    .filter(|h| h.source_kind.contains("IFRC"))
                    .count(),
                14400,
                false,
            ),
            make_row(
                "hazards.who_don",
                "WHO Disease Outbreak News",
                EndpointDomain::HazardsNews,
                &telemetry.who_meta,
                telemetry
                    .humanitarian_alerts
                    .iter()
                    .filter(|h| h.source_kind.contains("WHO"))
                    .count(),
                14400,
                false,
            ),
            make_row(
                "intel.unhcr_worldbank",
                "UNHCR & World Bank Context",
                EndpointDomain::HazardsNews,
                &telemetry.unhcr_wb_meta,
                telemetry.country_refs.len(),
                259200,
                false,
            ),
            // PHASE 8: BORDERS, GBFS, FUEL/EV, CITY ACTIVITY & BIOSPHERE
            make_row(
                "mobility.cbp_borders",
                "US CBP Border Wait Times",
                EndpointDomain::InfraEnergy,
                &telemetry.cbp_meta,
                telemetry
                    .ground_activities
                    .iter()
                    .filter(|a| a.kind == crate::feeds::research_beta::GroundActivityKind::CbpBorder)
                    .count(),
                3600,
                false,
            ),
            make_row(
                "mobility.gbfs",
                "GBFS Shared Mobility",
                EndpointDomain::InfraEnergy,
                &telemetry.gbfs_meta,
                telemetry
                    .ground_activities
                    .iter()
                    .filter(|a| a.kind == crate::feeds::research_beta::GroundActivityKind::GbfsHub)
                    .count(),
                259200,
                false,
            ),
            make_row(
                "mobility.fuel_ev",
                "French Live Fuel (Etalab)",
                EndpointDomain::InfraEnergy,
                &telemetry.fuel_ev_meta,
                telemetry
                    .ground_activities
                    .iter()
                    .filter(|a| {
                        matches!(
                            a.kind,
                            crate::feeds::research_beta::GroundActivityKind::FrenchFuel
                                | crate::feeds::research_beta::GroundActivityKind::NdwEv
                        )
                    })
                    .count(),
                7200,
                false,
            ),
            make_row(
                "mobility.city_activity",
                "Seattle 911 & Melbourne Ped",
                EndpointDomain::HazardsNews,
                &telemetry.city_activity_meta,
                telemetry
                    .ground_activities
                    .iter()
                    .filter(|a| {
                        matches!(
                            a.kind,
                            crate::feeds::research_beta::GroundActivityKind::SeattleFire
                                | crate::feeds::research_beta::GroundActivityKind::MelbournePed
                        )
                    })
                    .count(),
                3600,
                false,
            ),
            make_row(
                "biosphere.observations",
                "Biosphere (iNat/GBIF/OBIS/BW)",
                EndpointDomain::Weather,
                &telemetry.biosphere_meta,
                telemetry.bio_sightings.len(),
                7200,
                false,
            ),
            // WAVE 2: ENRICHMENT, RF/IONOSPHERE, FRONTIER SPACE, DEEP EARTH & CYBER OSINT
            make_row(
                "wave2.aviation_enrichment",
                "Aviation SIGMETs, TFRs & Special",
                EndpointDomain::AviationSea,
                &telemetry.wave2.enrichment_meta,
                telemetry.wave2.sigmets.len()
                    + telemetry.wave2.faa_tfrs.len()
                    + telemetry.wave2.special_aircraft.len(),
                1800,
                false,
            ),
            make_row(
                "wave2.wspr_ionosphere",
                "WSPR HF Arcs, Ionosonde & D-RAP",
                EndpointDomain::Space,
                &telemetry.wave2.rf_meta,
                telemetry.wave2.wspr_arcs.len() + telemetry.wave2.ionosondes.len(),
                1800,
                false,
            ),
            make_row(
                "wave2.frontier_space",
                "GMN Meteors, IceCube Neutrinos & GRBs",
                EndpointDomain::Space,
                &telemetry.wave2.frontier_space_meta,
                telemetry.wave2.meteor_streaks.len()
                    + telemetry.wave2.neutrino_alerts.len()
                    + telemetry.wave2.grb_catalog.len(),
                14400,
                false,
            ),
            make_row(
                "wave2.deep_earth",
                "Geomag, Vedur, Icebergs, Floods & Pop",
                EndpointDomain::HazardsNews,
                &telemetry.wave2.deep_earth_meta,
                telemetry.wave2.geomag_obs.len()
                    + telemetry.wave2.vedur_quakes.len()
                    + telemetry.wave2.icebergs.len()
                    + telemetry.wave2.uk_floods.len()
                    + telemetry.wave2.river_gauges.len(),
                3600,
                false,
            ),
            make_row(
                "wave2.osint_cyber",
                "GDELT, Tor, Bitnodes, Ransomware & IXPs",
                EndpointDomain::HazardsNews,
                &telemetry.wave2.osint_meta,
                telemetry.wave2.gdelt_events.len()
                    + telemetry.wave2.cyber_nodes.len()
                    + telemetry.wave2.bitnodes_clusters.len()
                    + telemetry.wave2.lightning_hubs.len(),
                3600,
                false,
            ),
        ];

        if config.world_cams {
            let (items,pending,failures)=crate::cam_client::health(ctx);
            endpoints.push(EndpointHealthRow {
                id: "world_cams", name:"World Cams · catalogue", domain:EndpointDomain::InfraEnergy,
                status: if items>0 {FeedStatus::Live} else if pending>0 {FeedStatus::Connecting} else {FeedStatus::Offline},
                source: if relay_enabled {"terra-relay /api/cameras".into()} else {"Public camera networks".into()},
                transport, item_count:items, age_secs:None, stale:false,
                last_error: (!failures.is_empty()).then(||format!("Catalogue refresh failed for {}",failures.join(", "))),
                optional_key_missing:false,
            });
        }
        let mut ok_count = 0usize;
        let mut warn_count = 0usize;
        let mut down_count = 0usize;
        let mut hydrated_feeds = 0usize;
        for row in &endpoints {
            if row.status != FeedStatus::Connecting {
                hydrated_feeds += 1;
            }
            if row.is_down() {
                down_count += 1;
            } else if row.is_issue() {
                warn_count += 1;
            } else if row.is_ok() {
                ok_count += 1;
            }
        }

        let relay_url_masked = config
            .relay_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(redact_secrets)
            .unwrap_or_else(|| "Direct upstream mode (no terra-relay URL configured)".to_string());

        let vector_source_summary = if telemetry.vector_scene.valid {
            format!(
                "MVT/PMTiles z{} · {} scene tiles ({} RAM cached)",
                telemetry.vector_scene.zoom,
                telemetry.vector_scene.tile_count,
                telemetry.vector_tile_cache.len()
            )
        } else if telemetry.openfreemap_tile_template.is_some() {
            format!(
                "OpenFreeMap ready · {} RAM cached",
                telemetry.vector_tile_cache.len()
            )
        } else {
            format!("Idle (orbital zoom) · {} RAM cached", telemetry.vector_tile_cache.len())
        };

        let sat_cache_summary = format!(
            "{} / {} GPU atlas slots ({} in-flight)",
            telemetry.sat_tiles.resident.len(),
            SAT_ATLAS_LAYERS,
            telemetry.sat_tiles.inflight.len()
        );

        let total_feeds = endpoints.len();
        let (
            relay_connected,
            legacy_relay,
            relay_version,
            uptime_label,
            rtt_ms,
            backend_hyd_warm,
            backend_hyd_total,
            hydration_complete,
            cache_summary,
            pmtiles_ready,
            db_status,
            db_connected,
            history_span_label,
            history_rows_summary,
            history_storage_label,
            history_storage_frac,
            history_retention_label,
        ) = if let Some(ref bs) = telemetry.backend_status {
            let up = if bs.uptime_s >= 3600 {
                format!("{}h {}m", bs.uptime_s / 3600, (bs.uptime_s % 3600) / 60)
            } else {
                format!("{}m {}s", bs.uptime_s / 60, bs.uptime_s % 60)
            };
            let total_reqs = bs.cache.hits + bs.cache.misses;
            let hit_pct = if total_reqs > 0 {
                (bs.cache.hits as f64 * 100.0) / total_reqs as f64
            } else {
                0.0
            };
            let ram_mb = bs.cache.ram_bytes as f64 / (1024.0 * 1024.0);
            let disk_mb = bs.cache.disk_bytes as f64 / (1024.0 * 1024.0);
            let cache_str = format!(
                "{hit_pct:.0}% hit · {} keys · {ram_mb:.1} MiB RAM · {disk_mb:.0} MiB disk · {} stale",
                bs.cache.entries, bs.cache.stale_served
            );
            let (db_str, db_conn, span_lbl, rows_lbl, stor_lbl, stor_frac, ret_lbl) =
                if let Some(ref h) = bs.history {
                    if h.connected {
                        let span_s = if h.oldest_unix > 0 && h.newest_unix >= h.oldest_unix {
                            (h.newest_unix - h.oldest_unix) as u64
                        } else {
                            0
                        };
                        let span_str = if span_s >= 365 * 86400 {
                            format!("{}y {}d", span_s / (365 * 86400), (span_s % (365 * 86400)) / 86400)
                        } else if span_s >= 86400 {
                            format!("{}d {}h", span_s / 86400, (span_s % 86400) / 3600)
                        } else if span_s >= 3600 {
                            format!("{}h {}m", span_s / 3600, (span_s % 3600) / 60)
                        } else {
                            format!("{}m", span_s / 60)
                        };
                        let since_str = chrono::DateTime::from_timestamp(h.oldest_unix, 0)
                            .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
                            .unwrap_or_else(|| "Initializing".to_string());
                        let fmt_k = |n: u64| {
                            if n >= 1_000_000 {
                                format!("{:.2}M", n as f64 / 1_000_000.0)
                            } else if n >= 1_000 {
                                format!("{:.1}k", n as f64 / 1_000.0)
                            } else {
                                format!("{n}")
                            }
                        };
                        let db_mb = h.total_bytes as f64 / (1024.0 * 1024.0);
                        let nvme_gb = h.nvme_free_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                        let budget_bytes = 40.0 * 1024.0 * 1024.0 * 1024.0;
                        let frac = ((h.total_bytes as f64) / budget_bytes).clamp(0.0, 1.0) as f32;
                        let comp_txt = if h.chunks_compressed > 0 {
                            format!("{}/{} chunks · {:.1}x comp", h.chunks_compressed, h.chunks_total, h.compression_ratio)
                        } else {
                            format!("{} active chunks", h.chunks_total)
                        };
                        let nvme_txt = if nvme_gb > 0.1 {
                            format!(" · {nvme_gb:.0} GiB NVMe free")
                        } else {
                            String::new()
                        };
                        (
                            format!("CONNECTED · {} · LOGGING LIVE", h.pg_version),
                            true,
                            format!("{span_str} · Since {since_str}"),
                            format!(
                                "{} total ({} metrics · {} events · {} tracks · {} H3)",
                                fmt_k(h.total_rows),
                                fmt_k(h.metric_rows),
                                fmt_k(h.event_rows),
                                fmt_k(h.track_rows),
                                fmt_k(h.rollup_rows),
                            ),
                            format!("{db_mb:.1} MiB / 40 GiB 5y budget · {comp_txt}{nvme_txt}"),
                            frac,
                            h.retention_summary.clone(),
                        )
                    } else if bs.db_status == "connecting" {
                        (
                            "Connecting to TimescaleDB...".to_string(),
                            false,
                            String::new(),
                            String::new(),
                            String::new(),
                            0.0,
                            h.retention_summary.clone(),
                        )
                    } else {
                        (
                            "Optional · RAM + NVMe cache active".to_string(),
                            false,
                            String::new(),
                            String::new(),
                            String::new(),
                            0.0,
                            String::new(),
                        )
                    }
                } else if bs.db_status == "not_wired" || bs.db_status.is_empty() {
                    (
                        "Optional · RAM + NVMe cache active".to_string(),
                        false,
                        String::new(),
                        String::new(),
                        String::new(),
                        0.0,
                        String::new(),
                    )
                } else {
                    (
                        bs.db_status.clone(),
                        bs.db_status == "connected",
                        String::new(),
                        String::new(),
                        String::new(),
                        0.0,
                        String::new(),
                    )
                };
            (
                bs.connected,
                bs.legacy_relay,
                bs.version.clone(),
                up,
                if bs.rtt_ms > 0 { Some(bs.rtt_ms) } else { None },
                if bs.hydration.total > 0 {
                    bs.hydration.warm as usize
                } else {
                    hydrated_feeds
                },
                if bs.hydration.total > 0 {
                    bs.hydration.total as usize
                } else {
                    total_feeds
                },
                bs.hydration.complete,
                cache_str,
                Some(bs.pmtiles_ready),
                db_str,
                db_conn,
                span_lbl,
                rows_lbl,
                stor_lbl,
                stor_frac,
                ret_lbl,
            )
        } else {
            (
                false,
                false,
                "—".to_string(),
                "—".to_string(),
                None,
                hydrated_feeds,
                total_feeds,
                hydrated_feeds >= total_feeds && total_feeds > 0,
                "Awaiting /api/system/status".to_string(),
                None,
                "Awaiting relay connection".to_string(),
                false,
                String::new(),
                String::new(),
                String::new(),
                0.0,
                String::new(),
            )
        };

        Self {
            endpoints,
            backend: BackendStatusView {
                relay_enabled,
                relay_connected,
                legacy_relay,
                relay_version,
                uptime_label,
                rtt_ms,
                relay_url_masked,
                hydrated_feeds: backend_hyd_warm,
                total_feeds: backend_hyd_total,
                hydration_complete,
                cache_summary,
                pmtiles_ready,
                db_status,
                db_connected,
                history_span_label,
                history_rows_summary,
                history_storage_label,
                history_storage_frac,
                history_retention_label,
                vector_source_summary,
                sat_cache_summary,
            },
            client: ClientStatusView {
                transport_label: if relay_enabled { "Relay" } else { "Direct" },
                quality_preset_label: config.quality_preset.label(),
                fps,
                vector_ram_tiles: telemetry.vector_tile_cache.len(),
                vector_ram_cap: DEFAULT_RAM_VTILE_CAPACITY,
                sat_atlas_tiles: telemetry.sat_tiles.resident.len(),
                sat_atlas_cap: SAT_ATLAS_LAYERS,
                local_radar_valid: telemetry.local_radar.valid,
                local_radar_zoom: telemetry.local_radar.zoom,
                local_radar_cached_frames: telemetry.radar_local_frames.len(),
                aircraft_count: telemetry.aircraft.len(),
                ship_count: telemetry.ships.len(),
                sat_count: telemetry.satellites.len(),
            },
            ok_count,
            warn_count,
            down_count,
        }
    }

    pub(crate) fn status_pill_text_and_color(&self, pal: &HudPalette) -> (String, Color32) {
        if self.down_count > 0 {
            (format!("SYS {} DOWN", self.down_count), pal.err)
        } else if self.warn_count > 0 {
            (format!("SYS {} WARN", self.warn_count), pal.warn)
        } else {
            (
                format!("SYS OK {}/{}", self.ok_count, self.endpoints.len()),
                pal.ok,
            )
        }
    }
}

/// Redacts API keys, tokens, passwords, Bearer credentials, and URL userinfo from any text
/// before rendering or copying T3 diagnostic prompts.
pub(crate) fn redact_secrets(raw: &str) -> String {
    let mut out = raw.replace(['\r', '\n'], " ");

    // 1. Redact URL credentials: scheme://user:pass@host -> scheme://[REDACTED]@host
    for scheme in ["https://", "http://", "wss://", "ws://"] {
        let mut search_from = 0usize;
        while let Some(rel) = out[search_from..].find(scheme) {
            let start = search_from + rel + scheme.len();
            let rest = &out[start..];
            let end_of_authority = rest
                .find(|c: char| c == '/' || c == '?' || c.is_whitespace() || c == '"' || c == '\'')
                .unwrap_or(rest.len());
            if let Some(at_pos) = rest[..end_of_authority].rfind('@') {
                out.replace_range(start..(start + at_pos), "[REDACTED]");
                search_from = start + "[REDACTED]@".len();
            } else {
                search_from = start + end_of_authority;
            }
        }
    }

    // 2. Redact Bearer / Token authorization values
    for prefix in ["Bearer ", "bearer ", "BEARER ", "Token ", "token "] {
        let mut search_from = 0usize;
        while let Some(rel) = out[search_from..].find(prefix) {
            let val_start = search_from + rel + prefix.len();
            let rest = &out[val_start..];
            let val_len = rest
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',' || c == ';')
                .unwrap_or(rest.len());
            if val_len > 0 && &rest[..val_len] != "[REDACTED]" {
                out.replace_range(val_start..(val_start + val_len), "[REDACTED]");
                search_from = val_start + "[REDACTED]".len();
            } else {
                search_from = val_start + val_len;
            }
        }
    }

    // 3. Redact sensitive query/key-value parameters (case-insensitive)
    const SENSITIVE_KEYS: &[&str] = &[
        "api_key=",
        "apikey=",
        "map_key=",
        "access_token=",
        "auth_token=",
        "appid=",
        "token=",
        "secret=",
        "password=",
        "passwd=",
        "key=",
        "auth=",
    ];
    let mut i = 0usize;
    while i < out.len() {
        let lower_tail = out[i..].to_ascii_lowercase();
        let mut matched_len: Option<usize> = None;
        for pat in SENSITIVE_KEYS {
            if lower_tail.starts_with(pat) {
                // Ensure parameter boundary so we don't match middle of unrelated words (e.g. monkey=)
                let prev_ok = if i == 0 {
                    true
                } else {
                    matches!(
                        out[..i].chars().last(),
                        Some('?' | '&' | ';' | ' ' | '"' | '\'' | '(' | ',')
                    )
                };
                if prev_ok {
                    matched_len = Some(pat.len());
                    break;
                }
            }
        }
        if let Some(plen) = matched_len {
            let val_start = i + plen;
            let rest = &out[val_start..];
            let val_len = rest
                .find(|c: char| {
                    c == '&' || c == '#' || c.is_whitespace() || c == '"' || c == '\'' || c == ')'
                })
                .unwrap_or(rest.len());
            if val_len > 0 && &rest[..val_len] != "[REDACTED]" {
                out.replace_range(val_start..(val_start + val_len), "[REDACTED]");
                i = val_start + "[REDACTED]".len();
            } else {
                i = val_start + val_len;
            }
        } else {
            let ch_len = out[i..].chars().next().map_or(1, char::len_utf8);
            i += ch_len;
        }
    }

    out.trim().to_string()
}

/// Formats the single-line copyable T3 fix prompt with all secrets/tokens redacted.
pub(crate) fn format_t3_fix_line(row: &EndpointHealthRow) -> String {
    let src = crate::feeds::health::redact_sensitive(&redact_secrets(&row.source)).replace('"', "'");
    let err =
        crate::feeds::health::redact_sensitive(&redact_secrets(&row.root_cause_plain())).replace('"', "'");
    if let Some(spec) = crate::feeds::health::ENDPOINT_SPECS
        .iter()
        .find(|s| s.id == row.id)
    {
        let route = spec.relay_route.unwrap_or("direct");
        return format!(
            "T3 FIX [{}] route={} upstream={} source={} error=\"{}\" transport={} owner={} client={} task=\"Reproduce, fix or replace this endpoint; preserve fallback; add parser/route test.\"",
            row.id, route, spec.upstream_host, src, err, row.transport, spec.owner_backend, spec.owner_client
        );
    }
    format!(
        "T3 FIX [{}] source={} error=\"{}\" transport={} client=src/feeds/mod.rs task=\"Reproduce, fix or replace this endpoint; preserve fallback; add parser/route test.\"",
        row.id, src, err, row.transport
    )
}

/// Formats all active issues as newline-separated copyable T3 fix lines.
pub(crate) fn format_all_t3_fix_lines(rows: &[EndpointHealthRow]) -> String {
    rows.iter()
        .filter(|r| r.is_issue())
        .map(format_t3_fix_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Copy text to clipboard via egui + Web Clipboard API on WASM, and store in selectable fallback box.
fn copy_text_with_fallback(ctx: &Context, text: String) {
    ctx.copy_text(text.clone());

    #[cfg(target_arch = "wasm32")]
    {
        if let Some(win) = web_sys::window() {
            let nav = win.navigator();
            let clip = nav.clipboard();
            let _ = clip.write_text(&text);
        }
    }

    ctx.data_mut(|d| {
        d.insert_temp(Id::new("terra_status_copy_buffer"), Some(text));
    });
}

/// Handle `F8` toggle key (and `Esc` close when drawer is open).
pub(crate) fn handle_health_drawer_hotkeys(ctx: &Context) {
    let open_id = Id::new("terra_health_drawer_open");
    let f8_pressed = ctx.input(|i| i.key_pressed(Key::F8));
    if f8_pressed {
        ctx.data_mut(|d| {
            let cur = d.get_temp::<bool>(open_id).unwrap_or(false);
            d.insert_temp(open_id, !cur);
        });
        return;
    }
    let is_open = ctx.data_mut(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    if is_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
        ctx.data_mut(|d| d.insert_temp(open_id, false));
    }
}

/// Compact top-bar indicator pill (`SYS OK n/n`, `SYS N WARN`, `SYS N DOWN`) toggling `[F8]` drawer.
pub(crate) fn draw_top_bar_health_pill(
    ctx: &Context,
    ui: &mut Ui,
    health: &HealthViewData,
    pal: &HudPalette,
) {
    let open_id = Id::new("terra_health_drawer_open");
    let is_open = ctx.data_mut(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    let (label, col) = health.status_pill_text_and_color(pal);

    let pill = Button::new(
        RichText::new(label)
            .font(FontId::monospace(9.8_f32))
            .color(col)
            .strong(),
    )
    .fill(if is_open { pal.bg_active } else { pal.bg_deep })
    .stroke(Stroke::new(1.0_f32, col))
    .corner_radius(CornerRadius::same(1))
    .min_size(Vec2::new(0.0_f32, 18.0_f32));

    if ui
        .add(pill)
        .on_hover_text("Toggle System & Endpoint Health Monitor [F8]")
        .clicked()
    {
        ctx.data_mut(|d| d.insert_temp(open_id, !is_open));
    }
}

pub(crate) fn is_health_drawer_open(ctx: &Context) -> bool {
    ctx.data_mut(|d| {
        d.get_temp::<bool>(Id::new("terra_health_drawer_open"))
            .unwrap_or(false)
    })
}

pub(crate) fn toggle_health_drawer(ctx: &Context) {
    let open_id = Id::new("terra_health_drawer_open");
    ctx.data_mut(|d| {
        let cur = d.get_temp::<bool>(open_id).unwrap_or(false);
        d.insert_temp(open_id, !cur);
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum StatusFilter {
    #[default]
    All,
    Issues,
    Stale,
    Ok,
}

/// Main 4-section System & Endpoint Health Monitor Drawer (`520 pt` wide, theme-harmonized).
pub(crate) fn draw_health_monitor_drawer(
    ctx: &Context,
    config: &AppConfig,
    health: &HealthViewData,
    pal: &HudPalette,
    hud_w: f32,
    hud_h: f32,
) {
    let open_id = Id::new("terra_health_drawer_open");
    let mut is_open = ctx.data_mut(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    if !is_open {
        return;
    }

    let status_filter_id = Id::new("terra_health_status_filter");
    let domain_filter_id = Id::new("terra_health_domain_filter");
    let expanded_id_key = Id::new("terra_health_expanded_ep");
    let copy_buf_id = Id::new("terra_status_copy_buffer");

    let mut status_filter = ctx
        .data_mut(|d| d.get_temp::<StatusFilter>(status_filter_id))
        .unwrap_or(StatusFilter::All);
    let mut domain_filter = ctx
        .data_mut(|d| d.get_temp::<Option<EndpointDomain>>(domain_filter_id))
        .unwrap_or(None);
    let mut expanded_ep = ctx
        .data_mut(|d| d.get_temp::<Option<String>>(expanded_id_key))
        .unwrap_or(None);
    let mut copy_buffer = ctx
        .data_mut(|d| d.get_temp::<Option<String>>(copy_buf_id))
        .unwrap_or(None);

    let drawer_w = 524.0_f32.min((hud_w - 32.0_f32).max(320.0_f32));
    let max_drawer_h = (hud_h - 110.0_f32).max(260.0_f32);

    let area_resp = Area::new(Id::new("terra_health_monitor_drawer"))
        .anchor(Align2::RIGHT_TOP, Vec2::new(-10.0_f32, 36.0_f32))
        .order(Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            panel_frame(config.theme, pal).show(ui, |ui| {
                ui.set_width(drawer_w);
                ui.spacing_mut().item_spacing.y = 6.0_f32;

                // Drawer Header
                ui.horizontal(|ui| {
                    let (pill_txt, pill_col) = health.status_pill_text_and_color(pal);
                    ui.label(
                        RichText::new("SYS // ENDPOINT & RUNTIME HEALTH MONITOR [F8]")
                            .font(FontId::monospace(10.5_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );
                    draw_provenance_badge(ui, &pill_txt, pill_col);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close_btn = Button::new(
                            RichText::new("[×]")
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.text_dim),
                        )
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim))
                        .min_size(Vec2::new(22.0_f32, 18.0_f32));
                        if ui.add(close_btn).on_hover_text("Close Health Monitor [F8]").clicked() {
                            is_open = false;
                        }
                    });
                });

                draw_hsep(ui, pal);

                ScrollArea::vertical()
                    .id_salt("terra_health_drawer_scroll")
                    .min_scrolled_height((max_drawer_h - 46.0_f32).max(400.0_f32))
                    .max_height((max_drawer_h - 42.0_f32).max(400.0_f32))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0_f32;

                        // ====================================================
                        // SECTION 1: ACTIVE ISSUES & COPYABLE T3 FIX PROMPTS
                        // ====================================================
                        let issues: Vec<&EndpointHealthRow> = health
                            .endpoints
                            .iter()
                            .filter(|r| r.is_issue())
                            .collect();

                        section_box(ui, pal, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "1. ACTIVE ISSUES & T3 FIX PROMPTS  [{}]",
                                        issues.len()
                                    ))
                                    .font(FontId::monospace(9.4_f32))
                                    .color(if issues.is_empty() {
                                        pal.ok
                                    } else if health.down_count > 0 {
                                        pal.err
                                    } else {
                                        pal.warn
                                    })
                                    .strong(),
                                );
                                if !issues.is_empty() {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let all_btn = Button::new(
                                            RichText::new("[COPY ALL ISSUES]")
                                                .font(FontId::monospace(8.4_f32))
                                                .color(pal.accent_bright)
                                                .strong(),
                                        )
                                        .fill(pal.bg_active)
                                        .stroke(Stroke::new(1.0_f32, pal.accent))
                                        .min_size(Vec2::new(0.0_f32, 17.0_f32));
                                        if ui.add(all_btn).clicked() {
                                            let all_txt = format_all_t3_fix_lines(&health.endpoints);
                                            copy_text_with_fallback(ctx, all_txt.clone());
                                            copy_buffer = Some(all_txt);
                                        }
                                    });
                                }
                            });

                            if issues.is_empty() {
                                ui.label(
                                    RichText::new("✓ All active endpoints healthy")
                                        .font(FontId::monospace(9.5_f32))
                                        .color(pal.ok)
                                        .strong(),
                                );
                            } else {
                                for row in &issues {
                                    let row_col = if row.is_down() { pal.err } else { pal.warn };
                                    Frame::new()
                                        .fill(pal.bg)
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            Color32::from_rgba_unmultiplied(
                                                row_col.r(),
                                                row_col.g(),
                                                row_col.b(),
                                                120,
                                            ),
                                        ))
                                        .corner_radius(CornerRadius::same(2))
                                        .inner_margin(Margin::symmetric(6, 4))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                let tag = if row.stale && row.status == FeedStatus::Live {
                                                    "STALE"
                                                } else {
                                                    row.status.tag()
                                                };
                                                draw_provenance_badge(ui, tag, row_col);
                                                ui.label(
                                                    RichText::new(row.name)
                                                        .font(FontId::monospace(9.2_f32))
                                                        .color(pal.accent_bright)
                                                        .strong(),
                                                );
                                                ui.label(
                                                    RichText::new(format!("[{}]", row.id))
                                                        .font(FontId::monospace(8.2_f32))
                                                        .color(pal.text_dim),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        let copy_btn = Button::new(
                                                            RichText::new("[COPY T3 FIX]")
                                                                .font(FontId::monospace(8.2_f32))
                                                                .color(pal.accent_bright)
                                                                .strong(),
                                                        )
                                                        .fill(pal.bg_active)
                                                        .stroke(Stroke::new(1.0_f32, row_col))
                                                        .min_size(Vec2::new(0.0_f32, 16.0_f32));
                                                        if ui.add(copy_btn).clicked() {
                                                            let line = format_t3_fix_line(row);
                                                            copy_text_with_fallback(
                                                                ctx,
                                                                line.clone(),
                                                            );
                                                            copy_buffer = Some(line);
                                                        }
                                                    },
                                                );
                                            });
                                            ui.label(
                                                RichText::new(truncate_label(
                                                    &row.root_cause_plain(),
                                                    110,
                                                ))
                                                .font(FontId::monospace(8.4_f32))
                                                .color(pal.text),
                                            );
                                        });
                                }
                            }

                            // Selectable read-only copy fallback box (essential for plain-HTTP browsers without navigator.clipboard)
                            if let Some(mut buf) = copy_buffer.clone() {
                                ui.add_space(2.0_f32);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("COPIED T3 PROMPT (Ctrl+C ready):")
                                            .font(FontId::monospace(8.0_f32))
                                            .color(pal.info),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add(
                                                Button::new(
                                                    RichText::new("[CLEAR]")
                                                        .font(FontId::monospace(7.8_f32))
                                                        .color(pal.text_dim),
                                                )
                                                .fill(pal.bg)
                                                .stroke(Stroke::new(1.0_f32, pal.border_dim)),
                                            )
                                            .clicked()
                                        {
                                            copy_buffer = None;
                                        }
                                    });
                                });
                                if copy_buffer.is_some() {
                                    let is_multi = buf.contains('\n');
                                    let te = if is_multi {
                                        TextEdit::multiline(&mut buf)
                                            .desired_rows(3)
                                            .desired_width(f32::INFINITY)
                                            .font(FontId::monospace(8.0_f32))
                                            .interactive(true)
                                    } else {
                                        TextEdit::singleline(&mut buf)
                                            .desired_width(f32::INFINITY)
                                            .font(FontId::monospace(8.0_f32))
                                            .interactive(true)
                                    };
                                    ui.add(te);
                                }
                            }
                        });

                        // ====================================================
                        // SECTION 2: BACKEND (terra-relay) LIVE STATUS
                        // ====================================================
                        section_box(ui, pal, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("2. BACKEND (TERRA-RELAY) STATUS")
                                        .font(FontId::monospace(9.4_f32))
                                        .color(pal.accent_bright)
                                        .strong(),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !health.backend.relay_enabled {
                                        draw_provenance_badge(ui, "DIRECT UPSTREAM", pal.info);
                                    } else if health.backend.relay_connected {
                                        let tag = if health.backend.legacy_relay {
                                            "LEGACY RELAY".to_string()
                                        } else if let Some(rtt) = health.backend.rtt_ms {
                                            format!("CONNECTED · {rtt}ms")
                                        } else {
                                            "CONNECTED".to_string()
                                        };
                                        let col = if health.backend.legacy_relay {
                                            pal.warn
                                        } else {
                                            pal.ok
                                        };
                                        draw_provenance_badge(ui, &tag, col);
                                    } else {
                                        draw_provenance_badge(ui, "RELAY UNREACHABLE", pal.err);
                                    }
                                });
                            });
                            kv_line(
                                ui,
                                "ENDPOINT",
                                &truncate_label(&health.backend.relay_url_masked, 52),
                                if health.backend.relay_connected {
                                    pal.ok
                                } else if health.backend.relay_enabled {
                                    pal.warn
                                } else {
                                    pal.text_dim
                                },
                                pal,
                            );
                            if health.backend.relay_enabled && health.backend.relay_connected {
                                kv_line(
                                    ui,
                                    "SERVER",
                                    &format!(
                                        "v{} · up {} · PMTiles {}",
                                        health.backend.relay_version,
                                        health.backend.uptime_label,
                                        match health.backend.pmtiles_ready {
                                            Some(true) => "READY",
                                            Some(false) => "LOADING",
                                            None => "—",
                                        }
                                    ),
                                    pal.text,
                                    pal,
                                );
                            }
                            let hyd_frac = if health.backend.total_feeds > 0 {
                                (health.backend.hydrated_feeds as f32
                                    / health.backend.total_feeds as f32)
                                    .clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let hyd_text = if health.backend.hydration_complete {
                                format!(
                                    "All Data Downloaded ({}/{})",
                                    health.backend.hydrated_feeds, health.backend.total_feeds
                                )
                            } else {
                                format!(
                                    "Warming {}/{} feeds",
                                    health.backend.hydrated_feeds, health.backend.total_feeds
                                )
                            };
                            draw_utilization_bar(
                                ui,
                                "HYDRATION",
                                hyd_frac,
                                &hyd_text,
                                if health.backend.hydration_complete {
                                    pal.ok
                                } else {
                                    pal.info
                                },
                                pal,
                            );
                            if health.backend.relay_enabled {
                                kv_line(
                                    ui,
                                    "BACKEND CACHE",
                                    &health.backend.cache_summary,
                                    pal.text,
                                    pal,
                                );
                                kv_line(
                                    ui,
                                    "DATABASE",
                                    &health.backend.db_status,
                                    if health.backend.db_connected {
                                        pal.ok
                                    } else {
                                        pal.text_dim
                                    },
                                    pal,
                                );
                                if health.backend.db_connected {
                                    kv_line(
                                        ui,
                                        "HISTORY SPAN",
                                        &health.backend.history_span_label,
                                        pal.accent_bright,
                                        pal,
                                    );
                                    kv_line(
                                        ui,
                                        "ARCHIVED ROWS",
                                        &health.backend.history_rows_summary,
                                        pal.text,
                                        pal,
                                    );
                                    draw_utilization_bar(
                                        ui,
                                        "ARCHIVE NVME",
                                        health.backend.history_storage_frac.max(0.01),
                                        &health.backend.history_storage_label,
                                        pal.ok,
                                        pal,
                                    );
                                    if !health.backend.history_retention_label.is_empty() {
                                        kv_line(
                                            ui,
                                            "RETENTION",
                                            &health.backend.history_retention_label,
                                            pal.text_dim,
                                            pal,
                                        );
                                    }
                                }
                            }
                            kv_line(
                                ui,
                                "VECTOR / PMTILES",
                                &health.backend.vector_source_summary,
                                pal.text,
                                pal,
                            );
                            kv_line(
                                ui,
                                "SATELLITE TILES",
                                &health.backend.sat_cache_summary,
                                pal.text,
                                pal,
                            );
                        });

                        // ====================================================
                        // SECTION 3: CLIENT STATUS (CONCISE & HIGH-SIGNAL)
                        // ====================================================
                        section_box(ui, pal, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("3. CLIENT RUNTIME & CACHE UTILIZATION")
                                        .font(FontId::monospace(9.4_f32))
                                        .color(pal.accent_bright)
                                        .strong(),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let fps_col = if health.client.fps >= 50.0 {
                                        pal.ok
                                    } else if health.client.fps >= 28.0 {
                                        pal.warn
                                    } else {
                                        pal.err
                                    };
                                    ui.label(
                                        RichText::new(format!(
                                            "{:.0} FPS · {} · {}",
                                            health.client.fps.clamp(0.0, 999.0),
                                            health.client.quality_preset_label,
                                            health.client.transport_label.to_ascii_uppercase()
                                        ))
                                        .font(FontId::monospace(8.4_f32))
                                        .color(fps_col)
                                        .strong(),
                                    );
                                });
                            });

                            draw_utilization_bar(
                                ui,
                                "VECTOR RAM",
                                health.client.vector_ram_tiles as f32
                                    / health.client.vector_ram_cap.max(1) as f32,
                                &format!(
                                    "{} / {} tiles",
                                    health.client.vector_ram_tiles, health.client.vector_ram_cap
                                ),
                                pal.info,
                                pal,
                            );
                            draw_utilization_bar(
                                ui,
                                "SAT ATLAS",
                                health.client.sat_atlas_tiles as f32
                                    / health.client.sat_atlas_cap.max(1) as f32,
                                &format!(
                                    "{} / {} layers",
                                    health.client.sat_atlas_tiles, health.client.sat_atlas_cap
                                ),
                                pal.accent,
                                pal,
                            );
                            let radar_str = if health.client.local_radar_valid {
                                format!(
                                    "ACTIVE z{} ({} cached patches)",
                                    health.client.local_radar_zoom,
                                    health.client.local_radar_cached_frames
                                )
                            } else {
                                format!("IDLE ({} cached patches)", health.client.local_radar_cached_frames)
                            };
                            kv_line(ui, "LOCAL RADAR", &radar_str, pal.text, pal);
                            kv_line(
                                ui,
                                "LIVE ENTITIES",
                                &format!(
                                    "{} AIR · {} AIS · {} SAT",
                                    format_commas_u64(health.client.aircraft_count as u64),
                                    format_commas_u64(health.client.ship_count as u64),
                                    format_commas_u64(health.client.sat_count as u64)
                                ),
                                pal.accent_bright,
                                pal,
                            );
                            #[cfg(not(target_arch = "wasm32"))]
                            {
                                kv_line(
                                    ui,
                                    "DISK CACHE CAP",
                                    "512 MiB Vector (vcache) · 1.0 GiB Satellite (rcache)",
                                    pal.text_dim,
                                    pal,
                                );
                            }
                        });

                        // ====================================================
                        // SECTION 4: ALL CONSUMED ENDPOINTS MATRIX
                        // ====================================================
                        section_box(ui, pal, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "4. ALL CONSUMED ENDPOINTS  [{} TOTAL · {} OK · {} WARN · {} DOWN]",
                                    health.endpoints.len(),
                                    health.ok_count,
                                    health.warn_count,
                                    health.down_count
                                ))
                                .font(FontId::monospace(9.4_f32))
                                .color(pal.accent_bright)
                                .strong(),
                            );

                            // Status filter chips
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0_f32, 3.0_f32);
                                for (sf, lbl, col) in [
                                    (StatusFilter::All, "ALL", pal.accent_bright),
                                    (StatusFilter::Issues, "ISSUES", pal.err),
                                    (StatusFilter::Stale, "STALE", pal.warn),
                                    (StatusFilter::Ok, "OK", pal.ok),
                                ] {
                                    let active = status_filter == sf;
                                    let btn = Button::new(
                                        RichText::new(lbl)
                                            .font(FontId::monospace(8.2_f32))
                                            .color(if active { col } else { pal.text_dim })
                                            .strong(),
                                    )
                                    .fill(if active { pal.bg_active } else { pal.bg })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if active { col } else { pal.border_dim },
                                    ))
                                    .min_size(Vec2::new(0.0_f32, 16.0_f32));
                                    if ui.add(btn).clicked() {
                                        status_filter = sf;
                                    }
                                }

                                draw_vsep(ui, pal);

                                // Domain filter chips
                                let all_dom = domain_filter.is_none();
                                let all_dom_btn = Button::new(
                                    RichText::new("ALL DOMAINS")
                                        .font(FontId::monospace(8.0_f32))
                                        .color(if all_dom {
                                            pal.accent_bright
                                        } else {
                                            pal.text_dim
                                        }),
                                )
                                .fill(if all_dom { pal.bg_active } else { pal.bg })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if all_dom { pal.accent } else { pal.border_dim },
                                ))
                                .min_size(Vec2::new(0.0_f32, 16.0_f32));
                                if ui.add(all_dom_btn).clicked() {
                                    domain_filter = None;
                                }

                                for dom in EndpointDomain::ALL {
                                    let active = domain_filter == Some(dom);
                                    let btn = Button::new(
                                        RichText::new(dom.label())
                                            .font(FontId::monospace(8.0_f32))
                                            .color(if active { pal.info } else { pal.text_dim }),
                                    )
                                    .fill(if active { pal.bg_active } else { pal.bg })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if active { pal.info } else { pal.border_dim },
                                    ))
                                    .min_size(Vec2::new(0.0_f32, 16.0_f32));
                                    if ui.add(btn).clicked() {
                                        domain_filter = Some(dom);
                                    }
                                }
                            });

                            draw_hsep(ui, pal);

                            // Compact grouped rows with expandable error detail on click
                            let mut shown_any = false;
                            for dom in EndpointDomain::ALL {
                                if let Some(filter_dom) = domain_filter {
                                    if filter_dom != dom {
                                        continue;
                                    }
                                }
                                let dom_rows: Vec<&EndpointHealthRow> = health
                                    .endpoints
                                    .iter()
                                    .filter(|r| r.domain == dom)
                                    .filter(|r| match status_filter {
                                        StatusFilter::All => true,
                                        StatusFilter::Issues => r.is_issue(),
                                        StatusFilter::Stale => r.stale,
                                        StatusFilter::Ok => r.is_ok(),
                                    })
                                    .collect();
                                if dom_rows.is_empty() {
                                    continue;
                                }
                                shown_any = true;
                                ui.label(
                                    RichText::new(dom.label())
                                        .font(FontId::monospace(8.2_f32))
                                        .color(pal.text_dim)
                                        .strong(),
                                );
                                for row in dom_rows {
                                    let is_exp = expanded_ep.as_deref() == Some(row.id);
                                    let badge_txt = if row.optional_key_missing
                                        && row.last_error.is_none()
                                        && row.item_count == 0
                                    {
                                        "OPT-KEY"
                                    } else if row.stale && row.status == FeedStatus::Live {
                                        "STALE"
                                    } else {
                                        row.status.tag()
                                    };
                                    let badge_col = if row.optional_key_missing
                                        && row.last_error.is_none()
                                        && row.item_count == 0
                                    {
                                        pal.text_dim
                                    } else if row.stale {
                                        pal.warn
                                    } else {
                                        pal.status_color(row.status)
                                    };
                                    let age_str = format_age_compact(row.age_secs);

                                    let row_resp = ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0_f32;
                                        draw_provenance_badge(ui, badge_txt, badge_col);
                                        let name_btn = Button::new(
                                            RichText::new(truncate_label(row.name, 22))
                                                .font(FontId::monospace(8.8_f32))
                                                .color(if is_exp {
                                                    pal.accent_bright
                                                } else {
                                                    pal.text
                                                }),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE);
                                        if ui
                                            .add(name_btn)
                                            .on_hover_text("Click to expand endpoint diagnostics & T3 fix")
                                            .clicked()
                                        {
                                            expanded_ep = if is_exp {
                                                None
                                            } else {
                                                Some(row.id.to_string())
                                            };
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0_f32;
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} items",
                                                        format_commas_u64(row.item_count as u64)
                                                    ))
                                                    .font(FontId::monospace(8.2_f32))
                                                    .color(pal.accent_bright),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} · {}",
                                                        truncate_label(&row.source, 16),
                                                        row.transport
                                                    ))
                                                    .font(FontId::monospace(8.0_f32))
                                                    .color(pal.text_dim),
                                                );
                                                ui.label(
                                                    RichText::new(age_str)
                                                        .font(FontId::monospace(8.2_f32))
                                                        .color(if row.stale {
                                                            pal.warn
                                                        } else {
                                                            pal.text_dim
                                                        }),
                                                );
                                            },
                                        );
                                    });
                                    let _ = row_resp;

                                    if is_exp {
                                        Frame::new()
                                            .fill(pal.bg)
                                            .stroke(Stroke::new(1.0_f32, pal.border_dim))
                                            .corner_radius(CornerRadius::same(2))
                                            .inner_margin(Margin::symmetric(6, 4))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "ID: {} · SOURCE: {} · TRANSPORT: {}",
                                                            row.id, row.source, row.transport
                                                        ))
                                                        .font(FontId::monospace(8.0_f32))
                                                        .color(pal.info),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if ui
                                                                .add(
                                                                    Button::new(
                                                                        RichText::new("[COPY T3 FIX]")
                                                                            .font(FontId::monospace(
                                                                                7.8_f32,
                                                                            ))
                                                                            .color(pal.accent_bright),
                                                                    )
                                                                    .fill(pal.bg_active)
                                                                    .stroke(Stroke::new(
                                                                        1.0_f32,
                                                                        pal.accent,
                                                                    )),
                                                                )
                                                                .clicked()
                                                            {
                                                                let line = format_t3_fix_line(row);
                                                                copy_text_with_fallback(
                                                                    ctx,
                                                                    line.clone(),
                                                                );
                                                                copy_buffer = Some(line);
                                                            }
                                                        },
                                                    );
                                                });
                                                let detail = row
                                                    .last_error
                                                    .as_deref()
                                                    .unwrap_or("No active error recorded.");
                                                ui.label(
                                                    RichText::new(detail)
                                                        .font(FontId::monospace(8.2_f32))
                                                        .color(if row.last_error.is_some() {
                                                            pal.warn
                                                        } else {
                                                            pal.text_dim
                                                        }),
                                                );
                                            });
                                    }
                                }
                            }
                            if !shown_any {
                                ui.label(
                                    RichText::new("No endpoints match the selected filter.")
                                        .font(FontId::monospace(8.8_f32))
                                        .color(pal.text_dim),
                                );
                            }
                        });
                    });
            });
        });

    let painter = ctx.layer_painter(area_resp.response.layer_id);
    paint_panel_chrome(&painter, area_resp.response.rect, config.theme, pal);

    ctx.data_mut(|d| {
        d.insert_temp(open_id, is_open);
        d.insert_temp(status_filter_id, status_filter);
        d.insert_temp(domain_filter_id, domain_filter);
        d.insert_temp(expanded_id_key, expanded_ep);
        d.insert_temp(copy_buf_id, copy_buffer);
    });
}

fn section_box(ui: &mut Ui, pal: &HudPalette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0_f32;
            add_contents(ui);
        });
}

fn kv_line(ui: &mut Ui, key: &str, val: &str, val_col: Color32, pal: &HudPalette) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(key)
                .font(FontId::monospace(8.4_f32))
                .color(pal.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(val)
                    .font(FontId::monospace(8.6_f32))
                    .color(val_col),
            );
        });
    });
}

fn draw_utilization_bar(
    ui: &mut Ui,
    label: &str,
    frac: f32,
    right_txt: &str,
    bar_col: Color32,
    pal: &HudPalette,
) {
    let clamped = frac.clamp(0.0_f32, 1.0_f32);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .font(FontId::monospace(8.4_f32))
                .color(pal.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(right_txt)
                    .font(FontId::monospace(8.4_f32))
                    .color(pal.text),
            );
            let bar_w = 132.0_f32;
            let bar_h = 7.0_f32;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, bar_h), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(1), pal.bg);
            if clamped > 0.001_f32 {
                let fill_r = Rect::from_min_max(
                    rect.min,
                    Pos2::new(rect.left() + bar_w * clamped, rect.bottom()),
                );
                ui.painter()
                    .rect_filled(fill_r, CornerRadius::same(1), bar_col);
            }
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(1),
                Stroke::new(1.0_f32, pal.border_dim),
                StrokeKind::Inside,
            );
        });
    });
}

fn format_age_compact(age_secs: Option<i64>) -> String {
    match age_secs {
        None => "never".to_string(),
        Some(s) if s < 60 => format!("{s}s"),
        Some(s) if s < 3600 => format!("{}m", s / 60),
        Some(s) => format!("{}h", s / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t3_fix_line_redacts_secrets_tokens_and_url_credentials() {
        let row = EndpointHealthRow {
            id: "open_meteo_global",
            name: "Open-Meteo Global Grid",
            domain: EndpointDomain::Weather,
            status: FeedStatus::Offline,
            source: "https://admin:SuperSecret99@relay.example.com/api?api_key=sk_live_123456&appid=OWM999".into(),
            transport: "relay",
            item_count: 0,
            age_secs: None,
            stale: false,
            last_error: Some(
                "HTTP 401 Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.secret\nurl=https://api.nasa.gov/neo?token=TOPSECRET_TOKEN&MAP_KEY=FIRMS_KEY_XYZ"
                    .into(),
            ),
            optional_key_missing: false,
        };

        let line = format_t3_fix_line(&row);
        assert!(line.starts_with("T3 FIX [open_meteo_global] "));
        assert!(!line.contains('\n'), "T3 fix line must be single-line");
        assert!(!line.contains("SuperSecret99"));
        assert!(!line.contains("sk_live_123456"));
        assert!(!line.contains("OWM999"));
        assert!(!line.contains("eyJhbGciOiJIUzI1NiJ9.secret"));
        assert!(!line.contains("TOPSECRET_TOKEN"));
        assert!(!line.contains("FIRMS_KEY_XYZ"));
        assert!(line.contains("[REDACTED]"));
        assert!(line.contains("transport=relay"));
        assert!(line.contains("client=src/feeds/mod.rs"));
    }

    #[test]
    fn health_view_data_summarizes_ok_warn_and_down_states() {
        let mut tele = TelemetryState::new();
        let cfg = AppConfig::default();
        let now = Utc::now();

        tele.air_meta.mark_live("ADSB.LOL");
        tele.quake_meta.mark_http_error(429, "USGS");
        tele.dsn_meta.mark_net_error("connection refused");

        let view = HealthViewData::from_telemetry(&Context::default(), &tele, &cfg, now, 60.0);
        assert!(view.down_count >= 1);
        assert!(view.warn_count >= 1);
        let pal = HudPalette::for_theme(cfg.theme);
        let (pill, col) = view.status_pill_text_and_color(&pal);
        assert!(pill.starts_with("SYS "));
        assert!(pill.ends_with("DOWN"));
        assert_eq!(col, pal.err);
    }
}
