//! Real-time ADS-B aircraft tracking (OpenSky Network & ADSB.lol),
//! live breadcrumb flight trails, military vs. civil classification,
//! HexDB public aircraft/route/airport enrichment, and ICAO type capacity lookup.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::geodesy::dead_reckon;

/// Smart cache TTLs for aircraft metadata (eliminates redundant HexDB/route lookups):
/// - Airframe specs (registration/manufacturer/model/owner) are virtually immutable -> 30 days.
/// - Flight plan/route for a given callsign lasts the full flight leg (up to 16+ hours) -> 12 hours.
pub const AIRFRAME_CACHE_TTL_SECS: i64 = 30 * 24 * 3600;
pub const FLIGHT_PLAN_CACHE_TTL_SECS: i64 = 12 * 3600;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedAirport {
    pub label: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
}

/// Evaluated real-time aircraft state for 60fps globe rendering, picking, and Cockpit/Chase cameras.
#[derive(Debug, Clone, Copy)]
pub struct AircraftKinematics {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_m: f64,
    /// Ground track / movement direction (deg clockwise from True North)
    pub track_deg: f64,
    /// Fuselage nose heading (prefers true_heading when available to show crosswind crabbing)
    pub fuselage_heading_deg: f64,
    /// Estimated pitch angle in degrees (+nose up, -nose down)
    pub pitch_deg: f64,
    /// Estimated bank / roll angle in degrees (+right wing down)
    pub roll_deg: f64,
}

#[derive(Debug, Clone)]
pub struct Aircraft {
    pub icao24: String,
    pub callsign: String,
    pub origin_country: String,
    pub registration: String,
    pub aircraft_type: String,
    pub emitter_category: String,
    pub emergency: String,
    pub is_military: bool,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_m: f64,
    pub velocity_mps: f64,
    pub heading_deg: f64,
    pub vertical_rate_mps: f64,
    pub squawk: String,
    pub on_ground: bool,
    pub updated_utc: DateTime<Utc>,
    pub source: &'static str,
    /// Recent recorded live track points `(lat_deg, lon_deg, alt_m)` for selected flight path rendering
    pub trail: Vec<(f64, f64, f64)>,
    /// Turn rate in deg/sec (from `track_rate`, or derived from bank `roll` & speed)
    pub track_rate_dps: f64,
    /// Bank angle in degrees (+right wing down) from ADS-B EHS `roll`
    pub roll_deg: f64,
    /// True fuselage heading (deg) when distinct from ground track (crosswind crabbing)
    pub true_heading_deg: Option<f64>,
    /// Autopilot selected heading (deg) for clamping turn prediction
    pub nav_heading_deg: Option<f64>,
    /// Autopilot MCP target altitude (meters) for clamping climb/descent extrapolation
    pub nav_altitude_m: Option<f64>,
    /// Source quality tier: 4=adsb_icao, 3=adsr/tisb_icao, 2=mlat, 1=other/adsc
    pub source_tier: u8,
    /// DO-260B horizontal navigation accuracy category (0..11)
    pub nac_p: u8,
    /// Indicated airspeed in knots (Mode-S EHS `ias`)
    pub ias_kt: Option<f32>,
    /// True airspeed in knots (Mode-S EHS `tas`)
    pub tas_kt: Option<f32>,
    /// Mach number (Mode-S EHS `mach`)
    pub mach: Option<f32>,
    /// Wind direction FROM in degrees true (Mode-S EHS `wd`)
    pub wind_dir_deg: Option<f32>,
    /// Wind speed in knots (Mode-S EHS `ws`)
    pub wind_spd_kt: Option<f32>,
    /// Outside air temperature in °C (Mode-S EHS `oat`)
    pub oat_c: Option<f32>,
    /// Total air temperature in °C (Mode-S EHS `tat`)
    pub tat_c: Option<f32>,
    /// Barometric altimeter setting QNH in hPa (Mode-S EHS `nav_qnh`)
    pub nav_qnh_hpa: Option<f32>,
    /// Active autopilot/FMS modes (`autopilot`, `vnav`, `lnav`, `althold`, `approach`, `tcas`)
    pub nav_modes: Vec<String>,
    /// Receiver signal strength indicator in dBFS (`rssi`)
    pub rssi_db: Option<f32>,
    /// Geometric (GNSS/WGS-84) altitude in meters (`alt_geom`)
    pub geom_alt_m: Option<f64>,
    /// Exponentially-damped visual residual offset from previous displayed position (eliminates poll snap-jumps!)
    pub blend_offset_lat: f64,
    pub blend_offset_lon: f64,
    pub blend_offset_alt_m: f64,
    pub blend_start_utc: DateTime<Utc>,
}

/// On-demand public enrichment for a selected aircraft (HexDB aircraft + route + airports),
/// persisted to local disk cache with smart split TTLs (30d airframe spec / 12h per-callsign route).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AircraftEnrichment {
    pub icao24: String,
    pub registration: String,
    pub manufacturer: String,
    pub model: String,
    pub icao_type: String,
    pub owner_operator: String,
    pub route_str: String,
    pub origin_icao: String,
    pub origin_name: String,
    pub origin_lat_lon: Option<(f64, f64)>,
    pub dest_icao: String,
    pub dest_name: String,
    pub dest_lat_lon: Option<(f64, f64)>,
    /// Unix timestamp (UTC) when airframe registration/spec was last resolved
    pub airframe_fetched_unix: i64,
    /// Normalized callsign associated with the cached route / flight plan
    pub route_callsign: String,
    /// Unix timestamp (UTC) when the flight plan/route for `route_callsign` was last resolved
    pub route_fetched_unix: i64,
    /// Aircraft thumbnail photo URL (e.g. Planespotters.net `thumbnail_large.src`)
    pub photo_url: String,
    /// Photo credit / photographer name
    pub photo_credit: String,
    /// Source page link for the aircraft photograph
    pub photo_link: String,
    /// Resolved airline / operator display name
    pub airline_name: String,
    #[serde(skip)]
    pub loading: bool,
}

impl AircraftEnrichment {
    /// Airframe specs (registration, type, owner) rarely change — only refresh after 30 days.
    pub fn needs_airframe_refresh(&self, now_unix: i64) -> bool {
        self.airframe_fetched_unix <= 0
            || (now_unix - self.airframe_fetched_unix) > AIRFRAME_CACHE_TTL_SECS
    }

    /// Flight plans for long-haul flights stay valid for hours — only refresh if callsign changed
    /// (next flight leg) or cached route is older than 12 hours.
    pub fn needs_route_refresh(&self, callsign: &str, now_unix: i64) -> bool {
        let cs = callsign.trim().to_ascii_uppercase();
        if cs.len() < 3 {
            return false;
        }
        if self.route_callsign != cs {
            return true;
        }
        self.route_fetched_unix <= 0
            || (now_unix - self.route_fetched_unix) > FLIGHT_PLAN_CACHE_TTL_SECS
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AircraftTypeSpec {
    pub model: &'static str,
    pub role: &'static str,
    pub pax_estimate: &'static str,
    pub is_military: bool,
}

#[inline]
fn shortest_angle_diff_deg(from_deg: f64, to_deg: f64) -> f64 {
    ((to_deg - from_deg + 540.0).rem_euclid(360.0)) - 180.0
}

#[inline]
fn approx_surface_distance_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let mean_lat = ((lat1 + lat2) * 0.5).to_radians();
    let dlat_m = (lat2 - lat1) * 111_132.0;
    let mut dlon = lon2 - lon1;
    if dlon > 180.0 {
        dlon -= 360.0;
    } else if dlon < -180.0 {
        dlon += 360.0;
    }
    let dlon_m = dlon * 111_320.0 * mean_lat.cos().abs().max(0.05);
    dlat_m.hypot(dlon_m)
}

/// Map `readsb` v2 `"type"` string to a numeric source-quality tier for multi-source fusion.
#[inline]
pub fn adsb_source_tier(adsb_type: &str) -> u8 {
    match adsb_type.trim().to_ascii_lowercase().as_str() {
        "adsb_icao" | "adsb_other" => 4,
        "adsr_icao" | "tisb_icao" | "adsr_other" => 3,
        "mlat" => 2,
        _ => 1,
    }
}

impl Aircraft {
    /// Raw extrapolated kinematics `(lat, lon, alt, track, fuselage_hdg, pitch, roll)` WITHOUT
    /// residual visual blend offset (used internally when computing poll-transition blends).
    fn raw_kinematics(&self, now: DateTime<Utc>) -> AircraftKinematics {
        if self.on_ground {
            let fuse_hdg = self.true_heading_deg.unwrap_or(self.heading_deg);
            return AircraftKinematics {
                lat_deg: self.lat_deg,
                lon_deg: self.lon_deg,
                alt_m: 0.0,
                track_deg: self.heading_deg,
                fuselage_heading_deg: fuse_hdg,
                pitch_deg: 0.0,
                roll_deg: 0.0,
            };
        }
        let dt = (now - self.updated_utc).num_milliseconds() as f64 / 1000.0;
        // Phase-aware dead-reckoning cap: never overshoot runways/turns during landing or low-level maneuvering!
        let mut max_dt: f64 = if self.alt_m < 1_000.0 || self.velocity_mps < 60.0 {
            12.0
        } else if self.alt_m < 3_000.0 {
            25.0
        } else {
            45.0
        };
        if self.vertical_rate_mps < -0.5 && self.alt_m > 0.0 {
            let time_to_ground = self.alt_m / (-self.vertical_rate_mps);
            max_dt = max_dt.min(time_to_ground);
        }
        let dt_clamped = dt.clamp(0.0, max_dt.max(0.0));

        // Curved constant-turn-rate integration (with exponential decay & nav_heading clamp!)
        let mut lat = self.lat_deg;
        let mut lon = self.lon_deg;
        let mut hdg = self.heading_deg;
        let omega0 = self.track_rate_dps.clamp(-8.0, 8.0);
        let eff_roll = if self.roll_deg.abs() > 0.25 {
            self.roll_deg.clamp(-45.0, 45.0)
        } else if omega0.abs() > 0.1 && self.velocity_mps > 25.0 {
            (omega0.to_radians() * self.velocity_mps / 9.80665)
                .atan()
                .to_degrees()
                .clamp(-35.0, 35.0)
        } else {
            0.0
        };

        let mut cur_roll = eff_roll;
        if omega0.abs() > 0.05 && dt_clamped > 0.05 && self.velocity_mps > 5.0 {
            // 4-step RK2/midpoint curved arc with tau = 10s exponential turn-rate decay
            let substeps = 4usize;
            let h_step = dt_clamped / substeps as f64;
            let mut t_acc = 0.0;
            for _ in 0..substeps {
                let t_mid = t_acc + h_step * 0.5;
                let decay = (-t_mid / 10.0).exp();
                let mut d_hdg = omega0 * decay * h_step;
                // If autopilot nav_heading is set and we're turning toward it, roll out cleanly on target!
                if let Some(target_hdg) = self.nav_heading_deg {
                    let rem = shortest_angle_diff_deg(hdg, target_hdg);
                    if rem.signum() == d_hdg.signum() && d_hdg.abs() > rem.abs() {
                        d_hdg = rem;
                    }
                }
                let mid_hdg = (hdg + d_hdg * 0.5).rem_euclid(360.0);
                let (nlat, nlon) = dead_reckon(lat, lon, self.velocity_mps, mid_hdg, h_step);
                lat = nlat;
                lon = nlon;
                hdg = (hdg + d_hdg).rem_euclid(360.0);
                t_acc += h_step;
            }
            cur_roll = eff_roll * (-dt_clamped / 10.0).exp();
        } else {
            let (nlat, nlon) =
                dead_reckon(lat, lon, self.velocity_mps, self.heading_deg, dt_clamped);
            lat = nlat;
            lon = nlon;
        }

        // Altitude integration with autopilot MCP target clamp (prevents climb/descent overshoot!)
        let mut alt = (self.alt_m + self.vertical_rate_mps * dt_clamped).clamp(0.0, 22_000.0);
        if let Some(mcp_alt) = self.nav_altitude_m {
            if self.vertical_rate_mps > 0.5 && self.alt_m <= mcp_alt && alt > mcp_alt {
                alt = mcp_alt;
            } else if self.vertical_rate_mps < -0.5 && self.alt_m >= mcp_alt && alt < mcp_alt {
                alt = mcp_alt;
            }
        }

        let crab_delta = self
            .true_heading_deg
            .map(|th| shortest_angle_diff_deg(self.heading_deg, th).clamp(-25.0, 25.0))
            .unwrap_or(0.0);
        let fuselage_heading_deg = (hdg + crab_delta).rem_euclid(360.0);
        let pitch_deg = if self.velocity_mps > 15.0 {
            (self.vertical_rate_mps / self.velocity_mps)
                .atan()
                .to_degrees()
                .clamp(-18.0, 22.0)
        } else {
            0.0
        };

        AircraftKinematics {
            lat_deg: lat,
            lon_deg: lon,
            alt_m: alt,
            track_deg: hdg,
            fuselage_heading_deg,
            pitch_deg,
            roll_deg: cur_roll,
        }
    }

