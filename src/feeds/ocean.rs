//! Real-time ocean & maritime telemetry parsers:
//! 1. NOAA NDBC meteorological & DART tsunami buoys (`latest_obs.txt` + `activestations.xml`)
//! 2. Argovis global autonomous Argo profiling floats (`compression=minimal`)
//! 3. IOOS National Glider DAC active underwater gliders (ERDDAP JSON)
//! 4. Open Waters public AIS WebSocket stream (`wss://ais.openwaters.io/v1/stream`)

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use serde_json::Value;

use crate::feeds::ships::Ship;

#[derive(Debug, Clone)]
pub struct OceanBuoy {
    pub id: String,
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub is_dart: bool,
    pub wave_height_m: Option<f32>,
    pub wave_period_s: Option<f32>,
    pub wind_speed_mps: Option<f32>,
    pub wind_dir_deg: Option<f32>,
    pub water_temp_c: Option<f32>,
    pub air_temp_c: Option<f32>,
    pub pressure_hpa: Option<f32>,
    pub obs_utc: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct ArgoFloat {
    pub id: String,
    pub wmo_id: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub timestamp_utc: Option<DateTime<Utc>>,
    pub surface_temp_c: Option<f32>,
    pub deep_temp_c: Option<f32>,
    pub max_pressure_dbar: Option<f32>,
    pub surface_salinity: Option<f32>,
    pub cycle_number: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct OceanGlider {
    pub id: String,
    pub title: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub updated_utc: Option<DateTime<Utc>>,
}

fn valid_lat_lon(lat: f64, lon: f64) -> bool {
    lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0
}

fn parse_ndbc_f32(token: Option<&str>) -> Option<f32> {
    let s = token?.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("MM") {
        return None;
    }
    let val = s.parse::<f32>().ok()?;
    val.is_finite().then_some(val)
}

fn parse_ndbc_timestamp(cols: &[&str]) -> Option<DateTime<Utc>> {
    let year: i32 = cols.get(3)?.parse().ok()?;
    let month: u32 = cols.get(4)?.parse().ok()?;
    let day: u32 = cols.get(5)?.parse().ok()?;
    let hour: u32 = cols.get(6)?.parse().ok()?;
    let min: u32 = cols.get(7)?.parse().ok()?;
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let dt = date.and_hms_opt(hour, min, 0)?;
    Some(dt.and_utc())
}

/// Parse NOAA NDBC `latest_obs.txt` whitespace-delimited observation rows.
/// Columns: `STN LAT LON YYYY MM DD hh mm WDIR WSPD GST WVHT DPD APD MWD PRES PTDY ATMP WTMP ...`
pub fn parse_ndbc_latest_obs(text: &str) -> Vec<OceanBuoy> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 8 {
            continue;
        }
        let id = cols[0].to_string();
        let Ok(lat_deg) = cols[1].parse::<f64>() else {
            continue;
        };
        let Ok(lon_deg) = cols[2].parse::<f64>() else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let obs_utc = parse_ndbc_timestamp(&cols);
        let wind_dir_deg = parse_ndbc_f32(cols.get(8).copied());
        let wind_speed_mps = parse_ndbc_f32(cols.get(9).copied());
        let wave_height_m = parse_ndbc_f32(cols.get(11).copied());
        let wave_period_s = parse_ndbc_f32(cols.get(12).copied());
        let pressure_hpa = parse_ndbc_f32(cols.get(15).copied());
        let air_temp_c = parse_ndbc_f32(cols.get(17).copied());
        let water_temp_c = parse_ndbc_f32(cols.get(18).copied());

        out.push(OceanBuoy {
            name: id.clone(),
            id,
            lat_deg,
            lon_deg,
            is_dart: false,
            wave_height_m,
            wave_period_s,
            wind_speed_mps,
            wind_dir_deg,
            water_temp_c,
            air_temp_c,
            pressure_hpa,
            obs_utc,
        });
    }
    out
}

fn decode_xml_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// Extract the attribute map of an XML opening / self-closing tag body (without `<tag` and `>`).
fn parse_xml_attrs(tag_body: &str) -> HashMap<String, String> {
    let mut attrs = HashMap::new();
    let bytes = tag_body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if i == key_start {
            break;
        }
        let key = tag_body[key_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        let val = if quote == b'"' || quote == b'\'' {
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let s = &tag_body[val_start..i];
            if i < bytes.len() {
                i += 1;
            }
            decode_xml_entities(s)
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' {
                i += 1;
            }
            decode_xml_entities(&tag_body[val_start..i])
        };
        attrs.insert(key, val);
    }
    attrs
}

