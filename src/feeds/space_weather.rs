//! Space weather, deep-space communications & real-time lightning telemetry:
//! 1. NOAA SWPC OVATION Aurora probability grid (360×181 equirectangular byte texture)
//! 2. NOAA SWPC planetary K-index (`Kp`)
//! 3. NASA Deep Space Network live dish status (`dsn.xml`)
//! 4. Blitzortung real-time lightning strikes (UTF-16 LZW decompressor + JSON parser)

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

pub const AURORA_WIDTH: u32 = 360;
pub const AURORA_HEIGHT: u32 = 181;

#[derive(Debug, Clone)]
pub struct AuroraGrid {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    pub observation_time: String,
    pub forecast_time: String,
    pub max_prob: u8,
    pub kp_index: f32,
    pub version: u64,
}

impl AuroraGrid {
    pub fn empty() -> Self {
        Self {
            width: AURORA_WIDTH,
            height: AURORA_HEIGHT,
            data: vec![0u8; (AURORA_WIDTH * AURORA_HEIGHT) as usize],
            observation_time: String::new(),
            forecast_time: String::new(),
            max_prob: 0,
            kp_index: 0.0,
            version: 0,
        }
    }

    /// Sample aurora probability (0..=100) at the given latitude/longitude.
    pub fn sample_prob(&self, lat_deg: f64, lon_deg: f64) -> u8 {
        if self.width == 0 || self.height == 0 || self.data.is_empty() {
            return 0;
        }
        let x = (lon_deg.round() as i64).rem_euclid(self.width as i64) as usize;
        let y = (90.0 - lat_deg.clamp(-90.0, 90.0))
            .round()
            .clamp(0.0, (self.height - 1) as f64) as usize;
        let idx = y * self.width as usize + x;
        let byte = self.data.get(idx).copied().unwrap_or(0);
        (byte as f32 / 2.55).round().clamp(0.0, 100.0) as u8
    }
}

#[derive(Debug, Clone)]
pub struct DsnLink {
    pub dish_name: String,
    pub station_name: String,
    pub station_lat: f64,
    pub station_lon: f64,
    pub spacecraft: String,
    pub azimuth_deg: Option<f64>,
    pub elevation_deg: Option<f64>,
    pub has_uplink: bool,
    pub has_downlink: bool,
    pub down_data_rate_bps: Option<f64>,
    pub up_freq_hz: Option<f64>,
    pub down_freq_hz: Option<f64>,
    pub rtlt_sec: Option<f64>,
    pub activity: String,
}

#[derive(Debug, Clone)]
pub struct LightningStrike {
    pub id: u64,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub received_sec: f32,
    pub obs_utc: DateTime<Utc>,
}

/// Parse NOAA SWPC OVATION Aurora JSON (`ovation_aurora_latest.json`) into a strict
/// 360×181 equirectangular probability grid without normalizing against frame max.
pub fn parse_ovation_aurora(json: &str, prev_version: u64, kp_index: f32) -> Option<AuroraGrid> {
    let root: Value = serde_json::from_str(json).ok()?;
    let coords = root.get("coordinates")?.as_array()?;

    let mut data = vec![0u8; (AURORA_WIDTH * AURORA_HEIGHT) as usize];
    let mut max_prob: u8 = 0;

    for item in coords {
        let Some(arr) = item.as_array() else {
            continue;
        };
        if arr.len() < 3 {
            continue;
        }
        let Some(lon) = arr[0].as_f64() else {
            continue;
        };
        let Some(lat) = arr[1].as_f64() else {
            continue;
        };
        let Some(prob) = arr[2].as_f64() else {
            continue;
        };
        if !lon.is_finite() || !lat.is_finite() || !prob.is_finite() {
            continue;
        }
        // Filter NOAA OVATION's known 1-4% equatorial baseline artifact at lat=0
        if lat.abs() < 25.0 && prob < 12.0 {
            continue;
        }
        let x = (lon.round() as i64).rem_euclid(AURORA_WIDTH as i64) as usize;
        let y = (90 - lat.round() as i64).clamp(0, (AURORA_HEIGHT - 1) as i64) as usize;
        let prob_clamped = prob.clamp(0.0, 100.0);
        let val = (prob_clamped * 2.55).round() as u8;
        data[y * AURORA_WIDTH as usize + x] = val;
        max_prob = max_prob.max(prob_clamped.round() as u8);
    }

    let observation_time = root
        .get("Observation Time")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let forecast_time = root
        .get("Forecast Time")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    Some(AuroraGrid {
        width: AURORA_WIDTH,
        height: AURORA_HEIGHT,
        data,
        observation_time,
        forecast_time,
        max_prob,
        kp_index,
        version: prev_version.wrapping_add(1),
    })
}

