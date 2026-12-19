//! Real-time 100% accurate satellite orbital tracking using CelesTrak GP/OMM elements
//! and the SGP4/SDP4 orbital propagator.

use chrono::{DateTime, Duration, Utc};
use glam::DVec3;
use std::collections::HashMap;

use crate::geo_data::{LineVertex, STATIONS_FALLBACK_JSON};
use crate::geodesy::{
    geodetic_to_flat_vec2, geodetic_to_world_vec3, sample_geodesic_circle,
    satellite_footprint_angle_rad, teme_km_to_world, world_to_geodetic,
};

pub const ISS_NORAD_ID: u64 = 25544;
pub const TIANGONG_NORAD_ID: u64 = 48274;
pub const HUBBLE_NORAD_ID: u64 = 20580;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SatelliteCategory {
    SpaceStation,
    Science,
    Military,
    Weather,
    Communications,
    NavigationGps,
    EarthObs,
    VisualBright,
    Other,
}

impl SatelliteCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::SpaceStation => "STATION",
            Self::Science => "SCIENCE",
            Self::Military => "MILITARY",
            Self::Weather => "WEATHER",
            Self::Communications => "COMMS",
            Self::NavigationGps => "GNSS/GPS",
            Self::EarthObs => "EARTH OBS",
            Self::VisualBright => "OPTICAL",
            Self::Other => "ACTIVE",
        }
    }

    pub fn color_code(self) -> f32 {
        match self {
            Self::SpaceStation => 1.0,
            Self::Science => 2.0,
            Self::Military => 3.0,
            Self::Weather => 4.0,
            Self::Communications => 5.0,
            Self::NavigationGps => 6.0,
            Self::EarthObs => 7.0,
            Self::VisualBright | Self::Other => 0.0,
        }
    }

    pub fn is_enabled(self, layers: &crate::config::LayerConfig) -> bool {
        match self {
            Self::SpaceStation => layers.sat_stations,
            Self::Science => layers.sat_science,
            Self::Military => layers.sat_military,
            Self::Weather => layers.sat_weather,
            Self::Communications => layers.sat_comms,
            Self::NavigationGps => layers.sat_gnss,
            Self::EarthObs => layers.sat_earth_obs,
            Self::VisualBright | Self::Other => layers.sat_stations || layers.sat_science,
        }
    }
}

pub struct TrackedSatellite {
    pub norad_id: u64,
    pub name: String,
    pub intl_designator: String,
    pub category: SatelliteCategory,
    pub elements: sgp4::Elements,
    pub constants: sgp4::Constants,
    pub epoch_utc: DateTime<Utc>,
    pub period_min: f64,
    pub inclination_deg: f64,
    // Live propagated state (updated every frame!)
    pub world_pos: DVec3,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_km: f64,
    pub speed_kms: f64,
    pub valid: bool,
}

impl TrackedSatellite {
    pub fn from_elements(el: sgp4::Elements, category: SatelliteCategory) -> Option<Self> {
        let constants = sgp4::Constants::from_elements(&el).ok()?;
        let epoch_utc = DateTime::<Utc>::from_naive_utc_and_offset(el.datetime, Utc);
        let period_min = if el.mean_motion > 0.0 {
            1440.0 / el.mean_motion
        } else {
            92.0
        };
        let name = el
            .object_name
            .clone()
            .unwrap_or_else(|| format!("NORAD {}", el.norad_id));
        let intl_designator = el.international_designator.clone().unwrap_or_default();
        let inclination_deg = el.inclination;
        let norad_id = el.norad_id;

        Some(Self {
            norad_id,
            name,
            intl_designator,
            category,
            elements: el,
            constants,
            epoch_utc,
            period_min,
            inclination_deg,
            world_pos: DVec3::ZERO,
            lat_deg: 0.0,
            lon_deg: 0.0,
            alt_km: 0.0,
            speed_kms: 0.0,
            valid: false,
        })
    }

