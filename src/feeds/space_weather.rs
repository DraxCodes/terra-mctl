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

#[derive(Debug, Clone, Default)]
pub struct SpaceWeatherSummary {
    pub solar_wind_kms: Option<f32>,
    pub imf_bt_nt: Option<f32>,
    pub imf_bz_nt: Option<f32>,
    pub xray_class: String,
    pub xray_max_class: String,
    pub goes_sat: Option<u32>,
    pub r_scale: u8,
    pub s_scale: u8,
    pub g_scale: u8,
    pub r_text: String,
    pub s_text: String,
    pub g_text: String,
    pub updated_utc: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct SpaceWeatherAlert {
    pub product_id: String,
    pub title: String,
    pub detail: String,
    pub issue_utc: DateTime<Utc>,
    pub severity_rank: u8,
}

#[derive(Debug, Clone)]
pub struct OrbitalLaunch {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub status_abbrev: String,
    pub status_name: String,
    pub net_utc: DateTime<Utc>,
    pub pad_name: String,
    pub location_name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub orbit_abbrev: String,
    pub mission_desc: String,
    pub url: String,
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

pub fn solar_wind_speed_url() -> String {
    "https://services.swpc.noaa.gov/products/summary/solar-wind-speed.json".to_string()
}

pub fn solar_wind_mag_url() -> String {
    "https://services.swpc.noaa.gov/products/summary/solar-wind-mag-field.json".to_string()
}

pub fn xray_flares_url() -> String {
    "https://services.swpc.noaa.gov/json/goes/primary/xray-flares-latest.json".to_string()
}

pub fn noaa_scales_url() -> String {
    "https://services.swpc.noaa.gov/products/noaa-scales.json".to_string()
}

pub fn swpc_alerts_url() -> String {
    "https://services.swpc.noaa.gov/products/alerts.json".to_string()
}

pub fn launches_upcoming_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/space/launches", r.trim_end_matches('/'))
    } else {
        "https://ll.thespacedevs.com/2.2.0/launch/upcoming/?limit=12".to_string()
    }
}

fn parse_flexible_f32(v: &Value) -> Option<f32> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .filter(|x| x.is_finite())
        .map(|x| x as f32)
}

fn parse_flexible_u8(v: &Value) -> Option<u8> {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        .and_then(|n| u8::try_from(n).ok())
}

/// Parse NOAA SWPC `solar-wind-speed.json` (`[{"proton_speed": 408, ...}]` or `{"WindSpeed":"408"}`).
pub fn parse_solar_wind_speed(json: &str) -> Option<f32> {
    let root: Value = serde_json::from_str(json).ok()?;
    let obj = root
        .as_array()
        .and_then(|a| a.last())
        .unwrap_or(&root);
    obj.get("proton_speed")
        .or_else(|| obj.get("WindSpeed"))
        .or_else(|| obj.get("speed"))
        .and_then(parse_flexible_f32)
}

/// Parse NOAA SWPC `solar-wind-mag-field.json` -> `(Bt nT, Bz GSM nT)`.
pub fn parse_solar_wind_mag(json: &str) -> Option<(f32, f32)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let obj = root
        .as_array()
        .and_then(|a| a.last())
        .unwrap_or(&root);
    let bt = obj
        .get("bt")
        .or_else(|| obj.get("Bt"))
        .and_then(parse_flexible_f32)?;
    let bz = obj
        .get("bz_gsm")
        .or_else(|| obj.get("Bz"))
        .and_then(parse_flexible_f32)?;
    Some((bt, bz))
}

/// Parse NOAA SWPC GOES `xray-flares-latest.json` -> `(current_class, max_class, goes_satellite)`.
pub fn parse_xray_flares_latest(json: &str) -> Option<(String, String, Option<u32>)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let obj = root
        .as_array()
        .and_then(|a| a.last())
        .unwrap_or(&root);
    let current = obj
        .get("current_class")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    let max_cls = obj
        .get("max_class")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let sat = obj
        .get("satellite")
        .and_then(|v| v.as_u64())
        .map(|n| n as u32);
    Some((current, max_cls, sat))
}

