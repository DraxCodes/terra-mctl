//! Wave 2 enrichment & HF RF / Ionosphere telemetry parsers (pure, WASM-safe, defensive).
//!
//! - **Phase 11 (Existing Layer Enrichment)**:
//!   - Aviation Special & Security: ADSB.lol special tags (`mil`/`pia`/`ladd`/`sqk/7700`),
//!     `plane-alert-db.csv`, FAA TFRs, AviationWeather ISIGMETs, Airport D-ATIS.
//!   - Satellites, Spaceflight & Geophysics: SatNOGS ground stations, Launch Library 2
//!     astronauts in space & docking events, USGS focal mechanism / significant earthquakes.
//! - **Phase 12 (Ionosphere, Global HF RF & Space Weather+)**:
//!   - WSPR Live (`FORMAT JSON` and array) with grid deduplication & 320-arc diversity cap,
//!     KC2G ionosonde stations, NOAA SWPC D-RAP global absorption matrix, and SWPC proton/
//!     electron/F10.7 particle summary with official NOAA S-scale derivation.

use std::collections::{BTreeMap, HashMap};

use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::geodesy::haversine_km;

const FEET_TO_METERS: f64 = 0.3048;
const MAX_WSPR_ARCS: usize = 320;
const DRAP_MIN_FREQ_MHZ: f32 = 5.0;

// ============================================================================
// SHARED DEFENSIVE HELPERS
// ============================================================================

#[inline]
fn val_as_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[inline]
fn val_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
        _ => None,
    }
}

#[inline]
fn val_as_i32(v: &Value) -> Option<i32> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .and_then(|i| i32::try_from(i).ok())
            .or_else(|| n.as_f64().filter(|x| x.is_finite()).map(|x| x.round() as i32)),
        Value::String(s) => {
            let t = s.trim();
            t.parse::<i32>()
                .ok()
                .or_else(|| t.parse::<f64>().ok().filter(|x| x.is_finite()).map(|x| x.round() as i32))
        }
        _ => None,
    }
}

#[inline]
fn val_as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|x| x.is_finite() && *x >= 0.0).map(|x| x.round() as u64)),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