    pub fn propagate(&mut self, utc: DateTime<Utc>) {
        let dt_min = (utc - self.epoch_utc).num_milliseconds() as f64 / 60_000.0;
        match self.constants.propagate(sgp4::MinutesSinceEpoch(dt_min)) {
            Ok(pred) => {
                let world = teme_km_to_world(pred.position, utc);
                let (lat, lon, alt_km) = world_to_geodetic(world);
                let v = pred.velocity;
                let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                self.world_pos = world;
                self.lat_deg = lat;
                self.lon_deg = lon;
                self.alt_km = alt_km;
                self.speed_kms = speed;
                self.valid = world.is_finite() && alt_km > 80.0 && alt_km < 120_000.0;
            }
            Err(_) => {
                self.valid = false;
            }
        }
    }

    /// Generate 3D orbital track + 2D ground track vertices for one full orbital period around `utc`.
    pub fn build_orbit_track(
        &self,
        utc: DateTime<Utc>,
        highlight: bool,
        out: &mut Vec<LineVertex>,
    ) {
        if !self.valid {
            return;
        }
        let steps = if highlight { 160 } else { 88 };
        let span_min = self.period_min.clamp(80.0, 720.0);
        let start_offset_min = -span_min * 0.25;
        let kind = if highlight { 7 } else { 6 };
        let seed = ((self.norad_id % 997) as f32) / 997.0;

        let mut prev: Option<(DVec3, f64, f64)> = None;
        for i in 0..=steps {
            let frac = i as f64 / steps as f64;
            let t_off = start_offset_min + frac * span_min;
            let sample_utc = utc + Duration::milliseconds((t_off * 60_000.0) as i64);
            let dt_min = (sample_utc - self.epoch_utc).num_milliseconds() as f64 / 60_000.0;
            if let Ok(pred) = self.constants.propagate(sgp4::MinutesSinceEpoch(dt_min)) {
                let world = teme_km_to_world(pred.position, sample_utc);
                if !world.is_finite() {
                    prev = None;
                    continue;
                }
                let (lat, lon, _) = world_to_geodetic(world);
                if let Some((pw, plat, plon)) = prev {
                    // Break segment cleanly across antimeridian in 2D flat projection
                    if (lon - plon).abs() < 165.0 {
                        let f0 = geodetic_to_flat_vec2(plat, plon);
                        let f1 = geodetic_to_flat_vec2(lat, lon);
                        out.push(LineVertex {
                            pos_globe: pw.as_vec3().to_array(),
                            pos_flat: f0.to_array(),
                            phase: frac as f32,
                            kind,
                            seed,
                        });
                        out.push(LineVertex {
                            pos_globe: world.as_vec3().to_array(),
                            pos_flat: f1.to_array(),
                            phase: (frac + 1.0 / steps as f64) as f32,
                            kind,
                            seed,
                        });
                    }
                }
                prev = Some((world, lat, lon));
            } else {
                prev = None;
            }
        }

        // For highlighted satellite (ISS or selected), add geometric horizon footprint ring on Earth surface
        // AND nadir altitude stalk from surface up to orbital position!
        if highlight {
            let foot_rad = satellite_footprint_angle_rad(self.alt_km, 5.0);
            let ring = sample_geodesic_circle(self.lat_deg, self.lon_deg, foot_rad, 96);
            for w in ring.windows(2) {
                let (lat0, lon0) = w[0];
                let (lat1, lon1) = w[1];
                if (lon1 - lon0).abs() < 160.0 {
                    let p0 = geodetic_to_world_vec3(lat0, lon0, 1200.0);
                    let p1 = geodetic_to_world_vec3(lat1, lon1, 1200.0);
                    let f0 = geodetic_to_flat_vec2(lat0, lon0);
                    let f1 = geodetic_to_flat_vec2(lat1, lon1);
                    out.push(LineVertex {
                        pos_globe: p0.to_array(),
                        pos_flat: f0.to_array(),
                        phase: 0.0,
                        kind: 8,
                        seed,
                    });
                    out.push(LineVertex {
                        pos_globe: p1.to_array(),
                        pos_flat: f1.to_array(),
                        phase: 1.0,
                        kind: 8,
                        seed,
                    });
                }
            }

            // Nadir altitude drop-line from satellite straight down to sub-satellite point on Earth
            let sub = geodetic_to_world_vec3(self.lat_deg, self.lon_deg, 150.0);
            let flat_sub = geodetic_to_flat_vec2(self.lat_deg, self.lon_deg);
            out.push(LineVertex {
                pos_globe: sub.to_array(),
                pos_flat: flat_sub.to_array(),
                phase: 0.0,
                kind: 9,
                seed,
            });
            out.push(LineVertex {
                pos_globe: self.world_pos.as_vec3().to_array(),
                pos_flat: flat_sub.to_array(),
                phase: 1.0,
                kind: 9,
                seed,
            });
        }
    }
}

