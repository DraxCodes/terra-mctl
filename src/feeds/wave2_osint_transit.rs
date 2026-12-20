//! Wave 2 live telemetry parsers covering:
//! - **Phase 15 — Global OSINT, Geopolitical, Cyber & Decentralized Infra**
//!   1. GDELT v2 15-minute event export TSV (`GdeltEvent`, `parse_gdelt_export_tsv`)
//!   2. Tor Onionoo running exit relays (`CyberNode`, `parse_tor_onionoo_exits_json`)
//!   3. RIPE Atlas connected probes (`parse_ripe_atlas_probes_json`)
//!   4. PeeringDB Internet Exchange Points (`parse_peeringdb_ix_json`)
//!   5. Ransomware.live recent victims (`parse_ransomware_live_json`)
//!   6. abuse.ch Feodo Tracker botnet C2 blocklist (`parse_feodo_botnet_json`)
//!   7. Bitnodes global Bitcoin node snapshot clustering (`BitnodesCluster`, `parse_bitnodes_snapshot_json`)
//!   8. mempool.space Lightning Network connectivity hubs (`LightningHub`, `parse_mempool_lightning_json`)
//! - **Phase 16 — Zero-Dependency GTFS-RT Protobuf Decoder & Global Transit**
//!   9. Bounds-checked GTFS-RT `FeedMessage` VehiclePositions decoder (`decode_gtfs_rt_vehicle_positions`)
//!  10. Toronto TTC UmoIQ public JSON feed (`parse_ttc_umoiq_json`)
//!  11. BC Ferries terminal capacity API (`FerryTerminalStatus`, `parse_bc_ferries_capacity_json`)
//!
//! Zero extra dependencies, fully WASM-safe, pure parsing & spatial post-processing.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::feeds::trains::{Train, TrainCategory};

// ============================================================================
// SHARED HELPERS & COUNTRY CENTROIDS
// ============================================================================

#[inline]
fn valid_lat_lon(lat: f64, lon: f64) -> bool {
    lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0
}

#[inline]
fn valid_nonzero_lat_lon(lat: f64, lon: f64) -> bool {
    valid_lat_lon(lat, lon) && !(lat.abs() < 1e-6 && lon.abs() < 1e-6)
}

#[inline]
fn wrap_lon(lon: f64) -> f64 {
    let wrapped = (lon + 180.0).rem_euclid(360.0) - 180.0;
    if wrapped == -180.0 && lon > 0.0 {
        180.0
    } else {
        wrapped
    }
}

#[inline]
fn normalize_heading(deg: f32) -> f32 {
    if !deg.is_finite() {
        0.0
    } else {
        deg.rem_euclid(360.0)
    }
}

fn value_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
        _ => None,
    }
}

fn value_as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_i64().filter(|&x| x >= 0).map(|x| x as u64))
            .or_else(|| {
                n.as_f64()
                    .filter(|x| x.is_finite() && *x >= 0.0)
                    .map(|x| x as u64)
            }),
        Value::String(s) => {
            let trimmed = s.trim();
            trimmed.parse::<u64>().ok().or_else(|| {
                trimmed
                    .parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite() && *x >= 0.0)
                    .map(|x| x as u64)
            })
        }
        _ => None,
    }
}