#[inline]
fn val_as_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_i64().map(|i| i != 0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "online" => Some(true),
            "false" | "0" | "no" | "offline" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

#[inline]
fn valid_lat_lon(lat: f64, lon: f64) -> bool {
    lat.is_finite() && lon.is_finite() && (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)
}

#[inline]
fn normalize_lon(lon: f64) -> f64 {
    if !lon.is_finite() {
        return lon;
    }
    let mut x = (lon + 180.0).rem_euclid(360.0) - 180.0;
    if x == -180.0 && lon > 0.0 {
        x = 180.0;
    }
    x
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' && cur.is_empty() {
            in_quotes = true;
        } else if c == ',' {
            fields.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    fields.push(cur.trim().to_string());
    fields
}

fn maidenhead_to_lat_lon(locator: &str) -> Option<(f64, f64)> {
    let b = locator.trim().as_bytes();
    if b.len() < 4 {
        return None;
    }
    let f0 = b[0].to_ascii_uppercase();
    let f1 = b[1].to_ascii_uppercase();
    if !(b'A'..=b'R').contains(&f0) || !(b'A'..=b'R').contains(&f1) {
        return None;
    }
    if !b[2].is_ascii_digit() || !b[3].is_ascii_digit() {
        return None;
    }
    let mut lon = (f0 - b'A') as f64 * 20.0 - 180.0 + (b[2] - b'0') as f64 * 2.0;
    let mut lat = (f1 - b'A') as f64 * 10.0 - 90.0 + (b[3] - b'0') as f64 * 1.0;

    if b.len() >= 6 {
        let s0 = b[4].to_ascii_lowercase();
        let s1 = b[5].to_ascii_lowercase();
        if (b'a'..=b'x').contains(&s0) && (b'a'..=b'x').contains(&s1) {
            lon += (s0 - b'a') as f64 * (2.0 / 24.0) + (1.0 / 24.0);
            lat += (s1 - b'a') as f64 * (1.0 / 24.0) + (0.5 / 24.0);
        } else {
            lon += 1.0;
            lat += 0.5;
        }
    } else {
        lon += 1.0;
        lat += 0.5;
    }

    if valid_lat_lon(lat, lon) {
        Some((lat, lon))
    } else {
        None
    }
}

fn lat_lon_to_grid4(lat: f64, lon: f64) -> String {
    let adj_lon = (normalize_lon(lon) + 180.0).clamp(0.0, 359.9999);
    let adj_lat = (lat + 90.0).clamp(0.0, 179.9999);
    let f_lon = (adj_lon / 20.0).floor() as u8;
    let f_lat = (adj_lat / 10.0).floor() as u8;
    let s_lon = ((adj_lon % 20.0) / 2.0).floor() as u8;
    let s_lat = ((adj_lat % 10.0) / 1.0).floor() as u8;
    format!(
        "{}{}{}{}",
        (b'A' + f_lon.min(17)) as char,
        (b'A' + f_lat.min(17)) as char,
        s_lon.min(9),
        s_lat.min(9)
    )
}

fn spherical_centroid(points: &[(f64, f64)]) -> (f64, f64) {
    let mut sx = 0.0_f64;
    let mut sy = 0.0_f64;
    let mut sz = 0.0_f64;
    for &(lat_deg, lon_deg) in points {
        let lat = lat_deg.to_radians();
        let lon = lon_deg.to_radians();
        let cos_lat = lat.cos();
        sx += cos_lat * lon.cos();
        sy += cos_lat * lon.sin();
        sz += lat.sin();
    }
    let norm = (sx * sx + sy * sy + sz * sz).sqrt();
    if norm < 1e-9 {
        return points[0];
    }
    let lat = (sz / norm).clamp(-1.0, 1.0).asin().to_degrees();
    let lon = sy.atan2(sx).to_degrees();
    (lat, lon)
}

fn us_state_centroid(code: &str) -> Option<(f64, f64)> {
    Some(match code.trim().to_ascii_uppercase().as_str() {
        "AL" => (32.8067, -86.7911),
        "AK" => (61.3707, -152.4044),
        "AZ" => (33.7298, -111.4312),
        "AR" => (34.9697, -92.3731),
        "CA" => (36.1162, -119.6816),
        "CO" => (39.0598, -105.3111),
        "CT" => (41.5978, -72.7554),
        "DE" => (39.3185, -75.5071),
        "DC" => (38.9072, -77.0369),
        "FL" => (27.7663, -81.6868),
        "GA" => (33.0406, -83.6431),
        "HI" => (21.0943, -157.4983),
        "ID" => (44.2405, -114.4788),
        "IL" => (40.3495, -88.9861),
        "IN" => (39.8494, -86.2583),
        "IA" => (42.0115, -93.2105),
        "KS" => (38.5266, -96.7265),
        "KY" => (37.6681, -84.6701),
        "LA" => (31.1695, -91.8678),
        "ME" => (44.6939, -69.3819),
        "MD" => (39.0639, -76.8021),
        "MA" => (42.2302, -71.5301),
        "MI" => (43.3266, -84.5361),
        "MN" => (45.6945, -93.9002),
        "MS" => (32.7416, -89.6787),
        "MO" => (38.4561, -92.2884),
        "MT" => (46.9219, -110.4544),
        "NE" => (41.1254, -98.2681),
        "NV" => (38.3135, -117.0554),
        "NH" => (43.4525, -71.5639),
        "NJ" => (40.2989, -74.5210),
        "NM" => (34.8405, -106.2485),
        "NY" => (42.1657, -74.9481),
        "NC" => (35.6301, -79.8064),
        "ND" => (47.5289, -99.7840),
        "OH" => (40.3888, -82.7649),
        "OK" => (35.5653, -96.9289),
        "OR" => (44.5720, -122.0709),
        "PA" => (40.5908, -77.2098),
        "RI" => (41.6809, -71.5118),
        "SC" => (33.8569, -80.9450),
        "SD" => (44.2998, -99.4388),
        "TN" => (35.7478, -86.6923),
        "TX" => (31.0545, -97.5635),
        "UT" => (40.1500, -111.8624),
        "VT" => (44.0459, -72.7107),
        "VA" => (37.7693, -78.1700),
        "WA" => (47.4009, -121.4905),
        "WV" => (38.4912, -80.9545),
        "WI" => (44.2685, -89.6165),
        "WY" => (42.7560, -107.3025),
        "PR" => (18.2208, -66.5901),
        "VI" => (18.3358, -64.8963),
        "GU" => (13.4443, 144.7937),
        "AS" => (-14.2710, -170.1322),
        "MP" => (15.0979, 145.6739),
        _ => return None,
    })
}

fn artcc_centroid(facility: &str) -> Option<(f64, f64)> {
    Some(match facility.trim().to_ascii_uppercase().as_str() {
        "ZAB" => (35.1743, -106.5673),
        "ZAN" => (61.2292, -149.7804),
        "ZAU" => (41.7825, -88.3312),
        "ZBW" => (42.7357, -71.4812),
        "ZDC" => (39.1016, -77.5426),
        "ZDV" => (40.1873, -105.1272),
        "ZFW" => (32.8306, -97.0665),
        "ZHN" => (21.3187, -157.9224),
        "ZHU" => (29.9619, -95.3314),
        "ZID" => (39.7364, -86.2804),
        "ZJX" => (30.6989, -81.9082),
        "ZKC" => (38.8806, -94.7908),
        "ZLA" => (34.6036, -118.0839),
        "ZLC" => (40.7861, -111.9522),
        "ZMA" => (25.8246, -80.3192),
        "ZME" => (35.0672, -89.9554),
        "ZMP" => (44.6373, -93.1522),
        "ZNY" => (40.7842, -73.0972),
        "ZOA" => (37.5432, -121.9585),
        "ZOB" => (41.2974, -82.2063),
        "ZSE" => (47.2870, -122.1885),
        "ZSU" => (18.4314, -66.0018),
        "ZTL" => (33.3797, -84.2966),
        "ZUA" => (13.4834, 144.7960),
        _ => return None,
    })
}

fn infer_wspr_band_m(freq_mhz: f64) -> Option<i32> {
    if !freq_mhz.is_finite() || freq_mhz <= 0.0 {
        return None;
    }
    Some(match freq_mhz {
        f if (0.13..0.14).contains(&f) => 2200,
        f if (0.47..0.48).contains(&f) => 630,
        f if (1.80..2.00).contains(&f) => 160,
        f if (3.50..4.00).contains(&f) => 80,
        f if (5.25..5.45).contains(&f) => 60,
        f if (7.00..7.30).contains(&f) => 40,
        f if (10.10..10.16).contains(&f) => 30,
        f if (14.00..14.36).contains(&f) => 20,
        f if (18.06..18.17).contains(&f) => 17,
        f if (21.00..21.46).contains(&f) => 15,
        f if (24.88..25.00).contains(&f) => 12,
        f if (28.00..29.70).contains(&f) => 10,
        f if (50.00..54.00).contains(&f) => 6,
        f if (70.00..71.00).contains(&f) => 4,
        f if (144.0..148.0).contains(&f) => 2,
        f if (420.0..450.0).contains(&f) => 70,
        _ => return None,
    })
}

fn wspr_band_code_to_m(code: i32) -> i32 {
    match code {
        -1 => 2200,
        0 => 630,
        1 => 160,
        3 => 80,
        5 => 60,
        7 => 40,
        10 => 30,
        14 => 20,
        18 => 17,
        21 => 15,
        24 => 12,
        28 => 10,
        50 => 6,
        70 => 4,
        144 => 2,
        other => other,
    }
}

fn energy_matches_mev(energy: &str, target: &str) -> bool {
    let lower = energy.to_ascii_lowercase();
    let cleaned: String = lower
        .chars()
        .map(|c| {
            if c.is_ascii_digit() || c == '.' {
                c
            } else {
                ' '
            }
        })
        .collect();
    cleaned.split_whitespace().any(|tok| tok == target)
}

fn parse_swpc_latest_flux(json: &str, target_mev: Option<&str>) -> Option<f64> {
    let root = serde_json::from_str::<Value>(json).ok()?;
    let rows = match &root {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(_) => {
            if let Some(flux) = root.get("flux").and_then(val_as_f64) {
                return (flux >= 0.0).then_some(flux);
            }
            return None;
        }
        _ => return None,
    };

    let mut best_ts: Option<i64> = None;
    let mut best_flux: Option<f64> = None;
    let mut fallback_last: Option<f64> = None;

    for row in rows {
        let Some(obj) = row.as_object() else {
            continue;
        };
        let Some(flux) = obj.get("flux").and_then(val_as_f64).filter(|f| *f >= 0.0) else {
            continue;
        };
        if let Some(target) = target_mev {
            match obj.get("energy").and_then(val_as_str) {
                Some(energy) if energy_matches_mev(&energy, target) => {}
                Some(_) => continue,
                None => {
                    fallback_last = Some(flux);
                    continue;
                }
            }
        }
        let ts_ms = obj
            .get("time_tag")
            .and_then(val_as_str)
            .and_then(|s| {
                DateTime::parse_from_rfc3339(&s)
                    .map(|dt| dt.timestamp_millis())
                    .ok()
                    .or_else(|| {
                        chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M:%S")
                            .or_else(|_| chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M:%S"))
                            .ok()
                            .map(|ndt| ndt.and_utc().timestamp_millis())
                    })
            });
        match (ts_ms, best_ts) {
            (Some(t), Some(bt)) if t >= bt => {
                best_ts = Some(t);
                best_flux = Some(flux);
            }
            (Some(t), None) => {
                best_ts = Some(t);
                best_flux = Some(flux);
            }
            (None, None) => {
                best_flux = Some(flux);
            }
            (Some(_), Some(_)) | (None, Some(_)) => {}
        }
    }

    best_flux.or(fallback_last)
}

// ============================================================================
// PHASE 11.1 — AVIATION SPECIAL & SECURITY
// ============================================================================

/// Special/security-tagged aircraft from `api.adsb.lol/v2/{mil,pia,ladd,sqk/7700}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecialAircraftTag {
    pub icao_hex: String,
    pub callsign: String,
    pub tag_kind: String,
    pub squawk: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_m: f32,
    pub description: String,
}

/// Parses `api.adsb.lol/v2/{mil,pia,ladd,sqk/7700}` JSON (`{"ac": [...]}`).
pub fn parse_adsblol_special_json(json: &str, tag_kind: &str) -> Vec<SpecialAircraftTag> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.get("ac").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(items.len());
    for ac in items {
        let Some(hex_raw) = ac.get("hex").and_then(val_as_str) else {
            continue;
        };
        let icao_hex = hex_raw.trim_start_matches('~').to_ascii_lowercase();
        if icao_hex.is_empty() {
            continue;
        }
        let (Some(lat_deg), Some(lon_deg)) = (
            ac.get("lat").and_then(val_as_f64),
            ac.get("lon").and_then(val_as_f64),
        ) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let alt_ft = match ac.get("alt_baro") {
            Some(Value::String(s)) if s.trim().eq_ignore_ascii_case("ground") => Some(0.0),
            Some(v) => val_as_f64(v),
            None => None,
        }
        .or_else(|| ac.get("alt_geom").and_then(val_as_f64))
        .unwrap_or(0.0);

        let callsign = ac.get("flight").and_then(val_as_str).unwrap_or_default();
        let squawk = ac.get("squawk").and_then(val_as_str).unwrap_or_default();

        let mut desc_parts = Vec::with_capacity(3);
        if let Some(d) = ac.get("desc").and_then(val_as_str) {
            desc_parts.push(d);
        } else if let Some(t) = ac.get("t").and_then(val_as_str) {
            desc_parts.push(t);
        }
        if let Some(r) = ac.get("r").and_then(val_as_str) {
            desc_parts.push(r);
        }
        if let Some(op) = ac.get("ownOp").and_then(val_as_str) {
            desc_parts.push(op);
        }
        let description = desc_parts.join(" · ");

        out.push(SpecialAircraftTag {
            icao_hex,
            callsign,
            tag_kind: tag_kind.to_string(),
            squawk,
            lat_deg,
            lon_deg,
            alt_m: (alt_ft.max(0.0) * FEET_TO_METERS) as f32,
            description,
        });
    }
    out
}

/// Curated aircraft alert record from `plane-alert-db.csv`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaneAlertRecord {
    pub icao_hex: String,
    pub registration: String,
    pub operator: String,
    pub aircraft_type: String,
    pub category: String,
}

