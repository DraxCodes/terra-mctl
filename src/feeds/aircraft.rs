//! Real-time ADS-B aircraft tracking (OpenSky Network & ADSB.lol),
//! live breadcrumb flight trails, military vs. civil classification,
//! HexDB public aircraft/route/airport enrichment, and ICAO type capacity lookup.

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

impl Aircraft {
    /// Current dead-reckoned position `(lat_deg, lon_deg, alt_m)` at `now`.
    pub fn current_position(&self, now: DateTime<Utc>) -> (f64, f64, f64) {
        if self.on_ground {
            return (self.lat_deg, self.lon_deg, self.alt_m.max(50.0));
        }
        let dt = (now - self.updated_utc).num_milliseconds() as f64 / 1000.0;
        let dt_clamped = dt.clamp(0.0, 90.0);
        let (lat, lon) = dead_reckon(
            self.lat_deg,
            self.lon_deg,
            self.velocity_mps,
            self.heading_deg,
            dt_clamped,
        );
        let alt = (self.alt_m + self.vertical_rate_mps * dt_clamped).clamp(100.0, 22_000.0);
        (lat, lon, alt)
    }

    /// Merge historical trail from previous snapshot and append current position if moved significantly.
    pub fn carry_trail_from(&mut self, prev: &Aircraft) {
        self.trail = prev.trail.clone();
        if self.aircraft_type.is_empty() && !prev.aircraft_type.is_empty() {
            self.aircraft_type = prev.aircraft_type.clone();
        }
        if self.registration.is_empty() && !prev.registration.is_empty() {
            self.registration = prev.registration.clone();
        }
        if prev.is_military {
            self.is_military = true;
        }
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

/// Parse OpenSky Network `/api/states/all` JSON response.
pub fn parse_opensky_states(json: &str) -> Vec<Aircraft> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(states) = root.get("states").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let now = Utc::now();
    let mut out = Vec::with_capacity(states.len());
    for st in states {
        let Some(arr) = st.as_array() else { continue };
        if arr.len() < 14 {
            continue;
        }
        let Some(lon) = arr[5].as_f64() else { continue };
        let Some(lat) = arr[6].as_f64() else { continue };
        let on_ground = arr[8].as_bool().unwrap_or(false);
        let baro_alt = arr[7].as_f64();
        let geo_alt = arr[13].as_f64();
        let alt_m = geo_alt.or(baro_alt).unwrap_or(if on_ground { 50.0 } else { 9_500.0 });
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

        if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
            continue;
        }

        let is_military = infer_military(&icao24, &callsign, "", "OPENSKY", 0);
        let alt_clamped = alt_m.max(50.0);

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
            alt_m: alt_clamped,
            velocity_mps,
            heading_deg,
            vertical_rate_mps,
            squawk,
            on_ground,
            updated_utc: now,
            source: "OPENSKY",
            trail: vec![(lat, lon, alt_clamped)],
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
        let emergency = ac
            .get("emergency")
            .and_then(|v| v.as_str())
            .filter(|s| !s.eq_ignore_ascii_case("none"))
            .unwrap_or("")
            .to_string();
        let db_flags = ac.get("dbFlags").and_then(|v| v.as_u64()).unwrap_or(0);

        let alt_val = ac.get("alt_geom").or_else(|| ac.get("alt_baro"));
        let on_ground = alt_val
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("ground"))
            .unwrap_or(false);
        let alt_ft = alt_val.and_then(|v| v.as_f64()).unwrap_or(0.0);
        let alt_m = if on_ground {
            50.0
        } else {
            (alt_ft * 0.3048).max(100.0)
        };
        let gs_knots = ac.get("gs").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let velocity_mps = gs_knots * 0.514_444;
        let heading_deg = ac
            .get("track")
            .or_else(|| ac.get("true_heading"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let geom_rate_fpm = ac
            .get("geom_rate")
            .or_else(|| ac.get("baro_rate"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let vertical_rate_mps = geom_rate_fpm * 0.005_08;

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
            updated_utc: now,
            source: source_tag,
            trail: vec![(lat, lon, alt_m)],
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
        "https://opensky-network.org/api/states/all".to_string()
    }
}

pub fn adsblol_mil_url(relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!("{}/api/aircraft/adsblol-mil", relay.trim_end_matches('/'))
    } else {
        "https://api.adsb.lol/v2/mil".to_string()
    }
}

pub fn adsbfi_mil_url() -> &'static str {
    "https://opendata.adsb.fi/api/v2/mil"
}

pub fn adsbfi_point_url(lat: f64, lon: f64, dist_nm: u32) -> String {
    format!("https://opendata.adsb.fi/api/v2/lat/{lat:.2}/lon/{lon:.2}/dist/{dist_nm}")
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
        let updated_utc = DateTime::<Utc>::from_timestamp(w.ts, 0).unwrap_or_else(Utc::now);
        let alt_clamped = w.al.max(50.0);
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
}