pub fn parse_celestrak_json(json: &str, category: SatelliteCategory) -> Vec<TrackedSatellite> {
    let elements: Vec<sgp4::Elements> = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(e) => {
            log::warn!("Failed parsing CelesTrak GP JSON ({category:?}): {e}");
            return Vec::new();
        }
    };
    elements
        .into_iter()
        .filter_map(|el| TrackedSatellite::from_elements(el, category))
        .collect()
}

pub fn load_fallback_satellites() -> Vec<TrackedSatellite> {
    let mut sats = parse_celestrak_json(STATIONS_FALLBACK_JSON, SatelliteCategory::SpaceStation);
    let now = Utc::now();
    for s in &mut sats {
        s.propagate(now);
    }
    sats
}

pub fn merge_satellites(existing: &mut Vec<TrackedSatellite>, incoming: Vec<TrackedSatellite>) {
    let mut by_id: HashMap<u64, TrackedSatellite> = existing
        .drain(..)
        .map(|s| (s.norad_id, s))
        .collect();
    for s in incoming {
        // Preserve SpaceStation priority label if already known as a station
        if let Some(prev) = by_id.get(&s.norad_id) {
            if prev.category == SatelliteCategory::SpaceStation
                && s.category != SatelliteCategory::SpaceStation
            {
                continue;
            }
        }
        by_id.insert(s.norad_id, s);
    }
    let now = Utc::now();
    let mut merged: Vec<TrackedSatellite> = by_id.into_values().collect();
    for s in &mut merged {
        s.propagate(now);
    }
    // Sort so ISS, Tiangong, Hubble, and Space Stations always come first
    merged.sort_by_key(|s| match s.norad_id {
        ISS_NORAD_ID => (0, 0),
        TIANGONG_NORAD_ID => (0, 1),
        HUBBLE_NORAD_ID => (0, 2),
        _ => (
            match s.category {
                SatelliteCategory::SpaceStation => 1,
                SatelliteCategory::Military => 2,
                SatelliteCategory::Science => 3,
                SatelliteCategory::Weather => 4,
                SatelliteCategory::EarthObs => 5,
                SatelliteCategory::NavigationGps => 6,
                SatelliteCategory::Communications => 7,
                SatelliteCategory::VisualBright => 8,
                SatelliteCategory::Other => 9,
            },
            s.norad_id,
        ),
    });
    *existing = merged;
}

pub const CELESTRAK_GROUPS: &[(&str, SatelliteCategory)] = &[
    ("stations", SatelliteCategory::SpaceStation),
    ("science", SatelliteCategory::Science),
    ("military", SatelliteCategory::Military),
    ("weather", SatelliteCategory::Weather),
    ("gps-ops", SatelliteCategory::NavigationGps),
    ("galileo", SatelliteCategory::NavigationGps),
    ("glo-ops", SatelliteCategory::NavigationGps),
    ("beidou", SatelliteCategory::NavigationGps),
    ("resource", SatelliteCategory::EarthObs),
    ("iridium-NEXT", SatelliteCategory::Communications),
    ("geo", SatelliteCategory::Communications),
    ("visual", SatelliteCategory::VisualBright),
];