    /// Full smoothed 60fps position & attitude at `now` (curved kinematics + exponential poll-blend).
    pub fn current_kinematics(&self, now: DateTime<Utc>) -> AircraftKinematics {
        let mut k = self.raw_kinematics(now);
        if self.blend_offset_lat.abs() > 1e-8
            || self.blend_offset_lon.abs() > 1e-8
            || self.blend_offset_alt_m.abs() > 0.05
        {
            let dt_blend = (now - self.blend_start_utc).num_milliseconds() as f64 / 1000.0;
            if dt_blend >= 0.0 && dt_blend < 6.0 {
                // Critically smooth decay (tau = 0.85s) eliminates snap-jumps on poll arrival
                let w = (-dt_blend / 0.85).exp();
                k.lat_deg = (k.lat_deg + self.blend_offset_lat * w).clamp(-89.99, 89.99);
                let mut lon = k.lon_deg + self.blend_offset_lon * w;
                if lon > 180.0 {
                    lon -= 360.0;
                } else if lon < -180.0 {
                    lon += 360.0;
                }
                k.lon_deg = lon;
                if !self.on_ground {
                    k.alt_m = (k.alt_m + self.blend_offset_alt_m * w).clamp(0.0, 22_000.0);
                }
            }
        }
        k
    }

    /// Current dead-reckoned & smoothly blended position `(lat_deg, lon_deg, alt_m)` at `now`.
    pub fn current_position(&self, now: DateTime<Utc>) -> (f64, f64, f64) {
        let k = self.current_kinematics(now);
        (k.lat_deg, k.lon_deg, k.alt_m)
    }

    /// Live headwind (+) / tailwind (-) component in knots computed from
    /// Mode-S EHS wind vector (`wind_dir_deg` FROM direction, `wind_spd_kt`) and `heading_deg`.
    pub fn headwind_kt(&self) -> Option<f32> {
        let wd = self.wind_dir_deg? as f64;
        let ws = self.wind_spd_kt? as f64;
        if !wd.is_finite() || !ws.is_finite() || ws < 0.0 || !self.heading_deg.is_finite() {
            return None;
        }
        let diff_rad = (wd - self.heading_deg).to_radians();
        Some((ws * diff_rad.cos()) as f32)
    }

    /// Backfill missing static/nav metadata from another observation without touching kinematics.
    pub fn backfill_metadata_from(&mut self, other: &Aircraft) {
        if self.callsign.is_empty() && !other.callsign.is_empty() {
            self.callsign = other.callsign.clone();
        }
        if self.aircraft_type.is_empty() && !other.aircraft_type.is_empty() {
            self.aircraft_type = other.aircraft_type.clone();
        }
        if self.registration.is_empty() && !other.registration.is_empty() {
            self.registration = other.registration.clone();
        }
        if self.origin_country.is_empty() && !other.origin_country.is_empty() {
            self.origin_country = other.origin_country.clone();
        }
        if self.emitter_category.is_empty() && !other.emitter_category.is_empty() {
            self.emitter_category = other.emitter_category.clone();
        }
        if self.squawk.is_empty() && !other.squawk.is_empty() {
            self.squawk = other.squawk.clone();
        }
        if self.nav_heading_deg.is_none() {
            self.nav_heading_deg = other.nav_heading_deg;
        }
        if self.nav_altitude_m.is_none() {
            self.nav_altitude_m = other.nav_altitude_m;
        }
        if self.true_heading_deg.is_none() {
            self.true_heading_deg = other.true_heading_deg;
        }
        if self.ias_kt.is_none() {
            self.ias_kt = other.ias_kt;
        }
        if self.tas_kt.is_none() {
            self.tas_kt = other.tas_kt;
        }
        if self.mach.is_none() {
            self.mach = other.mach;
        }
        if self.wind_dir_deg.is_none() {
            self.wind_dir_deg = other.wind_dir_deg;
        }
        if self.wind_spd_kt.is_none() {
            self.wind_spd_kt = other.wind_spd_kt;
        }
        if self.oat_c.is_none() {
            self.oat_c = other.oat_c;
        }
        if self.tat_c.is_none() {
            self.tat_c = other.tat_c;
        }
        if self.nav_qnh_hpa.is_none() {
            self.nav_qnh_hpa = other.nav_qnh_hpa;
        }
        if self.nav_modes.is_empty() && !other.nav_modes.is_empty() {
            self.nav_modes = other.nav_modes.clone();
        }
        if self.rssi_db.is_none() {
            self.rssi_db = other.rssi_db;
        }
        if self.geom_alt_m.is_none() {
            self.geom_alt_m = other.geom_alt_m;
        }
        if other.is_military {
            self.is_military = true;
        }
    }

    /// Merge historical trail & initialize smooth visual correction blend from previous snapshot.
    pub fn carry_trail_from(&mut self, prev: &Aircraft) {
        let now = Utc::now();
        let prev_k = prev.current_kinematics(now);
        let new_k = self.raw_kinematics(now);
        let jump_m = approx_surface_distance_m(
            prev_k.lat_deg,
            prev_k.lon_deg,
            new_k.lat_deg,
            new_k.lon_deg,
        );
        // Smoothly damp normal poll drift (< 25 km) over ~1.5s; snap immediately if teleporting across regions
        if jump_m > 1.0 && jump_m < 25_000.0 {
            let mut dlon = prev_k.lon_deg - new_k.lon_deg;
            if dlon > 180.0 {
                dlon -= 360.0;
            } else if dlon < -180.0 {
                dlon += 360.0;
            }
            self.blend_offset_lat = prev_k.lat_deg - new_k.lat_deg;
            self.blend_offset_lon = dlon;
            self.blend_offset_alt_m = (prev_k.alt_m - new_k.alt_m).clamp(-1_200.0, 1_200.0);
            self.blend_start_utc = now;
        }

        self.trail = prev.trail.clone();
        self.backfill_metadata_from(prev);
        let should_push = match self.trail.last() {
            Some(&(plat, plon, _)) => {
                (plat - self.lat_deg).abs() > 0.015 || (plon - self.lon_deg).abs() > 0.015
            }
            None => true,
        };
        if should_push {
            self.trail.push((self.lat_deg, self.lon_deg, self.alt_m));
            if self.trail.len() > 48 {
                let excess = self.trail.len() - 48;
                self.trail.drain(0..excess);
            }
        }
    }