fn value_as_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| {
            n.as_f64()
                .filter(|x| x.is_finite())
                .map(|x| x.round() as i64)
        }),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn value_as_str<'a>(v: &'a Value) -> Option<&'a str> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn get_str<'a>(obj: &'a Value, keys: &[&str]) -> &'a str {
    for &k in keys {
        if let Some(s) = obj.get(k).and_then(value_as_str) {
            return s;
        }
    }
    ""
}

fn fnv1a_64(input: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in input.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Deterministic slight offset around a country centroid so co-located markers do not stack.
fn jitter_from_seed(lat: f64, lon: f64, seed: &str, max_deg: f64) -> (f64, f64) {
    let h = fnv1a_64(seed);
    let u = ((h & 0xFFFF_FFFF) as f64 / u32::MAX as f64) * 2.0 - 1.0;
    let v = (((h >> 32) & 0xFFFF_FFFF) as f64 / u32::MAX as f64) * 2.0 - 1.0;
    let out_lat = (lat + u * max_deg).clamp(-85.0, 85.0);
    let cos_lat = out_lat.to_radians().cos().abs().max(0.25);
    let out_lon = wrap_lon(lon + (v * max_deg) / cos_lat);
    (out_lat, out_lon)
}

/// Approximate geographic centroid (latitude, longitude) for 80+ ISO-3166-1 alpha-2 countries.
pub fn country_iso2_centroid(cc: &str) -> Option<(f64, f64)> {
    let t = cc.trim();
    if t.len() != 2 || !t.is_ascii() {
        return None;
    }
    let code = [t.as_bytes()[0].to_ascii_uppercase(), t.as_bytes()[1].to_ascii_uppercase()];
    let coords = match &code {
        // North America & Caribbean
        b"US" => (39.83, -98.58),
        b"CA" => (56.13, -106.35),
        b"MX" => (23.63, -102.55),
        b"PA" => (8.54, -80.78),
        b"CR" => (9.75, -83.75),
        b"CU" => (21.52, -77.78),
        b"DO" => (18.74, -70.16),
        b"PR" => (18.22, -66.59),
        // South America
        b"BR" => (-14.24, -51.93),
        b"AR" => (-38.42, -63.62),
        b"CL" => (-35.68, -71.54),
        b"CO" => (4.57, -74.30),
        b"PE" => (-9.19, -75.02),
        b"VE" => (6.42, -66.59),
        b"EC" => (-1.83, -78.18),
        b"UY" => (-32.52, -55.77),
        b"BO" => (-16.29, -63.59),
        b"PY" => (-23.44, -58.44),
        // Europe
        b"GB" | b"UK" => (54.00, -2.50),
        b"IE" => (53.14, -7.69),
        b"FR" => (46.23, 2.21),
        b"DE" => (51.17, 10.45),
        b"NL" => (52.13, 5.29),
        b"BE" => (50.50, 4.47),
        b"LU" => (49.82, 6.13),
        b"CH" => (46.82, 8.23),
        b"AT" => (47.52, 14.55),
        b"ES" => (40.46, -3.75),
        b"PT" => (39.40, -8.22),
        b"IT" => (41.87, 12.57),
        b"NO" => (60.47, 8.47),
        b"SE" => (60.13, 18.64),
        b"FI" => (61.92, 25.75),
        b"DK" => (56.26, 9.50),
        b"IS" => (64.96, -19.02),
        b"PL" => (51.92, 19.15),
        b"CZ" => (49.82, 15.47),
        b"SK" => (48.67, 19.70),
        b"HU" => (47.16, 19.50),
        b"RO" => (45.94, 24.97),
        b"BG" => (42.73, 25.49),
        b"GR" => (39.07, 21.82),
        b"HR" => (45.10, 15.20),
        b"SI" => (46.15, 14.99),
        b"RS" => (44.02, 21.01),
        b"UA" => (48.38, 31.17),
        b"BY" => (53.71, 27.95),
        b"LT" => (55.17, 23.88),
        b"LV" => (56.88, 24.60),
        b"EE" => (58.60, 25.01),
        b"MD" => (47.41, 28.37),
        b"RU" => (61.52, 105.32),
        b"CY" => (35.13, 33.43),
        b"MT" => (35.94, 14.38),
        b"AL" => (41.15, 20.17),
        b"BA" => (43.92, 17.68),
        // Middle East
        b"TR" => (38.96, 35.24),
        b"IL" => (31.05, 34.85),
        b"SA" => (23.89, 45.08),
        b"AE" => (23.42, 53.85),
        b"QA" => (25.35, 51.18),
        b"KW" => (29.31, 47.48),
        b"BH" => (26.07, 50.56),
        b"OM" => (21.47, 55.98),
        b"JO" => (30.59, 36.24),
        b"LB" => (33.85, 35.86),
        b"IQ" => (33.22, 43.68),
        b"IR" => (32.43, 53.69),
        // Africa
        b"EG" => (26.82, 30.80),
        b"ZA" => (-30.56, 22.94),
        b"NG" => (9.08, 8.68),
        b"KE" => (-0.02, 37.91),
        b"MA" => (31.79, -7.09),
        b"DZ" => (28.03, 1.66),
        b"TN" => (33.89, 9.54),
        b"GH" => (7.95, -1.02),
        b"ET" => (9.15, 40.49),
        b"TZ" => (-6.37, 34.89),
        b"SN" => (14.50, -14.45),
        b"AO" => (-11.20, 17.87),
        // Asia-Pacific
        b"CN" => (35.86, 104.20),
        b"HK" => (22.32, 114.17),
        b"TW" => (23.70, 120.96),
        b"JP" => (36.20, 138.25),
        b"KR" => (35.91, 127.77),
        b"IN" => (20.59, 78.96),
        b"PK" => (30.38, 69.35),
        b"BD" => (23.68, 90.36),
        b"SG" => (1.35, 103.82),
        b"MY" => (4.21, 101.98),
        b"ID" => (-0.79, 113.92),
        b"TH" => (15.87, 100.99),
        b"VN" => (14.06, 108.28),
        b"PH" => (12.88, 121.77),
        b"KZ" => (48.02, 66.92),
        b"UZ" => (41.38, 64.59),
        b"LK" => (7.87, 80.77),
        b"NP" => (28.39, 84.12),
        b"KH" => (12.57, 104.99),
        b"MN" => (46.86, 103.85),
        b"AU" => (-25.27, 133.78),
        b"NZ" => (-40.90, 174.89),
        _ => return None,
    };
    Some(coords)
}

// ============================================================================
// PHASE 15 — GLOBAL OSINT, GEOPOLITICAL, CYBER & DECENTRALIZED INFRA
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GdeltEvent {
    pub event_id: String,
    pub date_utc: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub cameo_code: String,
    pub quad_class: u8,
    pub goldstein: f32,
    pub actor1: String,
    pub actor2: String,
    pub location_name: String,
    pub source_url: String,
}

fn format_gdelt_sqldate(raw: &str) -> String {
    let s = raw.trim();
    if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        format!("{}-{}-{}", &s[0..4], &s[4..6], &s[6..8])
    } else {
        s.to_string()
    }
}

/// Parses a GDELT v2 15-minute tab-separated export (61 columns).
/// Prioritizes conflict/protest/diplomacy (`quad_class` 3 & 4 or `|goldstein| >= 4.0`),
/// deduplicates by location, and caps to `max_items`.
pub fn parse_gdelt_export_tsv(tsv: &str, max_items: usize) -> Vec<GdeltEvent> {
    if max_items == 0 {
        return Vec::new();
    }

    let mut candidates: Vec<(u8, f32, GdeltEvent)> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    for line in tsv.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('\t').collect();
        if cols.len() < 58 {
            continue;
        }

        let event_id = cols[0].trim();
        if event_id.is_empty() || !seen_ids.insert(event_id.to_string()) {
            continue;
        }

        let Ok(lat_deg) = cols[56].trim().parse::<f64>() else {
            continue;
        };
        let Ok(lon_deg) = cols[57].trim().parse::<f64>() else {
            continue;
        };
        if !valid_nonzero_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let quad_class = cols[29].trim().parse::<u8>().unwrap_or(0);
        let goldstein = cols[30]
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);

        let high_priority = quad_class == 3 || quad_class == 4 || goldstein.abs() >= 4.0;
        let tier = if quad_class == 4 {
            3u8
        } else if quad_class == 3 {
            2u8
        } else if high_priority {
            1u8
        } else {
            0u8
        };

        let event = GdeltEvent {
            event_id: event_id.to_string(),
            date_utc: format_gdelt_sqldate(cols[1]),
            lat_deg,
            lon_deg,
            cameo_code: cols[26].trim().to_string(),
            quad_class,
            goldstein,
            actor1: cols[6].trim().to_string(),
            actor2: cols[16].trim().to_string(),
            location_name: cols[52].trim().to_string(),
            source_url: cols.get(60).copied().unwrap_or("").trim().to_string(),
        };

        candidates.push((tier, goldstein.abs(), event));
    }

    // Highest priority tier first, then strongest Goldstein magnitude, then newest date/id.
    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| b.2.date_utc.cmp(&a.2.date_utc))
            .then_with(|| a.2.event_id.cmp(&b.2.event_id))
    });

    let mut out = Vec::with_capacity(max_items.min(candidates.len()));
    let mut seen_loc_names: HashSet<String> = HashSet::new();
    let mut seen_grid: HashSet<(i32, i32)> = HashSet::new();

    for (_, _, ev) in candidates {
        if out.len() >= max_items {
            break;
        }
        let loc_key = ev.location_name.to_ascii_lowercase();
        let grid_key = (
            (ev.lat_deg * 10.0).round() as i32,
            (ev.lon_deg * 10.0).round() as i32,
        );
        if (!loc_key.is_empty() && !seen_loc_names.insert(loc_key)) || !seen_grid.insert(grid_key) {
            continue;
        }
        out.push(ev);
    }

    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CyberNode {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub country: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub weight: f32,
    pub detail: String,
}