/// Find the end index (exclusive of `>`) of a tag starting after its tag name, respecting quotes.
fn find_tag_end(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = start;
    let mut in_quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == q {
                in_quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            in_quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Lightweight pure-Rust parser for NOAA NDBC `activestations.xml`.
pub fn parse_ndbc_activestations_xml(xml: &str) -> Vec<OceanBuoy> {
    let mut out = Vec::new();
    let needle = "<station";
    let mut cursor = 0;

    while let Some(rel) = xml[cursor..].find(needle) {
        let tag_start = cursor + rel + needle.len();
        // Ensure we matched `<station` followed by whitespace, `/`, or `>`.
        match xml.as_bytes().get(tag_start).copied() {
            Some(b) if b.is_ascii_whitespace() || b == b'/' || b == b'>' => {}
            _ => {
                cursor = tag_start;
                continue;
            }
        }
        let Some(tag_end) = find_tag_end(xml, tag_start) else {
            break;
        };
        let body = &xml[tag_start..tag_end];
        cursor = tag_end + 1;

        let attrs = parse_xml_attrs(body);
        let Some(id) = attrs.get("id").map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(lat_deg) = attrs.get("lat").and_then(|s| s.trim().parse::<f64>().ok()) else {
            continue;
        };
        let Some(lon_deg) = attrs.get("lon").and_then(|s| s.trim().parse::<f64>().ok()) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let name = attrs
            .get("name")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| id.to_string());
        let is_dart = attrs
            .get("dart")
            .map(|v| {
                let lv = v.trim().to_ascii_lowercase();
                lv == "y" || lv == "yes" || lv == "true" || lv == "1"
            })
            .unwrap_or(false)
            || attrs
                .get("type")
                .map(|v| v.trim().eq_ignore_ascii_case("dart"))
                .unwrap_or(false);

        out.push(OceanBuoy {
            id: id.to_string(),
            name,
            lat_deg,
            lon_deg,
            is_dart,
            wave_height_m: None,
            wave_period_s: None,
            wind_speed_mps: None,
            wind_dir_deg: None,
            water_temp_c: None,
            air_temp_c: None,
            pressure_hpa: None,
            obs_utc: None,
        });
    }

    out
}

/// Merge human-readable names and `is_dart` flags from `activestations.xml` onto live
/// observation rows, while retaining all active DART tsunami stations even when absent from
/// `latest_obs.txt`.
pub fn merge_buoys(mut obs: Vec<OceanBuoy>, stations: Vec<OceanBuoy>) -> Vec<OceanBuoy> {
    let mut station_map: HashMap<String, OceanBuoy> = HashMap::with_capacity(stations.len());
    for st in stations {
        station_map.insert(st.id.to_ascii_uppercase(), st);
    }

    let mut seen: HashSet<String> = HashSet::with_capacity(obs.len());
    for buoy in &mut obs {
        let key = buoy.id.to_ascii_uppercase();
        if let Some(st) = station_map.get(&key) {
            if !st.name.trim().is_empty() {
                buoy.name = st.name.clone();
            }
            buoy.is_dart = buoy.is_dart || st.is_dart;
        }
        seen.insert(key);
    }

    for (key, st) in station_map {
        if st.is_dart && !seen.contains(&key) {
            obs.push(st);
        }
    }

    obs
}

fn parse_iso_utc(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s.trim())
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn split_argo_id(id: &str) -> (String, Option<u32>) {
    if let Some((wmo, cyc)) = id.split_once('_') {
        (wmo.to_string(), cyc.parse::<u32>().ok())
    } else {
        (id.to_string(), None)
    }
}

/// Parse Argovis `compression=minimal` array-of-arrays:
/// `[["5905547_124", lon, lat, iso_time, ...], ...]`
pub fn parse_argovis_minimal(json: &str) -> Vec<ArgoFloat> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(rows) = root
        .as_array()
        .or_else(|| root.get("data").and_then(|v| v.as_array()))
    else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(arr) = row.as_array() else {
            continue;
        };
        if arr.len() < 4 {
            continue;
        }
        let Some(id_str) = arr[0].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(lon_deg) = arr[1].as_f64() else {
            continue;
        };
        let Some(lat_deg) = arr[2].as_f64() else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let timestamp_utc = arr[3].as_str().and_then(parse_iso_utc);
        let (wmo_id, cycle_number) = split_argo_id(id_str);

        out.push(ArgoFloat {
            id: id_str.to_string(),
            wmo_id,
            lat_deg,
            lon_deg,
            timestamp_utc,
            surface_temp_c: None,
            deep_temp_c: None,
            max_pressure_dbar: None,
            surface_salinity: None,
            cycle_number,
        });
    }
    out
}