    /// Serialize into compact `RelayAircraftWire` for fast local disk snapshot caching.
    pub fn to_wire(&self) -> RelayAircraftWire {
        RelayAircraftWire {
            h: self.icao24.clone(),
            c: self.callsign.clone(),
            r: self.registration.clone(),
            t: self.aircraft_type.clone(),
            o: self.origin_country.clone(),
            cat: self.emitter_category.clone(),
            em: self.emergency.clone(),
            m: self.is_military,
            la: self.lat_deg,
            lo: self.lon_deg,
            al: self.alt_m,
            v: self.velocity_mps,
            hd: self.heading_deg,
            vr: self.vertical_rate_mps,
            sq: self.squawk.clone(),
            g: self.on_ground,
            ts: self.updated_utc.timestamp(),
            tr: self.track_rate_dps,
            rl: self.roll_deg,
            th: self.true_heading_deg,
            nh: self.nav_heading_deg,
            na: self.nav_altitude_m,
            qt: self.source_tier,
            np: self.nac_p,
            ias: self.ias_kt,
            tas: self.tas_kt,
            ma: self.mach,
            wd: self.wind_dir_deg,
            ws: self.wind_spd_kt,
            oat: self.oat_c,
            tat: self.tat_c,
            qnh: self.nav_qnh_hpa,
            nm: self.nav_modes.clone(),
            rs: self.rssi_db,
            ag: self.geom_alt_m,
        }
    }
}

/// Quality-aware, timestamp-gated multi-source fusion per ICAO24:
/// - Never lets an older observation overwrite a fresher fix (unless strictly higher tier within 2s)
/// - Rejects kinematic teleport outliers from lower-tier (MLAT/TIS-B) feeds
/// - Always backfills richer metadata (reg, type, military flag, nav targets) from both feeds
pub fn merge_aircraft_into(map: &mut HashMap<String, Aircraft>, mut incoming: Aircraft) {
    if incoming.icao24.is_empty() {
        return;
    }
    let Some(existing) = map.get_mut(&incoming.icao24) else {
        map.insert(incoming.icao24.clone(), incoming);
        return;
    };

    let dt_sec = (incoming.updated_utc - existing.updated_utc).num_milliseconds() as f64 / 1000.0;

    // 1. Kinematic outlier gate for lower-tier or cross-source position spikes
    if dt_sec > 0.25 && incoming.source_tier <= 2 && existing.source_tier >= 3 {
        let jump_m = approx_surface_distance_m(
            existing.lat_deg,
            existing.lon_deg,
            incoming.lat_deg,
            incoming.lon_deg,
        );
        let max_v = existing.velocity_mps.max(incoming.velocity_mps).max(120.0);
        let implied_v = jump_m / dt_sec;
        if implied_v > (max_v * 1.7 + 85.0).max(380.0) {
            existing.backfill_metadata_from(&incoming);
            return;
        }
    }

    // 2. Hysteresis-aware freshness & signal-quality selection
    let accept_kinematics = if incoming.source_tier > existing.source_tier {
        // Strictly better source tier (e.g. direct ADS-B over MLAT) wins if within 2s of existing
        dt_sec >= -2.0
    } else if incoming.source_tier == existing.source_tier {
        // Same tier: require fresher timestamp (or >= +2 NACp accuracy improvement if near-simultaneous)
        dt_sec > 0.25 || (dt_sec >= -1.0 && incoming.nac_p >= existing.nac_p.saturating_add(2))
    } else {
        // Lower tier only wins if existing fix is getting stale (> 6s newer)
        dt_sec > 6.0
    };

    if accept_kinematics {
        incoming.carry_trail_from(existing);
        *existing = incoming;
    } else {
        existing.backfill_metadata_from(&incoming);
    }
}

/// Curated public ICAO aircraft type specification table (model, role, typical seating capacity, military flag).
pub fn lookup_aircraft_spec(icao_type: &str) -> Option<AircraftTypeSpec> {
    let t = icao_type.trim().to_ascii_uppercase();
    let spec = match t.as_str() {
        // Commercial Narrowbody
        "B737" | "B73G" => AircraftTypeSpec { model: "Boeing 737-700", role: "Commercial Airliner", pax_estimate: "126–149 pax", is_military: false },
        "B738" => AircraftTypeSpec { model: "Boeing 737-800", role: "Commercial Airliner", pax_estimate: "162–189 pax", is_military: false },
        "B739" => AircraftTypeSpec { model: "Boeing 737-900ER", role: "Commercial Airliner", pax_estimate: "178–215 pax", is_military: false },
        "B38M" => AircraftTypeSpec { model: "Boeing 737 MAX 8", role: "Commercial Airliner", pax_estimate: "162–210 pax", is_military: false },
        "B39M" => AircraftTypeSpec { model: "Boeing 737 MAX 9", role: "Commercial Airliner", pax_estimate: "178–220 pax", is_military: false },
        "A319" | "A19N" => AircraftTypeSpec { model: "Airbus A319", role: "Commercial Airliner", pax_estimate: "124–156 pax", is_military: false },
        "A320" => AircraftTypeSpec { model: "Airbus A320", role: "Commercial Airliner", pax_estimate: "150–186 pax", is_military: false },
        "A20N" => AircraftTypeSpec { model: "Airbus A320neo", role: "Commercial Airliner", pax_estimate: "150–194 pax", is_military: false },
        "A321" => AircraftTypeSpec { model: "Airbus A321", role: "Commercial Airliner", pax_estimate: "185–220 pax", is_military: false },
        "A21N" => AircraftTypeSpec { model: "Airbus A321neo", role: "Commercial Airliner", pax_estimate: "185–244 pax", is_military: false },
        "BCS1" | "A221" => AircraftTypeSpec { model: "Airbus A220-100", role: "Commercial Airliner", pax_estimate: "100–135 pax", is_military: false },
        "BCS3" | "A223" => AircraftTypeSpec { model: "Airbus A220-300", role: "Commercial Airliner", pax_estimate: "120–160 pax", is_military: false },
        "B752" => AircraftTypeSpec { model: "Boeing 757-200", role: "Commercial / Cargo", pax_estimate: "200–239 pax", is_military: false },
        // Commercial Widebody
        "B763" => AircraftTypeSpec { model: "Boeing 767-300", role: "Widebody / Freighter", pax_estimate: "218–290 pax", is_military: false },
        "B772" => AircraftTypeSpec { model: "Boeing 777-200ER", role: "Long-Haul Widebody", pax_estimate: "305–380 pax", is_military: false },
        "B77W" => AircraftTypeSpec { model: "Boeing 777-300ER", role: "Long-Haul Widebody", pax_estimate: "350–400 pax", is_military: false },
        "B77L" => AircraftTypeSpec { model: "Boeing 777-200LR / F", role: "Long-Haul / Freighter", pax_estimate: "301 pax / Cargo", is_military: false },
        "B788" => AircraftTypeSpec { model: "Boeing 787-8 Dreamliner", role: "Long-Haul Widebody", pax_estimate: "242–290 pax", is_military: false },
        "B789" => AircraftTypeSpec { model: "Boeing 787-9 Dreamliner", role: "Long-Haul Widebody", pax_estimate: "280–330 pax", is_military: false },
        "B78X" => AircraftTypeSpec { model: "Boeing 787-10 Dreamliner", role: "Long-Haul Widebody", pax_estimate: "330–360 pax", is_military: false },
        "B744" => AircraftTypeSpec { model: "Boeing 747-400", role: "Heavy Widebody / Freighter", pax_estimate: "380–416 pax / Cargo", is_military: false },
        "B748" => AircraftTypeSpec { model: "Boeing 747-8", role: "Heavy Widebody / Freighter", pax_estimate: "364–467 pax / Cargo", is_military: false },
        "A332" => AircraftTypeSpec { model: "Airbus A330-200", role: "Long-Haul Widebody", pax_estimate: "247–293 pax", is_military: false },
        "A333" => AircraftTypeSpec { model: "Airbus A330-300", role: "Long-Haul Widebody", pax_estimate: "277–335 pax", is_military: false },
        "A339" => AircraftTypeSpec { model: "Airbus A330-900neo", role: "Long-Haul Widebody", pax_estimate: "287–360 pax", is_military: false },
        "A343" | "A346" => AircraftTypeSpec { model: "Airbus A340", role: "Long-Haul Widebody", pax_estimate: "295–380 pax", is_military: false },
        "A359" => AircraftTypeSpec { model: "Airbus A350-900", role: "Long-Haul Widebody", pax_estimate: "300–350 pax", is_military: false },
        "A35K" => AircraftTypeSpec { model: "Airbus A350-1000", role: "Long-Haul Widebody", pax_estimate: "350–410 pax", is_military: false },
        "A388" => AircraftTypeSpec { model: "Airbus A380-800", role: "Superjumbo Widebody", pax_estimate: "500–615 pax", is_military: false },
        // Regional & Business
        "E170" | "E75L" | "E75S" => AircraftTypeSpec { model: "Embraer E175", role: "Regional Jet", pax_estimate: "70–88 pax", is_military: false },
        "E190" | "E195" | "E290" | "E295" => AircraftTypeSpec { model: "Embraer E190/195", role: "Regional Jet", pax_estimate: "96–132 pax", is_military: false },
        "CRJ2" | "CRJ7" | "CRJ9" | "CRJX" => AircraftTypeSpec { model: "Bombardier CRJ Series", role: "Regional Jet", pax_estimate: "50–100 pax", is_military: false },
        "DH8D" => AircraftTypeSpec { model: "De Havilland Dash 8 Q400", role: "Regional Turboprop", pax_estimate: "74–86 pax", is_military: false },
        "AT72" | "AT75" | "AT76" => AircraftTypeSpec { model: "ATR 72", role: "Regional Turboprop", pax_estimate: "68–78 pax", is_military: false },
        "GLF5" | "GLF6" | "G650" | "GLEX" | "GL7T" => AircraftTypeSpec { model: "Long-Range Business Jet", role: "Private / Executive", pax_estimate: "12–19 pax", is_military: false },
        "C56X" | "C680" | "CL35" | "CL60" | "PC12" | "BE20" => AircraftTypeSpec { model: "Business / Utility Aircraft", role: "Private / Charter", pax_estimate: "6–12 pax", is_military: false },
        "C172" | "C182" | "SR22" | "PA28" => AircraftTypeSpec { model: "Light Single-Engine Aircraft", role: "General Aviation", pax_estimate: "2–4 pax", is_military: false },
        // Military Transport, Tankers, ISR, Fighters, Helicopters
        "C17" => AircraftTypeSpec { model: "Boeing C-17 Globemaster III", role: "Military Strategic Airlifter", pax_estimate: "Crew + up to 102 troops", is_military: true },
        "C5M" => AircraftTypeSpec { model: "Lockheed C-5M Super Galaxy", role: "Heavy Strategic Airlifter", pax_estimate: "Crew + heavy cargo", is_military: true },
        "C130" | "C30J" => AircraftTypeSpec { model: "Lockheed C-130 Hercules / J", role: "Military Tactical Transport", pax_estimate: "Crew + up to 92 troops", is_military: true },
        "A400" => AircraftTypeSpec { model: "Airbus A400M Atlas", role: "Military Tactical Airlifter", pax_estimate: "Crew + up to 116 troops", is_military: true },
        "K35R" | "K35E" => AircraftTypeSpec { model: "Boeing KC-135 Stratotanker", role: "Aerial Refueling Tanker", pax_estimate: "3–4 flight crew", is_military: true },
        "KC46" => AircraftTypeSpec { model: "Boeing KC-46A Pegasus", role: "Aerial Refueling Tanker", pax_estimate: "3–15 crew", is_military: true },
        "KC10" => AircraftTypeSpec { model: "McDonnell Douglas KC-10", role: "Aerial Refueling Tanker", pax_estimate: "4 crew", is_military: true },
        "A332MRTT" | "MRTT" => AircraftTypeSpec { model: "Airbus A330 MRTT", role: "Multi-Role Tanker Transport", pax_estimate: "Crew / troop transport", is_military: true },
        "P8" => AircraftTypeSpec { model: "Boeing P-8A Poseidon", role: "Maritime Patrol / ASW", pax_estimate: "9 mission crew", is_military: true },
        "E3CF" | "E3TF" => AircraftTypeSpec { model: "Boeing E-3 Sentry AWACS", role: "Airborne Early Warning", pax_estimate: "17–23 mission crew", is_military: true },
        "R135" => AircraftTypeSpec { model: "Boeing RC-135 Rivet Joint", role: "Strategic Reconnaissance / SIGINT", pax_estimate: "20–27 crew", is_military: true },
        "B52" => AircraftTypeSpec { model: "Boeing B-52 Stratofortress", role: "Strategic Bomber", pax_estimate: "5 crew", is_military: true },
        "B1" => AircraftTypeSpec { model: "Rockwell B-1B Lancer", role: "Supersonic Strategic Bomber", pax_estimate: "4 crew", is_military: true },
        "F15" => AircraftTypeSpec { model: "McDonnell Douglas F-15", role: "Tactical Fighter", pax_estimate: "1–2 crew", is_military: true },
        "F16" => AircraftTypeSpec { model: "General Dynamics F-16", role: "Multirole Fighter", pax_estimate: "1–2 crew", is_military: true },
        "F18" | "F18S" => AircraftTypeSpec { model: "Boeing F/A-18 Hornet", role: "Carrier Multirole Fighter", pax_estimate: "1–2 crew", is_military: true },
        "F35" => AircraftTypeSpec { model: "Lockheed Martin F-35", role: "5th-Gen Stealth Fighter", pax_estimate: "1 pilot", is_military: true },
        "EUFI" => AircraftTypeSpec { model: "Eurofighter Typhoon", role: "Multirole Fighter", pax_estimate: "1–2 crew", is_military: true },
        "RFAL" => AircraftTypeSpec { model: "Dassault Rafale", role: "Multirole Fighter", pax_estimate: "1–2 crew", is_military: true },
        "T38" | "TEX2" | "HAWK" | "T6" => AircraftTypeSpec { model: "Military Jet / Flight Trainer", role: "Military Training", pax_estimate: "1–2 crew", is_military: true },
        "RQ4" | "MQ9" => AircraftTypeSpec { model: "Unmanned ISR Drone", role: "Military UAV / Recon", pax_estimate: "0 (Unmanned)", is_military: true },
        "H60" | "UH60" | "S70" | "H47" | "V22" | "AS65" => AircraftTypeSpec { model: "Military / Coast Guard Rotorcraft", role: "Military Utility / SAR", pax_estimate: "3–4 crew + mission", is_military: true },
        _ => return None,
    };
    Some(spec)
}

/// Heuristic military callsign & ICAO24 range detection (supplements ADSB.lol `dbFlags & 1`).
fn infer_military(icao24: &str, callsign: &str, aircraft_type: &str, source_tag: &str, db_flags: u64) -> bool {
    if source_tag.contains("MIL") || (db_flags & 1) != 0 {
        return true;
    }
    if lookup_aircraft_spec(aircraft_type).is_some_and(|s| s.is_military) {
        return true;
    }
    // US DoD (AE0000..AFFFFF), UK RAF (43C000..43CFFF), France Mil (3B7000..3BFFFF),
    // Germany Mil (3F4000..3FBFFF), Italy Mil (33FF00..33FFFF), Australia RAAF (7CF800..7CFFFF)
    if let Ok(hex_val) = u32::from_str_radix(icao24.trim(), 16) {
        if (0xAE0000..=0xAFFFFF).contains(&hex_val)
            || (0x43C000..=0x43CFFF).contains(&hex_val)
            || (0x3B7000..=0x3BFFFF).contains(&hex_val)
            || (0x3F4000..=0x3FBFFF).contains(&hex_val)
            || (0x33FF00..=0x33FFFF).contains(&hex_val)
            || (0x7CF800..=0x7CFFFF).contains(&hex_val)
        {
            return true;
        }
    }
    let cs = callsign.trim().to_ascii_uppercase();
    const MIL_PREFIXES: &[&str] = &[
        "RCH", "REACH", "CNV", "EVAC", "SPAR", "SAM", "AF1", "AF2", "RRR", "ASCOT",
        "GAF", "CTM", "FAF", "IAM", "NATO", "FORTE", "JAKE", "LAGR", "NCHO", "QID",
        "DUKE", "PAT", "KING", "JOLLY", "NAVY", "USCG", "COAST",
    ];
    MIL_PREFIXES.iter().any(|p| cs.starts_with(p))
}

/// Returns `true` for non-aircraft surface emitters (airport calibration towers `TWR`,
/// ground vehicles `GND`/`C1`/`C2`, fixed obstacles `C3`/`B7`, non-transponder `adsb_icao_nt`).
pub fn is_non_aircraft_emitter(
    adsb_type: &str,
    aircraft_type: &str,
    registration: &str,
    emitter_category: &str,
) -> bool {
    if adsb_type.eq_ignore_ascii_case("adsb_icao_nt") {
        return true;
    }
    let t = aircraft_type.trim().to_ascii_uppercase();
    if matches!(t.as_str(), "TWR" | "GND" | "GRND" | "SERV" | "VEH") {
        return true;
    }
    let r = registration.trim().to_ascii_uppercase();
    if matches!(r.as_str(), "TWR" | "GND") {
        return true;
    }
    let cat = emitter_category.trim().to_ascii_uppercase();
    cat.starts_with('C') || cat == "B7"
}

/// Parse OpenSky Network `/api/states/all` JSON response.
pub fn parse_opensky_states(json: &str) -> Vec<Aircraft> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(states) = root.get("states").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let now = Utc::now();
    let now_unix = now.timestamp();
    let mut out = Vec::with_capacity(states.len());
    for st in states {
        let Some(arr) = st.as_array() else { continue };
        if arr.len() < 14 {
            continue;
        }
        // OpenSky category (index 17 when extended=1): 16=Surface Emergency, 17=Surface Service, 18..=20=Obstacles
        if let Some(cat) = arr.get(17).and_then(|v| v.as_u64()) {
            if cat >= 16 {
                continue;
            }
        }
        let Some(lon) = arr[5].as_f64() else { continue };
        let Some(lat) = arr[6].as_f64() else { continue };
        if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
            continue;
        }
        let pos_unix = arr[3]
            .as_i64()
            .or_else(|| arr[4].as_i64())
            .unwrap_or(now_unix);
        let age_sec = now_unix - pos_unix;
        if age_sec > 90 {
            continue;
        }
        let updated_utc = DateTime::<Utc>::from_timestamp(pos_unix.clamp(now_unix - 90, now_unix), 0)
            .unwrap_or(now);