/// Parses `plane-alert-db.csv` into a map keyed by lowercase ICAO hex.
pub fn parse_plane_alert_db_csv(csv: &str) -> HashMap<String, PlaneAlertRecord> {
    let mut map = HashMap::new();
    let trimmed_csv = csv.strip_prefix('\u{feff}').unwrap_or(csv);
    let mut lines = trimmed_csv.lines();

    let mut idx_icao: usize = 0;
    let mut idx_reg: usize = 1;
    let mut idx_op: usize = 2;
    let mut idx_type: usize = 3;
    let mut idx_cat: usize = 9;
    let mut header_seen = false;

    for raw_line in lines.by_ref() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols = parse_csv_line(line);
        if cols.is_empty() {
            continue;
        }

        if !header_seen {
            header_seen = true;
            let norm_cols: Vec<String> = cols
                .iter()
                .map(|c| c.trim_start_matches('$').trim().to_ascii_lowercase())
                .collect();
            if norm_cols.iter().any(|c| c == "icao" || c == "icao hex" || c == "hex") {
                for (i, name) in norm_cols.iter().enumerate() {
                    match name.as_str() {
                        "icao" | "icao hex" | "hex" => idx_icao = i,
                        "registration" | "reg" => idx_reg = i,
                        "operator" | "owner" => idx_op = i,
                        "type" | "aircraft type" => idx_type = i,
                        "category" | "cat" => idx_cat = i,
                        _ => {}
                    }
                }
                continue;
            }
            // No header row; fall through and parse this line as data.
        }

        let Some(hex_raw) = cols.get(idx_icao) else {
            continue;
        };
        let icao_hex = hex_raw.trim().to_ascii_lowercase();
        if icao_hex.len() < 4 || !icao_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }

        let registration = cols.get(idx_reg).cloned().unwrap_or_default();
        let operator = cols.get(idx_op).cloned().unwrap_or_default();
        let aircraft_type = cols.get(idx_type).cloned().unwrap_or_default();
        let category = cols
            .get(idx_cat)
            .filter(|s| !s.is_empty())
            .or_else(|| cols.get(6).filter(|s| !s.is_empty()))
            .cloned()
            .unwrap_or_default();

        map.insert(
            icao_hex.clone(),
            PlaneAlertRecord {
                icao_hex,
                registration,
                operator,
                aircraft_type,
                category,
            },
        );
    }

    map
}

/// FAA Temporary Flight Restriction summary from `tfr.faa.gov/tfrapi/exportTfrList`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaaTfrZone {
    pub notam_id: String,
    pub tfr_type: String,
    pub facility: String,
    pub state: String,
    pub description: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
}

/// Parses `tfr.faa.gov/tfrapi/exportTfrList`, falling back to US state/ARTCC centroids
/// when explicit coordinates are absent.
pub fn parse_faa_tfr_json(json: &str) -> Vec<FaaTfrZone> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let items = match &root {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(obj) => obj
            .get("items")
            .or_else(|| obj.get("data"))
            .or_else(|| obj.get("features"))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
        _ => return Vec::new(),
    };

    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let props = item.get("properties").unwrap_or(item);
        let Some(notam_id) = props
            .get("notam_id")
            .or_else(|| props.get("notamId"))
            .or_else(|| props.get("id"))
            .and_then(val_as_str)
        else {
            continue;
        };

        let tfr_type = props
            .get("type")
            .or_else(|| props.get("tfr_type"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let facility = props
            .get("facility")
            .or_else(|| props.get("artcc"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let state = props
            .get("state")
            .and_then(val_as_str)
            .unwrap_or_default();
        let description = props
            .get("description")
            .or_else(|| props.get("desc"))
            .and_then(val_as_str)
            .unwrap_or_default();

        let explicit_coords = props
            .get("lat")
            .or_else(|| props.get("latitude"))
            .and_then(val_as_f64)
            .zip(
                props
                    .get("lon")
                    .or_else(|| props.get("longitude"))
                    .or_else(|| props.get("lng"))
                    .and_then(val_as_f64),
            )
            .filter(|&(lat, lon)| valid_lat_lon(lat, lon))
            .or_else(|| {
                let coords = item
                    .get("geometry")
                    .and_then(|g| g.get("coordinates"))
                    .and_then(Value::as_array)?;
                if coords.len() >= 2 {
                    let lon = val_as_f64(&coords[0])?;
                    let lat = val_as_f64(&coords[1])?;
                    valid_lat_lon(lat, lon).then_some((lat, lon))
                } else {
                    None
                }
            });

        let Some((lat_deg, lon_deg)) = explicit_coords
            .or_else(|| us_state_centroid(&state))
            .or_else(|| artcc_centroid(&facility))
        else {
            continue;
        };

        out.push(FaaTfrZone {
            notam_id,
            tfr_type,
            facility,
            state,
            description,
            lat_deg,
            lon_deg,
        });
    }
    out
}

/// International SIGMET hazard polygon from `aviationweather.gov/api/data/isigmet?format=json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SigmetZone {
    pub id: String,
    pub hazard: String,
    pub fir_name: String,
    pub base_ft: i32,
    pub top_ft: i32,
    pub center_lat: f64,
    pub center_lon: f64,
    pub polygon: Vec<(f64, f64)>,
}

/// Parses `aviationweather.gov/api/data/isigmet?format=json`, filtering invalid polygons.
pub fn parse_isigmet_json(json: &str) -> Vec<SigmetZone> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let items = match &root {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(obj) => obj
            .get("data")
            .or_else(|| obj.get("features"))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
        _ => return Vec::new(),
    };

    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(coords) = item.get("coords").and_then(Value::as_array) else {
            continue;
        };
        let mut polygon = Vec::with_capacity(coords.len());
        for pt in coords {
            let Some(lat) = pt.get("lat").and_then(val_as_f64) else {
                continue;
            };
            let Some(lon) = pt.get("lon").and_then(val_as_f64) else {
                continue;
            };
            if valid_lat_lon(lat, lon) {
                polygon.push((lat, lon));
            }
        }
        // Require at least 3 distinct-enough vertices (exclude duplicate closing point in count check).
        let effective_len = if polygon.len() >= 2
            && (polygon[0].0 - polygon[polygon.len() - 1].0).abs() < 1e-6
            && (polygon[0].1 - polygon[polygon.len() - 1].1).abs() < 1e-6
        {
            polygon.len() - 1
        } else {
            polygon.len()
        };
        if effective_len < 3 {
            continue;
        }

        let (center_lat, center_lon) = spherical_centroid(&polygon[..effective_len]);
        let id = item
            .get("isigmetId")
            .or_else(|| item.get("id"))
            .or_else(|| item.get("seriesId"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let hazard = item
            .get("hazard")
            .and_then(val_as_str)
            .unwrap_or_else(|| "SIGMET".to_string());
        let fir_name = item
            .get("firName")
            .or_else(|| item.get("firId"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let base_ft = item.get("base").and_then(val_as_i32).unwrap_or(0);
        let top_ft = item.get("top").and_then(val_as_i32).unwrap_or(0);

        out.push(SigmetZone {
            id,
            hazard,
            fir_name,
            base_ft,
            top_ft,
            center_lat,
            center_lon,
            polygon,
        });
    }
    out
}

/// Digital ATIS broadcast from `datis.clowd.io/api/{icao}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirportDatis {
    pub icao: String,
    pub info_code: String,
    pub text: String,
    pub kind: String,
}

fn extract_atis_code(text: &str) -> String {
    let upper = text.to_ascii_uppercase();
    if let Some(pos) = upper.find("INFO ") {
        let rest = upper[pos + 5..].trim_start();
        if let Some(tok) = rest.split_whitespace().next() {
            let trimmed = tok.trim_matches(|c: char| !c.is_ascii_alphabetic());
            if trimmed.len() == 1 {
                return trimmed.to_string();
            }
        }
    }
    String::new()
}

/// Parses `datis.clowd.io/api/{icao}` JSON response.
pub fn parse_datis_json(json: &str) -> Vec<AirportDatis> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let single;
    let items = match &root {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(_) => {
            if root.get("error").is_some() {
                return Vec::new();
            }
            single = [root.clone()];
            &single
        }
        _ => return Vec::new(),
    };

    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if item.get("error").is_some() {
            continue;
        }
        let Some(text) = item
            .get("datis")
            .or_else(|| item.get("text"))
            .and_then(val_as_str)
        else {
            continue;
        };
        let icao = item
            .get("airport")
            .or_else(|| item.get("icao"))
            .and_then(val_as_str)
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_default();
        let kind = item
            .get("type")
            .or_else(|| item.get("kind"))
            .and_then(val_as_str)
            .unwrap_or_else(|| "combined".to_string());
        let info_code = item
            .get("code")
            .or_else(|| item.get("info_code"))
            .and_then(val_as_str)
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| extract_atis_code(&text));

        out.push(AirportDatis {
            icao,
            info_code,
            text,
            kind,
        });
    }
    out
}

// ============================================================================
// PHASE 11.2 — SATELLITES, SPACEFLIGHT & GEOPHYSICS ENRICHMENT
// ============================================================================

/// SatNOGS ground station from `network.satnogs.org/api/stations/?status=online`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SatnogsStation {
    pub id: u64,
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_m: f32,
    pub observations: u64,
    pub online: bool,
}

