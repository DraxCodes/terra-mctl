//! Wave 2 frontier space, astrophysics, and deep-Earth telemetry parsers.
//!
//! Pure, defensive, zero-extra-dependency, and fully WASM-safe parsers covering:
//!
//! - **Phase 13 — Debris, Orbital Decay, Shooting Stars, Neutrinos & GRBs**
//!   1. CelesTrak GP JSON orbital decay watchlist (`OrbitalDecayCandidate`, `compute_decay_watchlist_from_gp_json`)
//!   2. Global Meteor Network `traj_summary_*.txt` (`MeteorStreak`, `parse_gmn_meteors_txt`)
//!   3. IceCube Gold/Bronze GCN HTML neutrino alerts (`NeutrinoAlert`, `parse_icecube_neutrinos_html`)
//!   4. IceCube/UW GRBweb `Summary_table.txt` (`GammaRayBurst`, `parse_grbweb_summary_txt`)
//!
//! - **Phase 14 — Geomagnetism, Geothermal Swarms, Cryosphere, Hydrology, Grid & Population**
//!   5. GFZ Potsdam Hp30 geomagnetic index JSON (`Hp30Sample`, `parse_gfz_hp30_json`)
//!   6. USGS Geomagnetism observatories GeoJSON (`GeomagObservatory`, `parse_usgs_geomag_observatories_json`)
//!   7. Icelandic Met Office (Vedur) seismic swarms (`IcelandSwarmQuake`, `parse_vedur_quakes_json`)
//!   8. USNIC Antarctic icebergs tabular CSV (`AntarcticIceberg`, `parse_usnic_icebergs_csv`)
//!   9. UK Environment Agency flood warnings JSON (`UkFloodWarning`, `parse_uk_ea_floods_json`)
//!  10. USGS Water Data OGC API latest continuous gauges (`RiverStreamGauge`, `parse_usgs_water_ogc_json`)
//!  11. France ODRE Eco2mix grid snapshot JSON (`FranceGridSnapshot`, `parse_france_odre_eco2mix_json`)
//!  12. GeoNames `cities15000.txt` TSV + fast spatial exposure sum (`PopulationAnchor`, `parse_geonames_cities_tsv`, `estimate_population_within_km`)

use std::cmp::Ordering;
use std::collections::HashMap;
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::geodesy::haversine_km;

/// Earth standard gravitational parameter GM in km^3/s^2 (WGS-84 / EGM96).
const EARTH_MU_KM3_S2: f64 = 398_600.441_8;
/// WGS-84 equatorial radius in km.
const EARTH_EQUATORIAL_RADIUS_KM: f64 = 6_378.137;
/// Approximate atmospheric reentry interface altitude in km.
const REENTRY_INTERFACE_KM: f64 = 120.0;
/// 1 square nautical mile in square kilometers.
const SQ_NM_TO_SQ_KM: f32 = 3.429_904;

// ============================================================================
// SHARED PARSING HELPERS
// ============================================================================

#[inline]
fn valid_lat_lon(lat: f64, lon: f64) -> bool {
    lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0
}

#[inline]
fn valid_ra_dec(ra: f64, dec: f64) -> bool {
    ra.is_finite() && dec.is_finite() && (0.0..=360.0).contains(&ra) && (-90.0..=90.0).contains(&dec)
}

fn value_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => parse_f64_str(s),
        _ => None,
    }
}

fn value_as_f32(v: &Value) -> Option<f32> {
    value_as_f64(v)
        .map(|x| x as f32)
        .filter(|x| x.is_finite())
}

fn value_as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_i64().filter(|&x| x >= 0).map(|x| x as u64))
            .or_else(|| n.as_f64().filter(|x| x.is_finite() && *x >= 0.0).map(|x| x as u64)),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn value_as_i32(v: &Value) -> Option<i32> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .and_then(|x| i32::try_from(x).ok())
            .or_else(|| n.as_f64().filter(|x| x.is_finite()).map(|x| x as i32)),
        Value::String(s) => s.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn value_as_str(v: &Value) -> Option<String> {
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

fn parse_f64_str(raw: &str) -> Option<f64> {
    let s = raw.trim().replace(',', "");
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "nan" | "inf" | "-inf" | "none" | "null" | "n/a" | "na" | "-" | "--" | "..."
    ) {
        return None;
    }
    s.parse::<f64>().ok().filter(|x| x.is_finite())
}

fn parse_f32_str(raw: &str) -> Option<f32> {
    parse_f64_str(raw)
        .map(|x| x as f32)
        .filter(|x| x.is_finite())
}

fn parse_coord_with_hemi(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let last = s.chars().last()?;
    if matches!(last, 'N' | 'n' | 'S' | 's' | 'E' | 'e' | 'W' | 'w') {
        let num = parse_f64_str(&s[..s.len() - last.len_utf8()])?;
        let signed = match last {
            'S' | 's' | 'W' | 'w' => -num.abs(),
            _ => num.abs(),
        };
        Some(signed)
    } else {
        parse_f64_str(s)
    }
}

fn cmp_f64_asc(a: f64, b: f64) -> Ordering {
    a.total_cmp(&b)
}

fn cmp_f32_asc(a: f32, b: f32) -> Ordering {
    match (a.is_finite(), b.is_finite()) {
        (true, true) => a.total_cmp(&b),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => Ordering::Equal,
    }
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                fields.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    fields.push(cur.trim().to_string());
    fields
}

/// Strip HTML tags and decode common HTML entities into clean single-spaced text.
fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Find all case-insensitive `<tag ...>...</tag>` inner slices without external HTML crates.
fn extract_html_elements<'a>(html: &'a str, tag: &str) -> Vec<&'a str> {
    let lower = html.to_ascii_lowercase();
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut results = Vec::new();
    let mut cursor = 0usize;

    while let Some(rel_start) = lower[cursor..].find(&open_pat) {
        let start = cursor + rel_start;
        let after_name = start + open_pat.len();
        if let Some(next_ch) = lower[after_name..].chars().next() {
            if !next_ch.is_ascii_whitespace() && next_ch != '>' && next_ch != '/' {
                cursor = after_name;
                continue;
            }
        }
        let Some(rel_open_end) = lower[after_name..].find('>') else {
            break;
        };
        let content_start = after_name + rel_open_end + 1;
        let Some(rel_close) = lower[content_start..].find(&close_pat) else {
            break;
        };
        let content_end = content_start + rel_close;
        results.push(&html[content_start..content_end]);
        cursor = content_end + close_pat.len();
    }
    results
}

/// Extract inner text of both `<td>` and `<th>` cells in order inside a `<tr>`.
fn extract_html_row_cells(tr_inner: &str) -> Vec<(bool, String)> {
    let lower = tr_inner.to_ascii_lowercase();
    let mut cells = Vec::new();
    let mut cursor = 0usize;

    while cursor < lower.len() {
        let next_td = lower[cursor..].find("<td");
        let next_th = lower[cursor..].find("<th");
        let (rel_start, is_header, tag_len, close_pat) = match (next_td, next_th) {
            (Some(a), Some(b)) if a <= b => (a, false, 3, "</td>"),
            (Some(_), Some(b)) => (b, true, 3, "</th>"),
            (Some(a), None) => (a, false, 3, "</td>"),
            (None, Some(b)) => (b, true, 3, "</th>"),
            (None, None) => break,
        };
        let start = cursor + rel_start;
        let after_name = start + tag_len;
        if let Some(next_ch) = lower[after_name..].chars().next() {
            if !next_ch.is_ascii_whitespace() && next_ch != '>' && next_ch != '/' {
                cursor = after_name;
                continue;
            }
        }
        let Some(rel_open_end) = lower[after_name..].find('>') else {
            break;
        };
        let content_start = after_name + rel_open_end + 1;
        if let Some(rel_close) = lower[content_start..].find(close_pat) {
            let content_end = content_start + rel_close;
            cells.push((is_header, strip_html_tags(&tr_inner[content_start..content_end])));
            cursor = content_end + close_pat.len();
        } else {
            // Handle unclosed cell gracefully up to end of row or next cell marker
            let tail = &tr_inner[content_start..];
            cells.push((is_header, strip_html_tags(tail)));
            break;
        }
    }
    cells
}

// ============================================================================
// PHASE 13 — ORBITAL DECAY, METEORS (GMN), NEUTRINOS (ICECUBE) & GRBS
// ============================================================================

/// Low-perigee Earth-orbiting object flagged for atmospheric decay monitoring.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrbitalDecayCandidate {
    pub norad_id: u64,
    pub name: String,
    pub perigee_km: f64,
    pub apogee_km: f64,
    pub inclination_deg: f64,
    pub bstar: f64,
    pub mean_motion_dot: f64,
    pub risk_level: String,
    pub est_days_remaining: Option<f32>,
}