        let on_ground = arr[8].as_bool().unwrap_or(false);
        let baro_alt = arr[7].as_f64();
        let geo_alt = arr[13].as_f64();
        let alt_m = if on_ground {
            0.0
        } else {
            geo_alt.or(baro_alt).unwrap_or(9_500.0).max(0.0)
        };
        let velocity_mps = arr[9].as_f64().unwrap_or(0.0);
        let heading_deg = arr[10].as_f64().unwrap_or(0.0);
        let vertical_rate_mps = arr[11].as_f64().unwrap_or(0.0);
        let icao24 = arr[0].as_str().unwrap_or("").trim().to_ascii_uppercase();
        let callsign = arr[1].as_str().unwrap_or("").trim().to_string();
        let origin_country = arr[2].as_str().unwrap_or("").to_string();
        let squawk = arr
            .get(14)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let is_military = infer_military(&icao24, &callsign, "", "OPENSKY", 0);

        out.push(Aircraft {
            icao24,
            callsign,
            origin_country,
            registration: String::new(),
            aircraft_type: String::new(),
            emitter_category: String::new(),
            emergency: String::new(),
            is_military,
            lat_deg: lat,
            lon_deg: lon,
            alt_m,
            velocity_mps,
            heading_deg,
            vertical_rate_mps,
            squawk,
            on_ground,
            updated_utc,
            source: "OPENSKY",
            trail: vec![(lat, lon, alt_m)],
            track_rate_dps: 0.0,
            roll_deg: 0.0,
            true_heading_deg: None,
            nav_heading_deg: None,
            nav_altitude_m: None,
            source_tier: if arr.get(16).and_then(|v| v.as_u64()) == Some(2) {
                2 // OpenSky position_source 2 = MLAT
            } else {
                3
            },
            nac_p: 8,
            ias_kt: None,
            tas_kt: None,
            mach: None,
            wind_dir_deg: None,
            wind_spd_kt: None,
            oat_c: None,
            tat_c: None,
            nav_qnh_hpa: None,
            nav_modes: Vec::new(),
            rssi_db: None,
            geom_alt_m: geo_alt.filter(|v| v.is_finite()).map(|v| v.max(0.0)),
            blend_offset_lat: 0.0,
            blend_offset_lon: 0.0,
            blend_offset_alt_m: 0.0,
            blend_start_utc: updated_utc,
        });
    }
    out
}