/// Extract the latest planetary `Kp` float from NOAA SWPC `noaa-planetary-k-index.json`.
/// Supports both array-of-arrays (with header row) and array-of-objects formats.
pub fn parse_kp_index(json: &str) -> Option<f32> {
    let root: Value = serde_json::from_str(json).ok()?;
    let arr = root.as_array()?;
    if arr.is_empty() {
        return None;
    }

    // Format 1: array of objects `[{"time_tag":..., "Kp": 3.33}, ...]`
    if arr.last()?.is_object() {
        for item in arr.iter().rev() {
            let val = item
                .get("Kp")
                .or_else(|| item.get("kp"))
                .or_else(|| item.get("kp_index"))
                .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
            if let Some(kp) = val {
                if kp.is_finite() {
                    return Some(kp as f32);
                }
            }
        }
        return None;
    }

    // Format 2: header row `[["time_tag","Kp",...], ["2026-...", "3.33", ...]]`
    let kp_col = arr[0]
        .as_array()
        .and_then(|hdr| {
            hdr.iter().position(|c| {
                c.as_str()
                    .map(|s| s.eq_ignore_ascii_case("kp") || s.eq_ignore_ascii_case("kp_index"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(1);

    for row in arr.iter().skip(1).rev() {
        if let Some(cell) = row.as_array().and_then(|r| r.get(kp_col)) {
            let val = cell
                .as_f64()
                .or_else(|| cell.as_str().and_then(|s| s.trim().parse().ok()));
            if let Some(kp) = val {
                if kp.is_finite() {
                    return Some(kp as f32);
                }
            }
        }
    }
    None
}

fn dsn_station_coords(code: &str) -> (&'static str, f64, f64) {
    match code.trim().to_ascii_lowercase().as_str() {
        "gdscc" => ("Goldstone", 35.4267, -116.8900),
        "mdscc" => ("Madrid", 40.4314, -4.2481),
        "cdscc" => ("Canberra", -35.4014, 148.9817),
        _ => ("DSN Station", 0.0, 0.0),
    }
}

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
            s.replace("&amp;", "&")
                .replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' {
                i += 1;
            }
            tag_body[val_start..i].to_string()
        };
        attrs.insert(key, val);
    }
    attrs
}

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

fn parse_opt_f64(attrs: &HashMap<String, String>, key: &str) -> Option<f64> {
    attrs
        .get(key)
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

fn signal_is_active(attrs: &HashMap<String, String>) -> bool {
    if let Some(st) = attrs.get("signaltype") {
        let low = st.trim().to_ascii_lowercase();
        return !low.is_empty() && low != "none" && low != "off";
    }
    if let Some(active) = attrs.get("active") {
        return active.eq_ignore_ascii_case("true") || active == "1";
    }
    true
}

/// Parse NASA Deep Space Network live XML (`https://eyes.nasa.gov/dsn/data/dsn.xml`),
/// skipping idle dishes that have no `<target>`.
pub fn parse_nasa_dsn_xml(xml: &str) -> Vec<DsnLink> {
    let mut out = Vec::new();
    let mut cur_station_name = String::new();
    let mut cur_station_lat = 0.0_f64;
    let mut cur_station_lon = 0.0_f64;
    let mut cur_dish: Option<DsnLink> = None;

    let mut cursor = 0;
    while let Some(rel) = xml[cursor..].find('<') {
        let lt = cursor + rel;
        let Some(gt) = find_tag_end(xml, lt + 1) else {
            break;
        };
        let raw_inner = xml[lt + 1..gt].trim();
        cursor = gt + 1;

        if raw_inner.is_empty() || raw_inner.starts_with('?') || raw_inner.starts_with('!') {
            continue;
        }
        let is_close = raw_inner.starts_with('/');
        let is_self_closing = !is_close && raw_inner.ends_with('/');
        let inner = raw_inner
            .trim_start_matches('/')
            .trim_end_matches('/')
            .trim();
        let name_end = inner
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(inner.len());
        let tag_name = inner[..name_end].to_ascii_lowercase();
        let attr_str = &inner[name_end..];

        if is_close {
            if tag_name == "dish" {
                if let Some(dish) = cur_dish.take() {
                    if !dish.spacecraft.trim().is_empty() {
                        out.push(dish);
                    }
                }
            }
            continue;
        }

        let attrs = parse_xml_attrs(attr_str);
        match tag_name.as_str() {
            "station" => {
                let code = attrs.get("name").map(String::as_str).unwrap_or("");
                let (default_name, lat, lon) = dsn_station_coords(code);
                cur_station_name = attrs
                    .get("friendlyname")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| default_name.to_string());
                cur_station_lat = lat;
                cur_station_lon = lon;
            }
            "dish" => {
                if is_self_closing {
                    continue;
                }
                let dish_name = attrs
                    .get("name")
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                let azimuth_deg = parse_opt_f64(&attrs, "azimuthangle");
                let elevation_deg = parse_opt_f64(&attrs, "elevationangle");
                let activity = attrs
                    .get("activity")
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                cur_dish = Some(DsnLink {
                    dish_name,
                    station_name: cur_station_name.clone(),
                    station_lat: cur_station_lat,
                    station_lon: cur_station_lon,
                    spacecraft: String::new(),
                    azimuth_deg,
                    elevation_deg,
                    has_uplink: false,
                    has_downlink: false,
                    down_data_rate_bps: None,
                    up_freq_hz: None,
                    down_freq_hz: None,
                    rtlt_sec: None,
                    activity,
                });
            }
            "target" => {
                if let Some(dish) = cur_dish.as_mut() {
                    if dish.spacecraft.is_empty() {
                        if let Some(name) = attrs
                            .get("name")
                            .map(|s| s.trim())
                            .filter(|s| !s.is_empty())
                        {
                            dish.spacecraft = name.to_string();
                        }
                    }
                    if dish.rtlt_sec.is_none() {
                        dish.rtlt_sec = parse_opt_f64(&attrs, "rtlt");
                    }
                }
            }
            "upsignal" => {
                if let Some(dish) = cur_dish.as_mut() {
                    if signal_is_active(&attrs) {
                        dish.has_uplink = true;
                        if dish.up_freq_hz.is_none() {
                            dish.up_freq_hz = parse_opt_f64(&attrs, "frequency");
                        }
                    }
                }
            }
            "downsignal" => {
                if let Some(dish) = cur_dish.as_mut() {
                    if signal_is_active(&attrs) {
                        dish.has_downlink = true;
                        if dish.down_data_rate_bps.is_none() {
                            dish.down_data_rate_bps = parse_opt_f64(&attrs, "datarate");
                        }
                        if dish.down_freq_hz.is_none() {
                            dish.down_freq_hz = parse_opt_f64(&attrs, "frequency");
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(dish) = cur_dish.take() {
        if !dish.spacecraft.trim().is_empty() {
            out.push(dish);
        }
    }

    out
}

/// Exact UTF-16 LZW decoder matching Blitzortung's JavaScript `decode(b)` algorithm.
pub fn decompress_blitzortung_lzw(encoded: &str) -> String {
    let input: Vec<u16> = encoded.encode_utf16().collect();
    if input.is_empty() {
        return String::new();
    }

    let mut dict: HashMap<u32, Vec<u16>> = HashMap::new();
    let mut prev = vec![input[0]];
    let mut c = input[0];
    let mut out: Vec<u16> = prev.clone();
    let mut next_code: u32 = 256;

    for &code_unit in &input[1..] {
        let code = code_unit as u32;
        let entry = if code < 256 {
            vec![code_unit]
        } else if let Some(existing) = dict.get(&code) {
            existing.clone()
        } else {
            let mut e = prev.clone();
            e.push(c);
            e
        };
        out.extend_from_slice(&entry);
        if let Some(&first) = entry.first() {
            c = first;
            let mut new_entry = prev;
            new_entry.push(c);
            dict.insert(next_code, new_entry);
            next_code += 1;
        }
        prev = entry;
    }

    String::from_utf16_lossy(&out)
}

/// Parse a decompressed Blitzortung JSON lightning strike message.
pub fn parse_blitzortung_json(json: &str, now_sec: f32) -> Option<LightningStrike> {
    let root: Value = serde_json::from_str(json).ok()?;
    let lat_deg = root.get("lat").and_then(|v| v.as_f64())?;
    let lon_deg = root.get("lon").and_then(|v| v.as_f64())?;
    if !lat_deg.is_finite() || !lon_deg.is_finite() || lat_deg.abs() > 90.0 || lon_deg.abs() > 180.0
    {
        return None;
    }

    let raw_time = root.get("time").and_then(|v| v.as_i64()).unwrap_or(0);
    let obs_utc = if raw_time > 10_000_000_000_000_000 {
        // Nanoseconds since epoch
        let secs = raw_time.div_euclid(1_000_000_000);
        let nanos = raw_time.rem_euclid(1_000_000_000) as u32;
        DateTime::from_timestamp(secs, nanos).unwrap_or_else(Utc::now)
    } else if raw_time > 10_000_000_000_000 {
        // Microseconds since epoch
        let secs = raw_time.div_euclid(1_000_000);
        let nanos = (raw_time.rem_euclid(1_000_000) * 1000) as u32;
        DateTime::from_timestamp(secs, nanos).unwrap_or_else(Utc::now)
    } else if raw_time > 100_000_000_000 {
        // Milliseconds since epoch
        DateTime::from_timestamp_millis(raw_time).unwrap_or_else(Utc::now)
    } else if raw_time > 0 {
        DateTime::from_timestamp(raw_time, 0).unwrap_or_else(Utc::now)
    } else {
        Utc::now()
    };

    let id = if raw_time > 0 {
        raw_time as u64
    } else {
        let la = lat_deg.to_bits();
        let lo = lon_deg.to_bits();
        la ^ lo.rotate_left(17)
    };

    Some(LightningStrike {
        id,
        lat_deg,
        lon_deg,
        received_sec: now_sec,
        obs_utc,
    })
}

pub fn ovation_aurora_url() -> String {
    "https://services.swpc.noaa.gov/json/ovation_aurora_latest.json".to_string()
}

pub fn kp_index_url() -> String {
    "https://services.swpc.noaa.gov/products/noaa-planetary-k-index.json".to_string()
}

pub fn nasa_dsn_url() -> String {
    "https://eyes.nasa.gov/dsn/data/dsn.xml".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compress_blitzortung_lzw(plain: &str) -> String {
        let input: Vec<u16> = plain.encode_utf16().collect();
        if input.is_empty() {
            return String::new();
        }
        let mut dict: HashMap<Vec<u16>, u32> = HashMap::new();
        let mut phrase = vec![input[0]];
        let mut out: Vec<u16> = Vec::new();
        let mut next_code: u32 = 256;

        for &ch in &input[1..] {
            let mut candidate = phrase.clone();
            candidate.push(ch);
            if dict.contains_key(&candidate) {
                phrase = candidate;
            } else {
                let code = if phrase.len() > 1 {
                    dict[&phrase]
                } else {
                    phrase[0] as u32
                };
                out.push(code as u16);
                dict.insert(candidate, next_code);
                next_code += 1;
                phrase = vec![ch];
            }
        }
        let last_code = if phrase.len() > 1 {
            dict[&phrase]
        } else {
            phrase[0] as u32
        };
        out.push(last_code as u16);
        String::from_utf16(&out).unwrap()
    }

    #[test]
    fn ovation_packing_is_strict_and_unnormalized() {
        let json = r#"{
            "Observation Time": "2026-12-19T18:00:00Z",
            "Forecast Time": "2026-12-19T18:30:00Z",
            "coordinates": [
                [0, 90, 50],
                [-10, 70, 20],
                [180, -70, 100]
            ]
        }"#;
        let grid = parse_ovation_aurora(json, 4, 3.3).unwrap();
        assert_eq!(grid.version, 5);
        assert_eq!(grid.width, 360);
        assert_eq!(grid.height, 181);
        assert_eq!(grid.max_prob, 100);
        assert_eq!(grid.sample_prob(90.0, 0.0), 50);
        assert_eq!(grid.sample_prob(70.0, -10.0), 20);
        assert_eq!(grid.sample_prob(-70.0, 180.0), 100);
        assert_eq!(grid.sample_prob(0.0, 0.0), 0);

        // Low-activity frame must NOT be boosted to 100%
        let quiet = r#"{"Observation Time":"","Forecast Time":"","coordinates":[[10,75,10]]}"#;
        let qgrid = parse_ovation_aurora(quiet, 0, 1.0).unwrap();
        assert_eq!(qgrid.max_prob, 10);
        assert_eq!(qgrid.sample_prob(75.0, 10.0), 10);
    }

    #[test]
    fn parses_kp_both_formats() {
        let arr_fmt = r#"[["time_tag","Kp","a_running","station_count"],["2026-12-19 15:00:00.000","4.33","32","8"]]"#;
        assert!((parse_kp_index(arr_fmt).unwrap() - 4.33).abs() < 1e-4);

        let obj_fmt = r#"[{"time_tag":"2026-12-19T15:00:00","Kp":2.67}]"#;
        assert!((parse_kp_index(obj_fmt).unwrap() - 2.67).abs() < 1e-4);
    }

    #[test]
    fn parses_nasa_dsn_xml_skips_idle() {
        let xml = r#"<dsn>
          <station name="gdscc" friendlyName="Goldstone">
            <dish name="DSS14" azimuthAngle="123.4" elevationAngle="45.6" activity="spacecraft telemetry">
              <downSignal signalType="data" dataRate="150000" frequency="8420000000"/>
              <upSignal signalType="carrier" frequency="7170000000"/>
              <target name="VGR1" rtlt="165000"/>
            </dish>
            <dish name="DSS24" azimuthAngle="10.0" elevationAngle="89.0" activity="idle"/>
          </station>
          <station name="cdscc" friendlyName="Canberra">
            <dish name="DSS43" azimuthAngle="200.0" elevationAngle="30.0">
              <downSignal signalType="none"/>
              <target name="JWST" rtlt="10.1"/>
            </dish>
          </station>
        </dsn>"#;
        let links = parse_nasa_dsn_xml(xml);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].dish_name, "DSS14");
        assert_eq!(links[0].spacecraft, "VGR1");
        assert!(links[0].has_uplink && links[0].has_downlink);
        assert_eq!(links[0].down_data_rate_bps, Some(150_000.0));
        assert!((links[0].station_lat - 35.4267).abs() < 1e-4);
        assert_eq!(links[1].dish_name, "DSS43");
        assert!(!links[1].has_downlink);
        assert!((links[1].station_lon - 148.9817).abs() < 1e-4);
    }

    #[test]
    fn blitzortung_lzw_roundtrip_and_json() {
        let sample = r#"{"time":1700000000123456789,"lat":48.1234,"lon":11.5678,"alt":0,"pol":0,"mds":1234,"mcg":5678,"status":0,"region":1,"sig":[]}"#;
        let compressed = compress_blitzortung_lzw(sample);
        let decompressed = decompress_blitzortung_lzw(&compressed);
        assert_eq!(decompressed, sample);

        let strike = parse_blitzortung_json(&decompressed, 42.5).unwrap();
        assert_eq!(strike.id, 1700000000123456789);
        assert!((strike.lat_deg - 48.1234).abs() < 1e-6);
        assert!((strike.lon_deg - 11.5678).abs() < 1e-6);
        assert!((strike.received_sec - 42.5).abs() < 1e-6);
    }
}