/// Parse IOOS Glider DAC ERDDAP `table.rows` JSON:
/// `[datasetID, title, minLat, maxLat, minLon, maxLon, maxTime]`
pub fn parse_ioos_gliders_json(json: &str) -> Vec<OceanGlider> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(table) = root.get("table") else {
        return Vec::new();
    };
    let Some(rows) = table.get("rows").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let col_idx = |names: &[&str], fallback: usize| -> usize {
        if let Some(cols) = table.get("columnNames").and_then(|v| v.as_array()) {
            for (i, c) in cols.iter().enumerate() {
                if let Some(s) = c.as_str() {
                    if names.iter().any(|n| n.eq_ignore_ascii_case(s)) {
                        return i;
                    }
                }
            }
        }
        fallback
    };

    let i_id = col_idx(&["datasetID"], 0);
    let i_title = col_idx(&["title"], 1);
    let i_min_lat = col_idx(&["minLatitude", "minLat"], 2);
    let i_max_lat = col_idx(&["maxLatitude", "maxLat"], 3);
    let i_min_lon = col_idx(&["minLongitude", "minLon"], 4);
    let i_max_lon = col_idx(&["maxLongitude", "maxLon"], 5);
    let i_max_time = col_idx(&["maxTime", "time"], 6);

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(arr) = row.as_array() else {
            continue;
        };
        let Some(id) = arr
            .get(i_id)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if id.eq_ignore_ascii_case("allDatasets") {
            continue;
        }
        let Some(min_lat) = arr.get(i_min_lat).and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(max_lat) = arr.get(i_max_lat).and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(min_lon) = arr.get(i_min_lon).and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(max_lon) = arr.get(i_max_lon).and_then(|v| v.as_f64()) else {
            continue;
        };
        let lat_deg = 0.5 * (min_lat + max_lat);
        let lon_deg = 0.5 * (min_lon + max_lon);
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let title = arr
            .get(i_title)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id)
            .to_string();
        let updated_utc = arr
            .get(i_max_time)
            .and_then(|v| v.as_str())
            .and_then(parse_iso_utc);

        out.push(OceanGlider {
            id: id.to_string(),
            title,
            lat_deg,
            lon_deg,
            updated_utc,
        });
    }
    out
}

/// Parse a single `wss://ais.openwaters.io/v1/stream` JSON event message.
pub fn parse_openwaters_ais_message(json: &str) -> Option<Ship> {
    let root: Value = serde_json::from_str(json).ok()?;
    let msg_type = root.get("type").and_then(|v| v.as_str())?;
    if !msg_type.eq_ignore_ascii_case("event") {
        return None;
    }

    let obj = root
        .get("data")
        .or_else(|| root.get("payload"))
        .unwrap_or(&root);

    let mmsi = obj
        .get("mmsi")
        .or_else(|| root.get("mmsi"))
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        })?;
    if mmsi == 0 {
        return None;
    }

    let lat = obj
        .get("lat")
        .or_else(|| root.get("lat"))
        .and_then(|v| v.as_f64())?;
    let lon = obj
        .get("lon")
        .or_else(|| root.get("lon"))
        .and_then(|v| v.as_f64())?;
    if !valid_lat_lon(lat, lon) {
        return None;
    }

    let sog_knots = obj
        .get("sog")
        .or_else(|| root.get("sog"))
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    let cog_deg = obj
        .get("cog")
        .or_else(|| root.get("cog"))
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    let name = obj
        .get("name")
        .or_else(|| root.get("name"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("MMSI {mmsi}"));
    let updated_utc = obj
        .get("timestamp")
        .or_else(|| root.get("timestamp"))
        .and_then(|v| v.as_str())
        .and_then(parse_iso_utc)
        .unwrap_or_else(Utc::now);

    Some(Ship {
        mmsi,
        name,
        callsign: String::new(),
        imo: None,
        destination: String::new(),
        ship_type: 0,
        category: crate::feeds::ships::ShipCategory::Other,
        flag_country: crate::feeds::ships::mmsi_flag_country(mmsi),
        draught_m: None,
        length_m: None,
        beam_m: None,
        lat_deg: lat,
        lon_deg: lon,
        sog_knots,
        cog_deg,
        nav_status: 0,
        updated_utc,
        source: "OPENWATERS-AIS",
    })
}