/// Parses `network.satnogs.org/api/stations/?status=online` (supports paginated `{"results": [...]}` and raw array).
pub fn parse_satnogs_stations_json(json: &str) -> Vec<SatnogsStation> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let items = match &root {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(obj) => obj
            .get("results")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
        _ => return Vec::new(),
    };

    let mut out = Vec::with_capacity(items.len());
    for st in items {
        let Some(id) = st.get("id").and_then(val_as_u64) else {
            continue;
        };
        let (Some(lat_deg), Some(lon_deg)) = (
            st.get("lat").or_else(|| st.get("latitude")).and_then(val_as_f64),
            st.get("lng")
                .or_else(|| st.get("lon"))
                .or_else(|| st.get("longitude"))
                .and_then(val_as_f64),
        ) else {
            continue;
        };
        let lon_deg = normalize_lon(lon_deg);
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let name = st
            .get("name")
            .and_then(val_as_str)
            .unwrap_or_else(|| format!("SatNOGS #{id}"));
        let alt_m = st
            .get("altitude")
            .or_else(|| st.get("alt"))
            .and_then(val_as_f64)
            .unwrap_or(0.0) as f32;
        let observations = st
            .get("observations")
            .and_then(val_as_u64)
            .unwrap_or(0);
        let online = match st.get("status") {
            Some(Value::String(s)) => s.trim().eq_ignore_ascii_case("online"),
            Some(Value::Number(n)) => n.as_i64() == Some(2),
            _ => st.get("online").and_then(val_as_bool).unwrap_or(false),
        };

        out.push(SatnogsStation {
            id,
            name,
            lat_deg,
            lon_deg,
            alt_m,
            observations,
            online,
        });
    }
    out
}

/// Active astronaut from `ll.thespacedevs.com/2.2.0/astronaut/?in_space=true`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AstronautInSpace {
    pub id: u64,
    pub name: String,
    pub agency: String,
    pub role: String,
    pub in_space: bool,
    pub flights_count: u32,
    #[serde(default)]
    pub nationality: String,
    #[serde(default)]
    pub time_in_space: String,
    #[serde(default)]
    pub eva_time: String,
    #[serde(default)]
    pub age: Option<u32>,
    #[serde(default)]
    pub bio: String,
    #[serde(default)]
    pub wiki_url: String,
    #[serde(default)]
    pub is_tiangong: bool,
}

/// Official NASA Space Station Mission Log or Spaceflight News ISS technical update.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IssNewsUpdate {
    pub title: String,
    pub published_utc: String,
    pub source: String,
    pub summary: String,
    pub url: String,
    pub is_nasa_blog: bool,
}

fn format_iso_duration_compact(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() || s == "P0D" || s == "PT0S" {
        return "--".to_string();
    }
    let Some(rest) = s.strip_prefix('P') else {
        return s.to_string();
    };
    let (date_part, time_part) = match rest.split_once('T') {
        Some((d, t)) => (d, t),
        None => (rest, ""),
    };
    let mut days = 0u64;
    let mut hours = 0u64;
    let mut mins = 0u64;
    let mut num = String::new();
    for ch in date_part.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
        } else {
            let v = num.parse::<u64>().unwrap_or(0);
            num.clear();
            match ch {
                'Y' => days += v * 365,
                'M' => days += v * 30,
                'W' => days += v * 7,
                'D' => days += v,
                _ => {}
            }
        }
    }
    num.clear();
    for ch in time_part.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
        } else {
            let v = num.parse::<u64>().unwrap_or(0);
            num.clear();
            match ch {
                'H' => hours = v,
                'M' => mins = v,
                _ => {}
            }
        }
    }
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else if mins > 0 {
        format!("{mins}m")
    } else {
        "--".to_string()
    }
}

fn is_non_human_astronaut(name: &str, type_name: &str) -> bool {
    let lower_name = name.to_ascii_lowercase();
    let lower_type = type_name.to_ascii_lowercase();
    lower_name.contains("starman")
        || lower_type.contains("non-human")
        || lower_type.contains("animal")
        || lower_type.contains("robot")
        || lower_type.contains("mannequin")
}

/// Parses `ll.thespacedevs.com/2.2.0/astronaut/?in_space=true`, filtering out non-human entries.
pub fn parse_ll2_astronauts_json(json: &str) -> Vec<AstronautInSpace> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let items = match &root {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(obj) => obj
            .get("results")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
        _ => return Vec::new(),
    };

    let mut out = Vec::with_capacity(items.len());
    for a in items {
        let Some(id) = a.get("id").and_then(val_as_u64) else {
            continue;
        };
        let Some(name) = a.get("name").and_then(val_as_str) else {
            continue;
        };
        let type_name = a
            .get("type")
            .and_then(|t| t.get("name"))
            .and_then(val_as_str)
            .unwrap_or_default();
        if is_non_human_astronaut(&name, &type_name) {
            continue;
        }

        let agency = match a.get("agency") {
            Some(Value::Object(obj)) => obj
                .get("abbrev")
                .and_then(val_as_str)
                .or_else(|| obj.get("name").and_then(val_as_str))
                .unwrap_or_default(),
            Some(v) => val_as_str(v).unwrap_or_default(),
            None => String::new(),
        };
        let role = a
            .get("role")
            .and_then(val_as_str)
            .or_else(|| (!type_name.is_empty()).then_some(type_name))
            .unwrap_or_else(|| "Crew".to_string());
        let in_space = a.get("in_space").and_then(val_as_bool).unwrap_or(true);
        let flights_count = a
            .get("flights_count")
            .and_then(val_as_u64)
            .map(|c| c.min(u32::MAX as u64) as u32)
            .or_else(|| {
                a.get("flights")
                    .and_then(Value::as_array)
                    .map(|arr| arr.len() as u32)
            })
            .unwrap_or(0);
        let nationality = match a.get("nationality") {
            Some(Value::Array(arr)) => arr
                .first()
                .and_then(|n| n.get("nationality_name").or_else(|| n.get("name")))
                .and_then(val_as_str)
                .unwrap_or_default(),
            Some(v) => val_as_str(v).unwrap_or_default(),
            None => String::new(),
        };
        let time_in_space = a
            .get("time_in_space")
            .and_then(val_as_str)
            .map(|s| format_iso_duration_compact(&s))
            .unwrap_or_else(|| "--".to_string());
        let eva_time = a
            .get("eva_time")
            .and_then(val_as_str)
            .map(|s| format_iso_duration_compact(&s))
            .unwrap_or_else(|| "--".to_string());
        let age = a.get("age").and_then(val_as_u64).map(|v| v.min(120) as u32);
        let bio = a
            .get("bio")
            .and_then(val_as_str)
            .map(|b| {
                let trimmed = b.trim();
                if trimmed.chars().count() > 260 {
                    format!("{}…", trimmed.chars().take(260).collect::<String>().trim_end())
                } else {
                    trimmed.to_string()
                }
            })
            .unwrap_or_default();
        let wiki_url = a.get("wiki").and_then(val_as_str).unwrap_or_default();
        let ag_u = agency.to_ascii_uppercase();
        let nat_u = nationality.to_ascii_uppercase();
        let is_tiangong = ag_u.contains("CMSA")
            || ag_u.contains("CNSA")
            || ag_u.contains("CHINA")
            || nat_u.contains("CHINESE");

        out.push(AstronautInSpace {
            id,
            name,
            agency,
            role,
            in_space,
            flights_count,
            nationality,
            time_in_space,
            eva_time,
            age,
            bio,
            wiki_url,
            is_tiangong,
        });
    }
    out
}

fn strip_html_tags_compact(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars + 16));
    let mut in_tag = false;
    let mut last_space = true;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if !last_space {
                    out.push(' ');
                    last_space = true;
                }
            }
            c if !in_tag => {
                if c.is_whitespace() {
                    if !last_space {
                        out.push(' ');
                        last_space = true;
                    }
                } else {
                    out.push(c);
                    last_space = false;
                }
            }
            _ => {}
        }
    }
    let decoded = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#8217;", "'")
        .replace("&#8216;", "'")
        .replace("&#8220;", "\"")
        .replace("&#8221;", "\"")
        .replace("&#8211;", "–")
        .replace("&#8212;", "—")
        .replace("&nbsp;", " ")
        .replace("&#038;", "&");
    let trimmed = decoded.trim();
    if trimmed.chars().count() > max_chars {
        format!(
            "{}…",
            trimmed.chars().take(max_chars).collect::<String>().trim_end()
        )
    } else {
        trimmed.to_string()
    }
}