/// Computes an orbital decay watchlist from CelesTrak GP/OMM JSON.
///
/// Uses `a = (mu / n^2)^(1/3)` with `mu = 398600.4418 km^3/s^2`,
/// `perigee_km = a * (1 - e) - 6378.137`, and `apogee_km = a * (1 + e) - 6378.137`.
/// Retains objects with `80.0 < perigee_km <= max_perigee_km`, classified as:
/// `"IMMINENT"` (`< 180 km`), `"CRITICAL"` (`< 220 km`), or `"WATCH"` (`>= 220 km`),
/// sorted by lowest perigee first.
pub fn compute_decay_watchlist_from_gp_json(
    json: &str,
    max_perigee_km: f64,
) -> Vec<OrbitalDecayCandidate> {
    if !max_perigee_km.is_finite() || max_perigee_km <= 80.0 {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.as_array() else {
        return Vec::new();
    };

    let mut by_norad: HashMap<u64, OrbitalDecayCandidate> = HashMap::new();
    for item in items {
        let Some(norad_id) = item.get("NORAD_CAT_ID").and_then(value_as_u64) else {
            continue;
        };
        let Some(mean_motion) = item.get("MEAN_MOTION").and_then(value_as_f64) else {
            continue;
        };
        let Some(eccentricity) = item.get("ECCENTRICITY").and_then(value_as_f64) else {
            continue;
        };
        if !mean_motion.is_finite() || mean_motion <= 0.0 || !eccentricity.is_finite() {
            continue;
        }
        if !(0.0..1.0).contains(&eccentricity) {
            continue;
        }

        let n_rad_s = mean_motion * 2.0 * PI / 86_400.0;
        let a_km = (EARTH_MU_KM3_S2 / (n_rad_s * n_rad_s)).cbrt();
        if !a_km.is_finite() || a_km <= 0.0 {
            continue;
        }

        let perigee_km = a_km * (1.0 - eccentricity) - EARTH_EQUATORIAL_RADIUS_KM;
        let apogee_km = a_km * (1.0 + eccentricity) - EARTH_EQUATORIAL_RADIUS_KM;
        if !perigee_km.is_finite() || !apogee_km.is_finite() {
            continue;
        }
        if !(perigee_km > 80.0 && perigee_km <= max_perigee_km) {
            continue;
        }

        let name = item
            .get("OBJECT_NAME")
            .and_then(value_as_str)
            .unwrap_or_else(|| format!("NORAD {norad_id}"));
        let inclination_deg = item
            .get("INCLINATION")
            .and_then(value_as_f64)
            .unwrap_or(0.0);
        let bstar = item.get("BSTAR").and_then(value_as_f64).unwrap_or(0.0);
        let mean_motion_dot = item
            .get("MEAN_MOTION_DOT")
            .and_then(value_as_f64)
            .unwrap_or(0.0);

        let risk_level = if perigee_km < 180.0 {
            "IMMINENT"
        } else if perigee_km < 220.0 {
            "CRITICAL"
        } else {
            "WATCH"
        }
        .to_string();

        // First-order Keplerian decay estimate from CelesTrak MEAN_MOTION_DOT (n_dot / 2 in rev/day^2).
        let est_days_remaining = if perigee_km <= REENTRY_INTERFACE_KM {
            Some(0.0)
        } else if mean_motion_dot > 1e-6 {
            let da_dt_km_day = (2.0 / 3.0) * a_km * (2.0 * mean_motion_dot) / mean_motion;
            if da_dt_km_day.is_finite() && da_dt_km_day > 1e-4 {
                let days = (perigee_km - REENTRY_INTERFACE_KM) / da_dt_km_day;
                if days.is_finite() && (0.0..=3650.0).contains(&days) {
                    Some(days as f32)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let candidate = OrbitalDecayCandidate {
            norad_id,
            name,
            perigee_km,
            apogee_km,
            inclination_deg,
            bstar,
            mean_motion_dot,
            risk_level,
            est_days_remaining,
        };

        match by_norad.get(&norad_id) {
            Some(existing) if existing.perigee_km <= candidate.perigee_km => {}
            _ => {
                by_norad.insert(norad_id, candidate);
            }
        }
    }

    let mut out: Vec<OrbitalDecayCandidate> = by_norad.into_values().collect();
    out.sort_by(|a, b| {
        cmp_f64_asc(a.perigee_km, b.perigee_km).then_with(|| a.norad_id.cmp(&b.norad_id))
    });
    out
}

/// Multi-station triangulated meteor trajectory from the Global Meteor Network.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeteorStreak {
    pub id: String,
    pub utc: String,
    pub shower_code: String,
    pub lat_beg: f64,
    pub lon_beg: f64,
    pub ht_beg_km: f32,
    pub lat_end: f64,
    pub lon_end: f64,
    pub ht_end_km: f32,
    pub v_init_kms: f32,
    pub peak_mag: f32,
    pub mass_kg: f32,
    pub num_stations: u32,
}

#[derive(Default)]
struct GmnColumns {
    id: Option<usize>,
    utc: Option<usize>,
    shower_code: Option<usize>,
    v_init: Option<usize>,
    lat_beg: Option<usize>,
    lon_beg: Option<usize>,
    ht_beg: Option<usize>,
    lat_end: Option<usize>,
    lon_end: Option<usize>,
    ht_end: Option<usize>,
    peak_mag: Option<usize>,
    mass_kg: Option<usize>,
    num_stations: Option<usize>,
}

fn is_uncertainty_col(h: &str) -> bool {
    h.contains("+/-")
        || h.contains("sigma")
        || h.contains(" err")
        || h.ends_with("err")
        || h.starts_with("err")
        || h.contains("_sd")
        || h.contains(" sd")
        || h.contains("std")
}

fn map_gmn_header_columns(headers: &[String]) -> GmnColumns {
    let mut cols = GmnColumns::default();
    for (idx, raw) in headers.iter().enumerate() {
        let h = raw.trim().to_ascii_lowercase();
        let is_err = is_uncertainty_col(&h);

        if cols.id.is_none()
            && (h.contains("unique trajectory") || h == "id" || h == "traj_id" || h.starts_with("unique"))
        {
            cols.id = Some(idx);
        }
        if cols.utc.is_none() && (h.contains("utc") || h == "time_utc") {
            cols.utc = Some(idx);
        }
        if cols.shower_code.is_none()
            && ((h.contains("iau") && h.contains("code"))
                || h.contains("shower")
                || h == "iau_code")
        {
            cols.shower_code = Some(idx);
        }
        if !is_err
            && cols.v_init.is_none()
            && (h.contains("vinit") || h.contains("v_init") || h.contains("v init"))
        {
            cols.v_init = Some(idx);
        }
        if !is_err
            && cols.lat_beg.is_none()
            && (h.contains("latbeg") || h.contains("lat_beg") || h.contains("lat beg"))
        {
            cols.lat_beg = Some(idx);
        }
        if !is_err
            && cols.lon_beg.is_none()
            && (h.contains("lonbeg") || h.contains("lon_beg") || h.contains("lon beg"))
        {
            cols.lon_beg = Some(idx);
        }
        if !is_err
            && cols.ht_beg.is_none()
            && (h.contains("hbeg")
                || h.contains("htbeg")
                || h.contains("ht_beg")
                || h.contains("ht beg")
                || h.contains("h beg")
                || h.contains("h_beg"))
        {
            cols.ht_beg = Some(idx);
        }
        if !is_err
            && cols.lat_end.is_none()
            && (h.contains("latend") || h.contains("lat_end") || h.contains("lat end"))
        {
            cols.lat_end = Some(idx);
        }
        if !is_err
            && cols.lon_end.is_none()
            && (h.contains("lonend") || h.contains("lon_end") || h.contains("lon end"))
        {
            cols.lon_end = Some(idx);
        }
        if !is_err
            && cols.ht_end.is_none()
            && (h.contains("hend")
                || h.contains("htend")
                || h.contains("ht_end")
                || h.contains("ht end")
                || h.contains("h end")
                || h.contains("h_end"))
        {
            cols.ht_end = Some(idx);
        }
        if !is_err
            && cols.peak_mag.is_none()
            && ((h.contains("peak") && h.contains("mag"))
                || h.contains("peakmag")
                || h.contains("peak_mag")
                || h.contains("peak (abs"))
        {
            cols.peak_mag = Some(idx);
        }
        if !is_err && cols.mass_kg.is_none() && h.contains("mass") {
            cols.mass_kg = Some(idx);
        }
        if cols.num_stations.is_none()
            && !h.contains("list")
            && !h.contains("codes")
            && !h.contains("participating")
            && ((h.contains("num") && h.contains("stat"))
                || h.contains("nstat")
                || h.contains("num_stations")
                || h == "stations")
        {
            cols.num_stations = Some(idx);
        }
    }
    cols
}

/// Parses Global Meteor Network semicolon-delimited `traj_summary_*.txt`.
///
/// Inspects `#` comment headers dynamically (including two-line GMN headers) and falls back
/// to standard GMN positional indices if header names are absent. Returns up to `max_items`
/// meteors sorted brightest first (`peak_mag` ascending, most negative first).
pub fn parse_gmn_meteors_txt(txt: &str, max_items: usize) -> Vec<MeteorStreak> {
    if max_items == 0 {
        return Vec::new();
    }

    let comment_semi_lines: Vec<Vec<String>> = txt
        .lines()
        .take_while(|l| l.trim_start().starts_with('#') || l.trim().is_empty())
        .filter(|l| l.contains(';'))
        .map(|l| {
            l.trim_start()
                .trim_start_matches('#')
                .split(';')
                .map(|c| c.trim().to_string())
                .collect()
        })
        .collect();

    let mut cols = GmnColumns::default();
    if !comment_semi_lines.is_empty() {
        // Combine adjacent semicolon comment lines with matching width to support GMN 2-line headers.
        let mut best_headers: Vec<String> = Vec::new();
        for i in 0..comment_semi_lines.len() {
            let line = &comment_semi_lines[i];
            let lower_joined = line.join(" ").to_ascii_lowercase();
            let looks_header = lower_joined.contains("latbeg")
                || lower_joined.contains("lat_beg")
                || lower_joined.contains("vinit")
                || lower_joined.contains("unique")
                || lower_joined.contains("iau");
            if !looks_header {
                continue;
            }
            let combined: Vec<String> = if i + 1 < comment_semi_lines.len()
                && comment_semi_lines[i + 1].len() == line.len()
            {
                line.iter()
                    .zip(comment_semi_lines[i + 1].iter())
                    .map(|(a, b)| format!("{a} {b}").trim().to_string())
                    .collect()
            } else {
                line.clone()
            };
            if combined.len() >= best_headers.len() {
                best_headers = combined;
            }
        }
        if !best_headers.is_empty() {
            cols = map_gmn_header_columns(&best_headers);
        }
    }

    // Standard positional fallbacks for headerless GMN files.
    let id_idx = cols.id.unwrap_or(0);
    let utc_idx = cols.utc.unwrap_or(2);
    let shower_idx = cols.shower_code.unwrap_or(4);
    let v_init_idx = cols.v_init.unwrap_or(58);
    let lat_beg_idx = cols.lat_beg.unwrap_or(62);
    let lon_beg_idx = cols.lon_beg.unwrap_or(64);
    let ht_beg_idx = cols.ht_beg.unwrap_or(66);
    let lat_end_idx = cols.lat_end.unwrap_or(68);
    let lon_end_idx = cols.lon_end.unwrap_or(70);
    let ht_end_idx = cols.ht_end.unwrap_or(72);
    let peak_mag_idx = cols.peak_mag.unwrap_or(79);
    let mass_idx = cols.mass_kg.unwrap_or(82);
    let num_stat_idx = cols.num_stations.unwrap_or(83);

    let mut out = Vec::new();
    for line in txt.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || !trimmed.contains(';') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split(';').map(str::trim).collect();
        let Some(id) = parts.get(id_idx).copied().filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(lat_beg) = parts.get(lat_beg_idx).and_then(|s| parse_f64_str(s)) else {
            continue;
        };
        let Some(lon_beg) = parts.get(lon_beg_idx).and_then(|s| parse_f64_str(s)) else {
            continue;
        };
        let Some(lat_end) = parts.get(lat_end_idx).and_then(|s| parse_f64_str(s)) else {
            continue;
        };
        let Some(lon_end) = parts.get(lon_end_idx).and_then(|s| parse_f64_str(s)) else {
            continue;
        };
        if !valid_lat_lon(lat_beg, lon_beg) || !valid_lat_lon(lat_end, lon_end) {
            continue;
        }

        let utc = parts.get(utc_idx).copied().unwrap_or("").to_string();
        let raw_shower = parts.get(shower_idx).copied().unwrap_or("");
        let shower_code = if raw_shower.is_empty() || raw_shower == "..." || raw_shower == "-1" {
            "SPO".to_string()
        } else {
            raw_shower.to_ascii_uppercase()
        };
        let ht_beg_km = parts
            .get(ht_beg_idx)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let ht_end_km = parts
            .get(ht_end_idx)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let v_init_kms = parts
            .get(v_init_idx)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let peak_mag = parts
            .get(peak_mag_idx)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(99.0);
        let mass_kg = parts
            .get(mass_idx)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let num_stations = parts
            .get(num_stat_idx)
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);

        out.push(MeteorStreak {
            id: id.to_string(),
            utc,
            shower_code,
            lat_beg,
            lon_beg,
            ht_beg_km,
            lat_end,
            lon_end,
            ht_end_km,
            v_init_kms,
            peak_mag,
            mass_kg,
            num_stations,
        });
    }

    out.sort_by(|a, b| cmp_f32_asc(a.peak_mag, b.peak_mag).then_with(|| a.id.cmp(&b.id)));
    out.truncate(max_items);
    out
}

/// IceCube Gold/Bronze high-energy neutrino alert from NASA GCN.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeutrinoAlert {
    pub id: String,
    pub date_utc: String,
    pub tier: String,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub err90_arcmin: f32,
    pub energy_tev: f32,
    pub signalness: f32,
    pub far_per_yr: f32,
}