/// Major global maritime chokepoint bounding boxes (each < 90 deg²) for anonymous OpenWaters rotation.
pub const OPENWATERS_CHOKEPOINTS: &[[f64; 4]] = &[
    [48.0, -5.0, 54.0, 4.0],     // English Channel & Dover Strait (54 deg²)
    [35.0, -7.0, 38.0, 2.0],     // Strait of Gibraltar & W. Med (27 deg²)
    [-1.0, 100.0, 4.0, 106.5],   // Strait of Malacca & Singapore (32 deg²)
    [28.5, 31.5, 32.5, 35.5],    // Suez Canal & Eastern Med (16 deg²)
    [24.5, 53.5, 27.5, 58.0],    // Strait of Hormuz & Persian Gulf (13.5 deg²)
    [7.5, -81.5, 11.5, -77.5],   // Panama Canal & Approaches (16 deg²)
    [36.5, -76.5, 42.0, -69.5],  // US East Coast / NY / Chesapeake (38.5 deg²)
    [32.5, 134.5, 36.5, 141.5],  // Tokyo Bay & Seto Inland Sea (28 deg²)
];

/// Subscription payload for `wss://ais.openwaters.io/v1/stream`.
/// Anonymous connections enforce a 100 deg^2 bbox limit, so we rotate across global maritime
/// chokepoints (or subscribe to the full globe `[-65..75, -180..180]` when `has_key` is true).
pub fn openwaters_subscribe_json_idx(has_key: bool, chokepoint_idx: usize) -> String {
    let bbox = if has_key {
        [[-65.0_f64, -180.0_f64, 75.0_f64, 180.0_f64]]
    } else {
        [OPENWATERS_CHOKEPOINTS[chokepoint_idx % OPENWATERS_CHOKEPOINTS.len()]]
    };
    serde_json::json!({
        "type": "subscribe",
        "bbox": bbox,
    })
    .to_string()
}

pub fn openwaters_subscribe_json(has_key: bool) -> String {
    openwaters_subscribe_json_idx(has_key, 0)
}

pub fn ndbc_obs_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/ocean/ndbc-obs", r.trim_end_matches('/'))
    } else {
        "https://www.ndbc.noaa.gov/data/latest_obs/latest_obs.txt".to_string()
    }
}

pub fn ndbc_stations_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/ocean/ndbc-stations", r.trim_end_matches('/'))
    } else {
        "https://www.ndbc.noaa.gov/activestations.xml".to_string()
    }
}