/// Parse ADSB.lol / airplanes.live / adsb.fi `readsb` v2 JSON (`{"ac": [...]}` or `{"aircraft": [...]}`).
pub fn parse_adsblol_v2(json: &str, source_tag: &'static str) -> Vec<Aircraft> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(ac_list) = root
        .get("ac")
        .or_else(|| root.get("aircraft"))
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };

    let now = Utc::now();
    let mut out = Vec::with_capacity(ac_list.len());
    for ac in ac_list {
        let Some(lat) = ac.get("lat").and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(lon) = ac.get("lon").and_then(|v| v.as_f64()) else {
            continue;
        };
        if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
            continue;
        }
        let adsb_type = ac.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let registration = ac
            .get("r")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let aircraft_type = ac
            .get("t")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let emitter_category = ac
            .get("category")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if is_non_aircraft_emitter(adsb_type, &aircraft_type, &registration, &emitter_category) {
            continue;
        }
        let seen_pos = ac
            .get("seen_pos")
            .or_else(|| ac.get("seen"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if seen_pos > 90.0 {
            continue;
        }
        let updated_utc = now
            - chrono::Duration::milliseconds((seen_pos.clamp(0.0, 90.0) * 1000.0).round() as i64);

        let icao24 = ac
            .get("hex")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let callsign = ac
            .get("flight")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let squawk = ac
            .get("squawk")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let emergency = ac
            .get("emergency")
            .and_then(|v| v.as_str())
            .filter(|s| !s.eq_ignore_ascii_case("none"))
            .unwrap_or("")
            .to_string();
        let db_flags = ac.get("dbFlags").and_then(|v| v.as_u64()).unwrap_or(0);

        // Always inspect BOTH alt_baro and alt_geom for "ground": landing aircraft commonly
        // flip alt_baro -> "ground" while alt_geom still reports airport elevation (~250-1000 ft)!
        let alt_baro = ac.get("alt_baro");
        let alt_geom = ac.get("alt_geom");
        let on_ground = alt_baro
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("ground"))
            || alt_geom
                .and_then(|v| v.as_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("ground"));
        // Prefer alt_geom when valid; if falling back to alt_baro below transition altitude
        // (18,000 ft) and Mode-S EHS broadcast nav_qnh, apply local pressure-altitude correction!
        let alt_ft = if let Some(g_ft) = alt_geom.and_then(|v| v.as_f64()) {
            g_ft
        } else if let Some(b_ft) = alt_baro.and_then(|v| v.as_f64()) {
            if b_ft < 18_000.0 {
                if let Some(qnh) = ac.get("nav_qnh").and_then(|v| v.as_f64()) {
                    if (900.0..=1080.0).contains(&qnh) {
                        b_ft + (qnh - 1013.25) * 27.3
                    } else {
                        b_ft
                    }
                } else {
                    b_ft
                }
            } else {
                b_ft
            }
        } else {
            0.0
        };
        let alt_m = if on_ground {
            0.0
        } else {
            (alt_ft * 0.3048).max(0.0)
        };
        let gs_knots = ac.get("gs").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let velocity_mps = gs_knots * 0.514_444;
        let true_heading_deg = ac.get("true_heading").and_then(|v| v.as_f64());
        let heading_deg = ac
            .get("track")
            .and_then(|v| v.as_f64())
            .or(true_heading_deg)
            .or_else(|| ac.get("mag_heading").and_then(|v| v.as_f64()))
            .unwrap_or(0.0);
        let roll_deg = ac.get("roll").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let tas_mps = ac
            .get("tas")
            .and_then(|v| v.as_f64())
            .map(|kt| kt * 0.514_444)
            .unwrap_or(velocity_mps);
        let track_rate_dps = ac
            .get("track_rate")
            .and_then(|v| v.as_f64())
            .unwrap_or_else(|| {
                if roll_deg.abs() > 1.0 && tas_mps > 25.0 {
                    (9.80665 * roll_deg.to_radians().tan() / tas_mps).to_degrees()
                } else {
                    0.0
                }
            });
        let nav_heading_deg = ac.get("nav_heading").and_then(|v| v.as_f64());
        let nav_altitude_m = ac
            .get("nav_altitude_mcp")
            .or_else(|| ac.get("nav_altitude_fms"))
            .and_then(|v| v.as_f64())
            .map(|ft| (ft * 0.3048).clamp(0.0, 22_000.0));
        let source_tier = adsb_source_tier(adsb_type);
        let nac_p = ac
            .get("nac_p")
            .and_then(|v| v.as_u64())
            .unwrap_or(8)
            .min(11) as u8;
        let geom_rate_fpm = ac
            .get("geom_rate")
            .or_else(|| ac.get("baro_rate"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let vertical_rate_mps = geom_rate_fpm * 0.005_08;

        let opt_f32 = |key: &str| -> Option<f32> {
            ac.get(key)
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite())
                .map(|v| v as f32)
        };
        let ias_kt = opt_f32("ias");
        let tas_kt = opt_f32("tas");
        let mach = opt_f32("mach");
        let wind_dir_deg = opt_f32("wd");
        let wind_spd_kt = opt_f32("ws");
        let oat_c = opt_f32("oat");
        let tat_c = opt_f32("tat");
        let nav_qnh_hpa = opt_f32("nav_qnh");
        let nav_modes = ac
            .get("nav_modes")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let rssi_db = opt_f32("rssi");
        let geom_alt_m = alt_geom
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite())
            .map(|ft| (ft * 0.3048).max(0.0));

        let is_military = infer_military(&icao24, &callsign, &aircraft_type, source_tag, db_flags);
        let origin_country = ac
            .get("ownOp")
            .or_else(|| ac.get("desc"))
            .and_then(|v| v.as_str())
            .unwrap_or(&aircraft_type)
            .to_string();

        out.push(Aircraft {
            icao24,
            callsign,
            origin_country,
            registration,
            aircraft_type,
            emitter_category,
            emergency,
            is_military,
            lat_deg: lat,
            lon_deg: lon,
            alt_m,
            velocity_mps,
            heading_deg,
            vertical_rate_mps,
            squawk,
            on_ground,
            updated_utc,
            source: source_tag,
            trail: vec![(lat, lon, alt_m)],
            track_rate_dps,
            roll_deg,
            true_heading_deg,
            nav_heading_deg,
            nav_altitude_m,
            source_tier,
            nac_p,
            ias_kt,
            tas_kt,
            mach,
            wind_dir_deg,
            wind_spd_kt,
            oat_c,
            tat_c,
            nav_qnh_hpa,
            nav_modes,
            rssi_db,
            geom_alt_m,
            blend_offset_lat: 0.0,
            blend_offset_lon: 0.0,
            blend_offset_alt_m: 0.0,
            blend_start_utc: updated_utc,
        });
    }
    out
}

/// Parse HexDB `/api/v1/aircraft/{icao24}` response into an `AircraftEnrichment`.
pub fn parse_hexdb_aircraft(json: &str, target: &mut AircraftEnrichment) {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return;
    };
    if let Some(s) = v.get("Registration").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
        target.registration = s.trim().to_string();
    }
    if let Some(s) = v.get("Manufacturer").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
        target.manufacturer = s.trim().to_string();
    }
    if let Some(s) = v.get("Type").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
        target.model = s.trim().to_string();
    }
    if let Some(s) = v.get("ICAOTypeCode").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
        target.icao_type = s.trim().to_ascii_uppercase();
    }
    if let Some(s) = v.get("RegisteredOwners").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
        target.owner_operator = s.trim().to_string();
    }
}

/// Parse HexDB `/api/v1/route/icao/{callsign}` -> `(origin_icao, dest_icao, full_route)`.
pub fn parse_hexdb_route(json: &str) -> Option<(String, String, String)> {
    let v: Value = serde_json::from_str(json).ok()?;
    let route = v.get("route")?.as_str()?.trim();
    let mut parts = route.split('-');
    let orig = parts.next()?.trim().to_ascii_uppercase();
    let dest = parts.next_back()?.trim().to_ascii_uppercase();
    if orig.len() >= 3 && dest.len() >= 3 && orig != dest {
        Some((orig, dest, route.to_string()))
    } else {
        None
    }
}

/// Parse HexDB `/api/v1/airport/icao/{icao}` -> `(airport_label, lat, lon)`.
pub fn parse_hexdb_airport(json: &str) -> Option<(String, f64, f64)> {
    let v: Value = serde_json::from_str(json).ok()?;
    let lat = v.get("latitude")?.as_f64()?;
    let lon = v.get("longitude")?.as_f64()?;
    if !lat.is_finite() || !lon.is_finite() {
        return None;
    }
    let name = v.get("airport").and_then(|x| x.as_str()).unwrap_or("");
    let iata = v.get("iata").and_then(|x| x.as_str()).unwrap_or("");
    let cc = v.get("country_code").and_then(|x| x.as_str()).unwrap_or("");
    let label = if !iata.is_empty() && !name.is_empty() {
        format!("{iata} · {name} ({cc})")
    } else if !name.is_empty() {
        format!("{name} ({cc})")
    } else {
        cc.to_string()
    };
    Some((label, lat, lon))
}

pub fn opensky_url(relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!("{}/api/aircraft/opensky", relay.trim_end_matches('/'))
    } else {
        "https://opensky-network.org/api/states/all?extended=1".to_string()
    }
}

pub fn adsblol_mil_url(relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!("{}/api/aircraft/adsblol-mil", relay.trim_end_matches('/'))
    } else {
        "https://api.adsb.lol/v2/mil".to_string()
    }
}

pub fn adsblol_pia_url(relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!("{}/api/aircraft/adsblol-pia", relay.trim_end_matches('/'))
    } else {
        "https://api.adsb.lol/v2/pia".to_string()
    }
}

pub fn adsbfi_mil_url() -> &'static str {
    "https://opendata.adsb.fi/api/v2/mil"
}

pub fn adsbfi_point_url(lat: f64, lon: f64, dist_nm: u32) -> String {
    format!("https://opendata.adsb.fi/api/v3/lat/{lat:.2}/lon/{lon:.2}/dist/{dist_nm}")
}

pub fn airplanes_live_point_url(lat: f64, lon: f64, dist_nm: u32) -> String {
    format!("https://api.airplanes.live/v2/point/{lat:.2}/{lon:.2}/{dist_nm}")
}

pub fn airplanes_live_mil_url() -> &'static str {
    "https://api.airplanes.live/v2/mil"
}

pub fn adsbone_point_url(lat: f64, lon: f64, dist_nm: u32) -> String {
    format!("https://api.adsb.one/v2/point/{lat:.2}/{lon:.2}/{dist_nm}")
}

pub fn adsbdb_aircraft_url(icao24: &str, callsign: &str) -> String {
    let hex = icao24.trim().to_ascii_uppercase();
    let cs = callsign.trim().to_ascii_uppercase();
    if cs.len() >= 3 {
        format!("https://api.adsbdb.com/v0/aircraft/{hex}?callsign={cs}")
    } else {
        format!("https://api.adsbdb.com/v0/aircraft/{hex}")
    }
}