pub fn celestrak_url(group: &str, relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!("{}/api/satellites?group={group}", relay.trim_end_matches('/'))
    } else {
        format!("https://celestrak.org/NORAD/elements/gp.php?GROUP={group}&FORMAT=json")
    }
}

pub fn satnogs_tle_url() -> &'static str {
    "https://db.satnogs.org/api/tle/?format=json"
}

pub fn ivanstanojevic_tle_url(page: usize, page_size: usize) -> String {
    format!("https://tle.ivanstanojevic.me/api/tle/?page={page}&page-size={page_size}")
}

/// Automatically classify a satellite by NORAD ID and object name when fetched from uncategorized
/// live TLE mirrors (SatNOGS DB, Ivan Stanojevic TLE API).
pub fn classify_satellite_name(norad_id: u64, name: &str) -> SatelliteCategory {
    if matches!(norad_id, ISS_NORAD_ID | TIANGONG_NORAD_ID | 49044 | 53239 | 54216) {
        return SatelliteCategory::SpaceStation;
    }
    if norad_id == HUBBLE_NORAD_ID {
        return SatelliteCategory::Science;
    }
    let u = name.to_ascii_uppercase();
    if u.contains("ISS") || u.contains("CSS") || u.contains("TIANHE") || u.contains("WENTIAN")
        || u.contains("MENGTIAN") || u.contains("SOYUZ") || u.contains("PROGRESS")
        || u.contains("SHENZHOU") || u.contains("DRAGON") || u.contains("CYGNUS")
    {
        return SatelliteCategory::SpaceStation;
    }
    if u.contains("GPS ") || u.contains("NAVSTAR") || u.contains("GALILEO") || u.contains("GSAT")
        || u.contains("GLONASS") || u.contains("COSMOS 2") && u.contains("GLONASS")
        || u.contains("BEIDOU") || u.contains("QZSS") || u.contains("IRNSS")
    {
        return SatelliteCategory::NavigationGps;
    }
    if u.contains("NOAA") || u.contains("GOES") || u.contains("METEOSAT") || u.contains("METOP")
        || u.contains("HIMAWARI") || u.contains("FENGYUN") || u.contains("FY-") || u.contains("METEOR")
        || u.contains("DMSP") || u.contains("SUOMI") || u.contains("ELEKTRO")
    {
        return SatelliteCategory::Weather;
    }
    if u.contains("USA ") || u.contains("USA-") || u.contains("NROL") || u.contains("COSMOS")
        || u.contains("YAOGAN") || u.contains("SBIRS") || u.contains("WGS") || u.contains("MUOS")
        || u.contains("AEHF") || u.contains("MILSTAR") || u.contains("SKYNET") || u.contains("SYRACUSE")
        || u.contains("SAR-LUPE") || u.contains("SARAH") || u.contains("HELIOS") || u.contains("CSO-")
        || u.contains("OFEK") || u.contains("LIAN") || u.contains("GAOFEN")
    {
        return SatelliteCategory::Military;
    }
    if u.contains("LANDSAT") || u.contains("SENTINEL") || u.contains("TERRA") || u.contains("AQUA")
        || u.contains("AURA") || u.contains("ICE") || u.contains("SWOT") || u.contains("JASON")
        || u.contains("CRYOSAT") || u.contains("SPOT") || u.contains("PLEIADES") || u.contains("RADARSAT")
        || u.contains("WORLDVIEW") || u.contains("DEIMOS") || u.contains("ALOS") || u.contains("CARTOSAT")
        || u.contains("PLANET") || u.contains("FLOCK") || u.contains("DOVE")
    {
        return SatelliteCategory::EarthObs;
    }
    if u.contains("HST") || u.contains("HUBBLE") || u.contains("CHANDRA") || u.contains("FERMI")
        || u.contains("SWIFT") || u.contains("TESS") || u.contains("XMM") || u.contains("CHEOPS")
        || u.contains("EUCLID") || u.contains("JWST") || u.contains("CLUSTER") || u.contains("SWARM")
        || u.contains("THEMIS") || u.contains("MMS") || u.contains("SOLAR")
    {
        return SatelliteCategory::Science;
    }
    if u.contains("IRIDIUM") || u.contains("STARLINK") || u.contains("ONEWEB") || u.contains("INTELSAT")
        || u.contains("SES") || u.contains("EUTELSAT") || u.contains("INMARSAT") || u.contains("ORBCOMM")
        || u.contains("GLOBALSTAR") || u.contains("GONETS") || u.contains("TDRS") || u.contains("VIASAT")
        || u.contains("ASTRA") || u.contains("AMOS") || u.contains("TURKSAT") || u.contains("HISPASAT")
    {
        return SatelliteCategory::Communications;
    }
    SatelliteCategory::Science
}