pub fn argovis_url(now: DateTime<Utc>) -> String {
    let start = (now - chrono::Duration::hours(24)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let end = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    format!(
        "https://argovis-api.colorado.edu/argo?startDate={start}&endDate={end}&compression=minimal"
    )
}

pub fn ioos_gliders_url(now: DateTime<Utc>) -> String {
    let cutoff = (now - chrono::Duration::days(21)).to_rfc3339_opts(SecondsFormat::Secs, true);
    format!(
        "https://gliders.ioos.us/erddap/tabledap/allDatasets.json?datasetID%2Ctitle%2CminLatitude%2CmaxLatitude%2CminLongitude%2CmaxLongitude%2CmaxTime&maxTime%3E={cutoff}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    #[test]
    fn parses_ndbc_obs_and_merges_dart() {
        let obs_txt = "\
#STN       LAT      LON  YYYY MM DD hh mm WDIR WSPD   GST WVHT  DPD APD MWD   PRES  PTDY  ATMP  WTMP  DEWP  VIS   TIDE
#text      deg      deg   yr mo da hr mn degT  m/s   m/s   m   sec sec degT   hPa   hPa  degC  degC  degC  nmi     ft
41001   34.703  -72.242  2026 12 19 18 00  270  9.3  11.5  2.4   9.1  MM  MM 1018.2   MM  19.1  21.4   MM   MM     MM
46042   36.785 -122.396  2026 12 19 17 50   MM   MM    MM   MM    MM  MM  MM     MM   MM    MM    MM   MM   MM     MM
";
        let stations_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<stations created="2026-12-19T18:00:00UTC" count="2">
  <station id="41001" lat="34.703" lon="-72.242" elev="0" name="EAST HATTERAS" owner="NDBC" type="buoy" met="y" dart="n"/>
  <station id="46404" lat="45.855" lon="-128.775" elev="0" name="ASTORIA DART &amp; TSUNAMI" owner="NDBC" type="dart" dart="y"/>
</stations>"#;

        let obs = parse_ndbc_latest_obs(obs_txt);
        assert_eq!(obs.len(), 2);
        assert_eq!(obs[0].id, "41001");
        assert_eq!(obs[0].wave_height_m, Some(2.4));
        assert_eq!(obs[0].wind_speed_mps, Some(9.3));
        assert_eq!(obs[0].water_temp_c, Some(21.4));
        assert_eq!(obs[0].pressure_hpa, Some(1018.2));
        assert_eq!(obs[0].obs_utc.unwrap().year(), 2026);
        assert_eq!(obs[1].wave_height_m, None);
        assert_eq!(obs[1].wind_dir_deg, None);

        let stations = parse_ndbc_activestations_xml(stations_xml);
        assert_eq!(stations.len(), 2);
        assert!(!stations[0].is_dart);
        assert!(stations[1].is_dart);
        assert_eq!(stations[1].name, "ASTORIA DART & TSUNAMI");

        let merged = merge_buoys(obs, stations);
        assert_eq!(merged.len(), 3);
        let b41001 = merged.iter().find(|b| b.id == "41001").unwrap();
        assert_eq!(b41001.name, "EAST HATTERAS");
        assert!(merged.iter().any(|b| b.id == "46404" && b.is_dart));
    }

    #[test]
    fn parses_argovis_minimal_rows() {
        let json = r#"[["5905547_124", -140.25, 12.5, "2026-12-19T05:10:00.000Z"]]"#;
        let floats = parse_argovis_minimal(json);
        assert_eq!(floats.len(), 1);
        assert_eq!(floats[0].wmo_id, "5905547");
        assert_eq!(floats[0].cycle_number, Some(124));
        assert!((floats[0].lon_deg - (-140.25)).abs() < 1e-6);
        assert!((floats[0].lat_deg - 12.5).abs() < 1e-6);
        assert!(floats[0].timestamp_utc.is_some());
    }

    #[test]
    fn parses_ioos_gliders_midpoint() {
        let json = r#"{
            "table": {
                "columnNames": ["datasetID","title","minLatitude","maxLatitude","minLongitude","maxLongitude","maxTime"],
                "rows": [
                    ["allDatasets","All Datasets",-90,90,-180,180,"2026-12-19T12:00:00Z"],
                    ["ru30-20261201","Rutgers RU30",38.0,40.0,-74.0,-72.0,"2026-12-19T10:30:00Z"]
                ]
            }
        }"#;
        let gliders = parse_ioos_gliders_json(json);
        assert_eq!(gliders.len(), 1);
        assert_eq!(gliders[0].id, "ru30-20261201");
        assert!((gliders[0].lat_deg - 39.0).abs() < 1e-6);
        assert!((gliders[0].lon_deg - (-73.0)).abs() < 1e-6);
    }

    #[test]
    fn parses_openwaters_event_and_subscribe_bbox() {
        let msg = r#"{"type":"event","mmsi":235001234,"lat":51.1,"lon":1.4,"sog":14.2,"cog":82.5,"name":"CHANNEL RUNNER"}"#;
        let ship = parse_openwaters_ais_message(msg).unwrap();
        assert_eq!(ship.mmsi, 235001234);
        assert_eq!(ship.source, "OPENWATERS-AIS");
        assert_eq!(ship.name, "CHANNEL RUNNER");
        assert!((ship.sog_knots - 14.2).abs() < 1e-6);

        let anon: Value = serde_json::from_str(&openwaters_subscribe_json(false)).unwrap();
        let b = anon["bbox"][0].as_array().unwrap();
        let area = (b[2].as_f64().unwrap() - b[0].as_f64().unwrap())
            * (b[3].as_f64().unwrap() - b[1].as_f64().unwrap());
        assert!(area <= 100.0);
    }
}