fn extract_rss_tag(item: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let Some(start_idx) = item.find(&open) else {
        return String::new();
    };
    let after = &item[start_idx + open.len()..];
    let Some(gt) = after.find('>') else {
        return String::new();
    };
    let body = &after[gt + 1..];
    let Some(end_idx) = body.find(&close) else {
        return String::new();
    };
    let mut raw = body[..end_idx].trim();
    if let Some(inner) = raw
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
    {
        raw = inner.trim();
    }
    raw.to_string()
}

/// Parses NASA Space Station Official Mission Blog RSS (`blogs.nasa.gov/spacestation/feed/`).
pub fn parse_nasa_iss_blog_rss(xml: &str, max_items: usize) -> Vec<IssNewsUpdate> {
    let mut out = Vec::new();
    let mut rest = xml;
    while out.len() < max_items {
        let Some(start) = rest.find("<item>") else {
            break;
        };
        let after = &rest[start + 6..];
        let Some(end) = after.find("</item>") else {
            break;
        };
        let block = &after[..end];
        rest = &after[end + 7..];

        let title = strip_html_tags_compact(&extract_rss_tag(block, "title"), 180);
        let url = extract_rss_tag(block, "link");
        let pub_date = extract_rss_tag(block, "pubDate");
        let desc = strip_html_tags_compact(&extract_rss_tag(block, "description"), 340);
        if title.is_empty() || url.is_empty() {
            continue;
        }
        let published_utc = DateTime::parse_from_rfc2822(&pub_date)
            .map(|dt| dt.with_timezone(&chrono::Utc).format("%Y-%m-%d %H:%M UTC").to_string())
            .unwrap_or(pub_date);
        out.push(IssNewsUpdate {
            title,
            published_utc,
            source: "NASA ISS BLOG".to_string(),
            summary: desc,
            url,
            is_nasa_blog: true,
        });
    }
    out
}

/// Parses Spaceflight News API v4 JSON filtered for International Space Station updates.
pub fn parse_spaceflight_iss_news_json(json: &str, max_items: usize) -> Vec<IssNewsUpdate> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(results) = root.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in results.iter().take(max_items) {
        let title = item
            .get("title")
            .and_then(val_as_str)
            .unwrap_or_default();
        let url = item.get("url").and_then(val_as_str).unwrap_or_default();
        if title.is_empty() || url.is_empty() {
            continue;
        }
        let source = item
            .get("news_site")
            .and_then(val_as_str)
            .unwrap_or_else(|| "Spaceflight News".to_string());
        let summary = item
            .get("summary")
            .and_then(val_as_str)
            .map(|s| strip_html_tags_compact(&s, 300))
            .unwrap_or_default();
        let raw_pub = item
            .get("published_at")
            .and_then(val_as_str)
            .unwrap_or_default();
        let published_utc = DateTime::parse_from_rfc3339(&raw_pub)
            .map(|dt| dt.with_timezone(&chrono::Utc).format("%Y-%m-%d %H:%M UTC").to_string())
            .unwrap_or(raw_pub);
        out.push(IssNewsUpdate {
            title,
            published_utc,
            source,
            summary,
            url,
            is_nasa_blog: false,
        });
    }
    out
}

/// Orbital station docking event from `ll.thespacedevs.com/2.2.0/docking_event/`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockingEventItem {
    pub id: u64,
    pub spacecraft: String,
    pub station: String,
    pub port: String,
    pub docking_utc: String,
    pub departed: bool,
}

/// Parses `ll.thespacedevs.com/2.2.0/docking_event/`.
pub fn parse_ll2_dockings_json(json: &str) -> Vec<DockingEventItem> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let items = match &root {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(obj) => obj
            .get("results")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
        _ => return Vec::new(),
    };

    let mut out = Vec::with_capacity(items.len());
    for d in items {
        let Some(id) = d.get("id").and_then(val_as_u64) else {
            continue;
        };
        let spacecraft = d
            .get("flight_vehicle")
            .and_then(|fv| {
                fv.get("spacecraft")
                    .and_then(|sc| sc.get("name"))
                    .and_then(val_as_str)
                    .or_else(|| fv.get("name").and_then(val_as_str))
            })
            .or_else(|| d.get("spacecraft").and_then(val_as_str))
            .unwrap_or_default();
        let dock_loc = d.get("docking_location");
        let port = dock_loc
            .and_then(|loc| loc.get("name"))
            .and_then(val_as_str)
            .or_else(|| d.get("port").and_then(val_as_str))
            .unwrap_or_default();
        let station = dock_loc
            .and_then(|loc| loc.get("spacestation").or_else(|| loc.get("space_station")))
            .and_then(|st| st.get("name"))
            .and_then(val_as_str)
            .or_else(|| {
                d.get("space_station")
                    .and_then(|st| st.get("name"))
                    .and_then(val_as_str)
            })
            .or_else(|| d.get("station").and_then(val_as_str))
            .unwrap_or_default();
        if spacecraft.is_empty() && station.is_empty() {
            continue;
        }

        let docking_utc = d
            .get("docking")
            .or_else(|| d.get("docking_utc"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let departed = d
            .get("departure")
            .and_then(val_as_str)
            .is_some()
            || d.get("departed").and_then(val_as_bool).unwrap_or(false);

        out.push(DockingEventItem {
            id,
            spacecraft,
            station,
            port,
            docking_utc,
            departed,
        });
    }
    out
}

/// USGS earthquake focal mechanism / ShakeMap summary from GeoJSON feed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocalMechanismInfo {
    pub quake_id: String,
    pub place: String,
    pub mag: f32,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub depth_km: f32,
    pub mmi: Option<f32>,
    pub tsunami: bool,
}

/// Parses USGS GeoJSON earthquake features into `FocalMechanismInfo` records.
pub fn parse_usgs_focal_mechanisms_json(json: &str) -> Vec<FocalMechanismInfo> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let single;
    let features = match &root {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(obj) => {
            if let Some(arr) = obj.get("features").and_then(Value::as_array) {
                arr.as_slice()
            } else if obj.get("properties").is_some() && obj.get("geometry").is_some() {
                single = [root.clone()];
                &single
            } else {
                return Vec::new();
            }
        }
        _ => return Vec::new(),
    };

    let mut out = Vec::with_capacity(features.len());
    for feat in features {
        let Some(props) = feat.get("properties") else {
            continue;
        };
        let Some(coords) = feat
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        if coords.len() < 2 {
            continue;
        }
        let (Some(lon_deg), Some(lat_deg)) = (val_as_f64(&coords[0]), val_as_f64(&coords[1])) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let depth_km = coords.get(2).and_then(val_as_f64).unwrap_or(0.0) as f32;

        let Some(quake_id) = feat
            .get("id")
            .or_else(|| props.get("code"))
            .and_then(val_as_str)
        else {
            continue;
        };
        let place = props
            .get("place")
            .or_else(|| props.get("title"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let mag = props.get("mag").and_then(val_as_f64).unwrap_or(0.0) as f32;
        let mmi = props.get("mmi").and_then(val_as_f64).map(|v| v as f32);
        let tsunami = props.get("tsunami").and_then(val_as_bool).unwrap_or(false);

        out.push(FocalMechanismInfo {
            quake_id,
            place,
            mag,
            lat_deg,
            lon_deg,
            depth_km,
            mmi,
            tsunami,
        });
    }
    out
}

// ============================================================================
// PHASE 12 — IONOSPHERE, GLOBAL HF RF & SPACE WEATHER+
// ============================================================================

/// Deduplicated WSPR HF propagation spot arc from WSPR Live.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsprArc {
    pub tx_sign: String,
    pub rx_sign: String,
    pub tx_lat: f64,
    pub tx_lon: f64,
    pub rx_lat: f64,
    pub rx_lon: f64,
    pub band_m: i32,
    pub snr_db: i32,
    pub dist_km: u32,
    pub freq_mhz: f64,
}

