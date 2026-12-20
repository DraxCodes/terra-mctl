//! Research-Alpha live telemetry parsers covering Phases 2, 3, and 4:
//!
//! - **Phase 2 — High-Altitude Atmosphere & Aviation Ops**
//!   1. SondeHub v2 live radiosondes / weather balloons (`WeatherBalloon`, `parse_sondehub_json`)
//!   2. FAA NAS Status airport delays & ground stops (`AirportDelay`, `lookup_us_airport_coords`, `parse_faa_nas_xml`)
//! - **Phase 3 — Coastal Sea Level & Maritime Chokepoints**
//!   3. UNESCO IOC Sea-Level Monitoring station list (`TideGauge`, `parse_ioc_station_list`)
//!   4. IMF PortWatch satellite AIS maritime chokepoints (`MaritimeChokepoint`, `parse_imf_portwatch_json`)
//! - **Phase 4 — Rapid Seismic, Volcanism, Community Air Quality & River Floods**
//!   5. EMSC FDSN GeoJSON + USGS deduplication (`parse_emsc_geojson`, `merge_emsc_into_usgs`)
//!   6. Smithsonian GVP / USGS Weekly Volcano Report RSS (`parse_smithsonian_volcano_rss`)
//!   7. Sensor.Community 0.5° spatial-binned QC air quality (`parse_sensor_community_binned`)
//!   8. Open-Meteo GloFAS Flood API curated major river basins (`RiverFloodGauge`, `MAJOR_RIVER_BASINS`, `parse_open_meteo_flood_batch`)
//!
//! Zero extra dependencies, fully WASM-safe, pure parsing & spatial post-processing.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::feeds::events::{DisasterKind, Earthquake, GlobalEvent};
use crate::feeds::global_intel::AirQualityStation;
use crate::geodesy::haversine_km;

const SONDEHUB_ATTRIBUTION: &str = "SondeHub (CC BY-SA 4.0)";
const FAA_NAS_ATTRIBUTION: &str = "FAA NAS Status (Public Domain)";
const IOC_ATTRIBUTION: &str = "UNESCO IOC Sea-Level Monitoring (VLIZ)";
const PORTWATCH_ATTRIBUTION: &str = "IMF PortWatch (Satellite AIS · lagged daily)";
const GVP_ATTRIBUTION: &str = "Smithsonian GVP / USGS Weekly Report (preliminary)";
const SENSOR_COMMUNITY_ATTRIBUTION: &str = "Sensor.Community (ODbL)";
const OPEN_METEO_FLOOD_ATTRIBUTION: &str = "Open-Meteo GloFAS Flood API (CC BY 4.0 · Non-Commercial)";

const SONDE_MAX_AGE_SECS: i64 = 6 * 3600;
const SONDE_MAX_COUNT: usize = 400;
const TIDE_GAUGE_MAX_COUNT: usize = 260;
const EARTHQUAKE_MAX_COUNT: usize = 260;
const SENSOR_COMMUNITY_MAX_CELLS: usize = 320;
const SENSOR_COMMUNITY_MAX_AGE_SECS: i64 = 6 * 3600;

// ============================================================================
// SHARED PARSING HELPERS
// ============================================================================

#[inline]
fn valid_lat_lon(lat: f64, lon: f64) -> bool {
    lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0
}

fn value_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
        _ => None,
    }
}

fn value_as_f32(v: &Value) -> Option<f32> {
    value_as_f64(v).map(|x| x as f32).filter(|x| x.is_finite())
}

fn value_as_u32(v: &Value) -> Option<u32> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|x| u32::try_from(x).ok())
            .or_else(|| n.as_f64().filter(|x| x.is_finite() && *x >= 0.0).map(|x| x.round() as u32)),
        Value::String(s) => {
            let trimmed = s.trim();
            trimmed
                .parse::<u32>()
                .ok()
                .or_else(|| trimmed.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0).map(|x| x.round() as u32))
        }
        _ => None,
    }
}

fn parse_timestamp_value(v: &Value) -> Option<DateTime<Utc>> {
    match v {
        Value::String(s) => parse_datetime_utc(s),
        Value::Number(n) => {
            let raw = n.as_i64().or_else(|| n.as_f64().map(|x| x as i64))?;
            // Distinguish epoch milliseconds (>= 1e11) from seconds.
            if raw.abs() >= 100_000_000_000 {
                DateTime::from_timestamp_millis(raw)
            } else {
                DateTime::from_timestamp(raw, 0)
            }
        }
        _ => None,
    }
}

fn parse_datetime_utc(raw: &str) -> Option<DateTime<Utc>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(s) {
        return Some(dt.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(ndt.and_utc());
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(d.and_hms_opt(0, 0, 0)?.and_utc());
    }
    // Common FAA NAS header format, e.g. "Sun Dec 20 19:45:00 2026 GMT"
    if let Some(stripped) = s.strip_suffix(" GMT").or_else(|| s.strip_suffix(" UTC")) {
        for fmt in ["%a %b %e %H:%M:%S %Y", "%a %b %d %H:%M:%S %Y"] {
            if let Ok(ndt) = NaiveDateTime::parse_from_str(stripped.trim(), fmt) {
                return Some(ndt.and_utc());
            }
        }
    }
    None
}

fn format_date_from_value(v: &Value) -> Option<String> {
    if let Some(dt) = parse_timestamp_value(v) {
        return Some(dt.format("%Y-%m-%d").to_string());
    }
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(10).collect())
}

fn extract_xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut cursor = 0usize;
    while let Some(rel) = xml[cursor..].find(&open) {
        let start = cursor + rel;
        let after_name = start + open.len();
        let Some(next_ch) = xml[after_name..].chars().next() else {
            return None;
        };
        if next_ch != '>' && next_ch != '/' && !next_ch.is_whitespace() {
            cursor = after_name;
            continue;
        }
        let gt_rel = xml[after_name..].find('>')?;
        let gt_idx = after_name + gt_rel;
        if xml[..gt_idx].ends_with('/') {
            // Self-closing empty tag.
            return Some("");
        }
        let body_start = gt_idx + 1;
        let end_rel = xml[body_start..].find(&close)?;
        return Some(xml[body_start..body_start + end_rel].trim());
    }
    None
}

fn extract_xml_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut cursor = 0usize;

    while let Some(rel) = xml[cursor..].find(&open) {
        let start = cursor + rel;
        let after_name = start + open.len();
        let Some(next_ch) = xml[after_name..].chars().next() else {
            break;
        };
        if next_ch != '>' && next_ch != '/' && !next_ch.is_whitespace() {
            cursor = after_name;
            continue;
        }
        let Some(gt_rel) = xml[after_name..].find('>') else {
            break;
        };
        let gt_idx = after_name + gt_rel;
        if xml[..gt_idx].ends_with('/') {
            cursor = gt_idx + 1;
            continue;
        }
        let body_start = gt_idx + 1;
        let Some(end_rel) = xml[body_start..].find(&close) else {
            break;
        };
        out.push(xml[body_start..body_start + end_rel].trim());
        cursor = body_start + end_rel + close.len();
    }
    out
}