/// Parse `adsbdb.com` `/v0/aircraft/{hex}?callsign={cs}` combined aircraft + flightroute JSON.
pub fn parse_adsbdb_enrichment(json: &str, target: &mut AircraftEnrichment) -> bool {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return false;
    };
    let Some(resp) = root.get("response") else {
        return false;
    };
    let mut updated = false;
    if let Some(ac) = resp.get("aircraft") {
        if target.registration.is_empty() {
            if let Some(s) = ac.get("registration").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                target.registration = s.trim().to_string();
                updated = true;
            }
        }
        if target.manufacturer.is_empty() {
            if let Some(s) = ac.get("manufacturer").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                target.manufacturer = s.trim().to_string();
                updated = true;
            }
        }
        if target.model.is_empty() {
            if let Some(s) = ac.get("type").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                target.model = s.trim().to_string();
                updated = true;
            }
        }
        if target.icao_type.is_empty() {
            if let Some(s) = ac.get("icao_type").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                target.icao_type = s.trim().to_ascii_uppercase();
                updated = true;
            }
        }
        if target.owner_operator.is_empty() {
            if let Some(s) = ac.get("registered_owner").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                target.owner_operator = s.trim().to_string();
                updated = true;
            }
        }
    }
    if target.origin_icao.is_empty() {
        if let Some(fr) = resp.get("flightroute") {
            let orig = fr.get("origin");
            let dest = fr.get("destination");
            if let (Some(o_icao), Some(d_icao)) = (
                orig.and_then(|o| o.get("icao_code")).and_then(|v| v.as_str()),
                dest.and_then(|d| d.get("icao_code")).and_then(|v| v.as_str()),
            ) {
                let o = o_icao.trim().to_ascii_uppercase();
                let d = d_icao.trim().to_ascii_uppercase();
                if o.len() >= 3 && d.len() >= 3 && o != d {
                    target.origin_icao = o.clone();
                    target.dest_icao = d.clone();
                    target.route_str = format!("{o}-{d}");
                    if let Some(o_obj) = orig {
                        let name = o_obj.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let iata = o_obj.get("iata_code").and_then(|v| v.as_str()).unwrap_or("");
                        target.origin_name = if !iata.is_empty() && !name.is_empty() {
                            format!("{iata} · {name}")
                        } else {
                            name.to_string()
                        };
                        if let (Some(la), Some(lo)) = (
                            o_obj.get("latitude").and_then(|v| v.as_f64()),
                            o_obj.get("longitude").and_then(|v| v.as_f64()),
                        ) {
                            if la.is_finite() && lo.is_finite() {
                                target.origin_lat_lon = Some((la, lo));
                            }
                        }
                    }
                    if let Some(d_obj) = dest {
                        let name = d_obj.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let iata = d_obj.get("iata_code").and_then(|v| v.as_str()).unwrap_or("");
                        target.dest_name = if !iata.is_empty() && !name.is_empty() {
                            format!("{iata} · {name}")
                        } else {
                            name.to_string()
                        };
                        if let (Some(la), Some(lo)) = (
                            d_obj.get("latitude").and_then(|v| v.as_f64()),
                            d_obj.get("longitude").and_then(|v| v.as_f64()),
                        ) {
                            if la.is_finite() && lo.is_finite() {
                                target.dest_lat_lon = Some((la, lo));
                            }
                        }
                    }
                    updated = true;
                }
            }
        }
    }
    updated
}

pub fn adsblol_ladd_url(relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!("{}/api/aircraft/adsblol-ladd", relay.trim_end_matches('/'))
    } else {
        "https://api.adsb.lol/v2/ladd".to_string()
    }
}

pub fn adsblol_point_url(lat: f64, lon: f64, dist_nm: u32, relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!(
            "{}/api/aircraft/point?lat={lat:.2}&lon={lon:.2}&dist={dist_nm}",
            relay.trim_end_matches('/')
        )
    } else {
        format!("https://api.adsb.lol/v2/point/{lat:.2}/{lon:.2}/{dist_nm}")
    }
}

pub fn relay_global_aircraft_url(relay_url: &str) -> String {
    format!("{}/api/aircraft/global", relay_url.trim_end_matches('/'))
}

pub fn relay_aircraft_enrich_url(relay_url: &str, icao24: &str, callsign: &str) -> String {
    let base = relay_url.trim_end_matches('/');
    let hex = icao24.trim().to_ascii_uppercase();
    let cs = callsign.trim().to_ascii_uppercase();
    if cs.len() >= 3 {
        format!("{base}/api/aircraft/enrich?icao24={hex}&callsign={cs}")
    } else {
        format!("{base}/api/aircraft/enrich?icao24={hex}")
    }
}

pub fn hexdb_aircraft_url(icao24: &str) -> String {
    format!("https://hexdb.io/api/v1/aircraft/{}", icao24.trim().to_ascii_lowercase())
}

pub fn hexdb_route_url(callsign: &str) -> String {
    format!("https://hexdb.io/api/v1/route/icao/{}", callsign.trim().to_ascii_uppercase())
}

pub fn hexdb_airport_url(icao: &str) -> String {
    format!("https://hexdb.io/api/v1/airport/icao/{}", icao.trim().to_ascii_uppercase())
}

pub fn adsblol_routeset_url() -> &'static str {
    "https://api.adsb.lol/api/0/routeset"
}

pub fn planespotters_photo_url(icao24: &str) -> String {
    format!(
        "https://api.planespotters.net/pub/photos/hex/{}",
        icao24.trim().to_ascii_lowercase()
    )
}

/// Parse `api.adsb.lol/api/0/routeset` response for a given `callsign`.
/// Returns `(origin_code, dest_code, route_str)` using ICAO `airport_codes` when available,
/// falling back to `_airport_codes_iata` or `_airports`.
pub fn parse_adsblol_routeset_response(json: &str, callsign: &str) -> Option<(String, String, String)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let target_cs = callsign.trim().to_ascii_uppercase();
    let entries: &[Value] = if let Some(arr) = root.as_array() {
        arr.as_slice()
    } else if root.is_object() {
        std::slice::from_ref(&root)
    } else {
        return None;
    };

    let extract_route = |entry: &Value| -> Option<(String, String, String)> {
        if entry.get("plausible").and_then(|v| v.as_bool()) == Some(false) {
            return None;
        }
        let raw_route = entry
            .get("airport_codes")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("unknown"))
            .or_else(|| {
                entry
                    .get("_airport_codes_iata")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("unknown"))
            })
            .map(str::to_string)
            .or_else(|| {
                let airports = entry.get("_airports")?.as_array()?;
                let codes: Vec<String> = airports
                    .iter()
                    .filter_map(|ap| {
                        ap.get("icao")
                            .or_else(|| ap.get("iata"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.trim().to_ascii_uppercase())
                            .filter(|s| s.len() >= 3)
                    })
                    .collect();
                if codes.len() >= 2 {
                    Some(codes.join("-"))
                } else {
                    None
                }
            })?;

        let route_upper = raw_route.to_ascii_uppercase();
        let mut parts = route_upper.split('-').map(str::trim).filter(|s| !s.is_empty());
        let orig = parts.next()?.to_string();
        let dest = parts.next_back()?.to_string();
        if orig.len() >= 3 && dest.len() >= 3 && orig != dest {
            Some((orig, dest, route_upper))
        } else {
            None
        }
    };

    if !target_cs.is_empty() {
        for entry in entries {
            let entry_cs = entry
                .get("callsign")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_ascii_uppercase())
                .unwrap_or_default();
            if entry_cs == target_cs {
                if let Some(res) = extract_route(entry) {
                    return Some(res);
                }
            }
        }
        return None;
    }

    entries.iter().find_map(extract_route)
}