#[derive(Default)]
struct NeutrinoCols {
    id: Option<usize>,
    date: Option<usize>,
    time: Option<usize>,
    tier: Option<usize>,
    ra: Option<usize>,
    dec: Option<usize>,
    err90: Option<usize>,
    energy: Option<usize>,
    signalness: Option<usize>,
    far: Option<usize>,
}

fn map_neutrino_header(headers: &[String]) -> Option<NeutrinoCols> {
    let mut cols = NeutrinoCols::default();
    for (idx, raw) in headers.iter().enumerate() {
        let h = raw.to_ascii_lowercase();
        if cols.id.is_none() && (h.contains("runnum") || h.contains("event") || h == "id") {
            cols.id = Some(idx);
        } else if cols.date.is_none() && h.contains("date") {
            cols.date = Some(idx);
        } else if cols.time.is_none() && h.contains("time") {
            cols.time = Some(idx);
        } else if cols.tier.is_none() && (h.contains("notice") || h.contains("tier") || h.contains("type")) {
            cols.tier = Some(idx);
        } else if cols.ra.is_none() && (h == "ra" || h.starts_with("ra ") || h.starts_with("ra[") || h.contains("ra (")) {
            cols.ra = Some(idx);
        } else if cols.dec.is_none() && (h == "dec" || h.starts_with("dec ") || h.starts_with("dec[") || h.contains("dec (")) {
            cols.dec = Some(idx);
        } else if cols.err90.is_none() && (h.contains("err90") || h.contains("error90") || h.contains("error 90")) {
            cols.err90 = Some(idx);
        } else if cols.energy.is_none() && h.contains("energy") {
            cols.energy = Some(idx);
        } else if cols.signalness.is_none() && h.contains("signalness") {
            cols.signalness = Some(idx);
        } else if cols.far.is_none() && h.contains("far") {
            cols.far = Some(idx);
        }
    }
    if cols.ra.is_some() && cols.dec.is_some() {
        Some(cols)
    } else {
        None
    }
}

/// Parses `gcn.gsfc.nasa.gov/amon_icecube_gold_bronze_events.html` table rows without
/// external HTML parser crates.
pub fn parse_icecube_neutrinos_html(html: &str, max_items: usize) -> Vec<NeutrinoAlert> {
    if max_items == 0 {
        return Vec::new();
    }

    let mut mapped_cols: Option<NeutrinoCols> = None;
    let mut out = Vec::new();

    for tr_inner in extract_html_elements(html, "tr") {
        let cells_tagged = extract_html_row_cells(tr_inner);
        if cells_tagged.len() < 7 {
            continue;
        }
        let all_headers = cells_tagged.iter().all(|(is_th, _)| *is_th);
        let texts: Vec<String> = cells_tagged.into_iter().map(|(_, s)| s).collect();

        if all_headers || mapped_cols.is_none() {
            if let Some(hdr) = map_neutrino_header(&texts) {
                mapped_cols = Some(hdr);
                continue;
            }
            if all_headers {
                continue;
            }
        }

        let (id_i, date_i, time_i, tier_i, ra_i, dec_i, err90_i, energy_i, sig_i, far_i) =
            if let Some(ref c) = mapped_cols {
                (
                    c.id.unwrap_or(0),
                    c.date.unwrap_or(2),
                    c.time,
                    c.tier.unwrap_or(4),
                    c.ra.unwrap_or(5),
                    c.dec.unwrap_or(6),
                    c.err90.unwrap_or(7),
                    c.energy.unwrap_or(9),
                    c.signalness.unwrap_or(10),
                    c.far.unwrap_or(11),
                )
            } else if texts.len() >= 11 {
                // Standard GCN table: RunNum_EventNum, Rev, Date, Time UT, NoticeType, RA, Dec, Err90, Err50, Energy, Signalness, FAR
                (0, 2, Some(3), 4, 5, 6, 7, 9, 10, 11)
            } else {
                // Compact 9-col table: ID, Date, Tier, RA, Dec, Err90, Energy, Signalness, FAR
                (0, 1, None, 2, 3, 4, 5, 6, 7, 8)
            };

        let Some(ra_deg) = texts.get(ra_i).and_then(|s| parse_f64_str(s)) else {
            continue;
        };
        let Some(dec_deg) = texts.get(dec_i).and_then(|s| parse_f64_str(s)) else {
            continue;
        };
        if !valid_ra_dec(ra_deg, dec_deg) {
            continue;
        }
        let Some(id) = texts.get(id_i).filter(|s| !s.is_empty()).cloned() else {
            continue;
        };

        let date_part = texts.get(date_i).map(String::as_str).unwrap_or("");
        let date_utc = match time_i.and_then(|ti| texts.get(ti)) {
            Some(t) if !t.is_empty() && !date_part.contains(t.as_str()) => format!("{date_part} {t}").trim().to_string(),
            _ => date_part.trim().to_string(),
        };

        let raw_tier = texts.get(tier_i).map(String::as_str).unwrap_or("ALERT");
        let tier_upper = raw_tier.to_ascii_uppercase();
        let tier = if tier_upper.contains("GOLD") {
            "GOLD".to_string()
        } else if tier_upper.contains("BRONZE") {
            "BRONZE".to_string()
        } else {
            tier_upper
        };

        let err90_arcmin = texts
            .get(err90_i)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let energy_tev = texts
            .get(energy_i)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let signalness = texts
            .get(sig_i)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let far_per_yr = texts
            .get(far_i)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);

        out.push(NeutrinoAlert {
            id,
            date_utc,
            tier,
            ra_deg,
            dec_deg,
            err90_arcmin,
            energy_tev,
            signalness,
            far_per_yr,
        });
    }

    out.sort_by(|a, b| b.date_utc.cmp(&a.date_utc).then_with(|| b.id.cmp(&a.id)));
    out.truncate(max_items);
    out
}