fn decode_xml_entities(input: &str) -> String {
    let mut s = input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ");
    // Replace numeric decimal character references if present.
    while let Some(pos) = s.find("&#") {
        let rest = &s[pos + 2..];
        let Some(semi) = rest.find(';') else {
            break;
        };
        let token = &rest[..semi];
        let decoded = if let Some(hex) = token.strip_prefix('x').or_else(|| token.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        } else {
            token.parse::<u32>().ok().and_then(char::from_u32)
        };
        if let Some(ch) = decoded {
            s.replace_range(pos..pos + 2 + semi + 1, &ch.to_string());
        } else {
            break;
        }
    }
    s
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_xml_text(raw: &str) -> String {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(trimmed);
    let unescaped = decode_xml_entities(inner);
    strip_html_tags(&unescaped)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

// ============================================================================
// PHASE 2.1 — SONDEHUB V2 WEATHER BALLOONS (RADIOSONDES)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeatherBalloon {
    pub id: String,
    pub serial: String,
    pub sonde_type: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_m: f64,
    pub vel_v_mps: f32,
    pub vel_h_mps: f32,
    pub heading_deg: f32,
    pub temp_c: Option<f32>,
    pub humidity_pct: Option<f32>,
    pub pressure_hpa: Option<f32>,
    pub freq_mhz: Option<f32>,
    pub burst_detected: bool,
    pub observed_at: DateTime<Utc>,
    pub attribution: String,
}

fn parse_single_sonde(key_serial: Option<&str>, val: &Value, now: DateTime<Utc>) -> Option<WeatherBalloon> {
    let obj = val.as_object()?;
    let lat_deg = obj.get("lat").or_else(|| obj.get("latitude")).and_then(value_as_f64)?;
    let lon_deg = obj.get("lon").or_else(|| obj.get("longitude")).and_then(value_as_f64)?;
    if !valid_lat_lon(lat_deg, lon_deg) {
        return None;
    }

    let observed_at = obj
        .get("datetime")
        .or_else(|| obj.get("time_received"))
        .or_else(|| obj.get("timestamp"))
        .and_then(parse_timestamp_value)?;

    let age_secs = now.signed_duration_since(observed_at).num_seconds();
    if age_secs > SONDE_MAX_AGE_SECS || age_secs < -3600 {
        return None;
    }

    let serial = obj
        .get("serial")
        .and_then(|v| v.as_str())
        .or(key_serial)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let sonde_type = obj
        .get("type")
        .or_else(|| obj.get("sonde_type"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown")
        .to_string();

    let alt_m = obj
        .get("alt")
        .or_else(|| obj.get("altitude"))
        .and_then(value_as_f64)
        .unwrap_or(0.0);
    let vel_v_mps = obj.get("vel_v").and_then(value_as_f32).unwrap_or(0.0);
    let vel_h_mps = obj.get("vel_h").and_then(value_as_f32).unwrap_or(0.0);
    let heading_deg = obj
        .get("heading")
        .and_then(value_as_f32)
        .map(|h| h.rem_euclid(360.0))
        .unwrap_or(0.0);

    let temp_c = obj.get("temp").and_then(value_as_f32).filter(|&t| (-120.0..=80.0).contains(&t));
    let humidity_pct = obj
        .get("humidity")
        .and_then(value_as_f32)
        .filter(|&h| (0.0..=105.0).contains(&h))
        .map(|h| h.clamp(0.0, 100.0));
    let pressure_hpa = obj
        .get("pressure")
        .and_then(value_as_f32)
        .filter(|&p| (0.0..=1200.0).contains(&p));
    let freq_mhz = obj
        .get("frequency")
        .or_else(|| obj.get("tx_frequency"))
        .and_then(value_as_f32)
        .filter(|&f| f > 0.0);

    let burst_detected = obj
        .get("burst")
        .and_then(|v| v.as_bool())
        .unwrap_or(vel_v_mps < -4.0);

    Some(WeatherBalloon {
        id: format!("sonde:{serial}"),
        serial,
        sonde_type,
        lat_deg,
        lon_deg,
        alt_m,
        vel_v_mps,
        vel_h_mps,
        heading_deg,
        temp_c,
        humidity_pct,
        pressure_hpa,
        freq_mhz,
        burst_detected,
        observed_at,
        attribution: SONDEHUB_ATTRIBUTION.to_string(),
    })
}

/// Parse SondeHub v2 `/sondes` payload in either object-map format (`{ "serial": { ... } }`)
/// or array format (`[ { "serial": ..., ... } ]`), skipping stale (> 6h) or invalid coordinates
/// and capping to the 400 most recent balloons.
pub fn parse_sondehub_json(json: &str, now: DateTime<Utc>) -> Vec<WeatherBalloon> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    match &root {
        Value::Object(map) => {
            for (k, v) in map {
                if let Some(balloon) = parse_single_sonde(Some(k.as_str()), v, now) {
                    out.push(balloon);
                }
            }
        }
        Value::Array(items) => {
            for v in items {
                if let Some(balloon) = parse_single_sonde(None, v, now) {
                    out.push(balloon);
                }
            }
        }
        _ => return Vec::new(),
    }

    out.sort_by(|a, b| {
        b.observed_at
            .cmp(&a.observed_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    out.truncate(SONDE_MAX_COUNT);
    out
}

// ============================================================================
// PHASE 2.2 — FAA NAS STATUS AIRPORT DELAYS & GROUND STOPS
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirportDelay {
    pub iata: String,
    pub airport_name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub program_type: String,
    pub reason: String,
    pub avg_delay_mins: Option<u32>,
    pub max_delay_mins: Option<u32>,
    pub is_ground_stop: bool,
    pub updated_at: DateTime<Utc>,
    pub attribution: String,
}

/// Static coordinate table for 67 major US commercial and reliever airports.
pub fn lookup_us_airport_coords(iata: &str) -> Option<(&'static str, f64, f64)> {
    let code = iata.trim().to_ascii_uppercase();
    let entry = match code.as_str() {
        "ATL" => ("Hartsfield-Jackson Atlanta Intl", 33.6407, -84.4277),
        "ORD" => ("Chicago O'Hare Intl", 41.9742, -87.9073),
        "DFW" => ("Dallas/Fort Worth Intl", 32.8998, -97.0403),
        "DEN" => ("Denver Intl", 39.8561, -104.6737),
        "LAX" => ("Los Angeles Intl", 33.9416, -118.4085),
        "JFK" => ("John F. Kennedy Intl", 40.6413, -73.7781),
        "EWR" => ("Newark Liberty Intl", 40.6895, -74.1745),
        "LGA" => ("LaGuardia", 40.7769, -73.8740),
        "BOS" => ("Boston Logan Intl", 42.3656, -71.0096),
        "SFO" => ("San Francisco Intl", 37.6213, -122.3790),
        "SEA" => ("Seattle-Tacoma Intl", 47.4502, -122.3088),
        "MIA" => ("Miami Intl", 25.7959, -80.2870),
        "MCO" => ("Orlando Intl", 28.4312, -81.3081),
        "CLT" => ("Charlotte Douglas Intl", 35.2140, -80.9431),
        "LAS" => ("Harry Reid Intl (Las Vegas)", 36.0840, -115.1537),
        "PHX" => ("Phoenix Sky Harbor Intl", 33.4373, -112.0078),
        "IAH" => ("George Bush Intercontinental", 29.9902, -95.3368),
        "MSP" => ("Minneapolis-St. Paul Intl", 44.8848, -93.2223),
        "DTW" => ("Detroit Metropolitan Wayne County", 42.2162, -83.3554),
        "PHL" => ("Philadelphia Intl", 39.8744, -75.2424),
        "BWI" => ("Baltimore/Washington Intl", 39.1774, -76.6684),
        "DCA" => ("Ronald Reagan Washington National", 38.8512, -77.0402),
        "IAD" => ("Washington Dulles Intl", 38.9531, -77.4565),
        "SLC" => ("Salt Lake City Intl", 40.7899, -111.9791),
        "SAN" => ("San Diego Intl", 32.7338, -117.1933),
        "TPA" => ("Tampa Intl", 27.9755, -82.5332),
        "PDX" => ("Portland Intl", 45.5898, -122.5951),
        "HNL" => ("Daniel K. Inouye Intl (Honolulu)", 21.3187, -157.9225),
        "FLL" => ("Fort Lauderdale-Hollywood Intl", 26.0742, -80.1506),
        "MDW" => ("Chicago Midway Intl", 41.7868, -87.7522),
        "DAL" => ("Dallas Love Field", 32.8471, -96.8518),
        "AUS" => ("Austin-Bergstrom Intl", 30.1975, -97.6664),
        "BNA" => ("Nashville Intl", 36.1263, -86.6774),
        "STL" => ("St. Louis Lambert Intl", 38.7487, -90.3700),
        "HOU" => ("William P. Hobby", 29.6454, -95.2789),
        "OAK" => ("Oakland Intl", 37.7126, -122.2197),
        "SJC" => ("San Jose Mineta Intl", 37.3639, -121.9289),
        "RDU" => ("Raleigh-Durham Intl", 35.8801, -78.7880),
        "SMF" => ("Sacramento Intl", 38.6951, -121.5908),
        "SNA" => ("John Wayne (Orange County)", 33.6757, -117.8682),
        "CLE" => ("Cleveland Hopkins Intl", 41.4117, -81.8498),
        "IND" => ("Indianapolis Intl", 39.7173, -86.2944),
        "CMH" => ("John Glenn Columbus Intl", 39.9980, -82.8919),
        "PIT" => ("Pittsburgh Intl", 40.4915, -80.2329),
        "CVG" => ("Cincinnati/Northern Kentucky Intl", 39.0488, -84.6678),
        "MCI" => ("Kansas City Intl", 39.2976, -94.7139),
        "MKE" => ("Milwaukee Mitchell Intl", 42.9472, -87.8966),
        "SAT" => ("San Antonio Intl", 29.5337, -98.4698),
        "JAX" => ("Jacksonville Intl", 30.4941, -81.6879),
        "RSW" => ("Southwest Florida Intl", 26.5362, -81.7552),
        "PBI" => ("Palm Beach Intl", 26.6832, -80.0956),
        "MSY" => ("Louis Armstrong New Orleans Intl", 29.9934, -90.2580),
        "SJU" => ("Luis Munoz Marin Intl (San Juan)", 18.4394, -66.0018),
        "ANC" => ("Ted Stevens Anchorage Intl", 61.1743, -149.9962),
        "BUF" => ("Buffalo Niagara Intl", 42.9405, -78.7322),
        "OMA" => ("Eppley Airfield (Omaha)", 41.3032, -95.8941),
        "ABQ" => ("Albuquerque Intl Sunport", 35.0402, -106.6092),
        "OKC" => ("Will Rogers World", 35.3931, -97.6007),
        "TUL" => ("Tulsa Intl", 36.1984, -95.8881),
        "RNO" => ("Reno-Tahoe Intl", 39.4991, -119.7681),
        "ONT" => ("Ontario Intl", 34.0560, -117.6012),
        "BUR" => ("Hollywood Burbank", 34.2007, -118.3585),
        "TEB" => ("Teterboro", 40.8501, -74.0608),
        "HPN" => ("Westchester County", 41.0670, -73.7076),
        "ISP" => ("Long Island MacArthur", 40.7952, -73.1002),
        "PVD" => ("Rhode Island T. F. Green Intl", 41.7240, -71.4282),
        "BDL" => ("Bradley Intl", 41.9389, -72.6832),
        _ => return None,
    };
    Some(entry)
}

fn parse_faa_duration_mins(raw: &str) -> Option<u32> {
    let low = clean_xml_text(raw).to_ascii_lowercase();
    if low.is_empty() {
        return None;
    }
    let mut total: u32 = 0;
    let mut matched = false;
    let tokens: Vec<&str> = low.split_whitespace().collect();
    for i in 0..tokens.len() {
        if let Ok(n) = tokens[i].trim_matches(|c: char| !c.is_ascii_digit()).parse::<u32>() {
            let next = tokens.get(i + 1).copied().unwrap_or("");
            if next.starts_with("hour") || next.starts_with("hr") {
                total = total.saturating_add(n.saturating_mul(60));
                matched = true;
            } else if next.starts_with("min") {
                total = total.saturating_add(n);
                matched = true;
            } else if !matched && tokens.len() == 1 {
                total = n;
                matched = true;
            }
        }
    }
    matched.then_some(total)
}

fn push_faa_delay(
    out: &mut Vec<AirportDelay>,
    arpt: &str,
    program_type: &str,
    reason: String,
    avg_delay_mins: Option<u32>,
    max_delay_mins: Option<u32>,
    is_ground_stop: bool,
    updated_at: DateTime<Utc>,
) {
    let iata = arpt.trim().to_ascii_uppercase();
    let Some((airport_name, lat_deg, lon_deg)) = lookup_us_airport_coords(&iata) else {
        return;
    };
    out.push(AirportDelay {
        iata,
        airport_name: airport_name.to_string(),
        lat_deg,
        lon_deg,
        program_type: program_type.to_string(),
        reason: if reason.is_empty() {
            "Unspecified".to_string()
        } else {
            reason
        },
        avg_delay_mins,
        max_delay_mins,
        is_ground_stop,
        updated_at,
        attribution: FAA_NAS_ATTRIBUTION.to_string(),
    });
}

/// Parse FAA NAS Status `<AIRPORT_STATUS_INFORMATION>` XML feed for Ground Stops,
/// Ground Delay Programs, Arrival/Departure Delays, and Airport Closures.
pub fn parse_faa_nas_xml(xml: &str, now: DateTime<Utc>) -> Vec<AirportDelay> {
    if !xml.contains("AIRPORT_STATUS_INFORMATION") && !xml.contains("Delay_type") {
        return Vec::new();
    }
    let updated_at = extract_xml_tag(xml, "Update_Time")
        .and_then(|s| parse_datetime_utc(&clean_xml_text(s)))
        .unwrap_or(now);

    let mut out = Vec::new();

    for list in extract_xml_blocks(xml, "Ground_Stop_List") {
        for prog in extract_xml_blocks(list, "Program") {
            let Some(arpt) = extract_xml_tag(prog, "ARPT") else { continue };
            let reason = extract_xml_tag(prog, "Reason").map(clean_xml_text).unwrap_or_default();
            push_faa_delay(&mut out, arpt, "GROUND STOP", reason, None, None, true, updated_at);
        }
    }

    for list in extract_xml_blocks(xml, "Ground_Delay_List") {
        for gd in extract_xml_blocks(list, "Ground_Delay") {
            let Some(arpt) = extract_xml_tag(gd, "ARPT") else { continue };
            let reason = extract_xml_tag(gd, "Reason").map(clean_xml_text).unwrap_or_default();
            let avg = extract_xml_tag(gd, "Avg").and_then(parse_faa_duration_mins);
            let max = extract_xml_tag(gd, "Max").and_then(parse_faa_duration_mins);
            push_faa_delay(&mut out, arpt, "GROUND DELAY", reason, avg, max, false, updated_at);
        }
    }

    for list in extract_xml_blocks(xml, "Arrival_Departure_Delay_List") {
        for delay in extract_xml_blocks(list, "Delay") {
            let Some(arpt) = extract_xml_tag(delay, "ARPT") else { continue };
            let reason = extract_xml_tag(delay, "Reason").map(clean_xml_text).unwrap_or_default();
            let arr_dep = extract_xml_tag(delay, "Arrival_Departure").unwrap_or(delay);
            let min_d = extract_xml_tag(arr_dep, "Min").and_then(parse_faa_duration_mins);
            let max_d = extract_xml_tag(arr_dep, "Max").and_then(parse_faa_duration_mins);
            let avg = match (min_d, max_d) {
                (Some(lo), Some(hi)) => Some((lo + hi) / 2),
                (Some(lo), None) => Some(lo),
                (None, Some(hi)) => Some(hi),
                (None, None) => None,
            };
            push_faa_delay(
                &mut out,
                arpt,
                "ARRIVAL/DEPARTURE DELAY",
                reason,
                avg,
                max_d,
                false,
                updated_at,
            );
        }
    }

    for list in extract_xml_blocks(xml, "Airport_Closure_List") {
        for ap in extract_xml_blocks(list, "Airport") {
            let Some(arpt) = extract_xml_tag(ap, "ARPT") else { continue };
            let reason = extract_xml_tag(ap, "Reason").map(clean_xml_text).unwrap_or_default();
            push_faa_delay(&mut out, arpt, "CLOSURE", reason, None, None, false, updated_at);
        }
    }

    out
}

// ============================================================================
// PHASE 3.1 — UNESCO IOC SEA-LEVEL MONITORING TIDE GAUGES
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TideGauge {
    pub code: String,
    pub location: String,
    pub country: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub sensor_type: String,
    pub last_level_m: Option<f32>,
    pub status: String,
    pub observed_at: DateTime<Utc>,
    pub attribution: String,
}

fn is_ioc_status_inactive(status: &str) -> bool {
    let low = status.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    matches!(low.as_str(), "0" | "false" | "inactive" | "offline" | "closed" | "retired" | "disabled")
        || low.contains("inactive")
        || low.contains("decommission")
        || low.contains("offline")
        || low.contains("not operational")
}

/// Spatially thin stations so global coastal coverage is well-distributed and capped at `max_count`.
fn spatial_thin_tide_gauges(mut candidates: Vec<(TideGauge, u32)>, max_count: usize) -> Vec<TideGauge> {
    // Prioritize operational stations with live water level readings and low reporting delay.
    candidates.sort_by(|(a, delay_a), (b, delay_b)| {
        b.last_level_m
            .is_some()
            .cmp(&a.last_level_m.is_some())
            .then_with(|| delay_a.cmp(delay_b))
            .then_with(|| a.code.cmp(&b.code))
    });

    if candidates.len() <= max_count {
        return candidates.into_iter().map(|(g, _)| g).collect();
    }

    // Stage 1: keep the best station per 2.5° grid cell to collapse dense harbor clusters quickly.
    let mut seen_cells: HashSet<(i32, i32)> = HashSet::new();
    let mut thinned: Vec<TideGauge> = Vec::new();
    let mut overflow: Vec<TideGauge> = Vec::new();
    for (g, _) in candidates {
        let key = ((g.lat_deg / 2.5).floor() as i32, (g.lon_deg / 2.5).floor() as i32);
        if seen_cells.insert(key) {
            thinned.push(g);
        } else {
            overflow.push(g);
        }
    }

    if thinned.len() <= max_count {
        for g in overflow {
            if thinned.len() >= max_count {
                break;
            }
            thinned.push(g);
        }
        return thinned;
    }

    // Stage 2: greedy farthest-point sampling for uniform global coastal distribution.
    let n = thinned.len();
    let mut selected_idx = Vec::with_capacity(max_count);
    let mut used = vec![false; n];
    let mut min_dist = vec![f64::INFINITY; n];

    selected_idx.push(0usize);
    used[0] = true;
    let first = &thinned[0];
    for (i, g) in thinned.iter().enumerate() {
        if !used[i] {
            min_dist[i] = haversine_km(first.lat_deg, first.lon_deg, g.lat_deg, g.lon_deg);
        }
    }

    while selected_idx.len() < max_count {
        let mut best_i = None;
        let mut best_d = -1.0;
        for i in 0..n {
            if !used[i] && min_dist[i] > best_d {
                best_d = min_dist[i];
                best_i = Some(i);
            }
        }
        let Some(idx) = best_i else { break };
        used[idx] = true;
        selected_idx.push(idx);
        let chosen = &thinned[idx];
        for i in 0..n {
            if !used[i] {
                let d = haversine_km(chosen.lat_deg, chosen.lon_deg, thinned[i].lat_deg, thinned[i].lon_deg);
                if d < min_dist[i] {
                    min_dist[i] = d;
                }
            }
        }
    }

    selected_idx.sort_unstable();
    let mut pick = selected_idx.into_iter().peekable();
    let mut result = Vec::with_capacity(max_count);
    for (i, g) in thinned.into_iter().enumerate() {
        if pick.peek() == Some(&i) {
            pick.next();
            result.push(g);
        }
    }
    result
}

/// Parse UNESCO IOC v1 `stationlist` JSON array, retaining active operational coastal gauges
/// and spatially thinning to at most ~260 well-distributed global stations.
pub fn parse_ioc_station_list(json: &str, now: DateTime<Utc>) -> Vec<TideGauge> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root
        .as_array()
        .or_else(|| root.get("stations").and_then(|v| v.as_array()))
        .or_else(|| root.get("data").and_then(|v| v.as_array()))
    else {
        return Vec::new();
    };

    let mut seen_codes = HashSet::new();
    let mut candidates = Vec::new();

    for item in items {
        let Some(obj) = item.as_object() else { continue };
        let lat_deg = obj
            .get("Lat")
            .or_else(|| obj.get("lat"))
            .or_else(|| obj.get("latitude"))
            .and_then(value_as_f64);
        let lon_deg = obj
            .get("Lon")
            .or_else(|| obj.get("lon"))
            .or_else(|| obj.get("longitude"))
            .and_then(value_as_f64);
        let (Some(lat_deg), Some(lon_deg)) = (lat_deg, lon_deg) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let code = obj
            .get("Code")
            .or_else(|| obj.get("code"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(code) = code else { continue };
        let code_key = code.to_ascii_lowercase();
        if !seen_codes.insert(code_key) {
            continue;
        }

        let status = obj
            .get("status")
            .or_else(|| obj.get("Status"))
            .map(|v| match v {
                Value::String(s) => s.trim().to_string(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => if *b { "operational".to_string() } else { "inactive".to_string() },
                _ => String::new(),
            })
            .unwrap_or_default();
        if is_ioc_status_inactive(&status) {
            continue;
        }

        let delay_mins = obj
            .get("delay")
            .or_else(|| obj.get("Delay"))
            .and_then(value_as_u32)
            .unwrap_or(0);
        // Drop stations silent for more than 7 days when delay is reported.
        if delay_mins > 10_080 {
            continue;
        }

        let location = obj
            .get("Location")
            .or_else(|| obj.get("location"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or(code)
            .to_string();
        let country = obj
            .get("country")
            .or_else(|| obj.get("Country"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let sensor_type = obj
            .get("sensor")
            .or_else(|| obj.get("sensor_type"))
            .or_else(|| obj.get("Sensor"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("prs")
            .to_string();
        let last_level_m = obj
            .get("last_level")
            .or_else(|| obj.get("last_value"))
            .or_else(|| obj.get("water_level"))
            .and_then(value_as_f32);
        let observed_at = obj
            .get("datetime")
            .or_else(|| obj.get("last_time"))
            .or_else(|| obj.get("timestamp"))
            .and_then(parse_timestamp_value)
            .unwrap_or_else(|| now - Duration::minutes(delay_mins as i64));

        candidates.push((
            TideGauge {
                code: code.to_string(),
                location,
                country,
                lat_deg,
                lon_deg,
                sensor_type,
                last_level_m,
                status: if status.is_empty() {
                    "operational".to_string()
                } else {
                    status
                },
                observed_at,
                attribution: IOC_ATTRIBUTION.to_string(),
            },
            delay_mins,
        ));
    }

    spatial_thin_tide_gauges(candidates, TIDE_GAUGE_MAX_COUNT)
}

// ============================================================================
// PHASE 3.2 — IMF PORTWATCH MARITIME CHOKEPOINTS
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaritimeChokepoint {
    pub id: String,
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub transits_total: u32,
    pub transits_tanker: u32,
    pub transits_cargo: u32,
    pub capacity_mt: f64,
    pub stress_norm: f32,
    pub obs_date: String,
    pub attribution: String,
}

/// Known global maritime chokepoint coordinates and nominal daily transit baselines.
fn lookup_chokepoint_coords(name: &str) -> Option<(f64, f64, f64)> {
    let low = name.trim().to_ascii_lowercase();
    let table: &[(&str, f64, f64, f64)] = &[
        ("suez", 30.45, 32.35, 70.0),
        ("panama", 9.08, -79.68, 40.0),
        ("bosporus", 41.12, 29.06, 120.0),
        ("bosphorus", 41.12, 29.06, 120.0),
        ("bab el-mandeb", 12.60, 43.33, 60.0),
        ("bab-el-mandeb", 12.60, 43.33, 60.0),
        ("mandeb", 12.60, 43.33, 60.0),
        ("malacca", 2.50, 101.20, 230.0),
        ("gibraltar", 35.96, -5.60, 175.0),
        ("dover", 51.05, 1.50, 190.0),
        ("hormuz", 26.57, 56.25, 95.0),
        ("cape of good hope", -34.36, 18.47, 110.0),
        ("good hope", -34.36, 18.47, 110.0),
        ("taiwan strait", 24.00, 119.50, 150.0),
        ("lombok", -8.75, 115.72, 45.0),
        ("sunda", -6.00, 105.75, 50.0),
        ("magellan", -52.50, -70.00, 25.0),
        ("danish straits", 55.65, 11.00, 130.0),
        ("danish", 55.65, 11.00, 130.0),
        ("oresund", 55.70, 12.70, 100.0),
        ("torres", -10.50, 142.20, 35.0),
        ("luzon", 20.50, 121.50, 80.0),
        ("korea strait", 34.40, 129.00, 120.0),
        ("dardanelles", 40.20, 26.40, 115.0),
        ("kerch", 45.32, 36.60, 45.0),
        ("bering", 65.70, -168.90, 15.0),
        ("makassar", -1.50, 118.50, 55.0),
        ("mozambique", -18.50, 40.50, 45.0),
        ("yucatan", 21.50, -85.80, 60.0),
        ("florida", 24.20, -81.50, 90.0),
    ];
    for &(needle, lat, lon, baseline) in table {
        if low.contains(needle) {
            return Some((lat, lon, baseline));
        }
    }
    None
}

fn web_mercator_to_wgs84(x: f64, y: f64) -> Option<(f64, f64)> {
    const MAX_EXTENT: f64 = 20_037_508.34;
    if !x.is_finite() || !y.is_finite() || x.abs() > MAX_EXTENT || y.abs() > MAX_EXTENT {
        return None;
    }
    let lon = (x / MAX_EXTENT) * 180.0;
    let lat = ((y / MAX_EXTENT) * std::f64::consts::PI)
        .exp()
        .atan()
        .to_degrees()
        * 2.0
        - 90.0;
    valid_lat_lon(lat, lon).then_some((lat, lon))
}

fn extract_feature_coords(geom: Option<&Value>) -> Option<(f64, f64)> {
    let g = geom?;
    let x = g.get("x").and_then(value_as_f64)?;
    let y = g.get("y").and_then(value_as_f64)?;
    if valid_lat_lon(y, x) {
        Some((y, x))
    } else {
        web_mercator_to_wgs84(x, y)
    }
}

/// Parse IMF PortWatch ArcGIS FeatureServer JSON (`features[].attributes`), keeping the latest
/// observation date per chokepoint and preserving the ~1-week reporting lag date in `obs_date`.
pub fn parse_imf_portwatch_json(json: &str) -> Vec<MaritimeChokepoint> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    // Map chokepoint key -> (sort_date_str, MaritimeChokepoint, baseline_daily_transits)
    let mut latest: HashMap<String, (String, MaritimeChokepoint, f64)> = HashMap::new();

    for feat in features {
        let Some(attrs) = feat.get("attributes").and_then(|v| v.as_object()) else {
            continue;
        };

        let name = attrs
            .get("portname")
            .or_else(|| attrs.get("name"))
            .or_else(|| attrs.get("chokepoint_name"))
            .or_else(|| attrs.get("chokepoint"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(name) = name else { continue };

        let id = attrs
            .get("chokepoint_id")
            .or_else(|| attrs.get("portid"))
            .or_else(|| attrs.get("id"))
            .and_then(|v| match v {
                Value::String(s) => {
                    let t = s.trim();
                    (!t.is_empty()).then(|| t.to_string())
                }
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .unwrap_or_else(|| name.to_ascii_lowercase().replace(' ', "_"));

        let known = lookup_chokepoint_coords(name);
        let fallback_coords = extract_feature_coords(feat.get("geometry"));
        let (lat_deg, lon_deg, baseline) = match (known, fallback_coords) {
            (Some((lat, lon, base)), _) => (lat, lon, base),
            (None, Some((lat, lon))) => (lat, lon, 0.0),
            (None, None) => continue,
        };

        let obs_date = attrs
            .get("date")
            .or_else(|| attrs.get("Date"))
            .and_then(format_date_from_value)
            .unwrap_or_default();

        let transits_total = attrs.get("n_total").and_then(value_as_u32).unwrap_or(0);
        let transits_tanker = attrs.get("n_tanker").and_then(value_as_u32).unwrap_or(0);
        let transits_cargo = attrs.get("n_cargo").and_then(value_as_u32).unwrap_or(0);
        let capacity_mt = attrs.get("capacity").and_then(value_as_f64).unwrap_or(0.0);

        let key = id.to_ascii_lowercase();
        let should_replace = match latest.get(&key) {
            None => true,
            Some((prev_date, _, _)) => obs_date > *prev_date,
        };
        if should_replace {
            let cp = MaritimeChokepoint {
                id,
                name: name.to_string(),
                lat_deg,
                lon_deg,
                transits_total,
                transits_tanker,
                transits_cargo,
                capacity_mt,
                stress_norm: 0.0,
                obs_date: obs_date.clone(),
                attribution: PORTWATCH_ATTRIBUTION.to_string(),
            };
            latest.insert(key, (obs_date, cp, baseline));
        }
    }

    let max_observed = latest
        .values()
        .map(|(_, cp, _)| cp.transits_total)
        .max()
        .unwrap_or(1)
        .max(1) as f64;

    let mut out: Vec<MaritimeChokepoint> = latest
        .into_values()
        .map(|(_, mut cp, baseline)| {
            let denom = if baseline > 0.0 { baseline } else { max_observed };
            cp.stress_norm = (cp.transits_total as f64 / denom).clamp(0.0, 1.0) as f32;
            cp
        })
        .collect();

    out.sort_by(|a, b| {
        b.transits_total
            .cmp(&a.transits_total)
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

// ============================================================================
// PHASE 4.1 — EMSC SEISMIC GEOJSON & USGS DEDUPLICATION
// ============================================================================

/// Parse EMSC FDSN GeoJSON earthquake feed, prefixing IDs with `"emsc:"`.
pub fn parse_emsc_geojson(json: &str) -> Vec<Earthquake> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for feat in features {
        let Some(props) = feat.get("properties") else {
            continue;
        };
        let Some(mag) = props.get("mag").and_then(value_as_f32) else {
            continue;
        };
        if mag < 1.0 {
            continue;
        }
        let Some(coords) = feat
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(|v| v.as_array())
        else {
            continue;
        };
        if coords.len() < 2 {
            continue;
        }
        let Some(lon_deg) = value_as_f64(&coords[0]) else { continue };
        let Some(lat_deg) = value_as_f64(&coords[1]) else { continue };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let depth_km = coords.get(2).and_then(value_as_f64).unwrap_or(0.0);

        let Some(time_utc) = props.get("time").and_then(parse_timestamp_value) else {
            continue;
        };

        let raw_id = feat
            .get("id")
            .or_else(|| props.get("unid"))
            .or_else(|| props.get("source_id"))
            .and_then(|v| match v {
                Value::String(s) => Some(s.trim().to_string()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{}", time_utc.timestamp_millis()));

        let id = if raw_id.starts_with("emsc:") {
            raw_id.clone()
        } else {
            format!("emsc:{raw_id}")
        };
        let raw_no_prefix = id.strip_prefix("emsc:").unwrap_or(&raw_id);

        let place = props
            .get("place")
            .or_else(|| props.get("flynn_region"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown location")
            .to_string();

        let title = props
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("M{mag:.1} - {place}"));

        let tsunami = props
            .get("tsunami")
            .map(|v| v.as_i64().unwrap_or(0) != 0 || v.as_bool().unwrap_or(false))
            .unwrap_or(false);

        let url = props
            .get("url")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                format!("https://www.emsc-csem.org/Earthquake_information/earthquake.php?id={raw_no_prefix}")
            });

        out.push(Earthquake {
            id,
            title,
            place,
            lat_deg,
            lon_deg,
            depth_km,
            magnitude: mag,
            time_utc,
            tsunami,
            url,
            alert_level: "EMSC".to_string(),
        });
    }

    out.sort_by(|a, b| {
        b.time_utc
            .cmp(&a.time_utc)
            .then_with(|| b.magnitude.partial_cmp(&a.magnitude).unwrap_or(Ordering::Equal))
    });
    out
}

/// Merge EMSC rapid earthquakes into a USGS list, deduplicating events whose origin times are
/// within 20 seconds AND whose epicenters are within 55 km. Duplicates keep the USGS entry and
/// tag its `alert_level` with `EMSC`. Unique EMSC events are appended, sorted newest-first
/// (tie-broken by magnitude), and capped at 260 entries.
pub fn merge_emsc_into_usgs(usgs: &mut Vec<Earthquake>, emsc: Vec<Earthquake>) {
    for ev in emsc {
        let mut matched_idx = None;
        for (idx, existing) in usgs.iter().enumerate() {
            let dt_secs = existing
                .time_utc
                .signed_duration_since(ev.time_utc)
                .num_seconds()
                .abs();
            if dt_secs <= 20
                && haversine_km(existing.lat_deg, existing.lon_deg, ev.lat_deg, ev.lon_deg) < 55.0
            {
                matched_idx = Some(idx);
                break;
            }
        }
        if let Some(idx) = matched_idx {
            let target = &mut usgs[idx];
            if !target.alert_level.contains("EMSC") {
                if target.alert_level.trim().is_empty() {
                    target.alert_level = "USGS+EMSC".to_string();
                } else {
                    target.alert_level = format!("{}+EMSC", target.alert_level.trim());
                }
            }
        } else {
            usgs.push(ev);
        }
    }

    usgs.sort_by(|a, b| {
        b.time_utc
            .cmp(&a.time_utc)
            .then_with(|| b.magnitude.partial_cmp(&a.magnitude).unwrap_or(Ordering::Equal))
    });
    usgs.truncate(EARTHQUAKE_MAX_COUNT);
}

// ============================================================================
// PHASE 4.2 — SMITHSONIAN GVP / USGS WEEKLY VOLCANO REPORT RSS
// ============================================================================

fn parse_georss_point(raw: &str) -> Option<(f64, f64)> {
    let mut parts = raw.split_whitespace();
    let lat = parts.next()?.parse::<f64>().ok()?;
    let lon = parts.next()?.parse::<f64>().ok()?;
    valid_lat_lon(lat, lon).then_some((lat, lon))
}

/// Parse Smithsonian GVP / USGS Weekly Volcanic Activity Report RSS XML into `GlobalEvent`
/// records with `category: DisasterKind::Volcano`, ID prefix `"gvp:"`, and preliminary citation.
pub fn parse_smithsonian_volcano_rss(xml: &str, now: DateTime<Utc>) -> Vec<GlobalEvent> {
    let mut out = Vec::new();
    for item in extract_xml_blocks(xml, "item") {
        let coords = extract_xml_tag(item, "georss:point")
            .map(clean_xml_text)
            .and_then(|s| parse_georss_point(&s))
            .or_else(|| {
                let lat = extract_xml_tag(item, "geo:lat")?.trim().parse::<f64>().ok()?;
                let lon = extract_xml_tag(item, "geo:long")
                    .or_else(|| extract_xml_tag(item, "geo:lon"))?
                    .trim()
                    .parse::<f64>()
                    .ok()?;
                valid_lat_lon(lat, lon).then_some((lat, lon))
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let title = extract_xml_tag(item, "title")
            .map(clean_xml_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Volcanic Activity".to_string());
        let summary = extract_xml_tag(item, "description")
            .map(clean_xml_text)
            .map(|s| truncate_chars(&s, 360))
            .unwrap_or_default();
        let url = extract_xml_tag(item, "link")
            .map(clean_xml_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "https://volcano.si.edu/reports_weekly.cfm".to_string());
        let guid = extract_xml_tag(item, "guid")
            .map(clean_xml_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{}_{lat_deg:.2}_{lon_deg:.2}", title.to_ascii_lowercase().replace(' ', "_")));
        let id = if guid.starts_with("gvp:") {
            guid
        } else {
            format!("gvp:{guid}")
        };

        let time_utc = extract_xml_tag(item, "pubDate")
            .or_else(|| extract_xml_tag(item, "dc:date"))
            .and_then(|s| parse_datetime_utc(&clean_xml_text(s)))
            .unwrap_or(now);

        let low = format!("{title} {summary}").to_ascii_lowercase();
        let severity = if low.contains("new activity") {
            "NEW ACTIVITY"
        } else if low.contains("continuing") || low.contains("ongoing") {
            "CONTINUING"
        } else if low.contains("eruption") || low.contains("ash") || low.contains("lava") {
            "ERUPTION"
        } else {
            "WEEKLY REPORT"
        }
        .to_string();

        out.push(GlobalEvent {
            id,
            title,
            category: DisasterKind::Volcano,
            lat_deg,
            lon_deg,
            severity,
            time_utc,
            source: GVP_ATTRIBUTION.to_string(),
            summary,
            url,
            verified: false,
        });
    }
    out
}

// ============================================================================
// PHASE 4.3 — SENSOR.COMMUNITY SPATIAL-BINNED QC AIR QUALITY
// ============================================================================

struct AqBin {
    lat_sum: f64,
    lon_sum: f64,
    pm25_values: Vec<f32>,
    country_counts: HashMap<String, usize>,
}

fn median_f32(values: &mut [f32]) -> f32 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let n = values.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        values[n / 2]
    } else {
        0.5 * (values[n / 2 - 1] + values[n / 2])
    }
}

/// Parse Sensor.Community `data.1h.json` readings, apply PM2.5 QC bounds (`0.1 <= pm25 <= 500.0`,
/// finite, non-stale, and physically consistent against P1/PM10 when present), bin into 0.5° grid
/// cells using median PM2.5, and return up to 320 highest-coverage global cells with ODbL attribution.
pub fn parse_sensor_community_binned(json: &str, now: DateTime<Utc>) -> Vec<AirQualityStation> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.as_array() else {
        return Vec::new();
    };

    let mut bins: HashMap<(i32, i32), AqBin> = HashMap::new();

    for item in items {
        let Some(obj) = item.as_object() else { continue };
        // Reject explicitly stale readings (> 6h old) if a parseable timestamp is supplied.
        if let Some(ts) = obj.get("timestamp").and_then(parse_timestamp_value) {
            let age = now.signed_duration_since(ts).num_seconds();
            if age > SENSOR_COMMUNITY_MAX_AGE_SECS || age < -3600 {
                continue;
            }
        }

        let Some(loc) = obj.get("location").and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(lat_deg) = loc.get("latitude").and_then(value_as_f64) else {
            continue;
        };
        let Some(lon_deg) = loc.get("longitude").and_then(value_as_f64) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) || lat_deg.abs() > 85.0 {
            continue;
        }

        let Some(sdv) = obj.get("sensordatavalues").and_then(|v| v.as_array()) else {
            continue;
        };

        let mut p2_pm25: Option<f32> = None;
        let mut p1_pm10: Option<f32> = None;
        for entry in sdv {
            let Some(vtype) = entry.get("value_type").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(val) = entry.get("value").and_then(value_as_f32) else {
                continue;
            };
            match vtype.trim() {
                "P2" => p2_pm25 = Some(val),
                "P1" => p1_pm10 = Some(val),
                _ => {}
            }
        }

        let Some(pm25) = p2_pm25 else {
            continue;
        };
        if !pm25.is_finite() || !(0.1..=500.0).contains(&pm25) {
            continue;
        }
        // Reject physically impossible SDS011 glitches where PM2.5 wildly exceeds PM10.
        if let Some(pm10) = p1_pm10 {
            if pm10.is_finite() && pm10 > 0.0 && pm25 > pm10 * 1.25 + 1.0 {
                continue;
            }
        }

        let country = loc
            .get("country")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_uppercase();

        let lat_bin = (lat_deg * 2.0).floor() as i32;
        let lon_bin = (lon_deg * 2.0).floor() as i32;
        let bin = bins.entry((lat_bin, lon_bin)).or_insert_with(|| AqBin {
            lat_sum: 0.0,
            lon_sum: 0.0,
            pm25_values: Vec::new(),
            country_counts: HashMap::new(),
        });
        bin.lat_sum += lat_deg;
        bin.lon_sum += lon_deg;
        bin.pm25_values.push(pm25);
        if !country.is_empty() {
            *bin.country_counts.entry(country).or_insert(0) += 1;
        }
    }

    let mut ranked: Vec<(usize, AirQualityStation)> = bins
        .into_iter()
        .map(|((lat_bin, lon_bin), mut bin)| {
            let count = bin.pm25_values.len();
            let mean_lat = bin.lat_sum / count as f64;
            let mean_lon = bin.lon_sum / count as f64;
            let pm25 = median_f32(&mut bin.pm25_values);
            let country = bin
                .country_counts
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                .map(|(c, _)| c)
                .unwrap_or_default();
            let station = AirQualityStation {
                id: format!("sc_{lat_bin}_{lon_bin}"),
                name: format!(
                    "SC {mean_lat:.1},{mean_lon:.1} (n={count}) · {SENSOR_COMMUNITY_ATTRIBUTION}"
                ),
                country,
                lat_deg: mean_lat,
                lon_deg: mean_lon,
                pm25,
            };
            (count, station)
        })
        .collect();

    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    ranked.truncate(SENSOR_COMMUNITY_MAX_CELLS);
    ranked.into_iter().map(|(_, s)| s).collect()
}

// ============================================================================
// PHASE 4.4 — OPEN-METEO GLOFAS MAJOR RIVER BASIN FLOOD GAUGES
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiverFloodGauge {
    pub id: String,
    pub river_name: String,
    pub basin: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub discharge_m3s: f64,
    pub baseline_m3s: f64,
    pub ratio: f32,
    pub severity_norm: f32,
    pub obs_date: String,
    pub attribution: String,
}

/// 32 curated global river discharge monitoring points:
/// `(river_name, basin, lat_deg, lon_deg, mean_baseline_m3s)`.
pub const MAJOR_RIVER_BASINS: &[(&str, &str, f64, f64, f64)] = &[
    ("Amazon", "Amazon Basin", -1.94, -55.52, 175_000.0),
    ("Congo", "Congo Basin", -4.32, 15.32, 41_000.0),
    ("Yangtze", "Yangtze Basin", 30.82, 111.00, 30_000.0),
    ("Brahmaputra", "GBM Basin", 25.18, 89.66, 20_000.0),
    ("Ganges", "GBM Basin", 24.07, 89.03, 12_000.0),
    ("Mississippi", "Mississippi Basin", 32.31, -90.90, 16_800.0),
    ("Nile", "Nile Basin", 30.18, 31.14, 2_830.0),
    ("Mekong", "Mekong Basin", 11.56, 104.93, 15_000.0),
    ("Danube", "Danube Basin", 44.82, 20.46, 6_500.0),
    ("Rhine", "Rhine Basin", 51.84, 6.12, 2_200.0),
    ("Thames", "Thames Basin", 51.41, -0.31, 65.0),
    ("Seine", "Seine Basin", 48.86, 2.35, 500.0),
    ("Po", "Po Basin", 44.91, 11.61, 1_540.0),
    ("Elbe", "Elbe Basin", 53.54, 9.99, 860.0),
    ("Volga", "Volga Basin", 48.71, 44.51, 8_060.0),
    ("Yellow River", "Yellow River Basin", 34.91, 113.62, 2_570.0),
    ("Indus", "Indus Basin", 25.40, 68.36, 5_530.0),
    ("Niger", "Niger Basin", 7.80, 6.74, 5_590.0),
    ("Zambezi", "Zambezi Basin", -16.52, 28.76, 3_400.0),
    ("Parana", "La Plata Basin", -31.73, -60.52, 17_300.0),
    ("Orinoco", "Orinoco Basin", 8.15, -63.55, 37_000.0),
    ("Columbia", "Columbia Basin", 45.64, -121.18, 7_500.0),
    ("Colorado", "Colorado Basin", 32.73, -114.62, 620.0),
    ("St Lawrence", "Great Lakes / St Lawrence", 45.50, -73.55, 10_100.0),
    ("Murray-Darling", "Murray-Darling Basin", -34.11, 142.16, 450.0),
    ("Tigris", "Tigris-Euphrates Basin", 33.31, 44.36, 1_010.0),
    ("Euphrates", "Tigris-Euphrates Basin", 31.04, 46.26, 820.0),
    ("Amur", "Amur Basin", 48.48, 135.07, 10_900.0),
    ("Lena", "Lena Basin", 62.03, 129.74, 16_800.0),
    ("Mackenzie", "Mackenzie Basin", 67.45, -133.74, 9_910.0),
    ("Yukon", "Yukon Basin", 62.78, -164.48, 6_430.0),
    ("Severn", "Severn Basin", 52.19, -2.22, 107.0),
];

/// Build the Open-Meteo GloFAS multi-coordinate batch URL matching `MAJOR_RIVER_BASINS` order.
pub fn open_meteo_flood_batch_url() -> String {
    let lats = MAJOR_RIVER_BASINS
        .iter()
        .map(|b| format!("{:.2}", b.2))
        .collect::<Vec<_>>()
        .join(",");
    let lons = MAJOR_RIVER_BASINS
        .iter()
        .map(|b| format!("{:.2}", b.3))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "https://flood-api.open-meteo.com/v1/flood?latitude={lats}&longitude={lons}&daily=river_discharge&past_days=1&forecast_days=1"
    )
}

/// Parse an Open-Meteo GloFAS Flood API batch JSON array (or single object) response aligned
/// with `MAJOR_RIVER_BASINS`, computing `ratio = discharge / baseline` and normalized flood severity.
pub fn parse_open_meteo_flood_batch(json: &str) -> Vec<RiverFloodGauge> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };

    let entries: Vec<&Value> = match &root {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![&root],
        _ => return Vec::new(),
    };

    let mut out = Vec::with_capacity(entries.len().min(MAJOR_RIVER_BASINS.len()));
    for (idx, item) in entries.into_iter().enumerate() {
        let Some(&(river_name, basin, lat_deg, lon_deg, baseline_m3s)) = MAJOR_RIVER_BASINS.get(idx) else {
            break;
        };
        let Some(daily) = item.get("daily").and_then(|v| v.as_object()) else {
            continue;
        };
        let times = daily.get("time").and_then(|v| v.as_array());
        let discharges = daily
            .get("river_discharge")
            .or_else(|| daily.get("river_discharge_mean"))
            .and_then(|v| v.as_array());
        let Some(discharges) = discharges else {
            continue;
        };

        // Pick latest finite non-null discharge observation.
        let mut latest: Option<(usize, f64)> = None;
        for (i, v) in discharges.iter().enumerate().rev() {
            if let Some(d) = value_as_f64(v).filter(|&d| d >= 0.0) {
                latest = Some((i, d));
                break;
            }
        }
        let Some((obs_idx, discharge_m3s)) = latest else {
            continue;
        };

        let obs_date = times
            .and_then(|t| t.get(obs_idx))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        let safe_baseline = baseline_m3s.max(1.0);
        let ratio = (discharge_m3s / safe_baseline) as f32;
        // Normal flow (<= 1.0x) => 0.0; severe flood (>= 3.5x mean baseline) => 1.0.
        let severity_norm = ((ratio - 1.0) / 2.5).clamp(0.0, 1.0);
        let slug = river_name.to_ascii_lowercase().replace(' ', "_");

        out.push(RiverFloodGauge {
            id: format!("glofas:{slug}"),
            river_name: river_name.to_string(),
            basin: basin.to_string(),
            lat_deg,
            lon_deg,
            discharge_m3s,
            baseline_m3s,
            ratio,
            severity_norm,
            obs_date,
            attribution: OPEN_METEO_FLOOD_ATTRIBUTION.to_string(),
        });
    }

    out
}

// ============================================================================
// UNIT TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed_now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-20T20:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn parses_sondehub_map_and_array_with_staleness_and_cap() {
        let now = fixed_now();

        let map_json = r#"{
            "U4520111": {
                "lat": 51.5, "lon": -0.1, "alt": 24500.0,
                "vel_v": 5.2, "vel_h": 18.4, "heading": 92.0,
                "temp": -54.3, "humidity": 12.5, "pressure": 28.1,
                "type": "RS41", "frequency": 403.7,
                "datetime": "2026-12-20T19:45:00Z"
            },
            "STALE01": {
                "lat": 48.0, "lon": 2.0, "alt": 12000.0,
                "datetime": "2026-12-20T10:00:00Z"
            },
            "BADCOORD": {
                "lat": 95.0, "lon": 10.0, "alt": 1000.0,
                "datetime": "2026-12-20T19:50:00Z"
            },
            "BURST01": {
                "lat": 52.1, "lon": 4.3, "alt": 19000.0,
                "vel_v": -11.8, "vel_h": 22.0, "heading": -10.0,
                "type": "M20", "frequency": "404.5",
                "datetime": "2026-12-20T19:55:00Z"
            }
        }"#;

        let balloons = parse_sondehub_json(map_json, now);
        assert_eq!(balloons.len(), 2);
        // Sorted newest first
        assert_eq!(balloons[0].serial, "BURST01");
        assert!(balloons[0].burst_detected);
        assert!((balloons[0].heading_deg - 350.0).abs() < 0.01);
        assert_eq!(balloons[0].freq_mhz, Some(404.5));
        assert_eq!(balloons[1].serial, "U4520111");
        assert!(!balloons[1].burst_detected);
        assert_eq!(balloons[1].sonde_type, "RS41");
        assert_eq!(balloons[1].temp_c, Some(-54.3));
        assert_eq!(balloons[1].attribution, SONDEHUB_ATTRIBUTION);

        // Array format + 400 cap
        let arr_items: Vec<String> = (0..450)
            .map(|i| {
                let sec = (i % 60) as u32;
                let min = (i / 60) as u32;
                format!(
                    r#"{{"serial":"S{i:04}","lat":40.0,"lon":-75.0,"alt":10000,"datetime":"2026-12-20T19:{min:02}:{sec:02}Z"}}"#
                )
            })
            .collect();
        let arr_json = format!("[{}]", arr_items.join(","));
        let capped = parse_sondehub_json(&arr_json, now);
        assert_eq!(capped.len(), 400);
        assert_eq!(capped[0].serial, "S0449");
    }

    #[test]
    fn parses_faa_nas_xml_and_airport_table() {
        let now = fixed_now();
        for code in ["ATL", "ORD", "JFK", "LAX", "SEA", "HNL", "SJU", "ANC", "TEB", "BDL"] {
            assert!(lookup_us_airport_coords(code).is_some(), "missing {code}");
        }
        assert!(lookup_us_airport_coords("jfk").is_some());
        assert!(lookup_us_airport_coords("ZZZ").is_none());

        let xml = r#"
        <AIRPORT_STATUS_INFORMATION>
          <Update_Time>Sun Dec 20 19:50:00 2026 GMT</Update_Time>
          <Delay_type>
            <Name>Ground Stop Programs</Name>
            <Ground_Stop_List>
              <Program>
                <ARPT>EWR</ARPT>
                <Reason>thunderstorms</Reason>
                <End_Time>9:00 pm EST</End_Time>
              </Program>
            </Ground_Stop_List>
          </Delay_type>
          <Delay_type>
            <Name>Ground Delay Programs</Name>
            <Ground_Delay_List>
              <Ground_Delay>
                <ARPT>SFO</ARPT>
                <Reason>low ceilings</Reason>
                <Avg>1 hour and 15 minutes</Avg>
                <Max>2 hours and 30 minutes</Max>
              </Ground_Delay>
            </Ground_Delay_List>
          </Delay_type>
          <Delay_type>
            <Name>Arrival/Departure Delay Info</Name>
            <Arrival_Departure_Delay_List>
              <Delay>
                <ARPT>ORD</ARPT>
                <Reason>snow / ice</Reason>
                <Arrival_Departure Type="Arrival">
                  <Min>30 minutes</Min>
                  <Max>50 minutes</Max>
                </Arrival_Departure>
              </Delay>
              <Delay>
                <ARPT>XXX</ARPT>
                <Reason>unknown airport should be skipped</Reason>
              </Delay>
            </Arrival_Departure_Delay_List>
          </Delay_type>
          <Delay_type>
            <Name>Airport Closures</Name>
            <Airport_Closure_List>
              <Airport>
                <ARPT>BUF</ARPT>
                <Reason>!BUF 12/011 BUF AD AP CLSD</Reason>
              </Airport>
            </Airport_Closure_List>
          </Delay_type>
        </AIRPORT_STATUS_INFORMATION>"#;

        let delays = parse_faa_nas_xml(xml, now);
        assert_eq!(delays.len(), 4);

        let ewr = delays.iter().find(|d| d.iata == "EWR").unwrap();
        assert_eq!(ewr.program_type, "GROUND STOP");
        assert!(ewr.is_ground_stop);
        assert_eq!(ewr.reason, "thunderstorms");
        assert_eq!(ewr.attribution, FAA_NAS_ATTRIBUTION);

        let sfo = delays.iter().find(|d| d.iata == "SFO").unwrap();
        assert_eq!(sfo.program_type, "GROUND DELAY");
        assert!(!sfo.is_ground_stop);
        assert_eq!(sfo.avg_delay_mins, Some(75));
        assert_eq!(sfo.max_delay_mins, Some(150));

        let ord = delays.iter().find(|d| d.iata == "ORD").unwrap();
        assert_eq!(ord.program_type, "ARRIVAL/DEPARTURE DELAY");
        assert_eq!(ord.avg_delay_mins, Some(40));
        assert_eq!(ord.max_delay_mins, Some(50));

        let buf = delays.iter().find(|d| d.iata == "BUF").unwrap();
        assert_eq!(buf.program_type, "CLOSURE");
        assert!(!buf.is_ground_stop);
    }

    #[test]
    fn parses_ioc_station_list_filters_inactive_and_thins_globally() {
        let now = fixed_now();
        let basic = r#"[
            {"Code":"newl","Location":"Newlyn","country":"GBR","Lat":"50.10","Lon":"-5.54","status":"operational","delay":5,"last_level":2.14},
            {"Code":"dead","Location":"Old Pier","country":"GBR","Lat":50.2,"Lon":-5.1,"status":"inactive","delay":10},
            {"Code":"stale","Location":"Silent","country":"USA","Lat":37.8,"Lon":-122.4,"status":"operational","delay":20000},
            {"Code":"bad","Location":"Invalid","country":"XX","Lat":120.0,"Lon":0.0,"status":"operational","delay":1}
        ]"#;
        let gauges = parse_ioc_station_list(basic, now);
        assert_eq!(gauges.len(), 1);
        assert_eq!(gauges[0].code, "newl");
        assert_eq!(gauges[0].last_level_m, Some(2.14));
        assert_eq!(gauges[0].attribution, IOC_ATTRIBUTION);

        // Dense synthetic world dataset must thin down to <= 260 while keeping broad spread.
        let mut many = Vec::new();
        for i in 0..420 {
            let lat = -60.0 + ((i * 7) % 120) as f64;
            let lon = -180.0 + ((i * 19) % 360) as f64;
            many.push(format!(
                r#"{{"Code":"st{i:03}","Location":"Port {i}","country":"XX","Lat":{lat:.2},"Lon":{lon:.2},"status":"operational","delay":{}}}"#,
                i % 30
            ));
        }
        let thinned = parse_ioc_station_list(&format!("[{}]", many.join(",")), now);
        assert_eq!(thinned.len(), 260);
        let min_lon = thinned.iter().map(|g| g.lon_deg).fold(f64::INFINITY, f64::min);
        let max_lon = thinned.iter().map(|g| g.lon_deg).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_lon - min_lon > 300.0);
    }

    #[test]
    fn parses_imf_portwatch_keeps_latest_lagged_date_and_maps_coords() {
        let json = r#"{
            "features": [
                {
                    "attributes": {
                        "chokepoint_id": "chokepoint1",
                        "portname": "Suez Canal",
                        "date": 1765497600000,
                        "n_total": 45, "n_tanker": 12, "n_cargo": 28, "capacity": 2850000
                    }
                },
                {
                    "attributes": {
                        "chokepoint_id": "chokepoint1",
                        "portname": "Suez Canal",
                        "date": 1765584000000,
                        "n_total": 63, "n_tanker": 18, "n_cargo": 39, "capacity": 4100000
                    }
                },
                {
                    "attributes": {
                        "portid": "chokepoint_custom",
                        "portname": "Custom Strait",
                        "date": "2026-12-12",
                        "n_total": 20, "n_tanker": 5, "n_cargo": 12, "capacity": 900000
                    },
                    "geometry": { "x": 103.8, "y": 1.25 }
                }
            ]
        }"#;

        let cps = parse_imf_portwatch_json(json);
        assert_eq!(cps.len(), 2);
        let suez = cps.iter().find(|c| c.name == "Suez Canal").unwrap();
        assert_eq!(suez.transits_total, 63);
        assert_eq!(suez.transits_tanker, 18);
        assert_eq!(suez.obs_date, "2025-12-13");
        assert!((suez.lat_deg - 30.45).abs() < 0.01);
        assert!((suez.stress_norm - (63.0 / 70.0)).abs() < 0.01);
        assert_eq!(suez.attribution, PORTWATCH_ATTRIBUTION);

        let custom = cps.iter().find(|c| c.name == "Custom Strait").unwrap();
        assert!((custom.lat_deg - 1.25).abs() < 0.001);
        assert!((custom.lon_deg - 103.8).abs() < 0.001);
        assert_eq!(custom.obs_date, "2026-12-12");
    }

    #[test]
    fn parses_emsc_and_deduplicates_against_usgs() {
        let emsc_json = r#"{
            "features": [
                {
                    "id": "20261220_0001",
                    "geometry": { "type": "Point", "coordinates": [25.12, 35.42, 18.0] },
                    "properties": {
                        "mag": 4.9,
                        "flynn_region": "CRETE, GREECE",
                        "time": "2026-12-20T19:30:10.0Z"
                    }
                },
                {
                    "id": "20261220_0002",
                    "geometry": { "type": "Point", "coordinates": [140.5, 36.2, 42.0] },
                    "properties": {
                        "mag": 5.1,
                        "place": "Near East Coast of Honshu",
                        "time": "2026-12-20T19:50:00Z"
                    }
                }
            ]
        }"#;

        let emsc = parse_emsc_geojson(emsc_json);
        assert_eq!(emsc.len(), 2);
        assert!(emsc.iter().all(|e| e.id.starts_with("emsc:")));

        // Duplicate of Crete quake (10s apart, < 10km apart) already in USGS.
        let mut usgs = vec![Earthquake {
            id: "us7000abcd".to_string(),
            title: "M4.8 - Crete".to_string(),
            place: "Crete, Greece".to_string(),
            lat_deg: 35.40,
            lon_deg: 25.10,
            depth_km: 15.0,
            magnitude: 4.8,
            time_utc: DateTime::parse_from_rfc3339("2026-12-20T19:30:00Z")
                .unwrap()
                .with_timezone(&Utc),
            tsunami: false,
            url: "https://earthquake.usgs.gov/".to_string(),
            alert_level: "green".to_string(),
        }];

        merge_emsc_into_usgs(&mut usgs, emsc);
        assert_eq!(usgs.len(), 2);
        // Newest first (Honshu unique EMSC event at 19:50)
        assert_eq!(usgs[0].id, "emsc:20261220_0002");
        assert_eq!(usgs[1].id, "us7000abcd");
        assert_eq!(usgs[1].alert_level, "green+EMSC");
    }

    #[test]
    fn parses_smithsonian_volcano_rss() {
        let now = fixed_now();
        let xml = r#"
        <rss version="2.0" xmlns:georss="http://www.georss.org/georss" xmlns:geo="http://www.w3.org/2003/01/geo/wgs84_pos#">
          <channel>
            <item>
              <title><![CDATA[Etna (Italy) - New Activity]]></title>
              <link>https://volcano.si.edu/volcano.cfm?vn=211060</link>
              <guid>gvp-etna-20261220</guid>
              <pubDate>Wed, 16 Dec 2026 12:00:00 +0000</pubDate>
              <description><![CDATA[<p>Strombolian explosions and ash plume.</p>]]></description>
              <georss:point>37.748 14.999</georss:point>
            </item>
            <item>
              <title>Kilauea (United States)</title>
              <description>Continuing lava effusion inside caldera.</description>
              <geo:lat>19.421</geo:lat>
              <geo:long>-155.287</geo:long>
            </item>
          </channel>
        </rss>"#;

        let events = parse_smithsonian_volcano_rss(xml, now);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].category, DisasterKind::Volcano);
        assert_eq!(events[0].id, "gvp:gvp-etna-20261220");
        assert_eq!(events[0].source, GVP_ATTRIBUTION);
        assert_eq!(events[0].severity, "NEW ACTIVITY");
        assert!(!events[0].verified);
        assert!((events[0].lat_deg - 37.748).abs() < 0.001);
        assert_eq!(events[0].summary, "Strombolian explosions and ash plume.");

        assert_eq!(events[1].severity, "CONTINUING");
        assert!((events[1].lon_deg + 155.287).abs() < 0.001);
    }

    #[test]
    fn parses_and_bins_sensor_community_with_qc() {
        let now = fixed_now();
        let json = r#"[
            {"timestamp":"2026-12-20 19:30:00","location":{"latitude":"52.51","longitude":"13.38","country":"DE"},"sensordatavalues":[{"value_type":"P2","value":"10.0"},{"value_type":"P1","value":"18.0"}]},
            {"timestamp":"2026-12-20 19:35:00","location":{"latitude":"52.52","longitude":"13.41","country":"DE"},"sensordatavalues":[{"value_type":"P2","value":"12.0"},{"value_type":"P1","value":"20.0"}]},
            {"timestamp":"2026-12-20 19:40:00","location":{"latitude":"52.53","longitude":"13.42","country":"DE"},"sensordatavalues":[{"value_type":"P2","value":"40.0"},{"value_type":"P1","value":"55.0"}]},
            {"timestamp":"2026-12-20 19:40:00","location":{"latitude":"52.53","longitude":"13.42","country":"DE"},"sensordatavalues":[{"value_type":"P2","value":"999.9"}]},
            {"timestamp":"2026-12-20 19:40:00","location":{"latitude":"52.53","longitude":"13.42","country":"DE"},"sensordatavalues":[{"value_type":"P2","value":"0.0"}]},
            {"timestamp":"2026-12-20 19:40:00","location":{"latitude":"52.53","longitude":"13.42","country":"DE"},"sensordatavalues":[{"value_type":"P2","value":"80.0"},{"value_type":"P1","value":"10.0"}]},
            {"timestamp":"2026-12-20 19:40:00","location":{"latitude":"48.85","longitude":"2.35","country":"FR"},"sensordatavalues":[{"value_type":"P1","value":"22.0"}]},
            {"timestamp":"2026-12-20 10:00:00","location":{"latitude":"48.85","longitude":"2.35","country":"FR"},"sensordatavalues":[{"value_type":"P2","value":"15.0"}]}
        ]"#;

        let stations = parse_sensor_community_binned(json, now);
        assert_eq!(stations.len(), 1);
        assert_eq!(stations[0].country, "DE");
        // Median of [10.0, 12.0, 40.0] = 12.0 (QC rejected 999.9, 0.0, P2>>P1, P1-only, and stale)
        assert!((stations[0].pm25 - 12.0).abs() < 0.01);
        assert!(stations[0].name.contains("n=3"));
        assert!(stations[0].name.contains(SENSOR_COMMUNITY_ATTRIBUTION));
    }

    #[test]
    fn parses_open_meteo_flood_batch_array_and_single() {
        assert_eq!(MAJOR_RIVER_BASINS.len(), 32);
        let url = open_meteo_flood_batch_url();
        assert!(url.starts_with("https://flood-api.open-meteo.com/v1/flood?"));

        let batch = r#"[
            {
                "daily": {
                    "time": ["2026-12-19", "2026-12-20"],
                    "river_discharge": [175000.0, 262500.0]
                }
            },
            {
                "daily": {
                    "time": ["2026-12-19", "2026-12-20"],
                    "river_discharge": [41000.0, null]
                }
            }
        ]"#;
        let gauges = parse_open_meteo_flood_batch(batch);
        assert_eq!(gauges.len(), 2);
        assert_eq!(gauges[0].river_name, "Amazon");
        assert!((gauges[0].ratio - 1.5).abs() < 0.01);
        assert!((gauges[0].severity_norm - 0.2).abs() < 0.01);
        assert_eq!(gauges[0].obs_date, "2026-12-20");
        assert_eq!(gauges[0].attribution, OPEN_METEO_FLOOD_ATTRIBUTION);

        assert_eq!(gauges[1].river_name, "Congo");
        assert!((gauges[1].ratio - 1.0).abs() < 0.01);
        assert_eq!(gauges[1].severity_norm, 0.0);
        assert_eq!(gauges[1].obs_date, "2026-12-19");

        // Single object fallback
        let single = r#"{"daily":{"time":["2026-12-20"],"river_discharge":[700000.0]}}"#;
        let s_gauges = parse_open_meteo_flood_batch(single);
        assert_eq!(s_gauges.len(), 1);
        assert_eq!(s_gauges[0].severity_norm, 1.0);
    }
}