/// Parse Planespotters.net `/pub/photos/hex/{icao24}` response.
/// Returns `(thumbnail_large_src, photographer, link)` for the first available photograph.
pub fn parse_planespotters_photo_response(json: &str) -> Option<(String, String, String)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let photos = root.get("photos")?.as_array()?;
    for photo in photos {
        let src = photo
            .get("thumbnail_large")
            .and_then(|t| t.get("src"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                photo
                    .get("thumbnail")
                    .and_then(|t| t.get("src"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });
        let Some(url) = src else {
            continue;
        };
        let photographer = photo
            .get("photographer")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let link = photo
            .get("link")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        return Some((url.to_string(), photographer, link));
    }
    None
}

/// Compact wire format used by `terra-relay` `/api/aircraft/global` so clients download
/// the entire pre-merged global airspace in one tiny gzipped JSON request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayAircraftWire {
    pub h: String,         // icao24 hex
    #[serde(default)]
    pub c: String,         // callsign
    #[serde(default)]
    pub r: String,         // registration
    #[serde(default)]
    pub t: String,         // aircraft_type
    #[serde(default)]
    pub o: String,         // origin_country / owner
    #[serde(default)]
    pub cat: String,       // emitter_category
    #[serde(default)]
    pub em: String,        // emergency
    #[serde(default)]
    pub m: bool,           // is_military
    pub la: f64,           // lat_deg
    pub lo: f64,           // lon_deg
    pub al: f64,           // alt_m
    pub v: f64,            // velocity_mps
    pub hd: f64,           // heading_deg
    #[serde(default)]
    pub vr: f64,           // vertical_rate_mps
    #[serde(default)]
    pub sq: String,        // squawk
    #[serde(default)]
    pub g: bool,           // on_ground
    pub ts: i64,           // updated_utc unix timestamp
    #[serde(default)]
    pub tr: f64,           // track_rate_dps (deg/s)
    #[serde(default)]
    pub rl: f64,           // roll_deg (deg)
    #[serde(default)]
    pub th: Option<f64>,   // true_heading_deg
    #[serde(default)]
    pub nh: Option<f64>,   // nav_heading_deg
    #[serde(default)]
    pub na: Option<f64>,   // nav_altitude_m
    #[serde(default)]
    pub qt: u8,            // source_tier (4=adsb_icao, 3=tisb/adsr, 2=mlat, 1=other)
    #[serde(default)]
    pub np: u8,            // nac_p (0..11)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ias: Option<f32>,  // ias_kt
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tas: Option<f32>,  // tas_kt
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ma: Option<f32>,   // mach
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wd: Option<f32>,   // wind_dir_deg
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws: Option<f32>,   // wind_spd_kt
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oat: Option<f32>,  // oat_c
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tat: Option<f32>,  // tat_c
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qnh: Option<f32>,  // nav_qnh_hpa
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nm: Vec<String>,   // nav_modes
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rs: Option<f32>,   // rssi_db
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ag: Option<f64>,   // geom_alt_m
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayGlobalAircraftResponse {
    pub updated_unix: i64,
    pub source: String,
    pub aircraft: Vec<RelayAircraftWire>,
}

/// Parse `terra-relay` `/api/aircraft/global` response into live `Aircraft` structs.
pub fn parse_relay_global_aircraft(json: &str) -> Option<(String, Vec<Aircraft>)> {
    let parsed: RelayGlobalAircraftResponse = serde_json::from_str(json).ok()?;
    let mut out = Vec::with_capacity(parsed.aircraft.len());
    for w in parsed.aircraft {
        if !w.la.is_finite() || !w.lo.is_finite() || w.la.abs() > 90.0 || w.lo.abs() > 180.0 {
            continue;
        }
        if is_non_aircraft_emitter("", &w.t, &w.r, &w.cat) {
            continue;
        }
        let updated_utc = DateTime::<Utc>::from_timestamp(w.ts, 0).unwrap_or_else(Utc::now);
        let alt_clamped = if w.g { 0.0 } else { w.al.max(0.0) };
        out.push(Aircraft {
            icao24: w.h,
            callsign: w.c,
            origin_country: w.o,
            registration: w.r,
            aircraft_type: w.t,
            emitter_category: w.cat,
            emergency: w.em,
            is_military: w.m,
            lat_deg: w.la,
            lon_deg: w.lo,
            alt_m: alt_clamped,
            velocity_mps: w.v,
            heading_deg: w.hd,
            vertical_rate_mps: w.vr,
            squawk: w.sq,
            on_ground: w.g,
            updated_utc,
            source: "TERRA-RELAY",
            trail: vec![(w.la, w.lo, alt_clamped)],
            track_rate_dps: w.tr,
            roll_deg: w.rl,
            true_heading_deg: w.th,
            nav_heading_deg: w.nh,
            nav_altitude_m: w.na,
            source_tier: if w.qt > 0 { w.qt } else { 3 },
            nac_p: if w.np > 0 { w.np } else { 8 },
            ias_kt: w.ias,
            tas_kt: w.tas,
            mach: w.ma,
            wind_dir_deg: w.wd,
            wind_spd_kt: w.ws,
            oat_c: w.oat,
            tat_c: w.tat,
            nav_qnh_hpa: w.qnh,
            nav_modes: w.nm,
            rssi_db: w.rs,
            geom_alt_m: w.ag,
            blend_offset_lat: 0.0,
            blend_offset_lon: 0.0,
            blend_offset_alt_m: 0.0,
            blend_start_utc: updated_utc,
        });
    }
    Some((parsed.source, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_military_adsb_and_hexdb_enrichment() {
        let mil_json = r#"{"ac":[{"hex":"ae57d5","flight":"C2011 ","r":"2011","t":"C30J","dbFlags":1,"alt_geom":10675,"gs":287.1,"track":161.9,"lat":20.30,"lon":-156.78,"category":"A3"}]}"#;
        let acs = parse_adsblol_v2(mil_json, "ADSB.LOL-MIL");
        assert_eq!(acs.len(), 1);
        assert!(acs[0].is_military);
        assert_eq!(acs[0].aircraft_type, "C30J");
        assert_eq!(acs[0].registration, "2011");

        let spec = lookup_aircraft_spec("C30J").unwrap();
        assert!(spec.is_military);

        let mut enr = AircraftEnrichment { icao24: "AE2661".into(), ..Default::default() };
        parse_hexdb_aircraft(
            r#"{"ModeS":"AE2661","Registration":"6507","Manufacturer":"Aerospatiale","ICAOTypeCode":"AS65","Type":"MH-65E Dolphin","RegisteredOwners":"United States Coast Guard"}"#,
            &mut enr,
        );
        assert_eq!(enr.owner_operator, "United States Coast Guard");
        assert_eq!(enr.model, "MH-65E Dolphin");

        let (o, d, _) = parse_hexdb_route(r#"{"flight":"BAW117","route":"EGLL-KJFK"}"#).unwrap();
        assert_eq!((o.as_str(), d.as_str()), ("EGLL", "KJFK"));

        // Also support opendata.adsb.fi's `{"aircraft": [...]}` root key
        let fi_json = r#"{"aircraft":[{"hex":"4cac86","flight":"RYR22ZN ","r":"EI-HMZ","t":"B38M","category":"A3","lat":51.5,"lon":1.2,"alt_geom":31000,"gs":435.0,"track":112.0}]}"#;
        let fi_acs = parse_adsblol_v2(fi_json, "ADSB.FI");
        assert_eq!(fi_acs.len(), 1);
        assert!(!fi_acs[0].is_military);
        assert_eq!(fi_acs[0].aircraft_type, "B38M");
    }

    #[test]
    fn smart_aircraft_enrichment_ttl_reuses_long_haul_flight_plan() {
        let now = 1_760_000_000i64;
        let enr = AircraftEnrichment {
            icao24: "406A91".into(),
            registration: "G-ZBKA".into(),
            model: "Boeing 787-9 Dreamliner".into(),
            origin_icao: "EGLL".into(),
            dest_icao: "KJFK".into(),
            route_str: "EGLL-KJFK".into(),
            airframe_fetched_unix: now - 3600 * 24 * 5, // 5 days old -> still fresh!
            route_callsign: "BAW117".into(),
            route_fetched_unix: now - 3600 * 6,        // 6 hours into flight -> still fresh!
            ..Default::default()
        };
        assert!(!enr.needs_airframe_refresh(now));
        assert!(!enr.needs_route_refresh("BAW117", now));
        assert!(!enr.needs_route_refresh(" baw117 ", now));
        // Next flight leg with new callsign only refreshes route, not static airframe!
        assert!(enr.needs_route_refresh("BAW118", now));
        assert!(!enr.needs_airframe_refresh(now));
        // After 13 hours same callsign refreshes route
        assert!(enr.needs_route_refresh("BAW117", now + 3600 * 7));
        // After 31 days airframe refreshes
        assert!(enr.needs_airframe_refresh(now + 3600 * 24 * 26));
    }

    #[test]
    fn filters_ground_beacons_and_detects_landed_planes_with_numeric_alt_geom() {
        // Real Manchester Airport ADSB.lol snapshot:
        // - 425852 is an airport calibration tower (adsb_icao_nt / TWR) -> must be filtered out!
        // - 407e82 (RUK6887) just landed: alt_baro="ground", alt_geom=425, gs=93 -> MUST be on_ground=true!
        // - 010245 (MSR782) taxiing with seen_pos=3.0 -> must be kept, on_ground=true, updated_utc adjusted!
        let json = r#"{
            "ac": [
                {"hex":"425852","type":"adsb_icao_nt","r":"TWR","t":"TWR","alt_baro":"ground","gs":0.0,"lat":53.3409,"lon":-2.2833,"seen_pos":1.0},
                {"hex":"407e82","type":"adsb_icao","flight":"RUK6887 ","r":"G-RUKI","t":"B738","category":"A3","alt_baro":"ground","alt_geom":425,"gs":93.0,"track":230.3,"lat":53.3547,"lon":-2.2729,"seen_pos":37.1},
                {"hex":"010245","type":"adsb_icao","flight":"MSR782  ","r":"SU-GFU","t":"A21N","category":"A3","alt_baro":"ground","gs":10.8,"true_heading":53.44,"lat":53.3564,"lon":-2.2740,"seen_pos":3.0},
                {"hex":"abc123","type":"adsb_icao","r":"VEH1","t":"GND","category":"C2","alt_baro":"ground","gs":12.0,"lat":53.355,"lon":-2.275,"seen_pos":0.5}
            ]
        }"#;
        let acs = parse_adsblol_v2(json, "ADSB.LOL");
        assert_eq!(acs.len(), 2, "TWR beacon and C2 ground vehicle must be filtered out");

        let ruk = acs.iter().find(|a| a.icao24 == "407E82").unwrap();
        assert!(ruk.on_ground, "alt_baro=\"ground\" must mark aircraft on_ground even when alt_geom is numeric");
        assert_eq!(ruk.alt_m, 0.0);
        // Grounded aircraft must NOT dead-reckon off the runway!
        let future = Utc::now() + chrono::Duration::seconds(60);
        let (lat, lon, alt) = ruk.current_position(future);
        assert!((lat - ruk.lat_deg).abs() < 1e-9 && (lon - ruk.lon_deg).abs() < 1e-9 && alt == 0.0);

        let msr = acs.iter().find(|a| a.icao24 == "010245").unwrap();
        assert!(msr.on_ground);
        assert!((msr.heading_deg - 53.44).abs() < 0.01);
        let age_ms = (Utc::now() - msr.updated_utc).num_milliseconds();
        assert!(age_ms >= 2_500 && age_ms <= 6_000, "seen_pos must adjust updated_utc: {age_ms}ms");
    }

    #[test]
    fn descending_approach_dead_reckoning_stops_at_touchdown() {
        let now = Utc::now();
        let ac = Aircraft {
            icao24: "APPROACH".into(),
            callsign: "BAW1".into(),
            origin_country: "UK".into(),
            registration: String::new(),
            aircraft_type: "A320".into(),
            emitter_category: "A3".into(),
            emergency: String::new(),
            is_military: false,
            lat_deg: 53.36,
            lon_deg: -2.27,
            alt_m: 60.0,           // 60m AGL (~200 ft)
            velocity_mps: 70.0,    // ~136 kt
            heading_deg: 230.0,
            vertical_rate_mps: -4.0, // ~-800 fpm -> touchdown in 15s, capped by low-alt 12s
            squawk: String::new(),
            on_ground: false,
            updated_utc: now,
            source: "TEST",
            trail: vec![],
            track_rate_dps: 0.0,
            roll_deg: 0.0,
            true_heading_deg: None,
            nav_heading_deg: None,
            nav_altitude_m: None,
            source_tier: 4,
            nac_p: 10,
            ias_kt: None,
            tas_kt: None,
            mach: None,
            wind_dir_deg: None,
            wind_spd_kt: None,
            oat_c: None,
            tat_c: None,
            nav_qnh_hpa: None,
            nav_modes: Vec::new(),
            rssi_db: None,
            geom_alt_m: None,
            blend_offset_lat: 0.0,
            blend_offset_lon: 0.0,
            blend_offset_alt_m: 0.0,
            blend_start_utc: now,
        };
        let (lat_12, lon_12, _) = ac.current_position(now + chrono::Duration::seconds(12));
        let (lat_60, lon_60, _) = ac.current_position(now + chrono::Duration::seconds(60));
        assert!((lat_12 - lat_60).abs() < 1e-9 && (lon_12 - lon_60).abs() < 1e-9);
    }

    #[test]
    fn curved_turn_prediction_nav_clamps_and_quality_fusion_rejects_stale_and_mlat_outliers() {
        let now = Utc::now();
        let json = r#"{
            "ac": [
                {"hex":"406a91","type":"adsb_icao","flight":"BAW117","t":"B789","alt_baro":8000,"nav_qnh":990.0,"gs":250.0,"track":90.0,"track_rate":2.5,"roll":18.0,"nav_heading":100.0,"nav_altitude_mcp":10000,"geom_rate":2000,"nac_p":10,"lat":51.50,"lon":-0.10,"seen_pos":0.2}
            ]
        }"#;
        let acs = parse_adsblol_v2(json, "AIRPLANES.LIVE");
        assert_eq!(acs.len(), 1);
        let ac = &acs[0];
        // QNH 990 hPa (23.25 hPa below 1013.25) lowers pressure altitude by ~635 ft (~193 m)
        let uncorrected_m = 8000.0 * 0.3048;
        assert!(ac.alt_m < uncorrected_m - 150.0 && ac.alt_m > uncorrected_m - 240.0);

        // Curved turn should rotate heading toward 100 deg and clamp cleanly at nav_heading = 100!
        let k = ac.current_kinematics(ac.updated_utc + chrono::Duration::seconds(12));
        assert!(k.track_deg > 95.0 && k.track_deg <= 100.01, "heading={}", k.track_deg);
        // Climb should clamp cleanly at MCP 10,000 ft (3,048 m)!
        let k_climb = ac.current_kinematics(ac.updated_utc + chrono::Duration::seconds(35));
        assert!(k_climb.alt_m <= 10_000.0 * 0.3048 + 1.0);

        // Multi-source fusion: stale OpenSky fix must NOT overwrite fresher ADS-B fix
        let mut map: HashMap<String, Aircraft> = HashMap::new();
        merge_aircraft_into(&mut map, ac.clone());

        let mut stale = ac.clone();
        stale.lat_deg = 51.40;
        stale.updated_utc = ac.updated_utc - chrono::Duration::seconds(15);
        stale.source = "OPENSKY";
        stale.source_tier = 3;
        stale.registration = "G-ZBKA".into();
        merge_aircraft_into(&mut map, stale);
        let kept = map.get("406A91").unwrap();
        assert!((kept.lat_deg - 51.50).abs() < 1e-6, "stale fix must not clobber fresher ADS-B");
        assert_eq!(kept.registration, "G-ZBKA", "metadata must still backfill from rejected fix");

        // MLAT teleport outlier (10 km in 1s -> 10,000 m/s) must be rejected
        let mut mlat_spike = ac.clone();
        mlat_spike.lat_deg = 51.60;
        mlat_spike.updated_utc = ac.updated_utc + chrono::Duration::seconds(1);
        mlat_spike.source_tier = 2;
        merge_aircraft_into(&mut map, mlat_spike);
        assert!((map.get("406A91").unwrap().lat_deg - 51.50).abs() < 1e-6);

        // Valid newer ADS-B fix should be accepted and smoothly blended
        let mut newer = ac.clone();
        newer.lat_deg = 51.501;
        newer.lon_deg = -0.085;
        newer.updated_utc = now + chrono::Duration::seconds(2);
        merge_aircraft_into(&mut map, newer);
        assert!((map.get("406A91").unwrap().lon_deg - (-0.085)).abs() < 1e-6);
    }

    #[test]
    fn parses_mode_s_ehs_telemetry_and_computes_headwind() {
        let json = r#"{
            "ac": [
                {
                    "hex": "406a91",
                    "type": "adsb_icao",
                    "flight": "BAW117  ",
                    "r": "G-ZBKA",
                    "t": "B789",
                    "alt_baro": 36000,
                    "alt_geom": 36400,
                    "gs": 452.3,
                    "ias": 274,
                    "tas": 495,
                    "mach": 0.852,
                    "wd": 270,
                    "ws": 64,
                    "oat": -54,
                    "tat": -23,
                    "track": 270.0,
                    "true_heading": 268.5,
                    "nav_qnh": 1013.6,
                    "nav_altitude_mcp": 36000,
                    "nav_modes": ["autopilot", "vnav", "lnav", "tcas"],
                    "rssi": -14.2,
                    "lat": 52.10,
                    "lon": -15.40,
                    "seen_pos": 0.4
                }
            ]
        }"#;
        let acs = parse_adsblol_v2(json, "ADSB.LOL");
        assert_eq!(acs.len(), 1);
        let ac = &acs[0];
        assert_eq!(ac.ias_kt, Some(274.0));
        assert_eq!(ac.tas_kt, Some(495.0));
        assert!((ac.mach.unwrap() - 0.852).abs() < 1e-4);
        assert_eq!(ac.wind_dir_deg, Some(270.0));
        assert_eq!(ac.wind_spd_kt, Some(64.0));
        assert_eq!(ac.oat_c, Some(-54.0));
        assert_eq!(ac.tat_c, Some(-23.0));
        assert!((ac.nav_qnh_hpa.unwrap() - 1013.6).abs() < 1e-2);
        assert_eq!(ac.nav_modes, vec!["autopilot", "vnav", "lnav", "tcas"]);
        assert!((ac.rssi_db.unwrap() - (-14.2)).abs() < 1e-2);
        assert!((ac.geom_alt_m.unwrap() - 36_400.0 * 0.3048).abs() < 0.5);

        // Flying track 270 into wind FROM 270 -> pure +64 kt headwind
        assert!((ac.headwind_kt().unwrap() - 64.0).abs() < 0.05);

        // Flying eastbound (090) with wind FROM 270 -> pure -64 kt tailwind
        let mut east = ac.clone();
        east.heading_deg = 90.0;
        assert!((east.headwind_kt().unwrap() - (-64.0)).abs() < 0.05);

        // Crosswind from 270 flying north (000) -> 0 kt headwind component
        let mut north = ac.clone();
        north.heading_deg = 0.0;
        assert!(north.headwind_kt().unwrap().abs() < 0.05);

        // Missing wind yields None
        let mut calm = ac.clone();
        calm.wind_spd_kt = None;
        assert!(calm.headwind_kt().is_none());

        // Round-trip through RelayAircraftWire preserves all Mode-S EHS fields
        let wire_json = serde_json::to_string(&RelayGlobalAircraftResponse {
            updated_unix: ac.updated_utc.timestamp(),
            source: "TEST".into(),
            aircraft: vec![ac.to_wire()],
        })
        .unwrap();
        let (_, parsed) = parse_relay_global_aircraft(&wire_json).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].ias_kt, ac.ias_kt);
        assert_eq!(parsed[0].nav_modes, ac.nav_modes);
        assert_eq!(parsed[0].rssi_db, ac.rssi_db);
    }

    #[test]
    fn parses_adsblol_routeset_and_planespotters_photo() {
        let routeset_json = r#"[
            {
                "callsign": "OTHER1",
                "airport_codes": "KLAX-KJFK",
                "plausible": true
            },
            {
                "callsign": "BAW117",
                "airport_codes": "EGLL-KJFK",
                "_airport_codes_iata": "LHR-JFK",
                "plausible": false
            },
            {
                "callsign": "BAW117",
                "airport_codes": "EGLL-KORD-KJFK",
                "_airport_codes_iata": "LHR-ORD-JFK",
                "plausible": true
            }
        ]"#;
        let (orig, dest, route) = parse_adsblol_routeset_response(routeset_json, " baw117 ").unwrap();
        assert_eq!(orig, "EGLL");
        assert_eq!(dest, "KJFK");
        assert_eq!(route, "EGLL-KORD-KJFK");
        assert!(parse_adsblol_routeset_response(routeset_json, "NOPE99").is_none());

        // Fallback to _airports array when airport_codes is "unknown"
        let airports_fallback = r#"[{"callsign":"UAL901","airport_codes":"unknown","_airports":[{"icao":"KSFO","iata":"SFO"},{"icao":"EGLL","iata":"LHR"}],"plausible":true}]"#;
        let (fo, fd, fr) = parse_adsblol_routeset_response(airports_fallback, "UAL901").unwrap();
        assert_eq!((fo.as_str(), fd.as_str(), fr.as_str()), ("KSFO", "EGLL", "KSFO-EGLL"));

        let ps_json = r#"{
            "photos": [
                {
                    "id": "1523456",
                    "thumbnail": { "src": "https://t.plnspttrs.net/thumb.jpg" },
                    "thumbnail_large": { "src": "https://t.plnspttrs.net/large.jpg" },
                    "link": "https://www.planespotters.net/photo/1523456/g-zbka",
                    "photographer": "Jane Spotter"
                }
            ]
        }"#;
        let (src, credit, link) = parse_planespotters_photo_response(ps_json).unwrap();
        assert_eq!(src, "https://t.plnspttrs.net/large.jpg");
        assert_eq!(credit, "Jane Spotter");
        assert_eq!(link, "https://www.planespotters.net/photo/1523456/g-zbka");
        assert!(parse_planespotters_photo_response(r#"{"photos":[]}"#).is_none());

        // New AircraftEnrichment fields default cleanly when deserializing older cache entries
        let old_enr: AircraftEnrichment = serde_json::from_str(r#"{"icao24":"406A91","model":"Boeing 787-9"}"#).unwrap();
        assert_eq!(old_enr.photo_url, "");
        assert_eq!(old_enr.photo_credit, "");
        assert_eq!(old_enr.photo_link, "");
        assert_eq!(old_enr.airline_name, "");
    }
}