/// Parse NOAA SWPC `noaa-scales.json` key `"0"` (current observed R / S / G scales).
pub fn parse_noaa_scales(json: &str) -> Option<(u8, String, u8, String, u8, String)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let cur = root.get("0")?;
    let read_scale = |k: &str| -> (u8, String) {
        let entry = cur.get(k);
        let scale = entry
            .and_then(|e| e.get("Scale"))
            .and_then(parse_flexible_u8)
            .unwrap_or(0);
        let text = entry
            .and_then(|e| e.get("Text"))
            .and_then(|v| v.as_str())
            .unwrap_or("none")
            .to_string();
        (scale, text)
    };
    let (r, rt) = read_scale("R");
    let (s, st) = read_scale("S");
    let (g, gt) = read_scale("G");
    Some((r, rt, s, st, g, gt))
}

/// Parse NOAA SWPC `alerts.json`, returning up to 6 recent alerts/warnings/watches.
pub fn parse_swpc_alerts(json: &str) -> Vec<SpaceWeatherAlert> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.as_array() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in items.iter().take(12) {
        let product_id = item
            .get("product_id")
            .and_then(|v| v.as_str())
            .unwrap_or("SWPC")
            .trim()
            .to_string();
        let raw_msg = item
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if raw_msg.trim().is_empty() {
            continue;
        }
        let issue_utc = item
            .get("issue_datetime")
            .and_then(|v| v.as_str())
            .and_then(|s| {
                chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S%.f")
                    .or_else(|_| chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S"))
                    .ok()
                    .map(|dt| dt.and_utc())
            })
            .unwrap_or_else(Utc::now);

        // Extract the primary ALERT/WARNING/WATCH headline line from the SWPC bulletin
        let mut title = String::new();
        let mut detail = String::new();
        for line in raw_msg.lines() {
            let l = line.trim();
            if l.is_empty()
                || l.starts_with("Space Weather Message Code:")
                || l.starts_with("Serial Number:")
                || l.starts_with("Issue Time:")
            {
                continue;
            }
            if title.is_empty() {
                title = l.to_string();
            } else if detail.is_empty() && !l.starts_with("http") {
                detail = l.to_string();
                break;
            }
        }
        if title.is_empty() {
            continue;
        }
        let up = title.to_ascii_uppercase();
        let severity_rank = if up.contains("EXTREME") || up.contains("X-CLASS") || up.contains("G5") || up.contains("G4") {
            92
        } else if up.contains("ALERT:") || up.contains("WARNING:") || up.contains("STORM") {
            76
        } else if up.contains("WATCH:") {
            64
        } else {
            52
        };

        out.push(SpaceWeatherAlert {
            product_id,
            title,
            detail,
            issue_utc,
            severity_rank,
        });
        if out.len() >= 6 {
            break;
        }
    }
    out
}