/// Parses `onionoo.torproject.org/details?running=true&flag=Exit`.
/// Sorts by `observed_bandwidth` descending and falls back to country centroids when needed.
pub fn parse_tor_onionoo_exits_json(json: &str, max_items: usize) -> Vec<CyberNode> {
    if max_items == 0 {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(relays) = root.get("relays").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut ranked: Vec<(u64, CyberNode)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for r in relays {
        if r.get("running").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        if let Some(flags) = r.get("flags").and_then(Value::as_array) {
            if !flags.iter().any(|f| f.as_str() == Some("Exit")) {
                continue;
            }
        }

        let fingerprint = get_str(r, &["fingerprint"]);
        let nickname = get_str(r, &["nickname"]);
        let raw_id = if !fingerprint.is_empty() {
            fingerprint
        } else {
            nickname
        };
        if raw_id.is_empty() {
            continue;
        }
        let id = format!("tor:{raw_id}");
        if !seen.insert(id.clone()) {
            continue;
        }

        let country = get_str(r, &["country", "country_code"]).to_ascii_uppercase();
        let coords = r
            .get("latitude")
            .and_then(value_as_f64)
            .zip(r.get("longitude").and_then(value_as_f64))
            .filter(|&(lat, lon)| valid_nonzero_lat_lon(lat, lon))
            .or_else(|| {
                country_iso2_centroid(&country)
                    .map(|(lat, lon)| jitter_from_seed(lat, lon, &id, 1.0))
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let bw_bytes = r
            .get("observed_bandwidth")
            .and_then(value_as_u64)
            .unwrap_or(0);
        let bw_mbps = (bw_bytes as f64) * 8.0 / 1_000_000.0;
        let label = if !nickname.is_empty() {
            nickname.to_string()
        } else {
            raw_id.chars().take(12).collect()
        };
        let as_name = get_str(r, &["as_name", "as"]);
        let detail = if as_name.is_empty() {
            format!("{bw_mbps:.1} Mbps exit")
        } else {
            format!("{bw_mbps:.1} Mbps · {as_name}")
        };

        ranked.push((
            bw_bytes,
            CyberNode {
                id,
                kind: "tor_exit".to_string(),
                label,
                country,
                lat_deg,
                lon_deg,
                weight: bw_mbps as f32,
                detail,
            },
        ));
    }

    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    ranked.into_iter().take(max_items).map(|(_, n)| n).collect()
}

/// Parses `atlas.ripe.net/api/v2/probes/?status=1` (`results` array with GeoJSON `geometry.coordinates`).
pub fn parse_ripe_atlas_probes_json(json: &str, max_items: usize) -> Vec<CyberNode> {
    if max_items == 0 {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(results) = root
        .get("results")
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
    else {
        return Vec::new();
    };

    let mut ranked: Vec<(bool, CyberNode)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for p in results {
        if let Some(status_id) = p
            .get("status")
            .and_then(|s| s.get("id"))
            .and_then(value_as_i64)
        {
            if status_id != 1 {
                continue;
            }
        }

        let probe_id = p
            .get("id")
            .and_then(value_as_u64)
            .map(|n| n.to_string())
            .unwrap_or_else(|| get_str(p, &["id"]).to_string());
        if probe_id.is_empty() {
            continue;
        }
        let id = format!("ripe:{probe_id}");
        if !seen.insert(id.clone()) {
            continue;
        }

        let country = get_str(p, &["country_code", "country"]).to_ascii_uppercase();
        let geom_coords = p
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(Value::as_array)
            .and_then(|arr| {
                if arr.len() >= 2 {
                    let lon = value_as_f64(&arr[0])?;
                    let lat = value_as_f64(&arr[1])?;
                    valid_nonzero_lat_lon(lat, lon).then_some((lat, lon))
                } else {
                    None
                }
            });
        let coords = geom_coords.or_else(|| {
            country_iso2_centroid(&country).map(|(lat, lon)| jitter_from_seed(lat, lon, &id, 1.0))
        });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let is_anchor = p
            .get("is_anchor")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let asn_v4 = p.get("asn_v4").and_then(value_as_u64);
        let desc = get_str(p, &["description"]);
        let label = if !desc.is_empty() {
            desc.to_string()
        } else {
            format!("Probe #{probe_id}")
        };
        let detail = match (is_anchor, asn_v4) {
            (true, Some(asn)) => format!("Anchor · AS{asn}"),
            (true, None) => "Anchor probe".to_string(),
            (false, Some(asn)) => format!("Probe · AS{asn}"),
            (false, None) => "Connected probe".to_string(),
        };

        ranked.push((
            is_anchor,
            CyberNode {
                id,
                kind: "ripe_atlas".to_string(),
                label,
                country,
                lat_deg,
                lon_deg,
                weight: if is_anchor { 2.0 } else { 1.0 },
                detail,
            },
        ));
    }

    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    ranked.into_iter().take(max_items).map(|(_, n)| n).collect()
}

/// Parses `peeringdb.com/api/ix` (`data` array with `name`, `city`, `country`, `fac_count`, `net_count`).
pub fn parse_peeringdb_ix_json(json: &str, max_items: usize) -> Vec<CyberNode> {
    if max_items == 0 {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(data) = root
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
    else {
        return Vec::new();
    };

    let mut ranked: Vec<(u64, u64, CyberNode)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for ix in data {
        let name = get_str(ix, &["name", "name_long"]);
        let raw_id = ix
            .get("id")
            .and_then(value_as_u64)
            .map(|n| n.to_string())
            .unwrap_or_else(|| name.to_string());
        if raw_id.is_empty() || name.is_empty() {
            continue;
        }
        let id = format!("ix:{raw_id}");
        if !seen.insert(id.clone()) {
            continue;
        }

        let country = get_str(ix, &["country"]).to_ascii_uppercase();
        let coords = ix
            .get("latitude")
            .or_else(|| ix.get("lat"))
            .and_then(value_as_f64)
            .zip(
                ix.get("longitude")
                    .or_else(|| ix.get("lon"))
                    .and_then(value_as_f64),
            )
            .filter(|&(lat, lon)| valid_nonzero_lat_lon(lat, lon))
            .or_else(|| {
                country_iso2_centroid(&country)
                    .map(|(lat, lon)| jitter_from_seed(lat, lon, &id, 1.0))
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let net_count = ix.get("net_count").and_then(value_as_u64).unwrap_or(0);
        let fac_count = ix.get("fac_count").and_then(value_as_u64).unwrap_or(0);
        let city = get_str(ix, &["city"]);
        let detail = if city.is_empty() {
            format!("{net_count} nets · {fac_count} facs")
        } else {
            format!("{city} · {net_count} nets · {fac_count} facs")
        };

        ranked.push((
            net_count,
            fac_count,
            CyberNode {
                id,
                kind: "ixp".to_string(),
                label: name.to_string(),
                country,
                lat_deg,
                lon_deg,
                weight: net_count.max(1) as f32,
                detail,
            },
        ));
    }

    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.id.cmp(&b.2.id))
    });
    ranked
        .into_iter()
        .take(max_items)
        .map(|(_, _, n)| n)
        .collect()
}

/// Parses `api.ransomware.live/v2/recentvictims` and places victims at country centroids
/// with deterministic jitter so same-country hits do not stack.
pub fn parse_ransomware_live_json(json: &str, max_items: usize) -> Vec<CyberNode> {
    if max_items == 0 {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root
        .as_array()
        .or_else(|| root.get("victims").and_then(Value::as_array))
        .or_else(|| root.get("data").and_then(Value::as_array))
    else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(max_items.min(items.len()));
    let mut seen: HashSet<String> = HashSet::new();

    for v in items {
        if out.len() >= max_items {
            break;
        }
        let victim = get_str(v, &["victim", "post_title"]);
        let group = get_str(v, &["group", "group_name"]);
        if victim.is_empty() && group.is_empty() {
            continue;
        }
        let attackdate = get_str(v, &["attackdate", "discovered", "published"]);
        let dedup_key = format!(
            "rw:{}:{}:{}",
            group.to_ascii_lowercase(),
            victim.to_ascii_lowercase(),
            attackdate
        );
        if !seen.insert(dedup_key.clone()) {
            continue;
        }

        let country = get_str(v, &["country"]).to_ascii_uppercase();
        let Some((base_lat, base_lon)) = country_iso2_centroid(&country) else {
            continue;
        };
        let (lat_deg, lon_deg) = jitter_from_seed(base_lat, base_lon, &dedup_key, 1.2);

        let activity = get_str(v, &["activity", "sector"]);
        let label = if !victim.is_empty() {
            victim.to_string()
        } else {
            group.to_string()
        };
        let mut parts = Vec::new();
        if !group.is_empty() {
            parts.push(group);
        }
        if !activity.is_empty() {
            parts.push(activity);
        }
        if !attackdate.is_empty() {
            parts.push(attackdate);
        }
        let detail = parts.join(" · ");

        out.push(CyberNode {
            id: dedup_key,
            kind: "ransomware".to_string(),
            label,
            country,
            lat_deg,
            lon_deg,
            weight: 1.0,
            detail,
        });
    }

    out
}

/// Parses `feodotracker.abuse.ch/downloads/ipblocklist.json` botnet C2 entries.
pub fn parse_feodo_botnet_json(json: &str, max_items: usize) -> Vec<CyberNode> {
    if max_items == 0 {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root
        .as_array()
        .or_else(|| root.get("data").and_then(Value::as_array))
    else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(max_items.min(items.len()));
    let mut seen: HashSet<String> = HashSet::new();

    for entry in items {
        if out.len() >= max_items {
            break;
        }
        let ip = get_str(entry, &["ip_address", "ip"]);
        if ip.is_empty() {
            continue;
        }
        let port = entry.get("port").and_then(value_as_u64).unwrap_or(0);
        let id = format!("feodo:{ip}:{port}");
        if !seen.insert(id.clone()) {
            continue;
        }

        let country = get_str(entry, &["country"]).to_ascii_uppercase();
        let coords = entry
            .get("latitude")
            .and_then(value_as_f64)
            .zip(entry.get("longitude").and_then(value_as_f64))
            .filter(|&(lat, lon)| valid_nonzero_lat_lon(lat, lon))
            .or_else(|| {
                country_iso2_centroid(&country)
                    .map(|(lat, lon)| jitter_from_seed(lat, lon, &id, 1.0))
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let malware = get_str(entry, &["malware"]);
        let as_name = get_str(entry, &["as_name"]);
        let label = if !malware.is_empty() {
            format!("{malware} ({ip})")
        } else {
            ip.to_string()
        };
        let detail = if as_name.is_empty() {
            format!("{ip}:{port}")
        } else {
            format!("{ip}:{port} · {as_name}")
        };

        out.push(CyberNode {
            id,
            kind: "feodo_c2".to_string(),
            label,
            country,
            lat_deg,
            lon_deg,
            weight: 1.0,
            detail,
        });
    }

    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BitnodesCluster {
    pub country: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub node_count: u32,
    pub tor_count: u32,
}

/// Parses `bitnodes.io/api/v1/snapshots/latest/`, aggregating 23k+ nodes into
/// country / 2° grid clusters. Returns `(total_nodes, clusters)`.
pub fn parse_bitnodes_snapshot_json(json: &str) -> (u64, Vec<BitnodesCluster>) {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return (0, Vec::new());
    };
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        let total = root.get("total_nodes").and_then(value_as_u64).unwrap_or(0);
        return (total, Vec::new());
    };
    let total_nodes = root
        .get("total_nodes")
        .and_then(value_as_u64)
        .unwrap_or(nodes.len() as u64);

    // key -> (sum_lat, sum_lon, coord_count, node_count, tor_count)
    struct Accum {
        sum_lat: f64,
        sum_lon: f64,
        coord_count: u32,
        node_count: u32,
        tor_count: u32,
    }

    let mut buckets: HashMap<(String, i32, i32), Accum> = HashMap::new();

    for (addr, val) in nodes {
        let Some(arr) = val.as_array() else {
            continue;
        };
        let host = arr.get(5).and_then(Value::as_str).unwrap_or("");
        let raw_cc = arr
            .get(7)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let asn = arr.get(11).and_then(Value::as_str).unwrap_or("");
        let org = arr.get(12).and_then(Value::as_str).unwrap_or("");

        let is_tor = addr.to_ascii_lowercase().contains(".onion")
            || host.to_ascii_lowercase().contains(".onion")
            || asn.eq_ignore_ascii_case("TOR")
            || org.to_ascii_lowercase().contains("tor network");

        let lat_opt = arr.get(8).and_then(value_as_f64);
        let lon_opt = arr.get(9).and_then(value_as_f64);
        let mut country = raw_cc.to_ascii_uppercase();

        let coord = match (lat_opt, lon_opt) {
            (Some(lat), Some(lon)) if valid_nonzero_lat_lon(lat, lon) => Some((lat, lon)),
            _ => country_iso2_centroid(&country),
        };

        let (key, lat_lon) = match coord {
            Some((lat, lon)) => {
                if country.is_empty() {
                    country = if is_tor { "TOR" } else { "XX" }.to_string();
                }
                let bl = (lat / 2.0).round() as i32;
                let bg = (lon / 2.0).round() as i32;
                ((country, bl, bg), Some((lat, lon)))
            }
            None => {
                let cc = if is_tor {
                    "TOR".to_string()
                } else if !country.is_empty() {
                    country
                } else {
                    "XX".to_string()
                };
                ((cc, 0, 0), None)
            }
        };

        let acc = buckets.entry(key).or_insert(Accum {
            sum_lat: 0.0,
            sum_lon: 0.0,
            coord_count: 0,
            node_count: 0,
            tor_count: 0,
        });
        acc.node_count = acc.node_count.saturating_add(1);
        if is_tor {
            acc.tor_count = acc.tor_count.saturating_add(1);
        }
        if let Some((lat, lon)) = lat_lon {
            acc.sum_lat += lat;
            acc.sum_lon += lon;
            acc.coord_count = acc.coord_count.saturating_add(1);
        }
    }

    let mut clusters: Vec<BitnodesCluster> = buckets
        .into_iter()
        .map(|((country, _, _), acc)| {
            let (lat_deg, lon_deg) = if acc.coord_count > 0 {
                (
                    acc.sum_lat / acc.coord_count as f64,
                    acc.sum_lon / acc.coord_count as f64,
                )
            } else {
                (0.0, 0.0)
            };
            BitnodesCluster {
                country,
                lat_deg,
                lon_deg,
                node_count: acc.node_count,
                tor_count: acc.tor_count,
            }
        })
        .collect();

    clusters.sort_by(|a, b| {
        b.node_count
            .cmp(&a.node_count)
            .then_with(|| a.country.cmp(&b.country))
    });

    (total_nodes, clusters)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightningHub {
    pub public_key: String,
    pub alias: String,
    pub channels: u32,
    pub capacity_sats: u64,
    pub country: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
}

/// Parses `mempool.space/api/v1/lightning/nodes/rankings/connectivity`.
pub fn parse_mempool_lightning_json(json: &str, max_items: usize) -> Vec<LightningHub> {
    if max_items == 0 {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root
        .as_array()
        .or_else(|| root.get("data").and_then(Value::as_array))
    else {
        return Vec::new();
    };

    let mut hubs: Vec<LightningHub> = Vec::with_capacity(items.len());
    let mut seen: HashSet<String> = HashSet::new();

    for n in items {
        let public_key = get_str(n, &["publicKey", "public_key"]);
        if public_key.is_empty() || !seen.insert(public_key.to_string()) {
            continue;
        }
        let alias = get_str(n, &["alias"]);
        let channels = n
            .get("channels")
            .and_then(value_as_u64)
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        let capacity_sats = n
            .get("capacity")
            .or_else(|| n.get("capacity_sats"))
            .and_then(value_as_u64)
            .unwrap_or(0);

        let country = get_str(n, &["iso_code", "country_code", "country"]).to_ascii_uppercase();
        let coords = n
            .get("latitude")
            .or_else(|| n.get("lat"))
            .and_then(value_as_f64)
            .zip(
                n.get("longitude")
                    .or_else(|| n.get("lon"))
                    .and_then(value_as_f64),
            )
            .filter(|&(lat, lon)| valid_nonzero_lat_lon(lat, lon))
            .or_else(|| {
                country_iso2_centroid(&country)
                    .map(|(lat, lon)| jitter_from_seed(lat, lon, public_key, 1.0))
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        hubs.push(LightningHub {
            public_key: public_key.to_string(),
            alias: if alias.is_empty() {
                public_key.chars().take(12).collect()
            } else {
                alias.to_string()
            },
            channels,
            capacity_sats,
            country,
            lat_deg,
            lon_deg,
        });
    }

    hubs.sort_by(|a, b| {
        b.capacity_sats
            .cmp(&a.capacity_sats)
            .then_with(|| b.channels.cmp(&a.channels))
            .then_with(|| a.public_key.cmp(&b.public_key))
    });
    hubs.truncate(max_items);
    hubs
}

// ============================================================================
// PHASE 16 — ZERO-DEP GTFS-RT PROTOBUF DECODER & GLOBAL TRANSIT
// ============================================================================

struct ProtoReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> ProtoReader<'a> {
    #[inline]
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    #[inline]
    fn is_eof(&self) -> bool {
        self.pos >= self.buf.len()
    }

    fn read_varint(&mut self) -> Option<u64> {
        let mut result: u64 = 0;
        let mut shift: u32 = 0;
        for _ in 0..10 {
            let byte = *self.buf.get(self.pos)?;
            self.pos += 1;
            let low = (byte & 0x7F) as u64;
            if shift == 63 && low > 1 {
                return None;
            }
            result |= low << shift;
            if (byte & 0x80) == 0 {
                return Some(result);
            }
            shift += 7;
        }
        None
    }

    fn read_tag(&mut self) -> Option<(u32, u8)> {
        let raw = self.read_varint()?;
        let field_number = (raw >> 3) as u32;
        if field_number == 0 {
            return None;
        }
        let wire_type = (raw & 0x07) as u8;
        Some((field_number, wire_type))
    }

    fn read_fixed32_f32(&mut self) -> Option<f32> {
        let end = self.pos.checked_add(4)?;
        let slice = self.buf.get(self.pos..end)?;
        self.pos = end;
        let bytes: [u8; 4] = slice.try_into().ok()?;
        Some(f32::from_le_bytes(bytes))
    }

    fn read_len_delim(&mut self) -> Option<&'a [u8]> {
        let len_u64 = self.read_varint()?;
        let len = usize::try_from(len_u64).ok()?;
        let end = self.pos.checked_add(len)?;
        let slice = self.buf.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn read_string(&mut self) -> Option<String> {
        let bytes = self.read_len_delim()?;
        Some(String::from_utf8_lossy(bytes).trim().to_string())
    }

    fn skip_field(&mut self, wire_type: u8) -> Option<()> {
        match wire_type {
            0 => {
                self.read_varint()?;
            }
            1 => {
                let end = self.pos.checked_add(8)?;
                if end > self.buf.len() {
                    return None;
                }
                self.pos = end;
            }
            2 => {
                self.read_len_delim()?;
            }
            5 => {
                let end = self.pos.checked_add(4)?;
                if end > self.buf.len() {
                    return None;
                }
                self.pos = end;
            }
            _ => return None,
        }
        Some(())
    }
}

#[derive(Default)]
struct RawGtfsTrip {
    trip_id: String,
    route_id: String,
}

#[derive(Default)]
struct RawGtfsPosition {
    lat: Option<f32>,
    lon: Option<f32>,
    bearing: Option<f32>,
    speed_mps: Option<f32>,
}

#[derive(Default)]
struct RawGtfsVehicleDesc {
    id: String,
    label: String,
}

#[derive(Default)]
struct RawGtfsVehiclePos {
    trip: RawGtfsTrip,
    position: RawGtfsPosition,
    timestamp: Option<u64>,
    stop_id: String,
    vehicle: RawGtfsVehicleDesc,
}

fn decode_trip_descriptor(bytes: &[u8]) -> RawGtfsTrip {
    let mut r = ProtoReader::new(bytes);
    let mut out = RawGtfsTrip::default();
    while !r.is_eof() {
        let Some((field, wt)) = r.read_tag() else {
            break;
        };
        match (field, wt) {
            (1, 2) => {
                if let Some(s) = r.read_string() {
                    out.trip_id = s;
                } else {
                    break;
                }
            }
            (5, 2) => {
                if let Some(s) = r.read_string() {
                    out.route_id = s;
                } else {
                    break;
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

fn decode_position(bytes: &[u8]) -> RawGtfsPosition {
    let mut r = ProtoReader::new(bytes);
    let mut out = RawGtfsPosition::default();
    while !r.is_eof() {
        let Some((field, wt)) = r.read_tag() else {
            break;
        };
        match (field, wt) {
            (1, 5) => {
                if let Some(v) = r.read_fixed32_f32() {
                    out.lat = Some(v);
                } else {
                    break;
                }
            }
            (2, 5) => {
                if let Some(v) = r.read_fixed32_f32() {
                    out.lon = Some(v);
                } else {
                    break;
                }
            }
            (3, 5) => {
                if let Some(v) = r.read_fixed32_f32() {
                    out.bearing = Some(v);
                } else {
                    break;
                }
            }
            (5, 5) => {
                if let Some(v) = r.read_fixed32_f32() {
                    out.speed_mps = Some(v);
                } else {
                    break;
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

fn decode_vehicle_descriptor(bytes: &[u8]) -> RawGtfsVehicleDesc {
    let mut r = ProtoReader::new(bytes);
    let mut out = RawGtfsVehicleDesc::default();
    while !r.is_eof() {
        let Some((field, wt)) = r.read_tag() else {
            break;
        };
        match (field, wt) {
            (1, 2) => {
                if let Some(s) = r.read_string() {
                    out.id = s;
                } else {
                    break;
                }
            }
            (2, 2) => {
                if let Some(s) = r.read_string() {
                    out.label = s;
                } else {
                    break;
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

fn decode_vehicle_position(bytes: &[u8]) -> RawGtfsVehiclePos {
    let mut r = ProtoReader::new(bytes);
    let mut out = RawGtfsVehiclePos::default();
    while !r.is_eof() {
        let Some((field, wt)) = r.read_tag() else {
            break;
        };
        match (field, wt) {
            (1, 2) => {
                if let Some(sub) = r.read_len_delim() {
                    out.trip = decode_trip_descriptor(sub);
                } else {
                    break;
                }
            }
            (2, 2) => {
                if let Some(sub) = r.read_len_delim() {
                    out.position = decode_position(sub);
                } else {
                    break;
                }
            }
            (5, 0) => {
                if let Some(ts) = r.read_varint() {
                    out.timestamp = Some(ts);
                } else {
                    break;
                }
            }
            (7, 2) => {
                if let Some(s) = r.read_string() {
                    out.stop_id = s;
                } else {
                    break;
                }
            }
            (8, 2) => {
                if let Some(sub) = r.read_len_delim() {
                    out.vehicle = decode_vehicle_descriptor(sub);
                } else {
                    break;
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

fn infer_gtfs_category(operator: &str, route_id: &str) -> TrainCategory {
    let op = operator.to_ascii_lowercase();
    let rt = route_id.to_ascii_lowercase();
    if op.contains("metro")
        || op.contains("subway")
        || op.contains("tube")
        || op.contains("tram")
        || op.contains("light rail")
        || rt.contains("tram")
    {
        TrainCategory::Metro
    } else if op.contains("high-speed") || op.contains("tgv") || op.contains("ice") {
        TrainCategory::HighSpeed
    } else if op.contains("intercity") || op.contains("amtrak") || op.contains("via") {
        TrainCategory::InterCity
    } else {
        TrainCategory::Commuter
    }
}

/// Zero-dependency, bounds-checked protobuf wire-format decoder for GTFS-RT `FeedMessage`
/// `VehiclePositions`, mapping valid entries into `crate::feeds::trains::Train`.
#[allow(clippy::too_many_arguments)]
pub fn decode_gtfs_rt_vehicle_positions(
    bytes: &[u8],
    country: &str,
    operator: &str,
    source: &str,
    attribution: &str,
    id_prefix: &str,
    now: DateTime<Utc>,
    max_items: usize,
) -> Vec<Train> {
    if bytes.is_empty() || max_items == 0 {
        return Vec::new();
    }

    let mut r = ProtoReader::new(bytes);
    let mut by_id: HashMap<String, Train> = HashMap::new();

    while !r.is_eof() {
        let Some((field, wt)) = r.read_tag() else {
            break;
        };
        if field != 2 || wt != 2 {
            if r.skip_field(wt).is_none() {
                break;
            }
            continue;
        }
        let Some(entity_bytes) = r.read_len_delim() else {
            break;
        };

        let mut er = ProtoReader::new(entity_bytes);
        let mut entity_id = String::new();
        let mut veh_opt: Option<RawGtfsVehiclePos> = None;

        while !er.is_eof() {
            let Some((ef, ewt)) = er.read_tag() else {
                break;
            };
            match (ef, ewt) {
                (1, 2) => {
                    if let Some(s) = er.read_string() {
                        entity_id = s;
                    } else {
                        break;
                    }
                }
                (4, 2) => {
                    if let Some(vbytes) = er.read_len_delim() {
                        veh_opt = Some(decode_vehicle_position(vbytes));
                    } else {
                        break;
                    }
                }
                _ => {
                    if er.skip_field(ewt).is_none() {
                        break;
                    }
                }
            }
        }

        let Some(veh) = veh_opt else {
            continue;
        };
        let (Some(lat_f32), Some(lon_f32)) = (veh.position.lat, veh.position.lon) else {
            continue;
        };
        let lat_deg = lat_f32 as f64;
        let lon_deg = lon_f32 as f64;
        if !valid_nonzero_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let key = if !veh.vehicle.id.is_empty() {
            &veh.vehicle.id
        } else if !entity_id.is_empty() {
            &entity_id
        } else if !veh.vehicle.label.is_empty() {
            &veh.vehicle.label
        } else {
            continue;
        };
        let id = format!("{id_prefix}:{key}");

        let speed_kmh = veh
            .position
            .speed_mps
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|mps| (mps * 3.6).clamp(0.0, 600.0))
            .unwrap_or(0.0);
        let heading_deg = veh
            .position
            .bearing
            .map(normalize_heading)
            .unwrap_or(0.0);

        let observed_at = veh
            .timestamp
            .filter(|&ts| ts > 0 && ts <= i64::MAX as u64)
            .and_then(|ts| DateTime::<Utc>::from_timestamp(ts as i64, 0))
            .unwrap_or(now);

        let number = if !veh.trip.route_id.is_empty() {
            veh.trip.route_id.clone()
        } else if !veh.vehicle.label.is_empty() {
            veh.vehicle.label.clone()
        } else if !veh.vehicle.id.is_empty() {
            veh.vehicle.id.clone()
        } else {
            entity_id.clone()
        };

        let route_name = if !veh.trip.route_id.is_empty() {
            if !veh.vehicle.label.is_empty() && veh.vehicle.label != veh.trip.route_id {
                format!("{} ({})", veh.trip.route_id, veh.vehicle.label)
            } else {
                veh.trip.route_id.clone()
            }
        } else if !veh.trip.trip_id.is_empty() {
            veh.trip.trip_id.clone()
        } else {
            number.clone()
        };

        let status_text = if speed_kmh > 1.0 {
            format!("LIVE · {:.0} km/h", speed_kmh)
        } else {
            "AT STOP".to_string()
        };

        let next_stop = (!veh.stop_id.is_empty()).then_some(veh.stop_id);
        let category = infer_gtfs_category(operator, &veh.trip.route_id);

        let train = Train {
            id: id.clone(),
            number,
            route_name,
            operator: operator.to_string(),
            country: country.to_ascii_uppercase(),
            category,
            lat_deg,
            lon_deg,
            speed_kmh,
            heading_deg,
            delay_secs: None,
            next_stop,
            destination: None,
            status_text,
            observed_at,
            source: source.to_string(),
            attribution: attribution.to_string(),
        };

        match by_id.get(&id) {
            Some(existing) if existing.observed_at >= train.observed_at => {}
            _ => {
                by_id.insert(id, train);
            }
        }
    }

    let mut out: Vec<Train> = by_id.into_values().collect();
    out.sort_by(|a, b| b.observed_at.cmp(&a.observed_at).then_with(|| a.id.cmp(&b.id)));
    out.truncate(max_items);
    out
}

/// Parses Toronto TTC `webservices.umoiq.com/service/publicJSONFeed?command=vehicleLocations&a=ttc&t=0`.
pub fn parse_ttc_umoiq_json(json: &str, now: DateTime<Utc>, max_items: usize) -> Vec<Train> {
    if max_items == 0 {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(veh_val) = root.get("vehicle") else {
        return Vec::new();
    };
    let items: Vec<&Value> = match veh_val {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![veh_val],
        _ => return Vec::new(),
    };

    let mut out = Vec::with_capacity(max_items.min(items.len()));
    let mut seen: HashSet<String> = HashSet::new();

    for v in items {
        if out.len() >= max_items {
            break;
        }
        let raw_id = get_str(v, &["id"]);
        if raw_id.is_empty() {
            continue;
        }
        let id = format!("ca-ttc:{raw_id}");
        if !seen.insert(id.clone()) {
            continue;
        }

        let (Some(lat_deg), Some(lon_deg)) = (
            v.get("lat").and_then(value_as_f64),
            v.get("lon").and_then(value_as_f64),
        ) else {
            continue;
        };
        if !valid_nonzero_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let route_tag = get_str(v, &["routeTag"]);
        let heading_deg = v
            .get("heading")
            .and_then(value_as_f64)
            .map(|h| normalize_heading(h as f32))
            .unwrap_or(0.0);
        let speed_kmh = v
            .get("speedKmHr")
            .and_then(value_as_f64)
            .filter(|&s| s >= 0.0)
            .map(|s| (s as f32).clamp(0.0, 200.0))
            .unwrap_or(0.0);
        let secs_ago = v
            .get("secsSinceReport")
            .and_then(value_as_i64)
            .unwrap_or(0)
            .clamp(0, 86_400);
        let observed_at = now - Duration::seconds(secs_ago);

        let number = if !route_tag.is_empty() {
            route_tag.to_string()
        } else {
            raw_id.to_string()
        };
        let route_name = if !route_tag.is_empty() {
            format!("TTC {route_tag}")
        } else {
            format!("TTC #{raw_id}")
        };
        let status_text = if speed_kmh > 1.0 {
            format!("LIVE · {:.0} km/h", speed_kmh)
        } else {
            "AT STOP".to_string()
        };

        out.push(Train {
            id,
            number,
            route_name,
            operator: "TTC (Toronto)".to_string(),
            country: "CA".to_string(),
            category: TrainCategory::Metro,
            lat_deg,
            lon_deg,
            speed_kmh,
            heading_deg,
            delay_secs: None,
            next_stop: None,
            destination: None,
            status_text,
            observed_at,
            source: "ttc-umoiq".to_string(),
            attribution: "TTC / UmoIQ (Public JSON Feed)".to_string(),
        });
    }

    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FerryTerminalStatus {
    pub id: String,
    pub route_name: String,
    pub terminal: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub fill_pct: u8,
    pub next_sailing: String,
    pub status: String,
}

fn bc_ferries_terminal_coords(code: &str) -> (f64, f64) {
    match code.trim().to_ascii_uppercase().as_str() {
        "TSA" => (49.0067, -123.1286), // Tsawwassen
        "SWB" => (48.6889, -123.4114), // Swartz Bay
        "HSB" => (49.3772, -123.2714), // Horseshoe Bay
        "NAN" | "DEP" => (49.1939, -123.9564), // Departure Bay
        "DUK" => (49.1631, -123.8906), // Duke Point
        "LNG" => (49.4483, -123.4714), // Langdale
        "FUL" => (48.7706, -123.4508), // Fulford Harbour
        "SGI" => (48.8758, -123.3819), // Southern Gulf Islands (Village Bay)
        "BOW" => (49.3811, -123.3372), // Snug Cove (Bowen Island)
        "EAR" => (49.7544, -124.0169), // Earls Cove
        "SAL" => (49.7267, -124.1603), // Saltery Bay
        "COM" => (49.6711, -124.8961), // Comox (Little River)
        "POW" => (49.8442, -124.5344), // Powell River (Westview)
        "QCB" => (50.0369, -125.1972), // Quadra Island (Quathiaski Cove)
        "CAM" => (50.0258, -125.2428), // Campbell River
        "CRO" => (48.8672, -123.6425), // Crofton
        "VES" => (48.8861, -123.5681), // Vesuvius
        "PRR" => (54.2836, -130.3519), // Prince Rupert
        "SKP" => (53.2494, -131.9889), // Skidegate
        "PHS" => (50.6908, -127.4178), // Port Hardy (Bear Cove)
        _ => (49.1500, -123.5000),     // Strait of Georgia fallback
    }
}

/// Parses `bcferriesapi.ca/v2/capacity/`.
pub fn parse_bc_ferries_capacity_json(json: &str) -> Vec<FerryTerminalStatus> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(routes) = root
        .get("routes")
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
    else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(routes.len());
    let mut seen: HashSet<String> = HashSet::new();

    for route in routes {
        let from_code = get_str(route, &["fromTerminalCode", "fromCode", "from"]);
        let to_code = get_str(route, &["toTerminalCode", "toCode", "to"]);
        let route_code = get_str(route, &["routeCode", "code"]);
        let id_suffix = if !from_code.is_empty() && !to_code.is_empty() {
            format!("{from_code}-{to_code}")
        } else if !route_code.is_empty() {
            route_code.to_string()
        } else {
            continue;
        };
        let id = format!("bcferries:{id_suffix}");
        if !seen.insert(id.clone()) {
            continue;
        }

        let terminal_key = if !from_code.is_empty() {
            from_code
        } else {
            route_code
        };
        let (lat_deg, lon_deg) = bc_ferries_terminal_coords(terminal_key);

        let route_name = if !from_code.is_empty() && !to_code.is_empty() {
            format!("{from_code} → {to_code}")
        } else {
            route_code.to_string()
        };

        let sailings = route.get("sailings").and_then(Value::as_array);
        let chosen = sailings.and_then(|arr| {
            arr.iter()
                .find(|s| !s.get("isCancelled").and_then(Value::as_bool).unwrap_or(false))
                .or_else(|| arr.first())
        });

        let (fill_pct, next_sailing, status) = match chosen {
            Some(s) => {
                let fill = s
                    .get("fill")
                    .or_else(|| s.get("carFill"))
                    .and_then(value_as_u64)
                    .unwrap_or(0)
                    .min(100) as u8;
                let time = get_str(s, &["time", "sailingTime", "departureTime"]).to_string();
                let is_cancelled = s
                    .get("isCancelled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let vessel_status = get_str(s, &["vesselStatus", "status"]);
                let status_str = if is_cancelled {
                    "CANCELLED".to_string()
                } else if !vessel_status.is_empty() {
                    vessel_status.to_string()
                } else {
                    "ON TIME".to_string()
                };
                (fill, time, status_str)
            }
            None => (0, String::new(), "NO SAILINGS".to_string()),
        };

        out.push(FerryTerminalStatus {
            id,
            route_name,
            terminal: terminal_key.to_ascii_uppercase(),
            lat_deg,
            lon_deg,
            fill_pct,
            next_sailing,
            status,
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

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn encode_tag(field: u32, wire_type: u8, out: &mut Vec<u8>) {
        encode_varint(((field as u64) << 3) | (wire_type as u64), out);
    }

    fn encode_len_delim(field: u32, payload: &[u8], out: &mut Vec<u8>) {
        encode_tag(field, 2, out);
        encode_varint(payload.len() as u64, out);
        out.extend_from_slice(payload);
    }

    fn encode_f32(field: u32, v: f32, out: &mut Vec<u8>) {
        encode_tag(field, 5, out);
        out.extend_from_slice(&v.to_le_bytes());
    }

    fn encode_uint(field: u32, v: u64, out: &mut Vec<u8>) {
        encode_tag(field, 0, out);
        encode_varint(v, out);
    }

    #[test]
    fn test_country_centroids() {
        assert!(country_iso2_centroid("US").is_some());
        assert!(country_iso2_centroid("de").is_some());
        assert!(country_iso2_centroid("JP").is_some());
        assert!(country_iso2_centroid("ZZ").is_none());
        assert!(country_iso2_centroid("").is_none());
    }

    #[test]
    fn test_parse_gdelt_export_tsv() {
        let make_row = |id: &str,
                        date: &str,
                        a1: &str,
                        a2: &str,
                        code: &str,
                        qc: &str,
                        gold: &str,
                        loc: &str,
                        lat: &str,
                        lon: &str,
                        url: &str| {
            let mut cols = vec![""; 61];
            cols[0] = id;
            cols[1] = date;
            cols[6] = a1;
            cols[16] = a2;
            cols[26] = code;
            cols[29] = qc;
            cols[30] = gold;
            cols[52] = loc;
            cols[56] = lat;
            cols[57] = lon;
            cols[60] = url;
            cols.join("\t")
        };

        let tsv = [
            make_row(
                "100",
                "20261220",
                "CIV",
                "GOV",
                "010",
                "1",
                "1.0",
                "Paris, France",
                "48.8566",
                "2.3522",
                "https://example.com/1",
            ),
            make_row(
                "101",
                "20261220",
                "MIL",
                "REB",
                "190",
                "4",
                "-9.5",
                "Kyiv, Ukraine",
                "50.4501",
                "30.5234",
                "https://example.com/2",
            ),
            // Same location as 101 with weaker score -> should deduplicate out
            make_row(
                "102",
                "20261220",
                "GOV",
                "MIL",
                "120",
                "3",
                "-4.0",
                "Kyiv, Ukraine",
                "50.4502",
                "30.5233",
                "https://example.com/3",
            ),
            // Invalid 0,0 coords -> skipped
            make_row(
                "103",
                "20261220",
                "USA",
                "CHN",
                "040",
                "1",
                "2.0",
                "Null Island",
                "0.0",
                "0.0",
                "https://example.com/4",
            ),
        ]
        .join("\n");

        let events = parse_gdelt_export_tsv(&tsv, 10);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].event_id, "101");
        assert_eq!(events[0].date_utc, "2026-12-20");
        assert_eq!(events[0].quad_class, 4);
        assert!((events[0].goldstein - (-9.5)).abs() < 1e-4);
        assert_eq!(events[1].event_id, "100");

        let capped = parse_gdelt_export_tsv(&tsv, 1);
        assert_eq!(capped.len(), 1);
        assert_eq!(capped[0].event_id, "101");
    }

    #[test]
    fn test_parse_tor_onionoo_exits_json() {
        let json = r#"{
            "relays": [
                {
                    "nickname": "SlowExit",
                    "fingerprint": "AAA111",
                    "running": true,
                    "flags": ["Exit", "Running"],
                    "country": "us",
                    "observed_bandwidth": 1000000
                },
                {
                    "nickname": "FastExit",
                    "fingerprint": "BBB222",
                    "running": true,
                    "flags": ["Exit", "Fast", "Running"],
                    "country": "de",
                    "latitude": 50.11,
                    "longitude": 8.68,
                    "observed_bandwidth": 50000000,
                    "as_name": "Hetzner"
                },
                {
                    "nickname": "GuardOnly",
                    "fingerprint": "CCC333",
                    "running": true,
                    "flags": ["Guard", "Running"],
                    "country": "fr",
                    "observed_bandwidth": 99999999
                }
            ]
        }"#;
        let nodes = parse_tor_onionoo_exits_json(json, 10);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].id, "tor:BBB222");
        assert_eq!(nodes[0].kind, "tor_exit");
        assert!((nodes[0].lat_deg - 50.11).abs() < 1e-3);
        assert_eq!(nodes[1].id, "tor:AAA111");
    }

    #[test]
    fn test_parse_ripe_atlas_probes_json() {
        let json = r#"{
            "results": [
                {
                    "id": 1001,
                    "country_code": "NL",
                    "asn_v4": 3333,
                    "is_anchor": false,
                    "geometry": { "type": "Point", "coordinates": [4.9041, 52.3676] },
                    "status": { "id": 1, "name": "Connected" }
                },
                {
                    "id": 1002,
                    "country_code": "DE",
                    "asn_v4": 24940,
                    "is_anchor": true,
                    "geometry": { "type": "Point", "coordinates": [11.5820, 48.1351] },
                    "status": { "id": 1, "name": "Connected" }
                },
                {
                    "id": 1003,
                    "country_code": "US",
                    "status": { "id": 2, "name": "Disconnected" }
                }
            ]
        }"#;
        let nodes = parse_ripe_atlas_probes_json(json, 10);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].id, "ripe:1002"); // anchor sorted first
        assert!((nodes[0].lat_deg - 48.1351).abs() < 1e-4);
        assert!((nodes[1].lon_deg - 4.9041).abs() < 1e-4);
    }

    #[test]
    fn test_parse_peeringdb_ix_json() {
        let json = r#"{
            "data": [
                { "id": 1, "name": "Small IX", "city": "Oslo", "country": "NO", "fac_count": 2, "net_count": 40 },
                { "id": 31, "name": "DE-CIX Frankfurt", "city": "Frankfurt", "country": "DE", "fac_count": 30, "net_count": 1050 }
            ]
        }"#;
        let nodes = parse_peeringdb_ix_json(json, 10);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].label, "DE-CIX Frankfurt");
        assert_eq!(nodes[0].kind, "ixp");
        assert!(nodes[0].detail.contains("1050 nets"));
    }

    #[test]
    fn test_parse_ransomware_live_json() {
        let json = r#"[
            { "victim": "Acme Corp", "group": "lockbit", "country": "US", "attackdate": "2026-12-19", "activity": "Manufacturing" },
            { "victim": "Beta Inc", "group": "alphv", "country": "US", "attackdate": "2026-12-20", "activity": "Healthcare" }
        ]"#;
        let nodes = parse_ransomware_live_json(json, 10);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].kind, "ransomware");
        // Deterministic jitter separates co-located same-country hits.
        assert!(
            (nodes[0].lat_deg - nodes[1].lat_deg).abs() > 1e-4
                || (nodes[0].lon_deg - nodes[1].lon_deg).abs() > 1e-4
        );
    }

    #[test]
    fn test_parse_feodo_botnet_json() {
        let json = r#"[
            { "ip_address": "198.51.100.7", "port": 8080, "malware": "QakBot", "country": "DE", "as_name": "Example AS" },
            { "ip_address": "198.51.100.7", "port": 8080, "malware": "QakBot", "country": "DE", "as_name": "Example AS" }
        ]"#;
        let nodes = parse_feodo_botnet_json(json, 10);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].id, "feodo:198.51.100.7:8080");
        assert!(nodes[0].label.contains("QakBot"));
    }

    #[test]
    fn test_parse_bitnodes_snapshot_json() {
        let json = r#"{
            "total_nodes": 3,
            "nodes": {
                "1.2.3.4:8333": [70016, "/Satoshi:27.0/", 1700000000, 3081, 870000, "", "Frankfurt", "DE", 50.11, 8.68, "Europe/Berlin", "AS24940", "Hetzner"],
                "5.6.7.8:8333": [70016, "/Satoshi:27.0/", 1700000000, 3081, 870000, "", "Frankfurt", "DE", 50.12, 8.69, "Europe/Berlin", "AS24940", "Hetzner"],
                "xyz.onion:8333": [70016, "/Satoshi:27.0/", 1700000000, 3081, 870000, null, null, null, 0.0, 0.0, null, "TOR", "Tor network"]
            }
        }"#;
        let (total, clusters) = parse_bitnodes_snapshot_json(json);
        assert_eq!(total, 3);
        assert_eq!(clusters.len(), 2);
        assert_eq!(clusters[0].country, "DE");
        assert_eq!(clusters[0].node_count, 2);
        assert_eq!(clusters[0].tor_count, 0);
        assert_eq!(clusters[1].country, "TOR");
        assert_eq!(clusters[1].node_count, 1);
        assert_eq!(clusters[1].tor_count, 1);
    }

    #[test]
    fn test_parse_mempool_lightning_json() {
        let json = r#"[
            { "publicKey": "02aaa", "alias": "Small", "channels": 200, "capacity": 1000000000, "iso_code": "US" },
            { "publicKey": "03bbb", "alias": "ACINQ", "channels": 1800, "capacity": 45000000000, "iso_code": "IE" }
        ]"#;
        let hubs = parse_mempool_lightning_json(json, 10);
        assert_eq!(hubs.len(), 2);
        assert_eq!(hubs[0].alias, "ACINQ");
        assert_eq!(hubs[0].capacity_sats, 45_000_000_000);
        assert_eq!(hubs[0].country, "IE");
    }

    #[test]
    fn test_decode_gtfs_rt_vehicle_positions_binary_protobuf() {
        // TripDescriptor: trip_id="T-42" (1), route_id="RED" (5)
        let mut trip = Vec::new();
        encode_len_delim(1, b"T-42", &mut trip);
        encode_len_delim(5, b"RED", &mut trip);

        // Position: lat=42.3601 (1), lon=-71.0589 (2), bearing=135.5 (3), speed=15.0 m/s -> 54.0 km/h (5)
        let mut pos = Vec::new();
        encode_f32(1, 42.3601, &mut pos);
        encode_f32(2, -71.0589, &mut pos);
        encode_f32(3, 135.5, &mut pos);
        encode_f32(5, 15.0, &mut pos);

        // VehicleDescriptor: id="V-99" (1), label="1827" (2)
        let mut vdesc = Vec::new();
        encode_len_delim(1, b"V-99", &mut vdesc);
        encode_len_delim(2, b"1827", &mut vdesc);

        // VehiclePosition: trip (1), position (2), timestamp=1700000123 (5), stop_id="70075" (7), vehicle (8)
        let mut vpos = Vec::new();
        encode_len_delim(1, &trip, &mut vpos);
        encode_len_delim(2, &pos, &mut vpos);
        encode_uint(5, 1_700_000_123, &mut vpos);
        encode_len_delim(7, b"70075", &mut vpos);
        encode_len_delim(8, &vdesc, &mut vpos);

        // FeedEntity: id="ent-1" (1), vehicle (4)
        let mut entity = Vec::new();
        encode_len_delim(1, b"ent-1", &mut entity);
        encode_len_delim(4, &vpos, &mut entity);

        // FeedMessage: dummy header (1), entity (2)
        let mut msg = Vec::new();
        encode_len_delim(1, b"\x0a\x032.0", &mut msg);
        encode_len_delim(2, &entity, &mut msg);

        let now = DateTime::<Utc>::from_timestamp(1_700_000_200, 0).unwrap();
        let trains = decode_gtfs_rt_vehicle_positions(
            &msg,
            "US",
            "MBTA Subway",
            "mbta-gtfs-rt",
            "MBTA",
            "us-mbta",
            now,
            50,
        );
        assert_eq!(trains.len(), 1);
        let t = &trains[0];
        assert_eq!(t.id, "us-mbta:V-99");
        assert_eq!(t.number, "RED");
        assert_eq!(t.route_name, "RED (1827)");
        assert_eq!(t.next_stop.as_deref(), Some("70075"));
        assert!((t.lat_deg - 42.3601).abs() < 1e-4);
        assert!((t.lon_deg - (-71.0589)).abs() < 1e-4);
        assert!((t.heading_deg - 135.5).abs() < 1e-2);
        assert!((t.speed_kmh - 54.0).abs() < 1e-2);
        assert_eq!(t.observed_at.timestamp(), 1_700_000_123);

        // Truncated bytes must never panic.
        let truncated = &msg[..msg.len() / 2];
        let _ = decode_gtfs_rt_vehicle_positions(
            truncated,
            "US",
            "MBTA Subway",
            "mbta-gtfs-rt",
            "MBTA",
            "us-mbta",
            now,
            50,
        );
    }

    #[test]
    fn test_parse_ttc_umoiq_json() {
        let json = r#"{
            "vehicle": [
                { "id": "4401", "routeTag": "504", "lat": "43.6532", "lon": "-79.3832", "heading": "90", "speedKmHr": "24", "secsSinceReport": "12" }
            ]
        }"#;
        let now = DateTime::<Utc>::from_timestamp(1_700_000_100, 0).unwrap();
        let trains = parse_ttc_umoiq_json(json, now, 10);
        assert_eq!(trains.len(), 1);
        assert_eq!(trains[0].id, "ca-ttc:4401");
        assert_eq!(trains[0].number, "504");
        assert_eq!(trains[0].category, TrainCategory::Metro);
        assert!((trains[0].speed_kmh - 24.0).abs() < 1e-3);
        assert_eq!(trains[0].observed_at.timestamp(), 1_700_000_088);
    }

    #[test]
    fn test_parse_bc_ferries_capacity_json() {
        let json = r#"{
            "routes": [
                {
                    "routeCode": "TSASWB",
                    "fromTerminalCode": "TSA",
                    "toTerminalCode": "SWB",
                    "sailings": [
                        { "time": "09:00 AM", "fill": 100, "isCancelled": true, "vesselStatus": "Cancelled" },
                        { "time": "10:00 AM", "fill": 78, "isCancelled": false, "vesselStatus": "On Time" }
                    ]
                }
            ]
        }"#;
        let statuses = parse_bc_ferries_capacity_json(json);
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].id, "bcferries:TSA-SWB");
        assert_eq!(statuses[0].fill_pct, 78);
        assert_eq!(statuses[0].next_sailing, "10:00 AM");
        assert_eq!(statuses[0].status, "On Time");
        assert!((statuses[0].lat_deg - 49.0067).abs() < 1e-3);
    }
}