/// Parses ClickHouse `FORMAT JSON` (`{"data": [...]}`) AND simple array format from WSPR Live.
/// Deduplicates identical `(tx_grid, rx_grid, band)` pairs (keeping strongest SNR) and caps
/// to the 320 highest-distance / band-diverse arcs.
pub fn parse_wspr_live_json(json: &str) -> Vec<WsprArc> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows = match &root {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(obj) => obj
            .get("data")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
        _ => return Vec::new(),
    };

    let mut dedup: HashMap<(String, String, i32), WsprArc> = HashMap::new();

    for row in rows {
        let Some(tx_sign) = row.get("tx_sign").and_then(val_as_str) else {
            continue;
        };
        let Some(rx_sign) = row.get("rx_sign").and_then(val_as_str) else {
            continue;
        };
        let tx_loc_raw = row.get("tx_loc").and_then(val_as_str);
        let rx_loc_raw = row.get("rx_loc").and_then(val_as_str);

        let tx_coords = row
            .get("tx_lat")
            .and_then(val_as_f64)
            .zip(row.get("tx_lon").and_then(val_as_f64))
            .filter(|&(lat, lon)| valid_lat_lon(lat, lon))
            .or_else(|| tx_loc_raw.as_deref().and_then(maidenhead_to_lat_lon));
        let rx_coords = row
            .get("rx_lat")
            .and_then(val_as_f64)
            .zip(row.get("rx_lon").and_then(val_as_f64))
            .filter(|&(lat, lon)| valid_lat_lon(lat, lon))
            .or_else(|| rx_loc_raw.as_deref().and_then(maidenhead_to_lat_lon));

        let (Some((tx_lat, tx_lon)), Some((rx_lat, rx_lon))) = (tx_coords, rx_coords) else {
            continue;
        };

        let freq_mhz = row
            .get("freq_mhz")
            .and_then(val_as_f64)
            .or_else(|| {
                row.get("frequency")
                    .and_then(val_as_f64)
                    .map(|f| if f > 1_000.0 { f / 1_000_000.0 } else { f })
            })
            .unwrap_or(0.0);

        let band_m = row
            .get("band_m")
            .and_then(val_as_i32)
            .or_else(|| infer_wspr_band_m(freq_mhz))
            .or_else(|| row.get("band").and_then(val_as_i32).map(wspr_band_code_to_m))
            .unwrap_or(0);

        let snr_db = row
            .get("snr_db")
            .or_else(|| row.get("snr"))
            .and_then(val_as_i32)
            .unwrap_or(0);

        let dist_km = row
            .get("dist_km")
            .or_else(|| row.get("distance"))
            .and_then(val_as_f64)
            .filter(|&d| d > 0.0)
            .map(|d| d.round() as u32)
            .unwrap_or_else(|| haversine_km(tx_lat, tx_lon, rx_lat, rx_lon).round() as u32);

        let tx_grid = tx_loc_raw
            .map(|s| s.chars().take(4).collect::<String>().to_ascii_uppercase())
            .filter(|s| s.len() >= 4)
            .unwrap_or_else(|| lat_lon_to_grid4(tx_lat, tx_lon));
        let rx_grid = rx_loc_raw
            .map(|s| s.chars().take(4).collect::<String>().to_ascii_uppercase())
            .filter(|s| s.len() >= 4)
            .unwrap_or_else(|| lat_lon_to_grid4(rx_lat, rx_lon));

        let key = (tx_grid, rx_grid, band_m);
        let replace = match dedup.get(&key) {
            None => true,
            Some(prev) => snr_db > prev.snr_db || (snr_db == prev.snr_db && dist_km > prev.dist_km),
        };
        if replace {
            dedup.insert(
                key,
                WsprArc {
                    tx_sign,
                    rx_sign,
                    tx_lat,
                    tx_lon,
                    rx_lat,
                    rx_lon,
                    band_m,
                    snr_db,
                    dist_km,
                    freq_mhz,
                },
            );
        }
    }

    if dedup.len() <= MAX_WSPR_ARCS {
        let mut arcs: Vec<WsprArc> = dedup.into_values().collect();
        arcs.sort_by(|a, b| b.dist_km.cmp(&a.dist_km).then_with(|| b.snr_db.cmp(&a.snr_db)));
        return arcs;
    }

    // Round-robin across bands so diverse HF bands survive the 320-arc cap while prioritizing DX distance.
    let mut by_band: BTreeMap<i32, Vec<WsprArc>> = BTreeMap::new();
    for arc in dedup.into_values() {
        by_band.entry(arc.band_m).or_default().push(arc);
    }
    for bucket in by_band.values_mut() {
        bucket.sort_by(|a, b| b.dist_km.cmp(&a.dist_km).then_with(|| b.snr_db.cmp(&a.snr_db)));
        bucket.reverse(); // pop() returns the highest-distance arc
    }

    let mut selected = Vec::with_capacity(MAX_WSPR_ARCS);
    while selected.len() < MAX_WSPR_ARCS {
        let mut progressed = false;
        for bucket in by_band.values_mut() {
            if let Some(arc) = bucket.pop() {
                selected.push(arc);
                progressed = true;
                if selected.len() >= MAX_WSPR_ARCS {
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
    }
    selected.sort_by(|a, b| b.dist_km.cmp(&a.dist_km).then_with(|| b.snr_db.cmp(&a.snr_db)));
    selected
}

/// Real-time ionosonde sounding station from `prop.kc2g.com/api/stations.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IonosondeStation {
    pub code: String,
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub fof2_mhz: f32,
    pub mufd_mhz: f32,
    pub tec: Option<f32>,
}

/// Parses `prop.kc2g.com/api/stations.json`.
pub fn parse_kc2g_ionosonde_json(json: &str) -> Vec<IonosondeStation> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.as_array() else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let station = item.get("station").unwrap_or(item);
        let Some(code) = station.get("code").and_then(val_as_str) else {
            continue;
        };
        let (Some(lat_deg), Some(raw_lon)) = (
            station
                .get("latitude")
                .or_else(|| station.get("lat"))
                .and_then(val_as_f64),
            station
                .get("longitude")
                .or_else(|| station.get("lon"))
                .and_then(val_as_f64),
        ) else {
            continue;
        };
        let lon_deg = normalize_lon(raw_lon);
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let fof2_opt = item.get("fof2").and_then(val_as_f64).filter(|&v| v > 0.0);
        let mufd_opt = item.get("mufd").and_then(val_as_f64).filter(|&v| v > 0.0);
        if fof2_opt.is_none() && mufd_opt.is_none() {
            continue;
        }
        let tec = item
            .get("tec")
            .and_then(val_as_f64)
            .filter(|&v| v >= 0.0)
            .map(|v| v as f32);
        let name = station
            .get("name")
            .and_then(val_as_str)
            .unwrap_or_else(|| code.clone());

        out.push(IonosondeStation {
            code,
            name,
            lat_deg,
            lon_deg,
            fof2_mhz: fof2_opt.unwrap_or(0.0) as f32,
            mufd_mhz: mufd_opt.unwrap_or(0.0) as f32,
            tec,
        });
    }
    out
}

/// Elevated HF D-region radio absorption point from NOAA SWPC `drap_global_frequencies.txt`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrapBlackoutPoint {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub max_freq_mhz: f32,
}

/// Parses NOAA SWPC `drap_global_frequencies.txt`, returning only cells with absorption `>= 5.0 MHz`.
pub fn parse_swpc_drap_text(txt: &str) -> Vec<DrapBlackoutPoint> {
    let mut longitudes: Vec<f64> = Vec::new();
    let mut out = Vec::new();

    for raw_line in txt.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.chars().all(|c| matches!(c, '-' | '=' | '+' | '|' | ' ' | '\t')) {
            continue;
        }

        if let Some((lat_part, vals_part)) = line.split_once('|') {
            if longitudes.is_empty() {
                continue;
            }
            let Ok(lat_deg) = lat_part.trim().parse::<f64>() else {
                continue;
            };
            if !lat_deg.is_finite() || !(-90.0..=90.0).contains(&lat_deg) {
                continue;
            }
            for (idx, tok) in vals_part.split_whitespace().enumerate() {
                let Some(&raw_lon) = longitudes.get(idx) else {
                    break;
                };
                let Ok(freq) = tok.parse::<f32>() else {
                    continue;
                };
                if freq.is_finite() && freq >= DRAP_MIN_FREQ_MHZ && freq < 1_000.0 {
                    let lon_deg = normalize_lon(raw_lon);
                    if valid_lat_lon(lat_deg, lon_deg) {
                        out.push(DrapBlackoutPoint {
                            lat_deg,
                            lon_deg,
                            max_freq_mhz: freq,
                        });
                    }
                }
            }
        } else if longitudes.is_empty() {
            let parsed: Vec<f64> = line
                .split_whitespace()
                .filter_map(|t| t.parse::<f64>().ok())
                .filter(|v| v.is_finite() && (-180.0..=360.0).contains(v))
                .collect();
            if parsed.len() >= 2 {
                longitudes = parsed;
            }
        }
    }

    out
}

/// Summary of latest NOAA SWPC energetic particle fluxes and F10.7 solar radio flux.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SwpcParticleSummary {
    pub proton_10mev_pfu: f64,
    pub electron_2mev_flux: f64,
    pub f107_sfu: f64,
    pub s_scale: u8,
}