/// Gamma-ray burst entry from the IceCube/UW GRBweb catalog summary table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GammaRayBurst {
    pub name: String,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub pos_err_deg: f32,
    pub t90_s: f32,
    pub fluence: f64,
    pub mjd: f64,
}

#[derive(Default)]
struct GrbCols {
    name: Option<usize>,
    ra: Option<usize>,
    dec: Option<usize>,
    pos_err: Option<usize>,
    t90: Option<usize>,
    fluence: Option<usize>,
    mjd: Option<usize>,
}

fn map_grb_header(headers: &[&str]) -> Option<GrbCols> {
    let mut cols = GrbCols::default();
    for (idx, raw) in headers.iter().enumerate() {
        let h = raw.to_ascii_lowercase();
        if cols.name.is_none() && (h == "grb_name" || h == "name" || h == "grb") {
            cols.name = Some(idx);
        } else if cols.ra.is_none() && (h == "ra" || h == "ra_deg") {
            cols.ra = Some(idx);
        } else if cols.dec.is_none() && (h == "dec" || h == "decl" || h == "dec_deg") {
            cols.dec = Some(idx);
        } else if cols.pos_err.is_none()
            && (h == "pos_error" || h == "pos_err" || h == "pos_err_deg" || h == "error")
        {
            cols.pos_err = Some(idx);
        } else if cols.t90.is_none() && (h == "t90" || h == "t90_s") {
            cols.t90 = Some(idx);
        } else if cols.fluence.is_none() && h == "fluence" {
            cols.fluence = Some(idx);
        } else if cols.mjd.is_none() && h == "mjd" {
            cols.mjd = Some(idx);
        }
    }
    if cols.ra.is_some() && cols.dec.is_some() {
        Some(cols)
    } else {
        None
    }
}

/// Parses IceCube/UW `GRBweb Summary_table.txt`, skipping `#` comments and returning
/// the latest `max_items` bursts sorted by `mjd` descending.
pub fn parse_grbweb_summary_txt(txt: &str, max_items: usize) -> Vec<GammaRayBurst> {
    if max_items == 0 {
        return Vec::new();
    }

    let mut mapped_cols: Option<GrbCols> = None;
    let mut out = Vec::new();

    for line in txt.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(comment) = trimmed.strip_prefix('#') {
            let hdr_tokens: Vec<&str> = comment.split_whitespace().collect();
            if let Some(hdr) = map_grb_header(&hdr_tokens) {
                mapped_cols = Some(hdr);
            }
            continue;
        }

        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() < 7 {
            continue;
        }

        let (name_i, ra_i, dec_i, err_i, t90_i, flu_i, mjd_i) = if let Some(ref c) = mapped_cols {
            (
                c.name.unwrap_or(0),
                c.ra.unwrap_or(3),
                c.dec.unwrap_or(4),
                c.pos_err.unwrap_or(5),
                c.t90.unwrap_or(6),
                c.fluence.unwrap_or(9),
                c.mjd.unwrap_or(tokens.len() - 1),
            )
        } else if tokens.len() >= 12 {
            // Standard GRBweb layout: GRB_name GRB_name_Fermi T0 ra decl pos_error T90 T90_err T90_start fluence fluence_err redshift ... mjd
            (0, 3, 4, 5, 6, 9, tokens.len() - 1)
        } else {
            // Compact layout: name ra dec pos_err t90 fluence mjd
            (0, 1, 2, 3, 4, 5, 6)
        };

        let Some(name) = tokens.get(name_i).copied().filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(ra_deg) = tokens.get(ra_i).and_then(|s| parse_f64_str(s)) else {
            continue;
        };
        let Some(dec_deg) = tokens.get(dec_i).and_then(|s| parse_f64_str(s)) else {
            continue;
        };
        let Some(mjd) = tokens.get(mjd_i).and_then(|s| parse_f64_str(s)) else {
            continue;
        };
        if !valid_ra_dec(ra_deg, dec_deg) || !mjd.is_finite() {
            continue;
        }

        let pos_err_deg = tokens
            .get(err_i)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let t90_s = tokens
            .get(t90_i)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let fluence = tokens
            .get(flu_i)
            .and_then(|s| parse_f64_str(s))
            .unwrap_or(0.0);

        out.push(GammaRayBurst {
            name: name.to_string(),
            ra_deg,
            dec_deg,
            pos_err_deg,
            t90_s,
            fluence,
            mjd,
        });
    }

    out.sort_by(|a, b| cmp_f64_asc(b.mjd, a.mjd).then_with(|| a.name.cmp(&b.name)));
    out.truncate(max_items);
    out
}

// ============================================================================
// PHASE 14 — GEOMAG, GEOTHERMAL, CRYOSPHERE, HYDROLOGY, GRID & POPULATION
// ============================================================================

/// 30-minute planetary geomagnetic index sample from GFZ Potsdam.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hp30Sample {
    pub datetime: String,
    pub hp30: f32,
    pub status: String,
}

/// Parses `kp.gfz.de/app/json/?index=Hp30` (`datetime`, `Hp30` or `Kp`, `status` arrays).
pub fn parse_gfz_hp30_json(json: &str) -> Vec<Hp30Sample> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(times) = root.get("datetime").and_then(Value::as_array) else {
        return Vec::new();
    };
    let Some(values) = root
        .get("Hp30")
        .or_else(|| root.get("hp30"))
        .or_else(|| root.get("Kp"))
        .or_else(|| root.get("kp"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let statuses = root.get("status").and_then(Value::as_array);

    let len = times.len().min(values.len());
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let Some(datetime) = value_as_str(&times[i]) else {
            continue;
        };
        let Some(hp30) = value_as_f32(&values[i]) else {
            continue;
        };
        let status = statuses
            .and_then(|arr| arr.get(i))
            .and_then(value_as_str)
            .unwrap_or_default();
        out.push(Hp30Sample {
            datetime,
            hp30,
            status,
        });
    }
    out
}

/// Ground geomagnetic observatory station metadata from USGS.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeomagObservatory {
    pub code: String,
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub agency: String,
}

/// Parses `geomag.usgs.gov/ws/observatories/` GeoJSON FeatureCollection.
pub fn parse_usgs_geomag_observatories_json(json: &str) -> Vec<GeomagObservatory> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(features.len());
    for feat in features {
        let Some(coords) = feat
            .pointer("/geometry/coordinates")
            .and_then(Value::as_array)
            .filter(|c| c.len() >= 2)
        else {
            continue;
        };
        let Some(lon_deg) = value_as_f64(&coords[0]) else {
            continue;
        };
        let Some(lat_deg) = value_as_f64(&coords[1]) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let props = feat.get("properties");
        let code = feat
            .get("id")
            .and_then(value_as_str)
            .or_else(|| props.and_then(|p| p.get("id")).and_then(value_as_str))
            .or_else(|| props.and_then(|p| p.get("code")).and_then(value_as_str))
            .unwrap_or_default();
        if code.is_empty() {
            continue;
        }
        let name = props
            .and_then(|p| p.get("name"))
            .and_then(value_as_str)
            .unwrap_or_else(|| code.clone());
        let agency = props
            .and_then(|p| p.get("agency").or_else(|| p.get("institution")))
            .and_then(value_as_str)
            .unwrap_or_else(|| "USGS".to_string());

        out.push(GeomagObservatory {
            code,
            name,
            lat_deg,
            lon_deg,
            agency,
        });
    }
    out
}

/// Earthquake event from the Icelandic Meteorological Office (Veðurstofa Íslands).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IcelandSwarmQuake {
    pub id: String,
    pub time_utc: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub mag: f32,
    pub depth_km: f32,
    pub region: String,
}