fn parse_tle_pair(name: &str, l1: &str, l2: &str) -> Option<TrackedSatellite> {
    let clean_name = name.trim().trim_start_matches("0 ").trim();
    let el = sgp4::Elements::from_tle(
        Some(clean_name.to_string()),
        l1.trim().as_bytes(),
        l2.trim().as_bytes(),
    )
    .ok()?;
    let cat = classify_satellite_name(el.norad_id, clean_name);
    TrackedSatellite::from_elements(el, cat)
}

/// Parse SatNOGS DB TLE JSON array (`[{"tle0":...,"tle1":...,"tle2":...}]`) into categorized SGP4 satellites.
pub fn parse_satnogs_tle_json(json: &str, max_count: usize) -> Vec<TrackedSatellite> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len().min(max_count));
    for item in items {
        let name = item.get("tle0").and_then(|v| v.as_str()).unwrap_or("");
        let Some(l1) = item.get("tle1").and_then(|v| v.as_str()) else { continue };
        let Some(l2) = item.get("tle2").and_then(|v| v.as_str()) else { continue };
        if let Some(sat) = parse_tle_pair(name, l1, l2) {
            out.push(sat);
            if out.len() >= max_count {
                break;
            }
        }
    }
    out
}

/// Parse Ivan Stanojevic TLE API JSON (`{"member":[{"name":...,"line1":...,"line2":...}]}`).
pub fn parse_ivanstanojevic_tle_json(json: &str) -> Vec<TrackedSatellite> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.get("member").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let Some(l1) = item.get("line1").and_then(|v| v.as_str()) else { continue };
        let Some(l2) = item.get("line2").and_then(|v| v.as_str()) else { continue };
        if let Some(sat) = parse_tle_pair(name, l1, l2) {
            out.push(sat);
        }
    }
    out
}

/// Serialize current satellite catalog (`sgp4::Elements`) for fast disk caching across restarts.
pub fn serialize_satellites_cache(sats: &[TrackedSatellite]) -> Option<String> {
    let els: Vec<&sgp4::Elements> = sats.iter().map(|s| &s.elements).collect();
    serde_json::to_string(&els).ok()
}

/// Deserialize disk-cached `sgp4::Elements` with automatic re-classification.
pub fn parse_cached_satellites_json(json: &str) -> Vec<TrackedSatellite> {
    let Ok(elements) = serde_json::from_str::<Vec<sgp4::Elements>>(json) else {
        return Vec::new();
    };
    let now = Utc::now();
    let mut out = Vec::with_capacity(elements.len());
    for el in elements {
        let name = el.object_name.as_deref().unwrap_or("");
        let cat = classify_satellite_name(el.norad_id, name);
        if let Some(mut s) = TrackedSatellite::from_elements(el, cat) {
            s.propagate(now);
            if s.valid {
                out.push(s);
            }
        }
    }
    out
}