/// Parse Launch Library 2 `/2.2.0/launch/upcoming/` JSON into georeferenced `OrbitalLaunch` items.
pub fn parse_launch_library_upcoming(json: &str) -> Vec<OrbitalLaunch> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(results) = root.get("results").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(results.len());
    for item in results {
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(pad) = item.get("pad") else {
            continue;
        };
        let lat_deg = pad
            .get("latitude")
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let lon_deg = pad
            .get("longitude")
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let (Some(lat_deg), Some(lon_deg)) = (lat_deg, lon_deg) else {
            continue;
        };
        if !lat_deg.is_finite()
            || !lon_deg.is_finite()
            || lat_deg.abs() > 90.0
            || lon_deg.abs() > 180.0
        {
            continue;
        }
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Orbital Launch")
            .trim()
            .to_string();
        let provider = item
            .get("launch_service_provider")
            .and_then(|p| p.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("Spaceflight")
            .trim()
            .to_string();
        let status_abbrev = item
            .get("status")
            .and_then(|s| s.get("abbrev"))
            .and_then(|v| v.as_str())
            .unwrap_or("TBD")
            .trim()
            .to_string();
        let status_name = item
            .get("status")
            .and_then(|s| s.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or(&status_abbrev)
            .trim()
            .to_string();
        let net_utc = item
            .get("net")
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(Utc::now);
        let pad_name = pad
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Launch Pad")
            .trim()
            .to_string();
        let location_name = pad
            .get("location")
            .and_then(|l| l.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let orbit_abbrev = item
            .get("mission")
            .and_then(|m| m.get("orbit"))
            .and_then(|o| o.get("abbrev"))
            .and_then(|v| v.as_str())
            .unwrap_or("ORBIT")
            .trim()
            .to_string();
        let mission_desc = item
            .get("mission")
            .and_then(|m| m.get("description"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let url = pad
            .get("wiki_url")
            .or_else(|| item.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        out.push(OrbitalLaunch {
            id: id.to_string(),
            name,
            provider,
            status_abbrev,
            status_name,
            net_utc,
            pad_name,
            location_name,
            lat_deg,
            lon_deg,
            orbit_abbrev,
            mission_desc,
            url,
        });
    }
    out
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

    #[test]
    fn parses_swpc_solar_wind_xray_scales_and_launches() {
        assert_eq!(
            parse_solar_wind_speed(r#"[{"proton_speed": 408, "time_tag": "2026-12-19T19:03:00Z"}]"#),
            Some(408.0)
        );
        assert_eq!(
            parse_solar_wind_mag(r#"[{"bt": 7, "bz_gsm": -4.5, "time_tag": "2026-12-19T19:04:00Z"}]"#),
            Some((7.0, -4.5))
        );
        let (cur, max_c, sat) = parse_xray_flares_latest(
            r#"[{"satellite": 18, "current_class": "M1.4", "max_class": "M2.1"}]"#,
        )
        .unwrap();
        assert_eq!(cur, "M1.4");
        assert_eq!(max_c, "M2.1");
        assert_eq!(sat, Some(18));

        let (r, _, s, _, g, gt) = parse_noaa_scales(
            r#"{"0":{"R":{"Scale":"1","Text":"minor"},"S":{"Scale":"0","Text":"none"},"G":{"Scale":"2","Text":"moderate"}}}"#,
        )
        .unwrap();
        assert_eq!((r, s, g), (1, 0, 2));
        assert_eq!(gt, "moderate");

        let alerts = parse_swpc_alerts(
            r#"[{"product_id":"A20F","issue_datetime":"2026-12-19 14:57:31.720","message":"Space Weather Message Code: WATA20\r\nSerial Number: 1145\r\nIssue Time: 2026 Dec 19 1457 UTC\r\n\r\nWATCH: Geomagnetic Storm Category G2 Predicted\r\nHighest Storm Level Predicted: G2"}]"#,
        );
        assert_eq!(alerts.len(), 1);
        assert!(alerts[0].title.contains("G2"));

        let ll = r#"{"results":[{"id":"l1","name":"Falcon 9 | Starlink","net":"2026-12-20T12:00:00Z","status":{"abbrev":"Go","name":"Go for Launch"},"launch_service_provider":{"name":"SpaceX"},"pad":{"name":"SLC-40","latitude":"28.5619","longitude":"-80.5774","location":{"name":"Cape Canaveral, FL"}},"mission":{"orbit":{"abbrev":"LEO"},"description":"Broadband payload"}}]}"#;
        let launches = parse_launch_library_upcoming(ll);
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0].provider, "SpaceX");
        assert_eq!(launches[0].orbit_abbrev, "LEO");
        assert!((launches[0].lat_deg - 28.5619).abs() < 1e-4);
    }
}