/// Parses `api.vedur.is/quakes/events` (GeoJSON FeatureCollection, wrapped array, or plain array).
pub fn parse_vedur_quakes_json(json: &str) -> Vec<IcelandSwarmQuake> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };

    let items: &[Value] = if let Some(features) = root.get("features").and_then(Value::as_array) {
        features.as_slice()
    } else if let Some(arr) = root.as_array() {
        arr.as_slice()
    } else if let Some(arr) = root
        .get("results")
        .or_else(|| root.get("events"))
        .and_then(Value::as_array)
    {
        arr.as_slice()
    } else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let props = item.get("properties").unwrap_or(item);

        let (lat_deg, lon_deg) = if let Some(coords) = item
            .pointer("/geometry/coordinates")
            .and_then(Value::as_array)
            .filter(|c| c.len() >= 2)
        {
            match (value_as_f64(&coords[1]), value_as_f64(&coords[0])) {
                (Some(lat), Some(lon)) => (lat, lon),
                _ => continue,
            }
        } else {
            let lat = props
                .get("latitude")
                .or_else(|| props.get("lat"))
                .and_then(value_as_f64);
            let lon = props
                .get("longitude")
                .or_else(|| props.get("lon"))
                .or_else(|| props.get("lng"))
                .and_then(value_as_f64);
            match (lat, lon) {
                (Some(lat), Some(lon)) => (lat, lon),
                _ => continue,
            }
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let id = item
            .get("id")
            .and_then(value_as_str)
            .or_else(|| props.get("event_id").and_then(value_as_str))
            .or_else(|| props.get("id").and_then(value_as_str))
            .unwrap_or_else(|| format!("vedur-{idx}"));
        let time_utc = props
            .get("time_utc")
            .or_else(|| props.get("timestamp"))
            .or_else(|| props.get("time"))
            .or_else(|| props.get("origin_time"))
            .and_then(value_as_str)
            .unwrap_or_default();
        let mag = props
            .get("mag")
            .or_else(|| props.get("magnitude"))
            .or_else(|| props.get("size"))
            .and_then(value_as_f32)
            .unwrap_or(0.0);
        let depth_km = props
            .get("depth")
            .or_else(|| props.get("depth_km"))
            .and_then(value_as_f32)
            .or_else(|| {
                item.pointer("/geometry/coordinates/2")
                    .and_then(value_as_f32)
            })
            .unwrap_or(0.0);
        let region = props
            .get("region")
            .or_else(|| props.get("humanReadableLocation"))
            .or_else(|| props.get("location"))
            .or_else(|| props.get("place"))
            .and_then(value_as_str)
            .unwrap_or_else(|| "Iceland".to_string());

        out.push(IcelandSwarmQuake {
            id,
            time_utc,
            lat_deg,
            lon_deg,
            mag,
            depth_km,
            region,
        });
    }

    out.sort_by(|a, b| b.time_utc.cmp(&a.time_utc).then_with(|| b.id.cmp(&a.id)));
    out
}

/// Tracked Antarctic tabular iceberg from the US National Ice Center.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AntarcticIceberg {
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub length_nm: f32,
    pub width_nm: f32,
    pub area_sqkm: f32,
    pub last_update: String,
}

/// Parses `usicecenter.gov/pub/Iceberg_Tabular.csv`, sorted largest area first.
pub fn parse_usnic_icebergs_csv(csv: &str) -> Vec<AntarcticIceberg> {
    let mut name_i = 0usize;
    let mut len_i = 1usize;
    let mut wid_i = 2usize;
    let mut lat_i = 3usize;
    let mut lon_i = 4usize;
    let mut area_i = Some(5usize);
    let mut upd_i = 6usize;
    let mut header_seen = false;

    let mut out = Vec::new();
    for line in csv.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols = parse_csv_line(trimmed);
        if cols.len() < 5 {
            continue;
        }

        if !header_seen {
            let joined = cols.join(" ").to_ascii_lowercase();
            if joined.contains("iceberg") && (joined.contains("lat") || joined.contains("length")) {
                area_i = None;
                for (idx, col) in cols.iter().enumerate() {
                    let h = col.to_ascii_lowercase();
                    if h.contains("iceberg") || h == "name" {
                        name_i = idx;
                    } else if h.contains("length") {
                        len_i = idx;
                    } else if h.contains("width") {
                        wid_i = idx;
                    } else if h.contains("lat") {
                        lat_i = idx;
                    } else if h.contains("lon") {
                        lon_i = idx;
                    } else if h.contains("area") {
                        area_i = Some(idx);
                    } else if h.contains("update") || h.contains("date") {
                        upd_i = idx;
                    }
                }
                header_seen = true;
                continue;
            }
            header_seen = true;
        }

        let Some(name) = cols.get(name_i).filter(|s| !s.is_empty()).cloned() else {
            continue;
        };
        let Some(lat_deg) = cols.get(lat_i).and_then(|s| parse_coord_with_hemi(s)) else {
            continue;
        };
        let Some(lon_deg) = cols.get(lon_i).and_then(|s| parse_coord_with_hemi(s)) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let length_nm = cols
            .get(len_i)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let width_nm = cols
            .get(wid_i)
            .and_then(|s| parse_f32_str(s))
            .unwrap_or(0.0);
        let parsed_area = area_i
            .and_then(|ai| cols.get(ai))
            .and_then(|s| parse_f32_str(s))
            .filter(|&a| a > 0.0);
        let area_sqkm = parsed_area.unwrap_or_else(|| {
            if length_nm > 0.0 && width_nm > 0.0 {
                length_nm * width_nm * SQ_NM_TO_SQ_KM
            } else {
                0.0
            }
        });
        let last_update = cols.get(upd_i).cloned().unwrap_or_default();

        out.push(AntarcticIceberg {
            name,
            lat_deg,
            lon_deg,
            length_nm,
            width_nm,
            area_sqkm,
            last_update,
        });
    }

    out.sort_by(|a, b| cmp_f32_asc(b.area_sqkm, a.area_sqkm).then_with(|| a.name.cmp(&b.name)));
    out
}

/// Active flood warning or alert from the UK Environment Agency.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UkFloodWarning {
    pub id: String,
    pub area: String,
    pub severity_level: i32,
    pub severity: String,
    pub message: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
}

/// Maps UK Environment Agency region/area/county names to approximate geographic centroids.
fn uk_ea_area_centroid(hint: &str) -> (f64, f64) {
    let h = hint.to_ascii_lowercase();
    const REGIONS: &[(&[&str], f64, f64)] = &[
        (&["cumbria", "lancashire", "lake district", "carlisle"], 54.4609, -2.7420),
        (&["north east", "northumberland", "tyne", "wear", "tees", "durham", "newcastle"], 54.9783, -1.6178),
        (&["yorkshire", "leeds", "sheffield", "york", "humber", "doncaster", "calder", "aire", "ouse"], 53.9591, -1.0815),
        (&["greater manchester", "merseyside", "cheshire", "manchester", "liverpool", "mersey"], 53.4808, -2.2426),
        (&["lincolnshire", "northamptonshire", "lincoln", "boston", "welland", "nene"], 53.0500, -0.3500),
        (&["east midlands", "nottingham", "derby", "leicester", "trent"], 52.9548, -1.1581),
        (&["west midlands", "birmingham", "shropshire", "staffordshire", "worcester", "hereford", "severn"], 52.4862, -1.8904),
        (&["east anglia", "norfolk", "suffolk", "cambridge", "essex", "bedford", "norwich", "ipswich"], 52.4000, 0.7000),
        (&["thames", "london", "oxfordshire", "berkshire", "buckinghamshire", "surrey", "reading", "oxford"], 51.5074, -0.1278),
        (&["hertfordshire", "north london", "lea"], 51.8098, -0.2377),
        (&["kent", "sussex", "medway", "brighton", "canterbury", "south east"], 51.1000, 0.4500),
        (&["hampshire", "isle of wight", "southampton", "portsmouth", "winchester"], 51.0632, -1.3080),
        (&["wessex", "dorset", "somerset", "bristol", "bath", "wiltshire", "avon"], 51.1500, -2.6500),
        (&["devon", "cornwall", "exeter", "plymouth", "truro", "isles of scilly", "south west"], 50.6500, -3.9500),
        (&["gloucester", "cotswold", "stroud", "tewkesbury"], 51.8642, -2.2382),
        (&["wales", "cardiff", "swansea", "powys", "gwynedd"], 52.3302, -3.7664),
    ];

    for (keywords, lat, lon) in REGIONS {
        if keywords.iter().any(|kw| h.contains(kw)) {
            return (*lat, *lon);
        }
    }
    // England centroid fallback
    (52.3555, -1.1743)
}