/// Computes the NOAA Solar Radiation Storm scale (S0–S5) from `>=10 MeV` proton flux (pfu).
#[inline]
fn proton_flux_to_s_scale(pfu: f64) -> u8 {
    if pfu >= 100_000.0 {
        5
    } else if pfu >= 10_000.0 {
        4
    } else if pfu >= 1_000.0 {
        3
    } else if pfu >= 100.0 {
        2
    } else if pfu >= 10.0 {
        1
    } else {
        0
    }
}

/// Parses NOAA SWPC GOES integral protons, integral electrons, and F10.7 solar flux JSON payloads.
pub fn parse_swpc_particles(
    protons_json: &str,
    electrons_json: &str,
    f107_json: &str,
) -> SwpcParticleSummary {
    let proton_10mev_pfu = parse_swpc_latest_flux(protons_json, Some("10")).unwrap_or(0.0);
    let electron_2mev_flux = parse_swpc_latest_flux(electrons_json, Some("2")).unwrap_or(0.0);
    let f107_sfu = parse_swpc_latest_flux(f107_json, None).unwrap_or(0.0);
    let s_scale = proton_flux_to_s_scale(proton_10mev_pfu);

    SwpcParticleSummary {
        proton_10mev_pfu,
        electron_2mev_flux,
        f107_sfu,
        s_scale,
    }
}