/// Parses `environment.data.gov.uk/flood-monitoring/id/floods`, sorted by `severity_level`
/// ascending (1 = Severe Flood Warning first).
pub fn parse_uk_ea_floods_json(json: &str) -> Vec<UkFloodWarning> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let id = item
            .get("floodAreaID")
            .and_then(value_as_str)
            .or_else(|| item.get("@id").and_then(value_as_str))
            .unwrap_or_else(|| format!("ukea-{idx}"));
        let area = item
            .get("eaAreaName")
            .and_then(value_as_str)
            .or_else(|| item.pointer("/floodArea/riverOrSea").and_then(value_as_str))
            .or_else(|| item.get("description").and_then(value_as_str))
            .unwrap_or_else(|| "England".to_string());
        let severity_level = item
            .get("severityLevel")
            .and_then(value_as_i32)
            .unwrap_or(4);
        let severity = item
            .get("severity")
            .and_then(value_as_str)
            .unwrap_or_else(|| match severity_level {
                1 => "Severe Flood Warning".to_string(),
                2 => "Flood Warning".to_string(),
                3 => "Flood Alert".to_string(),
                _ => "Warning no longer in force".to_string(),
            });
        let message = item
            .get("message")
            .or_else(|| item.get("description"))
            .and_then(value_as_str)
            .unwrap_or_default();

        let explicit_coords = item
            .pointer("/floodArea/lat")
            .and_then(value_as_f64)
            .zip(
                item.pointer("/floodArea/long")
                    .or_else(|| item.pointer("/floodArea/lon"))
                    .and_then(value_as_f64),
            )
            .or_else(|| {
                item.get("lat").and_then(value_as_f64).zip(
                    item.get("long")
                        .or_else(|| item.get("lon"))
                        .and_then(value_as_f64),
                )
            })
            .filter(|&(lat, lon)| valid_lat_lon(lat, lon));

        let (lat_deg, lon_deg) = explicit_coords.unwrap_or_else(|| {
            let mut hint = String::with_capacity(area.len() + 64);
            hint.push_str(&area);
            if let Some(region) = item.get("eaRegionName").and_then(value_as_str) {
                hint.push(' ');
                hint.push_str(&region);
            }
            if let Some(county) = item.pointer("/floodArea/county").and_then(value_as_str) {
                hint.push(' ');
                hint.push_str(&county);
            }
            if let Some(river) = item.pointer("/floodArea/riverOrSea").and_then(value_as_str) {
                hint.push(' ');
                hint.push_str(&river);
            }
            if let Some(desc) = item.get("description").and_then(value_as_str) {
                hint.push(' ');
                hint.push_str(&desc);
            }
            uk_ea_area_centroid(&hint)
        });

        out.push(UkFloodWarning {
            id,
            area,
            severity_level,
            severity,
            message,
            lat_deg,
            lon_deg,
        });
    }

    out.sort_by(|a, b| a.severity_level.cmp(&b.severity_level).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Real-time continuous stream/river gauge observation from the USGS Water Data OGC API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiverStreamGauge {
    pub id: String,
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub value: f64,
    pub unit: String,
    pub observed_utc: String,
}

/// Parses `api.waterdata.usgs.gov/ogcapi/v0/collections/latest-continuous/items` GeoJSON.
pub fn parse_usgs_water_ogc_json(json: &str) -> Vec<RiverStreamGauge> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(features.len());
    for feat in features {
        let Some(coords) = feat
            .pointer("/geometry/coordinates")
            .and_then(Value::as_array)
            .filter(|c| c.len() >= 2)
        else {
            continue;
        };
        let Some(lon_deg) = value_as_f64(&coords[0]) else {
            continue;
        };
        let Some(lat_deg) = value_as_f64(&coords[1]) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let Some(props) = feat.get("properties") else {
            continue;
        };
        let Some(value) = props.get("value").and_then(value_as_f64) else {
            continue;
        };
        let id = props
            .get("monitoring_location_id")
            .and_then(value_as_str)
            .or_else(|| feat.get("id").and_then(value_as_str))
            .or_else(|| props.get("id").and_then(value_as_str))
            .unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let name = props
            .get("monitoring_location_name")
            .or_else(|| props.get("parameter_code"))
            .and_then(value_as_str)
            .unwrap_or_else(|| id.clone());
        let unit = props
            .get("unit_of_measure")
            .or_else(|| props.get("unit"))
            .and_then(value_as_str)
            .unwrap_or_default();
        let observed_utc = props
            .get("time")
            .or_else(|| props.get("datetime"))
            .or_else(|| props.get("observed_utc"))
            .and_then(value_as_str)
            .unwrap_or_default();

        out.push(RiverStreamGauge {
            id,
            name,
            lat_deg,
            lon_deg,
            value,
            unit,
            observed_utc,
        });
    }
    out
}

/// Real-time French electricity generation & carbon intensity snapshot from ODRE Eco2mix.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FranceGridSnapshot {
    pub timestamp: String,
    pub total_mw: f64,
    pub nuclear_mw: f64,
    pub wind_mw: f64,
    pub solar_mw: f64,
    pub hydro_mw: f64,
    pub co2_rate_gkwh: f32,
}

/// Parses `odre.opendatasoft.com` Eco2mix records (both OpenDataSoft v2.1 `results` and v1 `records`).
pub fn parse_france_odre_eco2mix_json(json: &str) -> Option<FranceGridSnapshot> {
    let root = serde_json::from_str::<Value>(json).ok()?;

    let mut candidates: Vec<&Value> = Vec::new();
    if let Some(results) = root.get("results").and_then(Value::as_array) {
        candidates.extend(results.iter());
    } else if let Some(records) = root.get("records").and_then(Value::as_array) {
        for rec in records {
            if let Some(fields) = rec.get("fields") {
                candidates.push(fields);
            } else {
                candidates.push(rec);
            }
        }
    } else if let Some(arr) = root.as_array() {
        candidates.extend(arr.iter());
    } else {
        return None;
    }

    let mut best: Option<FranceGridSnapshot> = None;
    for rec in candidates {
        let total = rec
            .get("consommation")
            .or_else(|| rec.get("total_mw"))
            .and_then(value_as_f64);
        let nuclear = rec
            .get("nucleaire")
            .or_else(|| rec.get("nuclear_mw"))
            .and_then(value_as_f64);
        let wind = rec
            .get("eolien")
            .or_else(|| rec.get("wind_mw"))
            .and_then(value_as_f64);
        let solar = rec
            .get("solaire")
            .or_else(|| rec.get("solar_mw"))
            .and_then(value_as_f64);
        let hydro = rec
            .get("hydraulique")
            .or_else(|| rec.get("hydro_mw"))
            .and_then(value_as_f64);
        if total.is_none() && nuclear.is_none() && wind.is_none() && solar.is_none() && hydro.is_none() {
            continue;
        }
        let timestamp = rec
            .get("date_heure")
            .or_else(|| rec.get("timestamp"))
            .and_then(value_as_str)
            .unwrap_or_default();
        let co2_rate_gkwh = rec
            .get("taux_co2")
            .or_else(|| rec.get("co2_rate_gkwh"))
            .and_then(value_as_f32)
            .unwrap_or(0.0);

        let snap = FranceGridSnapshot {
            timestamp,
            total_mw: total.unwrap_or(0.0),
            nuclear_mw: nuclear.unwrap_or(0.0),
            wind_mw: wind.unwrap_or(0.0),
            solar_mw: solar.unwrap_or(0.0),
            hydro_mw: hydro.unwrap_or(0.0),
            co2_rate_gkwh,
        };

        match &best {
            Some(cur) if cur.timestamp >= snap.timestamp => {}
            _ => best = Some(snap),
        }
    }
    best
}

/// Population anchor city from GeoNames `cities15000.txt` for instant exposure estimates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PopulationAnchor {
    pub name: String,
    pub country: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub population: u64,
}

/// Parses GeoNames `cities15000.txt` TSV lines (`name[1]`, `lat[4]`, `lon[5]`, `country[8]`, `pop[14]`),
/// keeping cities with `population >= min_pop`, sorted by population descending and capped to `max_items`.
pub fn parse_geonames_cities_tsv(tsv: &str, min_pop: u64, max_items: usize) -> Vec<PopulationAnchor> {
    if max_items == 0 {
        return Vec::new();
    }

    let mut out = Vec::new();
    for line in tsv.lines() {
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('\t').collect();
        if cols.len() < 15 {
            continue;
        }
        let name = cols[1].trim();
        if name.is_empty() {
            continue;
        }
        let Some(lat_deg) = parse_f64_str(cols[4]) else {
            continue;
        };
        let Some(lon_deg) = parse_f64_str(cols[5]) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let Some(population) = cols[14].trim().parse::<u64>().ok() else {
            continue;
        };
        if population < min_pop {
            continue;
        }
        let country = cols[8].trim().to_ascii_uppercase();
        out.push(PopulationAnchor {
            name: name.to_string(),
            country,
            lat_deg,
            lon_deg,
            population,
        });
    }

    out.sort_by(|a, b| b.population.cmp(&a.population).then_with(|| a.name.cmp(&b.name)));
    out.truncate(max_items);
    out
}

/// Fast spatial population sum for instant hazard dossier exposure readouts.
pub fn estimate_population_within_km(
    anchors: &[PopulationAnchor],
    lat_deg: f64,
    lon_deg: f64,
    radius_km: f64,
) -> u64 {
    if !valid_lat_lon(lat_deg, lon_deg) || !radius_km.is_finite() || radius_km <= 0.0 {
        return 0;
    }
    // Conservative lower bound (~110.5 km per degree of latitude) so pre-filter never misses a city.
    let dlat_max = radius_km / 110.5;
    let mut total: u64 = 0;
    for anchor in anchors {
        if (anchor.lat_deg - lat_deg).abs() > dlat_max {
            continue;
        }
        if haversine_km(lat_deg, lon_deg, anchor.lat_deg, anchor.lon_deg) <= radius_km {
            total = total.saturating_add(anchor.population);
        }
    }
    total
}