// ============================================================================
// UNIT TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adsblol_special_parses_and_filters() {
        let json = r#"{
            "ac": [
                {"hex":"AE1234","flight":"RCH401 ","squawk":"7700","lat":38.9,"lon":-77.04,"alt_baro":32000,"desc":"C-17A Globemaster","r":"08-8190","ownOp":"USAF"},
                {"hex":"~ABC123","flight":"PIA99","squawk":"1200","lat":51.5,"lon":-0.12,"alt_baro":"ground","t":"B738"},
                {"hex":"badno","flight":"NOCOORD"},
                {"hex":"dead01","lat":99.0,"lon":0.0}
            ]
        }"#;
        let out = parse_adsblol_special_json(json, "mil");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].icao_hex, "ae1234");
        assert_eq!(out[0].callsign, "RCH401");
        assert_eq!(out[0].tag_kind, "mil");
        assert_eq!(out[0].squawk, "7700");
        assert!((out[0].alt_m - 9753.6).abs() < 1.0);
        assert!(out[0].description.contains("C-17A Globemaster"));
        assert!(out[0].description.contains("USAF"));

        assert_eq!(out[1].icao_hex, "abc123");
        assert_eq!(out[1].alt_m, 0.0);
        assert_eq!(out[1].description, "B738");

        assert!(parse_adsblol_special_json("not json", "pia").is_empty());
        assert!(parse_adsblol_special_json("{}", "ladd").is_empty());
    }

    #[test]
    fn plane_alert_csv_handles_quotes_and_bom() {
        let csv = "\u{feff}$ICAO,$Registration,$Operator,$Type,$ICAO Type,$CMPG,$Tag 1,$Tag 2,$Tag 3,$Category\r\n\
AE1234,82-8000,\"USAF, \"\"Presidential\"\" Airlift\",Boeing VC-25A,B742,Mil,POTUS,,,\"Head of State\"\r\n\
A1B2C3,N123AB,Acme Corp,Gulfstream G650,GLF6,,Bizjet,,,\"Corporate\"\r\n\
INVALID,N000,Bad,C172,C172,,,,,GA\r\n";
        let db = parse_plane_alert_db_csv(csv);
        assert_eq!(db.len(), 2);
        let rec = db.get("ae1234").expect("lowercase hex key");
        assert_eq!(rec.registration, "82-8000");
        assert_eq!(rec.operator, "USAF, \"Presidential\" Airlift");
        assert_eq!(rec.aircraft_type, "Boeing VC-25A");
        assert_eq!(rec.category, "Head of State");

        let rec2 = db.get("a1b2c3").expect("second record");
        assert_eq!(rec2.category, "Corporate");

        assert!(parse_plane_alert_db_csv("").is_empty());
    }

    #[test]
    fn faa_tfr_uses_explicit_and_centroid_fallbacks() {
        let json = r#"[
            {"notam_id":"4/1234","type":"VIP","facility":"ZDC","state":"DC","description":"VIP Movement","lat":38.8977,"lon":-77.0365},
            {"notam_id":"4/5678","type":"SECURITY","facility":"ZLA","state":"CA","description":"Disney"},
            {"notam_id":"4/9999","type":"HAZARDS","facility":"ZOA","state":"","description":"Wildfire"},
            {"notam_id":"4/0000","type":"UNKNOWN","facility":"ZZZ","state":"XX","description":"No loc"}
        ]"#;
        let out = parse_faa_tfr_json(json);
        assert_eq!(out.len(), 3);
        assert!((out[0].lat_deg - 38.8977).abs() < 1e-4);
        assert!((out[1].lat_deg - 36.1162).abs() < 1e-4); // CA centroid
        assert!((out[2].lat_deg - 37.5432).abs() < 1e-4); // ZOA centroid
        assert!(parse_faa_tfr_json("bad").is_empty());
    }

    #[test]
    fn isigmet_computes_centroid_and_filters_invalid() {
        let json = r#"[
            {
                "isigmetId": 42,
                "hazard": "TS",
                "firName": "MIAMI OCEANIC",
                "base": 0,
                "top": 45000,
                "coords": [{"lat":20.0,"lon":-70.0},{"lat":20.0,"lon":-66.0},{"lat":24.0,"lon":-66.0},{"lat":24.0,"lon":-70.0},{"lat":20.0,"lon":-70.0}]
            },
            {
                "isigmetId": 43,
                "hazard": "ICE",
                "coords": [{"lat":10.0,"lon":10.0},{"lat":11.0,"lon":11.0}]
            }
        ]"#;
        let out = parse_isigmet_json(json);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "42");
        assert_eq!(out[0].hazard, "TS");
        assert_eq!(out[0].fir_name, "MIAMI OCEANIC");
        assert_eq!(out[0].top_ft, 45000);
        assert!((out[0].center_lat - 22.0).abs() < 0.1);
        assert!((out[0].center_lon - -68.0).abs() < 0.1);
        assert!(parse_isigmet_json("[]").is_empty());
    }

    #[test]
    fn datis_parses_array_and_rejects_errors() {
        let json = r#"[
            {"airport":"kjfk","type":"combined","code":"k","datis":"JFK ATIS INFO K 2151Z."},
            {"airport":"KLAX","type":"dep","datis":"LAX DEP INFO M 2153Z."}
        ]"#;
        let out = parse_datis_json(json);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].icao, "KJFK");
        assert_eq!(out[0].info_code, "K");
        assert_eq!(out[0].kind, "combined");
        assert_eq!(out[1].icao, "KLAX");
        assert_eq!(out[1].info_code, "M");
        assert!(parse_datis_json(r#"{"error":"Airport not found"}"#).is_empty());
    }

    #[test]
    fn satnogs_supports_paginated_and_raw_array() {
        let paginated = r#"{
            "count": 2,
            "results": [
                {"id":101,"name":"Alpha","lat":52.5,"lng":13.4,"altitude":42,"observations":1234,"status":"Online"},
                {"id":102,"name":"Beta","lat":35.0,"lng":139.0,"altitude":10,"observations":5,"status":"Offline"}
            ]
        }"#;
        let out = parse_satnogs_stations_json(paginated);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].id, 101);
        assert!(out[0].online);
        assert!(!out[1].online);
        assert_eq!(out[0].observations, 1234);

        let raw = r#"[{"id":7,"name":"Gamma","lat":0.0,"lon":200.0,"altitude":100,"observations":9,"status":2}]"#;
        let out2 = parse_satnogs_stations_json(raw);
        assert_eq!(out2.len(), 1);
        assert!(out2[0].online);
        assert!((out2[0].lon_deg - -160.0).abs() < 1e-6);
    }

    #[test]
    fn ll2_astronauts_filters_starman_and_non_human() {
        let json = r#"{
            "results": [
                {"id":1,"name":"Jane Doe","agency":{"name":"NASA","abbrev":"NASA"},"type":{"name":"Government"},"in_space":true,"flights_count":2},
                {"id":2,"name":"Starman","agency":{"name":"SpaceX"},"type":{"name":"Non-Human"},"in_space":true,"flights_count":1},
                {"id":3,"name":"Test Dummy","agency":{"abbrev":"ESA"},"type":{"name":"Mannequin"},"in_space":true,"flights_count":1}
            ]
        }"#;
        let out = parse_ll2_astronauts_json(json);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "Jane Doe");
        assert_eq!(out[0].agency, "NASA");
        assert_eq!(out[0].flights_count, 2);
        assert!(parse_ll2_astronauts_json("{}").is_empty());
    }

    #[test]
    fn ll2_dockings_parses_nested_fields() {
        let json = r#"{
            "results": [
                {
                    "id": 500,
                    "docking": "2026-10-01T12:00:00Z",
                    "departure": null,
                    "flight_vehicle": {"spacecraft": {"name": "Crew Dragon Endurance"}},
                    "docking_location": {"name": "Harmony Zenith", "spacestation": {"name": "International Space Station"}}
                },
                {
                    "id": 501,
                    "docking": "2026-08-01T08:00:00Z",
                    "departure": "2026-09-15T10:00:00Z",
                    "flight_vehicle": {"spacecraft": {"name": "Soyuz MS-28"}},
                    "docking_location": {"name": "Rassvet", "spacestation": {"name": "International Space Station"}}
                }
            ]
        }"#;
        let out = parse_ll2_dockings_json(json);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].spacecraft, "Crew Dragon Endurance");
        assert_eq!(out[0].station, "International Space Station");
        assert_eq!(out[0].port, "Harmony Zenith");
        assert!(!out[0].departed);
        assert!(out[1].departed);
    }

    #[test]
    fn usgs_focal_mechanisms_parses_geojson() {
        let json = r#"{
            "type": "FeatureCollection",
            "features": [
                {
                    "id": "us7000abcd",
                    "geometry": {"type":"Point","coordinates":[142.37,38.30,29.0]},
                    "properties": {"place":"Offshore Honshu","mag":7.4,"mmi":8.2,"tsunami":1}
                },
                {
                    "id": "bad",
                    "geometry": {"type":"Point","coordinates":[999.0,10.0,5.0]},
                    "properties": {"mag":4.0}
                }
            ]
        }"#;
        let out = parse_usgs_focal_mechanisms_json(json);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].quake_id, "us7000abcd");
        assert_eq!(out[0].mmi, Some(8.2));
        assert!(out[0].tsunami);
        assert!((out[0].depth_km - 29.0).abs() < 1e-3);
    }

    #[test]
    fn wspr_live_parses_clickhouse_dedups_and_caps_320() {
        let ch = r#"{
            "meta": [],
            "data": [
                {"tx_sign":"W1AW","rx_sign":"G4ABC","tx_loc":"FN31pr","rx_loc":"IO91","tx_lat":41.7,"tx_lon":-72.7,"rx_lat":51.5,"rx_lon":-0.1,"frequency":14097050,"band":14,"snr":-15,"distance":5570},
                {"tx_sign":"K1ABC","rx_sign":"M0XYZ","tx_loc":"FN31aa","rx_loc":"IO91zz","tx_lat":41.7,"tx_lon":-72.7,"rx_lat":51.5,"rx_lon":-0.1,"frequency":14097080,"band":14,"snr":-6,"distance":5570},
                {"tx_sign":"JA1ABC","rx_sign":"VK2XYZ","tx_loc":"PM95","rx_loc":"QF56","frequency":7040050,"band":7,"snr":-10}
            ]
        }"#;
        let out = parse_wspr_live_json(ch);
        assert_eq!(out.len(), 2); // FN31->IO91 on 20m deduplicated keeping stronger SNR (-6)
        let ja = out.iter().find(|a| a.tx_sign == "JA1ABC").expect("maidenhead decoded");
        assert_eq!(ja.band_m, 40);
        assert!(ja.dist_km > 7000);
        let us = out.iter().find(|a| a.band_m == 20).expect("20m arc");
        assert_eq!(us.tx_sign, "K1ABC");
        assert_eq!(us.snr_db, -6);

        // Build >320 distinct arcs across two bands and verify cap + band diversity.
        let mut many = Vec::new();
        for i in 0..400 {
            let lat = -60.0 + (i % 120) as f64;
            let lon = -170.0 + ((i * 7) % 340) as f64;
            let band_freq = if i % 2 == 0 { 14_097_050 } else { 7_040_050 };
            many.push(format!(
                r#"{{"tx_sign":"T{i}","rx_sign":"R{i}","tx_lat":{lat},"tx_lon":{lon},"rx_lat":0.0,"rx_lon":0.0,"frequency":{band_freq},"snr":-5}}"#
            ));
        }
        let capped = parse_wspr_live_json(&format!("[{}]", many.join(",")));
        assert_eq!(capped.len(), 320);
        assert!(capped.iter().any(|a| a.band_m == 20));
        assert!(capped.iter().any(|a| a.band_m == 40));
        assert!(capped.windows(2).all(|w| w[0].dist_km >= w[1].dist_km));
    }

    #[test]
    fn kc2g_ionosonde_parses_and_normalizes_lon() {
        let json = r#"[
            {"station":{"code":"WP937","name":"Wallops Island","latitude":37.9,"longitude":284.5},"fof2":7.8,"mufd":24.1,"tec":31.5},
            {"station":{"code":"BAD","name":"Empty","latitude":0.0,"longitude":0.0},"fof2":null,"mufd":null}
        ]"#;
        let out = parse_kc2g_ionosonde_json(json);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].code, "WP937");
        assert!((out[0].lon_deg - -75.5).abs() < 1e-6);
        assert!((out[0].fof2_mhz - 7.8).abs() < 1e-4);
        assert!((out[0].mufd_mhz - 24.1).abs() < 1e-4);
        assert_eq!(out[0].tec, Some(31.5));
        assert!(parse_kc2g_ionosonde_json("{}").is_empty());
    }

    #[test]
    fn swpc_drap_filters_below_5mhz() {
        let txt = "\
# SWPC D-Region Absorption Prediction
# Highest frequency affected by 1dB absorption (MHz)
    -120 -60  0  60 120
--------------------------------
 20 | 0.5  4.9  5.0 18.2 3.1
  0 | 0.0  6.5 22.0  4.0 0.0
-30 | 0.0  0.0  7.5  0.0 0.0
";
        let out = parse_swpc_drap_text(txt);
        assert_eq!(out.len(), 5);
        assert_eq!((out[0].lat_deg, out[0].lon_deg), (20.0, 0.0));
        assert!((out[0].max_freq_mhz - 5.0).abs() < 1e-4);
        assert_eq!((out[1].lat_deg, out[1].lon_deg), (20.0, 60.0));
        assert!((out[1].max_freq_mhz - 18.2).abs() < 1e-4);
        assert_eq!((out[2].lat_deg, out[2].lon_deg), (0.0, -60.0));
        assert_eq!((out[3].lat_deg, out[3].lon_deg), (0.0, 0.0));
        assert_eq!((out[4].lat_deg, out[4].lon_deg), (-30.0, 0.0));
        assert!((out[4].max_freq_mhz - 7.5).abs() < 1e-4);
        assert!(parse_swpc_drap_text("").is_empty());
    }

    #[test]
    fn swpc_particles_computes_latest_and_s_scale() {
        let protons = r#"[
            {"time_tag":"2026-12-20T20:00:00Z","flux":2500.0,"energy":">=10 MeV"},
            {"time_tag":"2026-12-20T21:00:00Z","flux":120.5,"energy":">=10 MeV"},
            {"time_tag":"2026-12-20T21:05:00Z","flux":1.2,"energy":">=100 MeV"}
        ]"#;
        let electrons = r#"[
            {"time_tag":"2026-12-20T21:00:00Z","flux":5400.0,"energy":">=2 MeV"},
            {"time_tag":"2026-12-20T21:05:00Z","flux":99999.0,"energy":">=0.8 MeV"}
        ]"#;
        let f107 = r#"[
            {"time_tag":"2026-12-19 20:00:00","flux":148.0},
            {"time_tag":"2026-12-20 20:00:00","flux":163.4}
        ]"#;

        let s = parse_swpc_particles(protons, electrons, f107);
        assert!((s.proton_10mev_pfu - 120.5).abs() < 1e-6);
        assert!((s.electron_2mev_flux - 5400.0).abs() < 1e-6);
        assert!((s.f107_sfu - 163.4).abs() < 1e-6);
        assert_eq!(s.s_scale, 2);

        let empty = parse_swpc_particles("bad", "", "{}");
        assert_eq!(empty.proton_10mev_pfu, 0.0);
        assert_eq!(empty.s_scale, 0);
        assert_eq!(proton_flux_to_s_scale(9.9), 0);
        assert_eq!(proton_flux_to_s_scale(10.0), 1);
        assert_eq!(proton_flux_to_s_scale(1_000.0), 3);
        assert_eq!(proton_flux_to_s_scale(10_000.0), 4);
        assert_eq!(proton_flux_to_s_scale(100_000.0), 5);
    }
}