// ============================================================================
// UNIT TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn mean_motion_for_circular_alt_km(alt_km: f64) -> f64 {
        let a_km = EARTH_EQUATORIAL_RADIUS_KM + alt_km;
        let n_rad_s = (EARTH_MU_KM3_S2 / (a_km * a_km * a_km)).sqrt();
        n_rad_s * 86_400.0 / (2.0 * PI)
    }

    #[test]
    fn orbital_decay_classifies_sorts_and_filters() {
        let n160 = mean_motion_for_circular_alt_km(160.0);
        let n200 = mean_motion_for_circular_alt_km(200.0);
        let n250 = mean_motion_for_circular_alt_km(250.0);
        let n420 = mean_motion_for_circular_alt_km(420.0);
        let n70 = mean_motion_for_circular_alt_km(70.0);

        let json = format!(
            r#"[
                {{"NORAD_CAT_ID": 1003, "OBJECT_NAME": "WATCH-SAT", "MEAN_MOTION": {n250}, "ECCENTRICITY": 0.0, "INCLINATION": 51.6, "BSTAR": 0.0004, "MEAN_MOTION_DOT": 0.005}},
                {{"NORAD_CAT_ID": 1004, "OBJECT_NAME": "ISS-SAFE", "MEAN_MOTION": {n420}, "ECCENTRICITY": 0.0, "INCLINATION": 51.6, "BSTAR": 0.0001, "MEAN_MOTION_DOT": 0.0001}},
                {{"NORAD_CAT_ID": 1001, "OBJECT_NAME": "IMMINENT-RB", "MEAN_MOTION": {n160}, "ECCENTRICITY": 0.0, "INCLINATION": 97.4, "BSTAR": 0.02, "MEAN_MOTION_DOT": 0.05}},
                {{"NORAD_CAT_ID": 1002, "OBJECT_NAME": "CRITICAL-DEB", "MEAN_MOTION": {n200}, "ECCENTRICITY": 0.0, "INCLINATION": 82.0, "BSTAR": 0.008, "MEAN_MOTION_DOT": 0.01}},
                {{"NORAD_CAT_ID": 1005, "OBJECT_NAME": "ALREADY-DOWN", "MEAN_MOTION": {n70}, "ECCENTRICITY": 0.0, "INCLINATION": 40.0, "BSTAR": 0.1, "MEAN_MOTION_DOT": 1.0}},
                {{"NORAD_CAT_ID": 1006, "OBJECT_NAME": "HYPERBOLIC", "MEAN_MOTION": 15.0, "ECCENTRICITY": 1.2, "INCLINATION": 20.0, "BSTAR": 0.0, "MEAN_MOTION_DOT": 0.0}}
            ]"#
        );

        let res = compute_decay_watchlist_from_gp_json(&json, 280.0);
        assert_eq!(res.len(), 3);
        assert_eq!(res[0].norad_id, 1001);
        assert_eq!(res[0].risk_level, "IMMINENT");
        assert!((res[0].perigee_km - 160.0).abs() < 0.01);
        assert!(res[0].est_days_remaining.is_some());
        assert_eq!(res[1].norad_id, 1002);
        assert_eq!(res[1].risk_level, "CRITICAL");
        assert_eq!(res[2].norad_id, 1003);
        assert_eq!(res[2].risk_level, "WATCH");
    }

    #[test]
    fn gmn_meteors_dynamic_two_line_header_and_brightness_sort() {
        let txt = "\
# Summary generated by GMN
# Unique trajectory; Beginning; Beginning; IAU; IAU; Vinit; LatBeg (+N); LonBeg (+E); Hbeg; LatEnd (+N); LonEnd (+E); Hend; Peak; Mass; Num
# ; (JD); (UTC Time); (No); (code); (km/s); (deg); (deg); (km); (deg); (deg); (km); (abs mag); (kg); (stat)
20240812_010000; 2460534.54; 2024-08-12 01:00:00; 7; PER; 58.2; 45.10; 10.20; 110.5; 44.80; 10.50; 82.1; -2.4; 0.0012; 4
20240812_011500; 2460534.55; 2024-08-12 01:15:00; -1; ...; 22.1; 48.00; 12.00; 95.0; 47.90; 12.10; 72.0; -6.8; 0.0850; 7
20240812_013000; 2460534.56; 2024-08-12 01:30:00; 13; SDA; 41.0; 999.0; 12.00; 100.0; 40.0; 12.10; 75.0; -9.0; 0.5000; 5
20240812_014500; 2460534.57; 2024-08-12 01:45:00; 2; STA; 29.0; 51.00; -1.20; 102.0; 50.80; -1.00; 79.0; 0.5; 0.0002; 2
";
        let meteors = parse_gmn_meteors_txt(txt, 2);
        assert_eq!(meteors.len(), 2);
        assert_eq!(meteors[0].id, "20240812_011500");
        assert_eq!(meteors[0].shower_code, "SPO");
        assert!((meteors[0].peak_mag - (-6.8)).abs() < 1e-4);
        assert_eq!(meteors[0].num_stations, 7);
        assert_eq!(meteors[1].id, "20240812_010000");
        assert_eq!(meteors[1].shower_code, "PER");
        assert!((meteors[1].v_init_kms - 58.2).abs() < 1e-4);
    }

    #[test]
    fn gmn_meteors_positional_fallback() {
        let mut cols = vec!["0.0"; 85];
        cols[0] = "20240812_020000";
        cols[2] = "2024-08-12 02:00:00";
        cols[4] = "GEM";
        cols[58] = "34.5";
        cols[62] = "37.5";
        cols[64] = "-122.1";
        cols[66] = "105.0";
        cols[68] = "37.2";
        cols[70] = "-121.8";
        cols[72] = "76.0";
        cols[79] = "-3.2";
        cols[82] = "0.004";
        cols[83] = "3";
        let line = cols.join("; ");
        let meteors = parse_gmn_meteors_txt(&line, 10);
        assert_eq!(meteors.len(), 1);
        assert_eq!(meteors[0].shower_code, "GEM");
        assert!((meteors[0].lat_beg - 37.5).abs() < 1e-6);
        assert!((meteors[0].v_init_kms - 34.5).abs() < 1e-4);
        assert_eq!(meteors[0].num_stations, 3);
    }

    #[test]
    fn icecube_neutrinos_html_strips_tags_and_parses_tiers() {
        let html = r#"
        <html><body><table>
          <tr><th>RunNum_EventNum</th><th>Rev</th><th>Date</th><th>Time UT</th><th>NoticeType</th><th>RA [deg]</th><th>Dec [deg]</th><th>Error90 [arcmin]</th><th>Error50 [arcmin]</th><th>Energy</th><th>Signalness</th><th>FAR [#/yr]</th></tr>
          <tr><td><a href="x">139001_111</a></td><td>0</td><td>24/11/01</td><td>04:12:33.10</td><td><b>BRONZE</b></td><td>125.43</td><td>-12.34</td><td>45.2</td><td>18.0</td><td>98.5</td><td>0.312</td><td>2.41</td></tr>
          <tr><td>139543_26478590</td><td>1</td><td>25/02/14</td><td>18:05:11.02</td><td><span>GOLD</span></td><td>211.10</td><td>+15.80</td><td>22.1</td><td>9.5</td><td>240.0</td><td>0.745</td><td>0.35</td></tr>
          <tr><td>bad_row</td><td>0</td><td>25/02/15</td><td>00:00:00</td><td>GOLD</td><td>999.0</td><td>0.0</td><td>1.0</td><td>1.0</td><td>100</td><td>0.5</td><td>0.1</td></tr>
        </table></body></html>
        "#;
        let alerts = parse_icecube_neutrinos_html(html, 10);
        assert_eq!(alerts.len(), 2);
        assert_eq!(alerts[0].id, "139543_26478590");
        assert_eq!(alerts[0].tier, "GOLD");
        assert!((alerts[0].energy_tev - 240.0).abs() < 1e-4);
        assert!((alerts[0].signalness - 0.745).abs() < 1e-4);
        assert_eq!(alerts[0].date_utc, "25/02/14 18:05:11.02");
        assert_eq!(alerts[1].tier, "BRONZE");
    }

    #[test]
    fn grbweb_summary_parses_header_and_sorts_latest_mjd() {
        let txt = "\
# GRBweb Summary Table
# GRB_name GRB_name_Fermi T0 ra decl pos_error T90 T90_error T90_start fluence fluence_error redshift T100 GBM_located mjd
GRB240101A None 00:01:02 10.5 -20.25 0.05 12.4 0.3 0.0 1.2e-5 1e-6 None 13.0 0 60310.001
GRB250305B GRB250305123 02:57:07 180.0 42.5 1.1 0.8 0.1 -0.1 4.5e-7 5e-8 0.82 1.0 1 60739.123
GRB240909A None 10:10:10 400.0 10.0 0.5 5.0 0.1 0.0 1e-6 1e-7 None 5.0 0 60562.423
";
        let grbs = parse_grbweb_summary_txt(txt, 5);
        assert_eq!(grbs.len(), 2);
        assert_eq!(grbs[0].name, "GRB250305B");
        assert!((grbs[0].mjd - 60739.123).abs() < 1e-6);
        assert!((grbs[0].t90_s - 0.8).abs() < 1e-4);
        assert!((grbs[0].fluence - 4.5e-7).abs() < 1e-12);
        assert_eq!(grbs[1].name, "GRB240101A");
    }

    #[test]
    fn gfz_hp30_parses_hp30_and_kp_fallback() {
        let j1 = r#"{"datetime":["2025-05-01T00:00:00Z","2025-05-01T00:30:00Z","2025-05-01T01:00:00Z"],"Hp30":[3.667,null,6.0],"status":["def","pre","pre"]}"#;
        let samples = parse_gfz_hp30_json(j1);
        assert_eq!(samples.len(), 2);
        assert!((samples[0].hp30 - 3.667).abs() < 1e-3);
        assert_eq!(samples[0].status, "def");
        assert!((samples[1].hp30 - 6.0).abs() < 1e-4);

        let j2 = r#"{"datetime":["2025-05-01T00:00:00Z"],"Kp":[5.33]}"#;
        let kp_samples = parse_gfz_hp30_json(j2);
        assert_eq!(kp_samples.len(), 1);
        assert!((kp_samples[0].hp30 - 5.33).abs() < 1e-3);
        assert_eq!(kp_samples[0].status, "");
    }

    #[test]
    fn usgs_geomag_observatories_parses_geojson() {
        let json = r#"{
            "type": "FeatureCollection",
            "features": [
                {"type":"Feature","id":"BOU","geometry":{"type":"Point","coordinates":[-105.237,40.137,1682]},"properties":{"name":"Boulder","agency":"USGS"}},
                {"type":"Feature","id":"BAD","geometry":{"type":"Point","coordinates":[200.0,10.0]},"properties":{"name":"Invalid"}}
            ]
        }"#;
        let obs = parse_usgs_geomag_observatories_json(json);
        assert_eq!(obs.len(), 1);
        assert_eq!(obs[0].code, "BOU");
        assert_eq!(obs[0].name, "Boulder");
        assert_eq!(obs[0].agency, "USGS");
        assert!((obs[0].lat_deg - 40.137).abs() < 1e-6);
        assert!((obs[0].lon_deg - (-105.237)).abs() < 1e-6);
    }

    #[test]
    fn vedur_quakes_supports_geojson_and_plain_array() {
        let geojson = r#"{
            "type":"FeatureCollection",
            "features":[
                {"type":"Feature","id":"v1","geometry":{"type":"Point","coordinates":[-22.42,63.88,4.2]},"properties":{"time":"2025-05-10T10:00:00Z","mag":2.1,"depth":4.2,"region":"Grindavik"}},
                {"type":"Feature","id":"v2","geometry":{"type":"Point","coordinates":[-22.40,63.89,3.1]},"properties":{"time":"2025-05-10T10:05:00Z","mag":3.4,"depth":3.1,"region":"Sundhnukur"}}
            ]
        }"#;
        let q1 = parse_vedur_quakes_json(geojson);
        assert_eq!(q1.len(), 2);
        assert_eq!(q1[0].id, "v2");
        assert_eq!(q1[0].region, "Sundhnukur");
        assert!((q1[0].mag - 3.4).abs() < 1e-4);

        let arr = r#"[{"timestamp":"2025-05-10T11:00:00Z","latitude":63.87,"longitude":-22.43,"depth":2.5,"size":1.9,"humanReadableLocation":"4.2 km N of Grindavik"}]"#;
        let q2 = parse_vedur_quakes_json(arr);
        assert_eq!(q2.len(), 1);
        assert!((q2[0].depth_km - 2.5).abs() < 1e-4);
        assert_eq!(q2[0].region, "4.2 km N of Grindavik");
    }

    #[test]
    fn usnic_icebergs_csv_parses_quotes_hemispheres_and_sorts() {
        let csv = "\
Iceberg,Length (NM),Width (NM),Latitude,Longitude,Area (sq km),Last Update,Remarks
B15AB,10,5,65.2S,170.4E,0,2025-05-01,\"Fragment, shrinking\"
A23A,40,35,-58.75,-45.25,3800,2025-05-02,Largest
BAD,1,1,120.0,0.0,10,2025-05-02,Invalid
";
        let bergs = parse_usnic_icebergs_csv(csv);
        assert_eq!(bergs.len(), 2);
        assert_eq!(bergs[0].name, "A23A");
        assert!((bergs[0].area_sqkm - 3800.0).abs() < 1e-3);
        assert_eq!(bergs[1].name, "B15AB");
        assert!((bergs[1].lat_deg - (-65.2)).abs() < 1e-6);
        assert!((bergs[1].lon_deg - 170.4).abs() < 1e-6);
        assert!((bergs[1].area_sqkm - (50.0 * SQ_NM_TO_SQ_KM)).abs() < 0.1);
    }

    #[test]
    fn uk_ea_floods_maps_centroids_and_sorts_by_severity() {
        let json = r#"{
            "items": [
                {"floodAreaID":"F2","eaAreaName":"Yorkshire","severityLevel":3,"severity":"Flood Alert","message":"River Ouse rising"},
                {"floodAreaID":"F1","eaAreaName":"Thames","severityLevel":1,"severity":"Severe Flood Warning","message":"Immediate danger"},
                {"floodAreaID":"F3","eaAreaName":"Custom","severityLevel":2,"severity":"Flood Warning","message":"Test","floodArea":{"lat":51.23,"long":-0.98}}
            ]
        }"#;
        let warnings = parse_uk_ea_floods_json(json);
        assert_eq!(warnings.len(), 3);
        assert_eq!(warnings[0].id, "F1");
        assert_eq!(warnings[0].severity_level, 1);
        assert!((warnings[0].lat_deg - 51.5074).abs() < 1e-3);
        assert_eq!(warnings[1].id, "F3");
        assert!((warnings[1].lat_deg - 51.23).abs() < 1e-6);
        assert_eq!(warnings[2].id, "F2");
        assert!((warnings[2].lat_deg - 53.9591).abs() < 1e-3);
    }

    #[test]
    fn usgs_water_ogc_parses_latest_continuous() {
        let json = r#"{
            "type":"FeatureCollection",
            "features":[
                {
                    "type":"Feature",
                    "id":"USGS-01646500-00060",
                    "geometry":{"type":"Point","coordinates":[-77.1275,38.9498]},
                    "properties":{
                        "monitoring_location_id":"USGS-01646500",
                        "monitoring_location_name":"Potomac River near Wash, DC",
                        "parameter_code":"00060",
                        "value":"14200",
                        "unit_of_measure":"ft^3/s",
                        "time":"2025-05-10T12:00:00Z"
                    }
                },
                {
                    "type":"Feature",
                    "id":"NULL-VAL",
                    "geometry":{"type":"Point","coordinates":[-77.0,39.0]},
                    "properties":{"monitoring_location_id":"NULL","value":null}
                }
            ]
        }"#;
        let gauges = parse_usgs_water_ogc_json(json);
        assert_eq!(gauges.len(), 1);
        assert_eq!(gauges[0].id, "USGS-01646500");
        assert!((gauges[0].value - 14_200.0).abs() < 1e-6);
        assert_eq!(gauges[0].unit, "ft^3/s");
    }

    #[test]
    fn france_odre_eco2mix_supports_v2_and_v1() {
        let v2 = r#"{
            "results": [
                {"date_heure":"2025-05-10T12:00:00+02:00","consommation":45000,"nucleaire":31000,"eolien":5200,"solaire":4100,"hydraulique":6000,"taux_co2":24},
                {"date_heure":"2025-05-10T12:15:00+02:00","consommation":46200,"nucleaire":31200,"eolien":5400,"solaire":4500,"hydraulique":6100,"taux_co2":22}
            ]
        }"#;
        let s2 = parse_france_odre_eco2mix_json(v2).expect("v2 snapshot");
        assert_eq!(s2.timestamp, "2025-05-10T12:15:00+02:00");
        assert!((s2.total_mw - 46_200.0).abs() < 1e-6);
        assert!((s2.co2_rate_gkwh - 22.0).abs() < 1e-4);

        let v1 = r#"{
            "records": [
                {"fields":{"date_heure":"2025-05-10T12:30:00+02:00","consommation":47000,"nucleaire":32000,"eolien":5000,"solaire":4800,"hydraulique":5900,"taux_co2":20}}
            ]
        }"#;
        let s1 = parse_france_odre_eco2mix_json(v1).expect("v1 snapshot");
        assert!((s1.nuclear_mw - 32_000.0).abs() < 1e-6);
        assert!((s1.solar_mw - 4_800.0).abs() < 1e-6);
        assert!(parse_france_odre_eco2mix_json("{}").is_none());
    }

    #[test]
    fn geonames_tsv_and_population_exposure_work() {
        let tsv = "\
1850147\tTokyo\tTokyo\t\t35.6895\t139.69171\tP\tPPLC\tJP\t\t40\t\t\t\t9733276\t\t44\tAsia/Tokyo\t2024-01-01
1853909\tOsaka\tOsaka\t\t34.69374\t135.50218\tP\tPPLA\tJP\t\t32\t\t\t\t2752412\t\t14\tAsia/Tokyo\t2024-01-01
1861060\tYokohama\tYokohama\t\t35.4437\t139.63803\tP\tPPLA\tJP\t\t19\t\t\t\t3777491\t\t26\tAsia/Tokyo\t2024-01-01
9999999\tSmallTown\tSmallTown\t\t35.65\t139.70\tP\tPPL\tJP\t\t40\t\t\t\t12000\t\t10\tAsia/Tokyo\t2024-01-01
";
        let anchors = parse_geonames_cities_tsv(tsv, 50_000, 10);
        assert_eq!(anchors.len(), 3);
        assert_eq!(anchors[0].name, "Tokyo");
        assert_eq!(anchors[1].name, "Yokohama");
        assert_eq!(anchors[2].name, "Osaka");

        // Tokyo + Yokohama are ~28 km apart; Osaka is ~400 km away.
        let near = estimate_population_within_km(&anchors, 35.6895, 139.69171, 50.0);
        assert_eq!(near, 9_733_276 + 3_777_491);

        let zero = estimate_population_within_km(&anchors, 35.6895, 139.69171, 0.0);
        assert_eq!(zero, 0);
    }

    #[test]
    fn empty_and_malformed_inputs_never_panic() {
        assert!(compute_decay_watchlist_from_gp_json("not json", 280.0).is_empty());
        assert!(parse_gmn_meteors_txt("", 10).is_empty());
        assert!(parse_icecube_neutrinos_html("<html>broken", 10).is_empty());
        assert!(parse_grbweb_summary_txt("# just header", 10).is_empty());
        assert!(parse_gfz_hp30_json("{}").is_empty());
        assert!(parse_usgs_geomag_observatories_json("[]").is_empty());
        assert!(parse_vedur_quakes_json("invalid").is_empty());
        assert!(parse_usnic_icebergs_csv("").is_empty());
        assert!(parse_uk_ea_floods_json("{}").is_empty());
        assert!(parse_usgs_water_ogc_json("{}").is_empty());
        assert!(parse_france_odre_eco2mix_json("bad").is_none());
        assert!(parse_geonames_cities_tsv("too\tfew\tcols", 0, 10).is_empty());
    }
}
