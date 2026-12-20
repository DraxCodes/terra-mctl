//! Real-time global rail tracking & line status parsers:
//! 1. Fintraffic Digitraffic (Finland) live GPS train locations
//! 2. MBTA / MassDOT (Boston, US) GTFS-RT rail vehicle positions
//! 3. Iarnród Éireann / Irish Rail (Ireland) live XML train positions
//! 4. Entur (Norway) SIRI-VM XML real-time rail/metro/tram vehicles
//! 5. Amtraker (US & Canada) Amtrak & VIA Rail live train telemetry
//! 6. Transport for London (UK) Live Arrivals (Elizabeth Line, Tube, Overground, DLR) & Line Status
//! 7. VBB / HAFAS Radar (Germany — ICE, RE, RB, S-Bahn, U-Bahn)
//! 8. SEPTA Regional Rail TrainView (Philadelphia, US)

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::geodesy::{dead_reckon, haversine_km};

const DIGITRAFFIC_MAX_AGE_SECS: i64 = 1800;
const MBTA_MAX_AGE_SECS: i64 = 1800;
const ENTUR_MAX_AGE_SECS: i64 = 1800;
const AMTRAKER_MAX_AGE_SECS: i64 = 3600;
const MIN_DEAD_RECKON_SPEED_KMH: f32 = 2.0;
const FULL_SPEED_DEAD_RECKON_SECS: f64 = 120.0;
const MAX_DEAD_RECKON_SECS: f64 = 360.0;
const MIN_HEADING_MOVE_M: f64 = 15.0;
const SPEED_PRESERVE_WINDOW_SECS: f64 = 95.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrainCategory {
    HighSpeed,
    InterCity,
    Regional,
    Commuter,
    Metro,
    Freight,
}

impl TrainCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::HighSpeed => "HIGH-SPEED RAIL",
            Self::InterCity => "INTERCITY",
            Self::Regional => "REGIONAL",
            Self::Commuter => "COMMUTER RAIL",
            Self::Metro => "METRO / TRAM",
            Self::Freight => "FREIGHT",
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::HighSpeed => 0,
            Self::InterCity => 1,
            Self::Regional => 2,
            Self::Commuter => 3,
            Self::Metro => 4,
            Self::Freight => 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Train {
    /// Globally unique identifier, e.g. `"fi:11"`, `"no:VYG:RE20:..."`, `"us-mbta:y1827"`.
    pub id: String,
    /// Train number or short service code, e.g. `"IC 11"`, `"P523"`, `"1"`, `"CR-1827"`.
    pub number: String,
    /// Human-readable route or service name, e.g. `"Sunset Limited"`, `"Cobh to Cork"`, `"RE20"`.
    pub route_name: String,
    /// Operating agency/company, e.g. `"VR (Digitraffic)"`, `"Vy / Entur"`, `"MBTA"`.
    pub operator: String,
    /// ISO-3166-1 alpha-2 country code, e.g. `"FI"`, `"NO"`, `"US"`, `"CA"`, `"IE"`, `"GB"`.
    pub country: String,
    pub category: TrainCategory,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub speed_kmh: f32,
    /// Compass bearing in degrees (0..360, North = 0 clockwise).
    pub heading_deg: f32,
    pub delay_secs: Option<i32>,
    pub next_stop: Option<String>,
    pub destination: Option<String>,
    pub status_text: String,
    pub observed_at: DateTime<Utc>,
    pub source: String,
    pub attribution: String,
}

impl Train {
    /// Dead-reckon position along `heading_deg` at `speed_kmh` for elapsed seconds
    /// up to `MAX_DEAD_RECKON_SECS` (full velocity for the first 120 s, then smoothly damped
    /// at 55% up to 360 s so slower-ticking feeds like Amtrak keep gliding without overshooting).
    /// Latitude is clamped to `[-85.0, 85.0]` and longitude is wrapped to `[-180.0, 180.0]`.
    pub fn current_position(&self, now: DateTime<Utc>) -> (f64, f64) {
        let base_lat = self.lat_deg.clamp(-85.0, 85.0);
        let base_lon = wrap_lon(self.lon_deg);

        if !self.speed_kmh.is_finite() || self.speed_kmh <= MIN_DEAD_RECKON_SPEED_KMH {
            return (base_lat, base_lon);
        }

        let dt_raw = ((now - self.observed_at).num_milliseconds() as f64 / 1000.0)
            .clamp(0.0, MAX_DEAD_RECKON_SECS);
        let eff_dt = dt_raw.min(FULL_SPEED_DEAD_RECKON_SECS)
            + (dt_raw - FULL_SPEED_DEAD_RECKON_SECS).max(0.0) * 0.55;
        let speed_mps = (self.speed_kmh as f64) / 3.6;
        let heading = normalize_heading(self.heading_deg as f64) as f64;

        let (lat, lon) = dead_reckon(base_lat, base_lon, speed_mps, heading, eff_dt);
        (lat.clamp(-85.0, 85.0), wrap_lon(lon))
    }

    pub fn is_fresh(&self, now: DateTime<Utc>, max_age_secs: i64) -> bool {
        (now - self.observed_at).num_seconds() <= max_age_secs
    }
}

/// Service status marker for metropolitan/national rail lines (e.g. Transport for London).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RailLineStatus {
    /// Globally unique line identifier, e.g. `"tfl:elizabeth"`.
    pub id: String,
    pub line_name: String,
    /// Transit mode, e.g. `"tube"`, `"elizabeth-line"`, `"overground"`, `"dlr"`, `"national-rail"`.
    pub mode_name: String,
    /// TfL status severity (10 = Good Service, lower values indicate more severe disruption).
    pub severity: i32,
    pub status_desc: String,
    pub reason: Option<String>,
    /// Deterministic London hub coordinate so lines can be plotted and clicked individually.
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub updated_at: DateTime<Utc>,
    pub attribution: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayTrainsBundle {
    pub updated_unix: i64,
    pub source: String,
    pub trains: Vec<Train>,
    pub line_statuses: Vec<RailLineStatus>,
    pub provider_counts: Vec<(String, usize)>,
}

// ---------------------------------------------------------------------------
// Heading & speed inference across polls
// ---------------------------------------------------------------------------

/// Compute true compass bearing and speed (km/h) for trains across consecutive polls:
/// - Infers heading for feeds without bearing (Digitraffic, Irish Rail, or zero-heading rows)
///   when a train moves more than 15 m, or preserves the prior heading when stopped.
/// - Infers speed (km/h) from position delta / dt for feeds that omit speed (Entur, Irish Rail,
///   SEPTA, or zero-speed moving rows), with exponential smoothing.
/// - Preserves prior velocity & fix timestamp across unchanged fast polls (< 95 s) so trains
///   keep gliding smoothly without snapping backward between upstream GPS ticks.
pub fn infer_headings_from_previous(prev: &[Train], next: &mut [Train]) {
    if prev.is_empty() || next.is_empty() {
        return;
    }
    let prev_by_id: HashMap<&str, &Train> = prev.iter().map(|t| (t.id.as_str(), t)).collect();

    for train in next.iter_mut() {
        let Some(old) = prev_by_id.get(train.id.as_str()) else {
            continue;
        };

        let dist_m = haversine_km(old.lat_deg, old.lon_deg, train.lat_deg, train.lon_deg) * 1000.0;
        let dt_secs = (train.observed_at - old.observed_at).num_milliseconds() as f64 / 1000.0;

        let feed_lacks_heading = matches!(train.source.as_str(), "digitraffic" | "irish-rail")
            || train.heading_deg.abs() < 1e-3;
        let feed_lacks_speed = matches!(
            train.source.as_str(),
            "entur-siri-vm" | "irish-rail" | "septa"
        );
        let same_fix_ts = dt_secs.abs() <= 1.0;

        if dist_m > MIN_HEADING_MOVE_M {
            if feed_lacks_heading {
                train.heading_deg =
                    initial_bearing_deg(old.lat_deg, old.lon_deg, train.lat_deg, train.lon_deg);
            }
            if (feed_lacks_speed || train.speed_kmh <= MIN_DEAD_RECKON_SPEED_KMH)
                && (2.0..=900.0).contains(&dt_secs)
            {
                let raw_kmh = ((dist_m / dt_secs) * 3.6).clamp(8.0, 260.0) as f32;
                let smooth_kmh = if old.speed_kmh.is_finite()
                    && old.speed_kmh > MIN_DEAD_RECKON_SPEED_KMH
                {
                    (old.speed_kmh * 0.35 + raw_kmh * 0.65).clamp(8.0, 260.0)
                } else {
                    raw_kmh
                };
                train.speed_kmh = smooth_kmh;
                if train.status_text == "Running" {
                    train.status_text = format!("Running (~{:.0} km/h)", smooth_kmh);
                }
            }
        } else {
            if feed_lacks_heading && old.heading_deg.is_finite() && old.heading_deg.abs() >= 1e-3 {
                train.heading_deg = normalize_heading(old.heading_deg as f64);
            }
            // Upstream GPS hasn't emitted a new coordinate yet: keep cruising smoothly until
            // genuinely stationary (> 95 s without moving) instead of freezing or snapping back.
            if (feed_lacks_speed || same_fix_ts)
                && train.speed_kmh <= MIN_DEAD_RECKON_SPEED_KMH
                && old.speed_kmh.is_finite()
                && old.speed_kmh > MIN_DEAD_RECKON_SPEED_KMH
                && dt_secs >= -1.0
                && dt_secs < SPEED_PRESERVE_WINDOW_SECS
            {
                train.speed_kmh = old.speed_kmh;
                train.observed_at = old.observed_at;
                if train.status_text == "Running" {
                    train.status_text = format!("Running (~{:.0} km/h)", old.speed_kmh);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 1. Fintraffic Digitraffic (Finland)
// ---------------------------------------------------------------------------

/// Parse Fintraffic Digitraffic `/train-locations/latest` GeoJSON array.
pub fn parse_digitraffic_trains(json: &str, now: DateTime<Utc>) -> Vec<Train> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(coords) = item
            .get("location")
            .and_then(|l| l.get("coordinates"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        if coords.len() < 2 {
            continue;
        }
        let (Some(lon_deg), Some(lat_deg)) = (coords[0].as_f64(), coords[1].as_f64()) else {
            continue;
        };
        if !is_valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let Some(observed_at) = item
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_utc)
        else {
            continue;
        };
        if is_stale(observed_at, now, DIGITRAFFIC_MAX_AGE_SECS) {
            continue;
        }

        let train_num = match item.get("trainNumber") {
            Some(Value::Number(n)) => n
                .as_u64()
                .map(|v| v.to_string())
                .or_else(|| n.as_i64().map(|v| v.to_string())),
            Some(Value::String(s)) => non_empty_owned(s),
            _ => None,
        };
        let Some(train_num) = train_num else {
            continue;
        };

        let speed_kmh = item
            .get("speed")
            .and_then(Value::as_f64)
            .map(|s| s.max(0.0) as f32)
            .unwrap_or(0.0);

        let category = if speed_kmh >= 180.0 {
            TrainCategory::HighSpeed
        } else if speed_kmh >= 100.0 {
            TrainCategory::InterCity
        } else {
            TrainCategory::Regional
        };

        let status_text = if speed_kmh > MIN_DEAD_RECKON_SPEED_KMH {
            format!("Running ({:.0} km/h)", speed_kmh)
        } else {
            "Stopped".to_string()
        };

        out.push(Train {
            id: format!("fi:{train_num}"),
            number: train_num.clone(),
            route_name: format!("Train {train_num}"),
            operator: "VR (Digitraffic)".to_string(),
            country: "FI".to_string(),
            category,
            lat_deg,
            lon_deg,
            speed_kmh,
            heading_deg: 0.0,
            delay_secs: None,
            next_stop: None,
            destination: None,
            status_text,
            observed_at,
            source: "digitraffic".to_string(),
            attribution: "Fintraffic Digitraffic (CC BY 4.0)".to_string(),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 2. MBTA / MassDOT GTFS-RT (Boston, US)
// ---------------------------------------------------------------------------

/// Parse MBTA GTFS-RT `VehiclePositions.json` payload, keeping only rail routes.
pub fn parse_mbta_rail(json: &str, now: DateTime<Utc>) -> Vec<Train> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let header_ts = root
        .get("header")
        .and_then(|h| h.get("timestamp"))
        .and_then(parse_unix_ts);

    let Some(entities) = root.get("entity").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(entities.len());
    for entity in entities {
        let Some(vehicle) = entity.get("vehicle") else {
            continue;
        };
        let Some(route_id) = vehicle
            .get("trip")
            .and_then(|t| t.get("route_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !is_mbta_rail_route(route_id) {
            continue;
        }

        let Some(pos) = vehicle.get("position") else {
            continue;
        };
        let (Some(lat_deg), Some(lon_deg)) = (
            pos.get("latitude").and_then(Value::as_f64),
            pos.get("longitude").and_then(Value::as_f64),
        ) else {
            continue;
        };
        if !is_valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let Some(observed_at) = vehicle
            .get("timestamp")
            .and_then(parse_unix_ts)
            .or(header_ts)
        else {
            continue;
        };
        if is_stale(observed_at, now, MBTA_MAX_AGE_SECS) {
            continue;
        }

        let veh_desc = vehicle.get("vehicle");
        let veh_id = veh_desc
            .and_then(|v| v.get("id"))
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .or_else(|| {
                entity
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(non_empty_owned)
            });
        let Some(veh_id) = veh_id else {
            continue;
        };

        let label = veh_desc
            .and_then(|v| v.get("label"))
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .unwrap_or_else(|| route_id.to_string());

        let speed_kmh = pos
            .get("speed")
            .and_then(Value::as_f64)
            .map(|mps| (mps.max(0.0) * 3.6) as f32)
            .unwrap_or(0.0);
        let heading_deg = pos
            .get("bearing")
            .and_then(Value::as_f64)
            .map(normalize_heading)
            .unwrap_or(0.0);

        let category = if route_id.starts_with("CR-") {
            TrainCategory::Commuter
        } else {
            TrainCategory::Metro
        };

        let route_name = mbta_route_display_name(route_id);
        let next_stop = vehicle
            .get("stop_id")
            .and_then(Value::as_str)
            .and_then(non_empty_owned);

        let status_text = match vehicle.get("current_status").and_then(Value::as_str) {
            Some("IN_TRANSIT_TO") => "In Transit".to_string(),
            Some("STOPPED_AT") => "Stopped at station".to_string(),
            Some("INCOMING_AT") => "Approaching station".to_string(),
            Some(other) if !other.trim().is_empty() => other.trim().replace('_', " "),
            _ => "Running".to_string(),
        };

        out.push(Train {
            id: format!("us-mbta:{veh_id}"),
            number: label,
            route_name,
            operator: "MBTA".to_string(),
            country: "US".to_string(),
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
            source: "mbta-gtfs-rt".to_string(),
            attribution: "MBTA / MassDOT Open Data".to_string(),
        });
    }
    out
}

fn is_mbta_rail_route(route_id: &str) -> bool {
    route_id.starts_with("CR-")
        || route_id.starts_with("Green-")
        || matches!(route_id, "Red" | "Orange" | "Blue" | "Mattapan")
}

fn mbta_route_display_name(route_id: &str) -> String {
    match route_id {
        "Red" => "Red Line".to_string(),
        "Orange" => "Orange Line".to_string(),
        "Blue" => "Blue Line".to_string(),
        "Mattapan" => "Mattapan Line".to_string(),
        _ => route_id.to_string(),
    }
}

// ---------------------------------------------------------------------------
// 3. Iarnród Éireann / Irish Rail (Ireland)
// ---------------------------------------------------------------------------

/// Parse Iarnród Éireann `getCurrentTrainsXML` response.
pub fn parse_irish_rail_xml(xml: &str, now: DateTime<Utc>) -> Vec<Train> {
    let blocks = extract_xml_blocks(xml, "objTrainPositions");
    let mut out = Vec::with_capacity(blocks.len());

    for block in blocks {
        let Some(lat_deg) = extract_xml_tag(block, "TrainLatitude").and_then(|s| s.parse().ok())
        else {
            continue;
        };
        let Some(lon_deg) = extract_xml_tag(block, "TrainLongitude").and_then(|s| s.parse().ok())
        else {
            continue;
        };
        if !is_valid_lat_lon(lat_deg, lon_deg) || (lat_deg.abs() < 1.0 && lon_deg.abs() < 1.0) {
            continue;
        }

        let Some(train_code) = extract_xml_tag(block, "TrainCode").and_then(|s| non_empty_owned(&s))
        else {
            continue;
        };

        let raw_status = extract_xml_tag(block, "TrainStatus").unwrap_or_default();
        let direction = extract_xml_tag(block, "Direction").unwrap_or_default();
        let public_msg = extract_xml_tag(block, "PublicMessage").unwrap_or_default();

        // Irish Rail sometimes emits literal `\n` escape sequences inside PublicMessage.
        let normalized_msg = public_msg.replace("\\n", "\n");
        let msg_lines: Vec<&str> = normalized_msg
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();

        let route_name = msg_lines
            .iter()
            .skip(1)
            .copied()
            .find(|line| line.contains(" to ") || line.contains(" - "))
            .or_else(|| msg_lines.get(1).copied())
            .filter(|line| !line.eq_ignore_ascii_case(&train_code))
            .map(str::to_string)
            .or_else(|| non_empty_owned(&direction))
            .unwrap_or_else(|| train_code.clone());

        let destination = if let Some(rest) = direction
            .strip_prefix("To ")
            .or_else(|| direction.strip_prefix("to "))
        {
            non_empty_owned(rest)
        } else if let Some((_, dest)) = route_name.split_once(" to ") {
            non_empty_owned(dest.split('(').next().unwrap_or(dest))
        } else {
            non_empty_owned(&direction)
        };

        let status_text = match raw_status.trim() {
            "R" => "Running".to_string(),
            "N" => "Not yet running".to_string(),
            "T" => "Terminated".to_string(),
            other if !other.is_empty() => other.to_string(),
            _ => "Running".to_string(),
        };

        let delay_secs = parse_irish_delay_secs(&normalized_msg);

        let category = match train_code.chars().next() {
            Some('A') => TrainCategory::InterCity,
            Some('E') | Some('D') => TrainCategory::Commuter,
            Some('F') => TrainCategory::Freight,
            _ => TrainCategory::Regional,
        };

        out.push(Train {
            id: format!("ie:{train_code}"),
            number: train_code,
            route_name,
            operator: "Iarnród Éireann".to_string(),
            country: "IE".to_string(),
            category,
            lat_deg,
            lon_deg,
            speed_kmh: 0.0,
            heading_deg: 0.0,
            delay_secs,
            next_stop: None,
            destination,
            status_text,
            observed_at: now,
            source: "irish-rail".to_string(),
            attribution: "Iarnród Éireann / Irish Rail".to_string(),
        });
    }
    out
}

fn parse_irish_delay_secs(msg: &str) -> Option<i32> {
    let lower = msg.to_ascii_lowercase();
    for (idx, _) in lower.match_indices("min") {
        let before = lower[..idx].trim_end();
        let digits: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if let Ok(mins) = digits.parse::<i32>() {
            let after = &lower[idx..];
            if after.contains("late") {
                return Some(mins.abs() * 60);
            }
            if after.contains("early") {
                return Some(-(mins.abs() * 60));
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 4. Entur SIRI-VM (Norway)
// ---------------------------------------------------------------------------

/// Parse Entur Norway SIRI-VM XML feed, keeping only rail/metro/tram vehicles.
pub fn parse_entur_siri_vm(xml: &str, now: DateTime<Utc>) -> Vec<Train> {
    let blocks = extract_xml_blocks(xml, "VehicleActivity");
    let mut out = Vec::with_capacity(blocks.len());

    for block in blocks {
        let recorded_at = extract_xml_tag(block, "RecordedAtTime").and_then(|s| parse_rfc3339_utc(&s));
        let Some(observed_at) = recorded_at else {
            continue;
        };
        if is_stale(observed_at, now, ENTUR_MAX_AGE_SECS) {
            continue;
        }

        let journey = extract_xml_blocks(block, "MonitoredVehicleJourney")
            .into_iter()
            .next()
            .unwrap_or(block);

        let data_source = extract_xml_tag(journey, "DataSource").unwrap_or_default();
        let data_source_upper = data_source.to_ascii_uppercase();
        let mode_lower = extract_xml_tag(journey, "VehicleMode")
            .unwrap_or_default()
            .to_ascii_lowercase();

        let is_rail_operator = matches!(data_source_upper.as_str(), "VYG" | "GOA" | "SJN");
        let keep = matches!(mode_lower.as_str(), "rail" | "metro" | "tram")
            || (mode_lower.is_empty() && is_rail_operator);
        if !keep {
            continue;
        }

        let loc_block = extract_xml_blocks(journey, "VehicleLocation")
            .into_iter()
            .next()
            .unwrap_or(journey);
        let Some(lat_deg) = extract_xml_tag(loc_block, "Latitude").and_then(|s| s.parse().ok())
        else {
            continue;
        };
        let Some(lon_deg) = extract_xml_tag(loc_block, "Longitude").and_then(|s| s.parse().ok())
        else {
            continue;
        };
        if !is_valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let line_ref = extract_xml_tag(journey, "LineRef").unwrap_or_default();
        let short_line = line_ref
            .rsplit(':')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("")
            .to_string();

        let vehicle_ref = extract_xml_tag(journey, "VehicleRef")
            .or_else(|| extract_xml_tag(journey, "DatedVehicleJourneyRef"))
            .or_else(|| extract_xml_tag(journey, "JourneyCode"))
            .unwrap_or_default();
        if vehicle_ref.is_empty() && short_line.is_empty() {
            continue;
        }

        let ds_id = if data_source_upper.is_empty() {
            "NO"
        } else {
            data_source_upper.as_str()
        };
        let id = if short_line.is_empty() {
            format!("no:{ds_id}:{vehicle_ref}")
        } else if vehicle_ref.is_empty() {
            format!("no:{ds_id}:{short_line}")
        } else {
            format!("no:{ds_id}:{short_line}:{vehicle_ref}")
        };

        let heading_deg = extract_xml_tag(journey, "Bearing")
            .and_then(|s| s.parse::<f64>().ok())
            .map(normalize_heading)
            .unwrap_or(0.0);
        let delay_secs = extract_xml_tag(journey, "Delay").and_then(|s| parse_iso8601_duration_secs(&s));
        let destination = extract_xml_tag(journey, "DestinationName").and_then(|s| non_empty_owned(&s));

        let operator = match data_source_upper.as_str() {
            "VYG" => "Vy / Entur".to_string(),
            "GOA" => "Go-Ahead / Entur".to_string(),
            "SJN" => "SJ Norge / Entur".to_string(),
            "FLT" => "Flytoget / Entur".to_string(),
            "RUT" => "Ruter / Entur".to_string(),
            "SKY" => "Skyss / Entur".to_string(),
            "ATB" => "AtB / Entur".to_string(),
            "" => "Entur".to_string(),
            other => format!("{other} / Entur"),
        };

        let upper_line = short_line.to_ascii_uppercase();
        let category = if matches!(mode_lower.as_str(), "metro" | "tram") {
            TrainCategory::Metro
        } else if upper_line.starts_with("FLY") {
            TrainCategory::HighSpeed
        } else if upper_line.starts_with('F') && upper_line.len() <= 3 {
            TrainCategory::InterCity
        } else if upper_line.starts_with('L') {
            TrainCategory::Commuter
        } else {
            TrainCategory::Regional
        };

        let status_text = match delay_secs {
            Some(d) if d >= 60 => format!("{}m late", d / 60),
            Some(d) if d <= -60 => format!("{}m early", (-d) / 60),
            Some(_) => "On time".to_string(),
            None => "Running".to_string(),
        };

        let number = if !short_line.is_empty() {
            short_line.clone()
        } else {
            vehicle_ref
        };
        let route_name = if !short_line.is_empty() {
            short_line
        } else {
            destination.clone().unwrap_or_else(|| number.clone())
        };

        out.push(Train {
            id,
            number,
            route_name,
            operator,
            country: "NO".to_string(),
            category,
            lat_deg,
            lon_deg,
            speed_kmh: 0.0,
            heading_deg,
            delay_secs,
            next_stop: None,
            destination,
            status_text,
            observed_at,
            source: "entur-siri-vm".to_string(),
            attribution: "Entur / NLOD (Norway)".to_string(),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 5. Amtraker (Amtrak & VIA Rail, US & Canada)
// ---------------------------------------------------------------------------

/// Parse Amtraker `/v3/trains` JSON object mapping train number -> array of active train objects.
pub fn parse_amtraker_trains(json: &str, now: DateTime<Utc>) -> Vec<Train> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (train_key, entry) in map {
        let Some(instances) = entry.as_array() else {
            continue;
        };
        for item in instances {
            let state = item
                .get("trainState")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if state.eq_ignore_ascii_case("Completed")
                || state.eq_ignore_ascii_case("Predeparture")
            {
                continue;
            }

            let (Some(lat_deg), Some(lon_deg)) = (
                item.get("lat").and_then(Value::as_f64),
                item.get("lon").and_then(Value::as_f64),
            ) else {
                continue;
            };
            if !is_valid_lat_lon(lat_deg, lon_deg) {
                continue;
            }

            let Some(observed_at) = item.get("updatedAt").and_then(parse_unix_ts) else {
                continue;
            };
            if is_stale(observed_at, now, AMTRAKER_MAX_AGE_SECS) {
                continue;
            }

            let provider = item.get("provider").and_then(Value::as_str).unwrap_or("");
            let is_via = provider.eq_ignore_ascii_case("Via");
            let (country, operator, id_prefix) = if is_via {
                ("CA", "VIA Rail", "ca-via")
            } else {
                ("US", "Amtrak", "us-amtrak")
            };

            let train_num = item
                .get("trainNum")
                .and_then(value_to_string)
                .unwrap_or_else(|| train_key.clone());
            let train_id = item
                .get("trainID")
                .and_then(value_to_string)
                .unwrap_or_else(|| train_num.clone());

            let route_name = item
                .get("routeName")
                .and_then(Value::as_str)
                .and_then(non_empty_owned)
                .unwrap_or_else(|| format!("Train {train_num}"));

            let speed_kmh = item
                .get("velocity")
                .and_then(Value::as_f64)
                .map(|mph| (mph.max(0.0) * 1.609_34) as f32)
                .unwrap_or(0.0);

            let heading_deg = match item.get("heading") {
                Some(Value::Number(n)) => n.as_f64().map(normalize_heading).unwrap_or(0.0),
                Some(Value::String(s)) => parse_cardinal_heading(s).unwrap_or(0.0),
                _ => 0.0,
            };

            let destination = item
                .get("destName")
                .and_then(Value::as_str)
                .and_then(non_empty_owned);

            let (next_stop, delay_secs) = extract_amtraker_next_stop_and_delay(item);

            let route_lower = route_name.to_ascii_lowercase();
            let category = if route_lower.contains("acela") {
                TrainCategory::HighSpeed
            } else if route_lower.contains("regional")
                || route_lower.contains("surfliner")
                || route_lower.contains("corridor")
                || route_lower.contains("keystone")
                || route_lower.contains("downeaster")
            {
                TrainCategory::Regional
            } else {
                TrainCategory::InterCity
            };

            let status_text = if !state.is_empty() {
                state.to_string()
            } else {
                "Running".to_string()
            };

            out.push(Train {
                id: format!("{id_prefix}:{train_id}"),
                number: train_num,
                route_name,
                operator: operator.to_string(),
                country: country.to_string(),
                category,
                lat_deg,
                lon_deg,
                speed_kmh,
                heading_deg,
                delay_secs,
                next_stop,
                destination,
                status_text,
                observed_at,
                source: "amtraker".to_string(),
                attribution: "Amtraker / Amtrak & VIA Rail".to_string(),
            });
        }
    }
    out
}

fn extract_amtraker_next_stop_and_delay(item: &Value) -> (Option<String>, Option<i32>) {
    let Some(stations) = item.get("stations").and_then(Value::as_array) else {
        return (None, None);
    };

    let target = stations
        .iter()
        .find(|s| {
            matches!(
                s.get("status").and_then(Value::as_str),
                Some("Enroute") | Some("Active") | Some("Station")
            )
        })
        .or_else(|| {
            stations.iter().find(|s| {
                s.get("status")
                    .and_then(Value::as_str)
                    .map(|st| !st.eq_ignore_ascii_case("Departed"))
                    .unwrap_or(false)
            })
        });

    let Some(station) = target else {
        return (None, None);
    };

    let next_stop = station
        .get("name")
        .or_else(|| station.get("stationName"))
        .or_else(|| station.get("code"))
        .and_then(Value::as_str)
        .and_then(non_empty_owned);

    let delay_secs = match (
        station.get("arr").and_then(Value::as_str).and_then(parse_rfc3339_utc),
        station.get("schArr").and_then(Value::as_str).and_then(parse_rfc3339_utc),
    ) {
        (Some(est), Some(sch)) => Some((est - sch).num_seconds().clamp(-86_400, 86_400) as i32),
        _ => None,
    };

    (next_stop, delay_secs)
}

// ---------------------------------------------------------------------------
// 6. Transport for London (TfL) Line Status
// ---------------------------------------------------------------------------

/// Parse Transport for London `/Line/Mode/.../Status` JSON array.
pub fn parse_tfl_line_status(json: &str, now: DateTime<Utc>) -> Vec<RailLineStatus> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(raw_id) = item
            .get("id")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
        else {
            continue;
        };
        let line_name = item
            .get("name")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .unwrap_or_else(|| raw_id.clone());
        let mode_name = item
            .get("modeName")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .unwrap_or_else(|| "tube".to_string());

        let (severity, status_desc, reason) = item
            .get("lineStatuses")
            .and_then(Value::as_array)
            .and_then(|statuses| {
                statuses.iter().min_by_key(|s| {
                    let sev = s
                        .get("statusSeverity")
                        .and_then(Value::as_i64)
                        .unwrap_or(10) as i32;
                    if sev == 10 {
                        100
                    } else {
                        sev
                    }
                })
            })
            .map(|st| {
                let sev = st
                    .get("statusSeverity")
                    .and_then(Value::as_i64)
                    .unwrap_or(10) as i32;
                let desc = st
                    .get("statusSeverityDescription")
                    .and_then(Value::as_str)
                    .and_then(non_empty_owned)
                    .unwrap_or_else(|| "Unknown".to_string());
                let rsn = st
                    .get("reason")
                    .and_then(Value::as_str)
                    .and_then(non_empty_owned);
                (sev, desc, rsn)
            })
            .unwrap_or((10, "Unknown".to_string(), None));

        let (lat_deg, lon_deg) = tfl_line_hub_coords(&raw_id, &mode_name);

        out.push(RailLineStatus {
            id: format!("tfl:{raw_id}"),
            line_name,
            mode_name,
            severity,
            status_desc,
            reason,
            lat_deg,
            lon_deg,
            updated_at: now,
            attribution: "Transport for London (OGL v2)".to_string(),
        });
    }
    out
}

/// Deterministic central London hub coordinates per TfL line ID so markers spread cleanly.
fn tfl_line_hub_coords(line_id: &str, mode_name: &str) -> (f64, f64) {
    match line_id.to_ascii_lowercase().as_str() {
        // London Underground
        "bakerloo" => (51.5226, -0.1571),          // Baker Street
        "central" => (51.5133, -0.0886),           // Bank
        "circle" => (51.5154, -0.1755),            // Paddington
        "district" => (51.4920, -0.1973),          // Earl's Court
        "hammersmith-city" => (51.4936, -0.2251),  // Hammersmith
        "jubilee" => (51.5036, -0.0195),           // Canary Wharf
        "metropolitan" => (51.5308, -0.1238),      // King's Cross
        "northern" => (51.5282, -0.1337),          // Euston
        "piccadilly" => (51.5113, -0.1281),        // Leicester Square
        "victoria" => (51.4952, -0.1441),          // Victoria
        "waterloo-city" => (51.5033, -0.1147),     // Waterloo
        // Elizabeth line, DLR, Overground, Tram
        "elizabeth" => (51.5206, -0.1053),         // Farringdon
        "dlr" => (51.5117, -0.0569),               // Shadwell / Limehouse corridor
        "london-overground" | "overground" => (51.4644, -0.1703), // Clapham Junction
        "liberty" => (51.5748, 0.1831),            // Romford
        "lioness" => (51.5523, -0.2968),           // Wembley Central
        "mildmay" => (51.5416, -0.0042),           // Stratford
        "suffragette" => (51.5396, 0.0810),        // Barking
        "weaver" => (51.5178, -0.0823),            // Liverpool Street
        "windrush" => (51.4682, -0.1680),          // Clapham Junction (East)
        "tram" => (51.3755, -0.0921),              // East Croydon
        // National Rail & regional operators
        "thameslink" => (51.5319, -0.1263),        // St Pancras
        "southeastern" | "south-eastern" => (51.5045, -0.0865), // London Bridge
        "southern" => (51.4930, -0.1425),          // Victoria (South)
        "south-western-railway" => (51.5015, -0.1125), // Waterloo (Main)
        "greater-anglia" => (51.5190, -0.0805),    // Liverpool Street (Main)
        "great-western-railway" => (51.5170, -0.1785), // Paddington (Main)
        "govia-thameslink-railway" => (51.5116, -0.1033), // Blackfriars
        "c2c" => (51.5117, -0.0785),               // Fenchurch Street
        "chiltern-railways" => (51.5225, -0.1631), // Marylebone
        "lner" => (51.5320, -0.1233),              // King's Cross (Main)
        "avanti-west-coast" => (51.5290, -0.1340), // Euston (Main)
        "london-northwestern-railway" => (51.5275, -0.1355), // Euston (NW)
        "east-midlands-railway" => (51.5325, -0.1245), // St Pancras (EMR)
        "heathrow-express" => (51.4713, -0.4543),  // Heathrow Central
        "stansted-express" => (51.5882, -0.0594),  // Tottenham Hale
        "grand-central" => (51.5335, -0.1220),
        "hull-trains" => (51.5342, -0.1248),
        "lumo" => (51.5301, -0.1210),
        other => {
            // Deterministic hash offset around the mode hub so unknown lines never overlap.
            let (base_lat, base_lon) = match mode_name.to_ascii_lowercase().as_str() {
                "elizabeth-line" => (51.5180, -0.1100),
                "overground" => (51.5300, -0.0750),
                "dlr" => (51.5050, -0.0250),
                "national-rail" => (51.5090, -0.1180),
                _ => (51.5074, -0.1278),
            };
            let hash = other
                .bytes()
                .fold(5381u32, |acc, b| acc.wrapping_mul(33).wrapping_add(b as u32));
            let dlat = ((hash % 100) as f64 - 50.0) * 0.0007;
            let dlon = (((hash / 100) % 100) as f64 - 50.0) * 0.0011;
            (base_lat + dlat, base_lon + dlon)
        }
    }
}

// ---------------------------------------------------------------------------
// 7. Transport for London (UK) Live Running Trains (StopPoints + Arrivals)
// ---------------------------------------------------------------------------

/// Parse a TfL `/Line/{ids}/StopPoints` JSON array into a lookup table from
/// `naptanId` / `id` / `stationNaptan` -> `(lat, lon)`.
pub fn parse_tfl_stop_points_json(json: &str) -> HashMap<String, (f64, f64)> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else {
        return HashMap::new();
    };
    let mut out = HashMap::with_capacity(items.len() * 2);
    for item in items {
        let (Some(lat), Some(lon)) = (
            item.get("lat").and_then(parse_f64_flexible),
            item.get("lon").and_then(parse_f64_flexible),
        ) else {
            continue;
        };
        if !is_valid_lat_lon(lat, lon) {
            continue;
        }
        for key in ["naptanId", "id", "stationNaptan"] {
            if let Some(s) = item.get(key).and_then(Value::as_str).and_then(non_empty_owned) {
                out.entry(s).or_insert((lat, lon));
            }
        }
    }
    out
}

struct TflPred {
    naptan_id: String,
    station_name: String,
    line_name: String,
    mode_name: String,
    destination: Option<String>,
    current_location: Option<String>,
    time_to_station: i64,
}

/// Parse a TfL `/Line/{ids}/Arrivals` JSON array using a cached StopPoints map into live
/// moving UK trains with interpolated track position, true bearing, and leg speed.
pub fn parse_tfl_arrivals_trains(
    json: &str,
    stops: &HashMap<String, (f64, f64)>,
    now: DateTime<Utc>,
) -> Vec<Train> {
    if stops.is_empty() {
        return Vec::new();
    }
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };

    let mut by_vehicle: HashMap<(String, String), Vec<TflPred>> = HashMap::new();
    for item in items {
        let Some(line_id) = item
            .get("lineId")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
        else {
            continue;
        };
        let Some(vehicle_id) = item
            .get("vehicleId")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
        else {
            continue;
        };
        let Some(naptan_id) = item
            .get("naptanId")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
        else {
            continue;
        };
        let Some(tts) = item.get("timeToStation").and_then(Value::as_i64) else {
            continue;
        };
        if !(0..=1800).contains(&tts) {
            continue;
        }
        let station_name = item
            .get("stationName")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .unwrap_or_else(|| naptan_id.clone());
        let line_name = item
            .get("lineName")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .unwrap_or_else(|| line_id.clone());
        let mode_name = item
            .get("modeName")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .unwrap_or_else(|| "tube".to_string());
        let destination = item
            .get("destinationName")
            .or_else(|| item.get("towards"))
            .and_then(Value::as_str)
            .and_then(non_empty_owned);
        let current_location = item
            .get("currentLocation")
            .and_then(Value::as_str)
            .and_then(non_empty_owned);

        by_vehicle
            .entry((line_id, vehicle_id))
            .or_default()
            .push(TflPred {
                naptan_id,
                station_name,
                line_name,
                mode_name,
                destination,
                current_location,
                time_to_station: tts,
            });
    }

    let mut out = Vec::with_capacity(by_vehicle.len());
    for ((line_id, vehicle_id), mut preds) in by_vehicle {
        preds.sort_by_key(|p| p.time_to_station);
        // Pick first stop with known coordinates that is actively approaching (<= 15 min)
        let Some((idx0, &(lat0, lon0))) = preds
            .iter()
            .enumerate()
            .find_map(|(i, p)| stops.get(&p.naptan_id).map(|c| (i, c)))
        else {
            continue;
        };
        let s0 = &preds[idx0];
        if s0.time_to_station > 900 {
            continue;
        }

        // Find next distinct stop down the line for exact track bearing & leg speed
        let s1_opt = preds[idx0 + 1..].iter().find_map(|p| {
            if p.naptan_id == s0.naptan_id {
                return None;
            }
            let &(lat1, lon1) = stops.get(&p.naptan_id)?;
            let dist_m = haversine_km(lat0, lon0, lat1, lon1) * 1000.0;
            (dist_m > 60.0).then_some((p, lat1, lon1, dist_m))
        });

        let default_kmh: f32 = match s0.mode_name.as_str() {
            "elizabeth-line" => 68.0,
            "overground" => 48.0,
            "dlr" => 40.0,
            _ => 38.0,
        };

        let (lat_deg, lon_deg, heading_deg, speed_kmh) = if let Some((s1, lat1, lon1, leg_m)) = s1_opt {
            let hdg = initial_bearing_deg(lat0, lon0, lat1, lon1);
            let dt_leg = (s1.time_to_station - s0.time_to_station) as f64;
            let spd = if dt_leg >= 15.0 {
                ((leg_m / dt_leg) * 3.6).clamp(22.0, 125.0) as f32
            } else {
                default_kmh
            };
            if s0.time_to_station <= 12 {
                (lat0, lon0, hdg, spd * 0.65)
            } else {
                let speed_mps = (spd as f64) / 3.6;
                let back_m = (speed_mps * (s0.time_to_station as f64).min(240.0)).min(leg_m * 0.85);
                let rev_hdg = ((hdg as f64) + 180.0).rem_euclid(360.0);
                let (ilat, ilon) = dead_reckon(lat0, lon0, back_m, rev_hdg, 1.0);
                (ilat.clamp(-85.0, 85.0), wrap_lon(ilon), hdg, spd)
            }
        } else {
            // Arriving at final terminus stop
            (lat0, lon0, 0.0, if s0.time_to_station > 20 { default_kmh * 0.5 } else { 0.0 })
        };

        let category = match s0.mode_name.as_str() {
            "elizabeth-line" => TrainCategory::Regional,
            "overground" => TrainCategory::Commuter,
            _ => TrainCategory::Metro,
        };

        let clean_next = s0
            .station_name
            .replace(" Underground Station", "")
            .replace(" Rail Station", "")
            .replace(" DLR Station", "")
            .trim()
            .to_string();
        let clean_dest = s0.destination.as_ref().map(|d| {
            d.replace(" Underground Station", "")
                .replace(" Rail Station", "")
                .replace(" DLR Station", "")
                .trim()
                .to_string()
        });

        let status_text = if let Some(ref loc) = s0.current_location {
            loc.clone()
        } else if s0.time_to_station <= 30 {
            format!("Approaching {clean_next}")
        } else {
            format!("Next: {clean_next} ({}m)", (s0.time_to_station + 30) / 60)
        };

        let short_num = if vehicle_id.len() > 6 {
            vehicle_id[vehicle_id.len() - 4..].to_string()
        } else {
            vehicle_id.clone()
        };

        out.push(Train {
            id: format!("gb-tfl:{line_id}:{vehicle_id}"),
            number: short_num,
            route_name: s0.line_name.clone(),
            operator: format!("TfL · {}", s0.line_name),
            country: "GB".to_string(),
            category,
            lat_deg,
            lon_deg,
            speed_kmh,
            heading_deg,
            delay_secs: None,
            next_stop: Some(clean_next),
            destination: clean_dest,
            status_text,
            observed_at: now,
            source: "tfl-arrivals".to_string(),
            attribution: "Transport for London Live Arrivals (OGL v2)".to_string(),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 8. VBB / HAFAS Live Rail Radar (Germany: ICE / RE / RB / S-Bahn / U-Bahn)
// ---------------------------------------------------------------------------

/// Parse `v6.vbb.transport.rest/radar` JSON payload, keeping only rail products
/// (`express`, `regional`, `suburban`, `subway`) and deriving heading & speed from stopovers.
pub fn parse_vbb_radar_trains(json: &str, now: DateTime<Utc>) -> Vec<Train> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(movements) = root.get("movements").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(movements.len());
    for m in movements {
        let Some(line) = m.get("line") else {
            continue;
        };
        let product = line
            .get("product")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(product.as_str(), "express" | "regional" | "suburban" | "subway") {
            continue;
        }

        let Some(loc) = m.get("location") else {
            continue;
        };
        let (Some(lat_deg), Some(lon_deg)) = (
            loc.get("latitude").and_then(parse_f64_flexible),
            loc.get("longitude").and_then(parse_f64_flexible),
        ) else {
            continue;
        };
        if !is_valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let Some(trip_id) = m
            .get("tripId")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
        else {
            continue;
        };

        let line_name = line
            .get("name")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .unwrap_or_else(|| product.to_uppercase());
        let operator = line
            .get("operator")
            .and_then(|o| o.get("name"))
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .unwrap_or_else(|| "DB / VBB".to_string());
        let destination = m
            .get("direction")
            .and_then(Value::as_str)
            .and_then(non_empty_owned);

        let default_kmh: f32 = match product.as_str() {
            "express" => 145.0,
            "regional" => 84.0,
            "suburban" => 52.0,
            _ => 36.0,
        };

        // Find the first upcoming stopover (>= now - 30s) to derive heading, speed, next stop, and delay.
        let mut next_stop: Option<String> = None;
        let mut delay_secs: Option<i32> = None;
        let mut heading_deg: f32 = 0.0;
        let mut speed_kmh: f32 = default_kmh;

        if let Some(stopovers) = m.get("nextStopovers").and_then(Value::as_array) {
            let mut prev_coords: Option<(f64, f64)> = None;
            let mut chosen: Option<(&Value, (f64, f64), Option<DateTime<Utc>>)> = None;
            for st in stopovers {
                let st_loc = st.get("stop").and_then(|s| s.get("location"));
                let coords = st_loc.and_then(|l| {
                    let la = l.get("latitude").and_then(parse_f64_flexible)?;
                    let lo = l.get("longitude").and_then(parse_f64_flexible)?;
                    is_valid_lat_lon(la, lo).then_some((la, lo))
                });
                let arr_dt = st
                    .get("arrival")
                    .or_else(|| st.get("plannedArrival"))
                    .or_else(|| st.get("departure"))
                    .or_else(|| st.get("plannedDeparture"))
                    .and_then(Value::as_str)
                    .and_then(parse_rfc3339_utc);

                if let Some(c) = coords {
                    if let Some(dt) = arr_dt {
                        if (dt - now).num_seconds() >= -30 {
                            chosen = Some((st, c, Some(dt)));
                            break;
                        }
                    }
                    prev_coords = Some(c);
                }
            }

            if let Some((st, (nlat, nlon), arr_dt)) = chosen {
                next_stop = st
                    .get("stop")
                    .and_then(|s| s.get("name"))
                    .and_then(Value::as_str)
                    .and_then(non_empty_owned);
                delay_secs = st
                    .get("arrivalDelay")
                    .or_else(|| st.get("departureDelay"))
                    .and_then(Value::as_i64)
                    .map(|d| d.clamp(-86_400, 86_400) as i32);

                let dist_m = haversine_km(lat_deg, lon_deg, nlat, nlon) * 1000.0;
                if dist_m > 40.0 {
                    heading_deg = initial_bearing_deg(lat_deg, lon_deg, nlat, nlon);
                    if let Some(dt) = arr_dt {
                        let eta_s = (dt - now).num_seconds() as f64;
                        if eta_s >= 15.0 && eta_s <= 3600.0 {
                            speed_kmh = ((dist_m / eta_s) * 3.6).clamp(20.0, 230.0) as f32;
                        }
                    }
                } else if let Some((plat, plon)) = prev_coords {
                    if haversine_km(plat, plon, nlat, nlon) * 1000.0 > 40.0 {
                        heading_deg = initial_bearing_deg(plat, plon, nlat, nlon);
                    }
                }
            }
        }

        let category = match product.as_str() {
            "express" => {
                if line_name.to_ascii_uppercase().starts_with("ICE") {
                    TrainCategory::HighSpeed
                } else {
                    TrainCategory::InterCity
                }
            }
            "regional" => TrainCategory::Regional,
            "suburban" => TrainCategory::Commuter,
            _ => TrainCategory::Metro,
        };

        let status_text = match delay_secs {
            Some(d) if d >= 60 => format!("{}m late", d / 60),
            Some(d) if d <= -60 => format!("{}m early", (-d) / 60),
            _ => format!("Running (~{:.0} km/h)", speed_kmh),
        };

        out.push(Train {
            id: format!("de-vbb:{trip_id}"),
            number: line_name.clone(),
            route_name: line_name,
            operator,
            country: "DE".to_string(),
            category,
            lat_deg,
            lon_deg,
            speed_kmh,
            heading_deg,
            delay_secs,
            next_stop,
            destination,
            status_text,
            observed_at: now,
            source: "vbb-radar".to_string(),
            attribution: "VBB / transport.rest (CC BY 3.0 DE)".to_string(),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 9. SEPTA Regional Rail TrainView (Philadelphia, US)
// ---------------------------------------------------------------------------

/// Parse SEPTA `https://www3.septa.org/api/TrainView/index.php` JSON array.
pub fn parse_septa_trainview_json(json: &str, now: DateTime<Utc>) -> Vec<Train> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let (Some(lat_deg), Some(lon_deg)) = (
            item.get("lat").and_then(parse_f64_flexible),
            item.get("lon").and_then(parse_f64_flexible),
        ) else {
            continue;
        };
        if !is_valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let Some(train_no) = item.get("trainno").and_then(value_to_string) else {
            continue;
        };
        let line = item
            .get("line")
            .and_then(Value::as_str)
            .and_then(non_empty_owned)
            .unwrap_or_else(|| format!("SEPTA {train_no}"));
        let destination = item
            .get("dest")
            .and_then(Value::as_str)
            .and_then(non_empty_owned);
        let next_stop = item
            .get("nextstop")
            .and_then(Value::as_str)
            .and_then(non_empty_owned);
        let heading_deg = item
            .get("heading")
            .and_then(parse_f64_flexible)
            .map(normalize_heading)
            .unwrap_or(0.0);
        let delay_secs = item
            .get("late")
            .and_then(parse_f64_flexible)
            .map(|mins| (mins.round() as i32) * 60);
        let status_text = match delay_secs {
            Some(d) if d >= 60 => format!("{}m late", d / 60),
            Some(d) if d <= -60 => format!("{}m early", (-d) / 60),
            _ => "Running".to_string(),
        };

        out.push(Train {
            id: format!("us-septa:{train_no}"),
            number: train_no,
            route_name: line,
            operator: "SEPTA Regional Rail".to_string(),
            country: "US".to_string(),
            category: TrainCategory::Commuter,
            lat_deg,
            lon_deg,
            speed_kmh: 0.0,
            heading_deg,
            delay_secs,
            next_stop,
            destination,
            status_text,
            observed_at: now,
            source: "septa".to_string(),
            attribution: "SEPTA Open Data".to_string(),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Minimal dependency-free XML helpers
// ---------------------------------------------------------------------------

/// Extract the inner slices of all `<tag ...>...</tag>` elements in `xml`.
/// Handles optional whitespace/attributes in the opening tag and skips self-closing tags.
fn extract_xml_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let mut blocks = Vec::new();
    let close_pat = format!("</{tag}>");
    let mut pos = 0;

    while pos < xml.len() {
        let Some((open_idx, content_start, self_closing)) = find_open_tag(&xml[pos..], tag) else {
            break;
        };
        let abs_content_start = pos + content_start;
        if self_closing {
            pos = abs_content_start;
            continue;
        }
        let Some(rel_close) = xml[abs_content_start..].find(&close_pat) else {
            // Unclosed tag; avoid infinite loop.
            pos = pos + open_idx + tag.len() + 1;
            continue;
        };
        let abs_close = abs_content_start + rel_close;
        blocks.push(&xml[abs_content_start..abs_close]);
        pos = abs_close + close_pat.len();
    }
    blocks
}

/// Extract trimmed, unescaped text content of the first `<tag ...>...</tag>` inside `block`.
fn extract_xml_tag(block: &str, tag: &str) -> Option<String> {
    let (_, content_start, self_closing) = find_open_tag(block, tag)?;
    if self_closing {
        return None;
    }
    let close_pat = format!("</{tag}>");
    let rel_close = block[content_start..].find(&close_pat)?;
    let mut inner = block[content_start..content_start + rel_close].trim();
    if let Some(stripped) = inner
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
    {
        inner = stripped.trim();
    }
    Some(unescape_xml(inner))
}

/// Locate `<tag>`, `<tag attr="...">`, or `<tag .../>` in `s`.
/// Returns `(tag_start, after_close_bracket, is_self_closing)`.
fn find_open_tag(s: &str, tag: &str) -> Option<(usize, usize, bool)> {
    let needle = format!("<{tag}");
    let mut search = 0;
    while let Some(rel) = s[search..].find(&needle) {
        let idx = search + rel;
        let after_name = idx + needle.len();
        let next_byte = s.as_bytes().get(after_name).copied();
        let valid_boundary = matches!(next_byte, Some(b'>') | Some(b'/') | Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n'));
        if valid_boundary {
            let gt_rel = s[after_name..].find('>')?;
            let gt_idx = after_name + gt_rel;
            let self_closing = s[after_name..gt_idx].trim_end().ends_with('/');
            return Some((idx, gt_idx + 1, self_closing));
        }
        search = after_name;
    }
    None
}

/// Unescape standard XML named and numeric character entities in a single pass.
fn unescape_xml(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        if let Some(semi) = after_amp.find(';') {
            let entity = &after_amp[..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                e if e.starts_with("#x") || e.starts_with("#X") => {
                    u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32)
                }
                e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after_amp[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// Parsing & geodesy utilities
// ---------------------------------------------------------------------------

/// Parse an ISO-8601 duration string (e.g. `"PT5M30S"`, `"-PT6M"`, `"P1DT2H"`) to signed seconds.
fn parse_iso8601_duration_secs(s: &str) -> Option<i32> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (sign, body) = if let Some(rest) = trimmed.strip_prefix('-') {
        (-1.0_f64, rest)
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (1.0_f64, rest)
    } else {
        (1.0_f64, trimmed)
    };
    let rest = body.strip_prefix('P').or_else(|| body.strip_prefix('p'))?;
    if rest.is_empty() {
        return None;
    }

    let mut in_time = false;
    let mut total_secs = 0.0_f64;
    let mut saw_component = false;
    let mut num_buf = String::new();

    for ch in rest.chars() {
        if ch == 'T' || ch == 't' {
            in_time = true;
            num_buf.clear();
            continue;
        }
        if ch.is_ascii_digit() || ch == '.' {
            num_buf.push(ch);
            continue;
        }
        if num_buf.is_empty() {
            return None;
        }
        let val = num_buf.parse::<f64>().ok()?;
        num_buf.clear();
        saw_component = true;
        match ch.to_ascii_uppercase() {
            'D' if !in_time => total_secs += val * 86_400.0,
            'W' if !in_time => total_secs += val * 604_800.0,
            'H' if in_time => total_secs += val * 3_600.0,
            'M' if in_time => total_secs += val * 60.0,
            'S' if in_time => total_secs += val,
            _ => return None,
        }
    }

    if !saw_component || !num_buf.is_empty() || !total_secs.is_finite() {
        return None;
    }
    Some((sign * total_secs).round().clamp(i32::MIN as f64, i32::MAX as f64) as i32)
}

fn parse_cardinal_heading(s: &str) -> Option<f32> {
    let trimmed = s.trim();
    if let Ok(deg) = trimmed.parse::<f64>() {
        return Some(normalize_heading(deg));
    }
    let deg = match trimmed.to_ascii_uppercase().as_str() {
        "N" | "NORTH" => 0.0,
        "NNE" => 22.5,
        "NE" | "NORTHEAST" => 45.0,
        "ENE" => 67.5,
        "E" | "EAST" => 90.0,
        "ESE" => 112.5,
        "SE" | "SOUTHEAST" => 135.0,
        "SSE" => 157.5,
        "S" | "SOUTH" => 180.0,
        "SSW" => 202.5,
        "SW" | "SOUTHWEST" => 225.0,
        "WSW" => 247.5,
        "W" | "WEST" => 270.0,
        "WNW" => 292.5,
        "NW" | "NORTHWEST" => 315.0,
        "NNW" => 337.5,
        _ => return None,
    };
    Some(deg)
}

fn initial_bearing_deg(lat1_deg: f64, lon1_deg: f64, lat2_deg: f64, lon2_deg: f64) -> f32 {
    let lat1 = lat1_deg.to_radians();
    let lat2 = lat2_deg.to_radians();
    let dlon = (lon2_deg - lon1_deg).to_radians();

    let y = dlon.sin() * lat2.cos();
    let x = lat1.cos() * lat2.sin() - lat1.sin() * lat2.cos() * dlon.cos();
    normalize_heading(y.atan2(x).to_degrees())
}

fn is_valid_lat_lon(lat: f64, lon: f64) -> bool {
    lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
        && !(lat.abs() < 1e-6 && lon.abs() < 1e-6)
}

fn wrap_lon(lon: f64) -> f64 {
    if !lon.is_finite() {
        return 0.0;
    }
    let mut wrapped = (lon + 180.0).rem_euclid(360.0) - 180.0;
    if wrapped == -180.0 && lon > 0.0 {
        wrapped = 180.0;
    }
    wrapped
}

fn normalize_heading(deg: f64) -> f32 {
    if !deg.is_finite() {
        return 0.0;
    }
    deg.rem_euclid(360.0) as f32
}

fn parse_rfc3339_utc(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s.trim())
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn parse_unix_ts(v: &Value) -> Option<DateTime<Utc>> {
    match v {
        Value::Number(n) => {
            let secs_or_ms = n.as_i64().or_else(|| n.as_f64().map(|f| f as i64))?;
            if secs_or_ms > 10_000_000_000 {
                DateTime::from_timestamp_millis(secs_or_ms)
            } else {
                DateTime::from_timestamp(secs_or_ms, 0)
            }
        }
        Value::String(s) => {
            if let Some(dt) = parse_rfc3339_utc(s) {
                return Some(dt);
            }
            let secs_or_ms = s.trim().parse::<i64>().ok()?;
            if secs_or_ms > 10_000_000_000 {
                DateTime::from_timestamp_millis(secs_or_ms)
            } else {
                DateTime::from_timestamp(secs_or_ms, 0)
            }
        }
        _ => None,
    }
}

fn is_stale(ts: DateTime<Utc>, now: DateTime<Utc>, max_age_secs: i64) -> bool {
    (now - ts).num_seconds() > max_age_secs
}

fn non_empty_owned(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn value_to_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => non_empty_owned(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn parse_f64_flexible(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn sample_now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-20T20:25:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn train_category_labels_and_codes() {
        assert_eq!(TrainCategory::HighSpeed.code(), 0);
        assert_eq!(TrainCategory::InterCity.code(), 1);
        assert_eq!(TrainCategory::Regional.code(), 2);
        assert_eq!(TrainCategory::Commuter.code(), 3);
        assert_eq!(TrainCategory::Metro.code(), 4);
        assert_eq!(TrainCategory::Freight.code(), 5);
        assert_eq!(TrainCategory::HighSpeed.label(), "HIGH-SPEED RAIL");
        assert_eq!(TrainCategory::Metro.label(), "METRO / TRAM");
    }

    #[test]
    fn current_position_dead_reckoning_and_clamping() {
        let now = sample_now();
        let mut train = Train {
            id: "test:1".into(),
            number: "1".into(),
            route_name: "Test".into(),
            operator: "Test".into(),
            country: "FI".into(),
            category: TrainCategory::InterCity,
            lat_deg: 60.0,
            lon_deg: 24.0,
            speed_kmh: 108.0, // 30 m/s
            heading_deg: 0.0, // due North
            delay_secs: None,
            next_stop: None,
            destination: None,
            status_text: "Running".into(),
            observed_at: now - Duration::seconds(60),
            source: "test".into(),
            attribution: "test".into(),
        };

        let (lat, lon) = train.current_position(now);
        // 30 m/s * 60 s = 1800 m north ≈ +0.0162° lat
        assert!((lat - 60.0162).abs() < 0.002, "unexpected lat {lat}");
        assert!((lon - 24.0).abs() < 1e-4, "unexpected lon {lon}");
        assert!(train.is_fresh(now, 120));
        assert!(!train.is_fresh(now, 30));

        // Smooth damped clamping: full speed to 120s, damped to 360s, clamped past 360s
        let (lat_120, _) = train.current_position(train.observed_at + Duration::seconds(120));
        let (lat_240, _) = train.current_position(train.observed_at + Duration::seconds(240));
        let (lat_360, _) = train.current_position(train.observed_at + Duration::seconds(360));
        let (lat_clamped, _) = train.current_position(now + Duration::seconds(600));
        assert!(lat_240 > lat_120, "train should continue advancing smoothly past 120s");
        assert!(lat_360 > lat_240, "train should continue advancing smoothly to 360s");
        assert!((lat_clamped - lat_360).abs() < 1e-9);

        // Low speed (<= 2 km/h) does not move
        train.speed_kmh = 1.5;
        let (lat_still, lon_still) = train.current_position(now);
        assert_eq!((lat_still, lon_still), (60.0, 24.0));

        // Latitude clamping & longitude wrapping
        train.lat_deg = 89.0;
        train.lon_deg = 190.0;
        let (lat_wrap, lon_wrap) = train.current_position(now);
        assert_eq!(lat_wrap, 85.0);
        assert!((lon_wrap - (-170.0)).abs() < 1e-9);
    }

    #[test]
    fn infer_headings_moves_and_preserves_when_stopped() {
        let now = sample_now();
        let make = |id: &str, lat: f64, lon: f64, heading: f32, source: &str| Train {
            id: id.into(),
            number: "11".into(),
            route_name: "Test".into(),
            operator: "Test".into(),
            country: "FI".into(),
            category: TrainCategory::InterCity,
            lat_deg: lat,
            lon_deg: lon,
            speed_kmh: 120.0,
            heading_deg: heading,
            delay_secs: None,
            next_stop: None,
            destination: None,
            status_text: "Running".into(),
            observed_at: now,
            source: source.into(),
            attribution: "test".into(),
        };

        let prev = vec![
            make("fi:11", 60.0000, 24.0000, 0.0, "digitraffic"),
            make("fi:12", 60.0000, 24.0000, 142.5, "digitraffic"),
            make("us-mbta:1", 42.3500, -71.0600, 210.0, "mbta-gtfs-rt"),
        ];
        let mut next = vec![
            // Moved east (~556 m) -> bearing ≈ 90°
            make("fi:11", 60.0000, 24.0100, 0.0, "digitraffic"),
            // Stopped (< 30 m) -> preserve 142.5°
            make("fi:12", 60.00005, 24.00005, 0.0, "digitraffic"),
            // MBTA supplied heading -> must not be overwritten
            make("us-mbta:1", 42.3600, -71.0600, 275.0, "mbta-gtfs-rt"),
        ];

        infer_headings_from_previous(&prev, &mut next);
        assert!((next[0].heading_deg - 90.0).abs() < 1.0, "got {}", next[0].heading_deg);
        assert!((next[1].heading_deg - 142.5).abs() < 0.01, "got {}", next[1].heading_deg);
        assert!((next[2].heading_deg - 275.0).abs() < 0.01, "got {}", next[2].heading_deg);
    }

    #[test]
    fn parse_digitraffic_payload_and_filter_stale() {
        let now = sample_now();
        let json = r#"[
            {
                "accuracy": 0,
                "isGpsLocation": true,
                "location": {"type": "Point", "coordinates": [24.9414, 60.1719]},
                "speed": 139,
                "trainNumber": 11,
                "departureDate": "2026-12-20",
                "timestamp": "2026-12-20T20:23:10.000Z"
            },
            {
                "accuracy": 0,
                "isGpsLocation": true,
                "location": {"type": "Point", "coordinates": [23.7609, 61.4978]},
                "speed": 80,
                "trainNumber": 99,
                "departureDate": "2026-12-20",
                "timestamp": "2026-12-20T19:00:00.000Z"
            },
            {
                "location": {"type": "Point", "coordinates": [999.0, 60.0]},
                "speed": 50,
                "trainNumber": 77,
                "timestamp": "2026-12-20T20:24:00.000Z"
            }
        ]"#;

        let trains = parse_digitraffic_trains(json, now);
        assert_eq!(trains.len(), 1);
        let t = &trains[0];
        assert_eq!(t.id, "fi:11");
        assert_eq!(t.country, "FI");
        assert_eq!(t.operator, "VR (Digitraffic)");
        assert_eq!(t.category, TrainCategory::InterCity);
        assert!((t.lat_deg - 60.1719).abs() < 1e-4);
        assert!((t.lon_deg - 24.9414).abs() < 1e-4);
        assert!((t.speed_kmh - 139.0).abs() < 0.01);
        assert_eq!(t.heading_deg, 0.0);
        assert_eq!(t.attribution, "Fintraffic Digitraffic (CC BY 4.0)");
    }

    #[test]
    fn parse_mbta_rail_filters_buses_and_stale() {
        let now = sample_now();
        let fresh_ts = (now - Duration::seconds(45)).timestamp();
        let stale_ts = (now - Duration::seconds(2400)).timestamp();

        let json = format!(
            r#"{{
                "header": {{"timestamp": {fresh_ts}}},
                "entity": [
                    {{
                        "id": "y1827",
                        "vehicle": {{
                            "position": {{"latitude": 42.3655, "longitude": -71.0616, "bearing": 195.0, "speed": 15.0}},
                            "timestamp": {fresh_ts},
                            "trip": {{"route_id": "CR-Fitchburg"}},
                            "vehicle": {{"id": "y1827", "label": "CR-1827"}},
                            "current_status": "IN_TRANSIT_TO",
                            "stop_id": "place-north"
                        }}
                    }},
                    {{
                        "id": "r101",
                        "vehicle": {{
                            "position": {{"latitude": 42.3554, "longitude": -71.0604, "bearing": 350.0, "speed": 10.0}},
                            "timestamp": {fresh_ts},
                            "trip": {{"route_id": "Red"}},
                            "vehicle": {{"id": "r101", "label": "R-101"}},
                            "current_status": "STOPPED_AT"
                        }}
                    }},
                    {{
                        "id": "bus1",
                        "vehicle": {{
                            "position": {{"latitude": 42.33, "longitude": -71.08}},
                            "timestamp": {fresh_ts},
                            "trip": {{"route_id": "66"}},
                            "vehicle": {{"id": "b66", "label": "66"}}
                        }}
                    }},
                    {{
                        "id": "old-green",
                        "vehicle": {{
                            "position": {{"latitude": 42.34, "longitude": -71.09}},
                            "timestamp": {stale_ts},
                            "trip": {{"route_id": "Green-B"}},
                            "vehicle": {{"id": "g1", "label": "G-1"}}
                        }}
                    }}
                ]
            }}"#
        );

        let trains = parse_mbta_rail(&json, now);
        assert_eq!(trains.len(), 2);

        let cr = &trains[0];
        assert_eq!(cr.id, "us-mbta:y1827");
        assert_eq!(cr.number, "CR-1827");
        assert_eq!(cr.category, TrainCategory::Commuter);
        assert!((cr.speed_kmh - 54.0).abs() < 0.1);
        assert_eq!(cr.next_stop.as_deref(), Some("place-north"));
        assert_eq!(cr.status_text, "In Transit");

        let red = &trains[1];
        assert_eq!(red.route_name, "Red Line");
        assert_eq!(red.category, TrainCategory::Metro);
        assert_eq!(red.status_text, "Stopped at station");
    }

    #[test]
    fn parse_irish_rail_xml_handles_entities_and_zero_coords() {
        let now = sample_now();
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <ArrayOfObjTrainPositions>
            <objTrainPositions>
                <TrainStatus>R</TrainStatus>
                <TrainLatitude>51.8495</TrainLatitude>
                <TrainLongitude>-8.2943</TrainLongitude>
                <TrainCode>P523</TrainCode>
                <PublicMessage>P523\nCobh to Cork\nExpected Departure 20:30 (4 mins late) &amp; on track</PublicMessage>
                <Direction>To Cork</Direction>
            </objTrainPositions>
            <objTrainPositions>
                <TrainStatus>N</TrainStatus>
                <TrainLatitude>0</TrainLatitude>
                <TrainLongitude>0</TrainLongitude>
                <TrainCode>A999</TrainCode>
                <PublicMessage>A999\nDublin to Sligo</PublicMessage>
                <Direction>To Sligo</Direction>
            </objTrainPositions>
        </ArrayOfObjTrainPositions>"#;

        let trains = parse_irish_rail_xml(xml, now);
        assert_eq!(trains.len(), 1);
        let t = &trains[0];
        assert_eq!(t.id, "ie:P523");
        assert_eq!(t.number, "P523");
        assert_eq!(t.route_name, "Cobh to Cork");
        assert_eq!(t.destination.as_deref(), Some("Cork"));
        assert_eq!(t.delay_secs, Some(240));
        assert_eq!(t.operator, "Iarnród Éireann");
        assert_eq!(t.country, "IE");
        assert_eq!(t.status_text, "Running");
    }

    #[test]
    fn parse_entur_siri_vm_filters_non_rail_and_parses_delay() {
        let now = sample_now();
        let xml = r#"<Siri xmlns="http://www.siri.org.uk/siri">
            <ServiceDelivery>
                <VehicleMonitoringDelivery>
                    <VehicleActivity>
                        <RecordedAtTime>2026-12-20T20:24:00Z</RecordedAtTime>
                        <MonitoredVehicleJourney>
                            <LineRef>VYG:Line:RE20</LineRef>
                            <VehicleMode>rail</VehicleMode>
                            <DataSource>VYG</DataSource>
                            <VehicleLocation>
                                <Longitude>10.7522</Longitude>
                                <Latitude>59.9139</Latitude>
                            </VehicleLocation>
                            <Bearing>165.4</Bearing>
                            <Delay>-PT6M</Delay>
                            <OriginName>Oslo S</OriginName>
                            <DestinationName>Halden</DestinationName>
                            <VehicleRef>VYG:Vehicle:102</VehicleRef>
                        </MonitoredVehicleJourney>
                    </VehicleActivity>
                    <VehicleActivity>
                        <RecordedAtTime>2026-12-20T20:24:30Z</RecordedAtTime>
                        <MonitoredVehicleJourney>
                            <LineRef>GOA:Line:F5</LineRef>
                            <DataSource>GOA</DataSource>
                            <VehicleLocation>
                                <Longitude>5.7331</Longitude>
                                <Latitude>58.9700</Latitude>
                            </VehicleLocation>
                            <Delay>PT2M30S</Delay>
                            <DestinationName>Stavanger</DestinationName>
                            <VehicleRef>GOA-55</VehicleRef>
                        </MonitoredVehicleJourney>
                    </VehicleActivity>
                    <VehicleActivity>
                        <RecordedAtTime>2026-12-20T20:24:00Z</RecordedAtTime>
                        <MonitoredVehicleJourney>
                            <LineRef>RUT:Line:31</LineRef>
                            <VehicleMode>bus</VehicleMode>
                            <DataSource>RUT</DataSource>
                            <VehicleLocation>
                                <Longitude>10.75</Longitude>
                                <Latitude>59.91</Latitude>
                            </VehicleLocation>
                            <VehicleRef>BUS-1</VehicleRef>
                        </MonitoredVehicleJourney>
                    </VehicleActivity>
                    <VehicleActivity>
                        <RecordedAtTime>2026-12-20T19:00:00Z</RecordedAtTime>
                        <MonitoredVehicleJourney>
                            <LineRef>SJN:Line:F6</LineRef>
                            <VehicleMode>rail</VehicleMode>
                            <DataSource>SJN</DataSource>
                            <VehicleLocation>
                                <Longitude>10.39</Longitude>
                                <Latitude>63.43</Latitude>
                            </VehicleLocation>
                            <VehicleRef>OLD-1</VehicleRef>
                        </MonitoredVehicleJourney>
                    </VehicleActivity>
                </VehicleMonitoringDelivery>
            </ServiceDelivery>
        </Siri>"#;

        let trains = parse_entur_siri_vm(xml, now);
        assert_eq!(trains.len(), 2);

        let vy = &trains[0];
        assert_eq!(vy.id, "no:VYG:RE20:VYG:Vehicle:102");
        assert_eq!(vy.route_name, "RE20");
        assert_eq!(vy.operator, "Vy / Entur");
        assert_eq!(vy.delay_secs, Some(-360));
        assert_eq!(vy.status_text, "6m early");
        assert_eq!(vy.destination.as_deref(), Some("Halden"));
        assert!((vy.heading_deg - 165.4).abs() < 0.05);

        let goa = &trains[1];
        assert_eq!(goa.operator, "Go-Ahead / Entur");
        assert_eq!(goa.category, TrainCategory::InterCity);
        assert_eq!(goa.delay_secs, Some(150));
        assert_eq!(goa.status_text, "2m late");
    }

    #[test]
    fn parse_amtraker_amtrak_and_via_cardinal_and_numeric_headings() {
        let now = sample_now();
        let json = r#"{
            "1": [
                {
                    "routeName": "Sunset Limited",
                    "trainNum": "1",
                    "trainID": "1-19",
                    "lat": 29.7604,
                    "lon": -95.3698,
                    "heading": "NW",
                    "velocity": 70.0,
                    "origName": "New Orleans",
                    "destName": "Los Angeles",
                    "trainState": "Active",
                    "provider": "Amtrak",
                    "updatedAt": "2026-12-20T20:10:00.000Z",
                    "stations": [
                        {"name": "Houston", "status": "Departed"},
                        {
                            "name": "San Antonio",
                            "status": "Enroute",
                            "schArr": "2026-12-20T22:00:00Z",
                            "arr": "2026-12-20T22:15:00Z"
                        }
                    ]
                },
                {
                    "routeName": "Sunset Limited",
                    "trainNum": "1",
                    "trainID": "1-18",
                    "lat": 34.05,
                    "lon": -118.24,
                    "heading": 90,
                    "velocity": 0,
                    "trainState": "Completed",
                    "provider": "Amtrak",
                    "updatedAt": "2026-12-20T20:10:00.000Z"
                }
            ],
            "2150": [
                {
                    "routeName": "Acela",
                    "trainNum": "2150",
                    "trainID": "2150-20",
                    "lat": 40.7505,
                    "lon": -73.9934,
                    "heading": 42.5,
                    "velocity": 120.0,
                    "destName": "Boston South",
                    "trainState": "Active",
                    "provider": "Amtrak",
                    "updatedAt": "2026-12-20T20:20:00Z"
                }
            ],
            "72": [
                {
                    "routeName": "Corridor",
                    "trainNum": "72",
                    "trainID": "72-20",
                    "lat": 43.6452,
                    "lon": -79.3806,
                    "heading": "ENE",
                    "velocity": 55.0,
                    "destName": "Toronto Union",
                    "trainState": "Active",
                    "provider": "Via",
                    "updatedAt": "2026-12-20T20:15:00Z"
                }
            ],
            "99": [
                {
                    "routeName": "Stale Express",
                    "trainNum": "99",
                    "trainID": "99-19",
                    "lat": 41.88,
                    "lon": -87.63,
                    "heading": "N",
                    "velocity": 40.0,
                    "trainState": "Active",
                    "provider": "Amtrak",
                    "updatedAt": "2026-12-20T18:00:00Z"
                }
            ]
        }"#;

        let trains = parse_amtraker_trains(json, now);
        assert_eq!(trains.len(), 3);

        let sunset = trains.iter().find(|t| t.id == "us-amtrak:1-19").unwrap();
        assert_eq!(sunset.country, "US");
        assert_eq!(sunset.operator, "Amtrak");
        assert!((sunset.heading_deg - 315.0).abs() < 0.01);
        assert!((sunset.speed_kmh - 112.65).abs() < 0.1);
        assert_eq!(sunset.next_stop.as_deref(), Some("San Antonio"));
        assert_eq!(sunset.delay_secs, Some(900));

        let acela = trains.iter().find(|t| t.id == "us-amtrak:2150-20").unwrap();
        assert_eq!(acela.category, TrainCategory::HighSpeed);
        assert!((acela.heading_deg - 42.5).abs() < 0.01);

        let via = trains.iter().find(|t| t.id == "ca-via:72-20").unwrap();
        assert_eq!(via.country, "CA");
        assert_eq!(via.operator, "VIA Rail");
        assert!((via.heading_deg - 67.5).abs() < 0.01);
        assert_eq!(via.category, TrainCategory::Regional);
    }

    #[test]
    fn parse_tfl_line_status_assigns_distinct_hubs_and_picks_worst_severity() {
        let now = sample_now();
        let json = r#"[
            {
                "id": "elizabeth",
                "name": "Elizabeth line",
                "modeName": "elizabeth-line",
                "lineStatuses": [
                    {"statusSeverity": 10, "statusSeverityDescription": "Good Service"},
                    {"statusSeverity": 6, "statusSeverityDescription": "Severe Delays", "reason": "Signal failure at Paddington"}
                ]
            },
            {
                "id": "central",
                "name": "Central",
                "modeName": "tube",
                "lineStatuses": [
                    {"statusSeverity": 10, "statusSeverityDescription": "Good Service"}
                ]
            },
            {
                "id": "dlr",
                "name": "DLR",
                "modeName": "dlr",
                "lineStatuses": [
                    {"statusSeverity": 9, "statusSeverityDescription": "Minor Delays", "reason": "Earlier track fault"}
                ]
            }
        ]"#;

        let statuses = parse_tfl_line_status(json, now);
        assert_eq!(statuses.len(), 3);

        let liz = &statuses[0];
        assert_eq!(liz.id, "tfl:elizabeth");
        assert_eq!(liz.severity, 6);
        assert_eq!(liz.status_desc, "Severe Delays");
        assert_eq!(liz.reason.as_deref(), Some("Signal failure at Paddington"));
        assert_eq!(liz.attribution, "Transport for London (OGL v2)");

        let central = &statuses[1];
        assert_eq!(central.severity, 10);
        assert!(
            (liz.lat_deg - central.lat_deg).abs() > 0.001
                || (liz.lon_deg - central.lon_deg).abs() > 0.001
        );
    }

    #[test]
    fn iso8601_duration_parsing() {
        assert_eq!(parse_iso8601_duration_secs("PT5M30S"), Some(330));
        assert_eq!(parse_iso8601_duration_secs("-PT6M"), Some(-360));
        assert_eq!(parse_iso8601_duration_secs("+PT1H2M3S"), Some(3723));
        assert_eq!(parse_iso8601_duration_secs("P1DT2H"), Some(93_600));
        assert_eq!(parse_iso8601_duration_secs("PT0S"), Some(0));
        assert_eq!(parse_iso8601_duration_secs("PT45.5S"), Some(46));
        assert_eq!(parse_iso8601_duration_secs("invalid"), None);
        assert_eq!(parse_iso8601_duration_secs(""), None);
    }

    #[test]
    fn xml_entity_unescaping_is_single_pass() {
        assert_eq!(
            unescape_xml("A &amp; B &lt;C&gt; &quot;D&quot; &#39;E&#39; &#x26; &amp;lt;"),
            "A & B <C> \"D\" 'E' & &lt;"
        );
    }

    #[test]
    fn infer_speed_and_preserve_across_unchanged_polls() {
        let t0 = sample_now();
        let t1 = t0 + Duration::seconds(30);
        let t2 = t1 + Duration::seconds(15);

        let make = |lat: f64, lon: f64, spd: f32, hdg: f32, ts: DateTime<Utc>| Train {
            id: "ie:P523".into(),
            number: "P523".into(),
            route_name: "Cobh to Cork".into(),
            operator: "Iarnród Éireann".into(),
            country: "IE".into(),
            category: TrainCategory::Regional,
            lat_deg: lat,
            lon_deg: lon,
            speed_kmh: spd,
            heading_deg: hdg,
            delay_secs: None,
            next_stop: None,
            destination: Some("Cork".into()),
            status_text: "Running".into(),
            observed_at: ts,
            source: "irish-rail".into(),
            attribution: "Irish Rail".into(),
        };

        // Poll 1 -> Poll 2: moved ~600 m north in 30s -> ~72 km/h, heading ~0°
        let p0 = vec![make(51.8500, -8.3000, 0.0, 0.0, t0)];
        let mut p1 = vec![make(51.8554, -8.3000, 0.0, 0.0, t1)];
        infer_headings_from_previous(&p0, &mut p1);
        assert!(p1[0].speed_kmh > 60.0 && p1[0].speed_kmh < 85.0, "got {}", p1[0].speed_kmh);
        assert!(p1[0].heading_deg < 2.0 || p1[0].heading_deg > 358.0, "got {}", p1[0].heading_deg);

        // Poll 3 (15s later, upstream GPS hasn't ticked yet): preserve speed & observed_at
        let mut p2 = vec![make(51.8554, -8.3000, 0.0, 0.0, t2)];
        infer_headings_from_previous(&p1, &mut p2);
        assert!((p2[0].speed_kmh - p1[0].speed_kmh).abs() < 0.01);
        assert_eq!(p2[0].observed_at, t1);
    }

    #[test]
    fn parse_tfl_stop_points_and_arrivals_produces_moving_uk_trains() {
        let now = sample_now();
        let stops_json = r#"[
            {"id": "910GPADTON", "naptanId": "910GPADTON", "lat": 51.5154, "lon": -0.1755},
            {"id": "910GBONDST", "naptanId": "910GBONDST", "lat": 51.5142, "lon": -0.1494}
        ]"#;
        let stops = parse_tfl_stop_points_json(stops_json);
        assert_eq!(stops.len(), 2);

        let arrivals_json = r#"[
            {
                "vehicleId": "202612208721360",
                "naptanId": "910GPADTON",
                "stationName": "Paddington Rail Station",
                "lineId": "elizabeth",
                "lineName": "Elizabeth line",
                "modeName": "elizabeth-line",
                "destinationName": "Shenfield Rail Station",
                "timeToStation": 90
            },
            {
                "vehicleId": "202612208721360",
                "naptanId": "910GBONDST",
                "stationName": "Bond Street Rail Station",
                "lineId": "elizabeth",
                "lineName": "Elizabeth line",
                "modeName": "elizabeth-line",
                "destinationName": "Shenfield Rail Station",
                "timeToStation": 240
            }
        ]"#;
        let trains = parse_tfl_arrivals_trains(arrivals_json, &stops, now);
        assert_eq!(trains.len(), 1);
        let t = &trains[0];
        assert_eq!(t.country, "GB");
        assert_eq!(t.source, "tfl-arrivals");
        assert_eq!(t.category, TrainCategory::Regional);
        assert!(t.speed_kmh > 25.0, "expected live speed, got {}", t.speed_kmh);
        assert!(t.heading_deg > 70.0 && t.heading_deg < 115.0, "expected eastbound bearing, got {}", t.heading_deg);
        // Backtracked west of Paddington
        assert!(t.lon_deg < -0.1755, "expected interpolated approach west of Paddington, got {}", t.lon_deg);
    }

    #[test]
    fn parse_vbb_radar_filters_buses_and_derives_kinematics() {
        let now = sample_now();
        let json = r#"{
            "movements": [
                {
                    "tripId": "1|100|0|86|20122026",
                    "direction": "Berlin Hbf",
                    "location": {"latitude": 52.5000, "longitude": 13.3000},
                    "line": {"name": "ICE 504", "product": "express", "operator": {"name": "DB Fernverkehr"}},
                    "nextStopovers": [
                        {
                            "stop": {"name": "Berlin Hbf", "location": {"latitude": 52.5251, "longitude": 13.3694}},
                            "arrival": "2026-12-20T20:28:00Z",
                            "arrivalDelay": 120
                        }
                    ]
                },
                {
                    "tripId": "bus|200",
                    "direction": "Alex",
                    "location": {"latitude": 52.52, "longitude": 13.40},
                    "line": {"name": "M41", "product": "bus"}
                }
            ]
        }"#;
        let trains = parse_vbb_radar_trains(json, now);
        assert_eq!(trains.len(), 1);
        let t = &trains[0];
        assert_eq!(t.country, "DE");
        assert_eq!(t.category, TrainCategory::HighSpeed);
        assert_eq!(t.delay_secs, Some(120));
        assert!(t.speed_kmh > 60.0, "got {}", t.speed_kmh);
        assert!(t.heading_deg > 45.0 && t.heading_deg < 75.0, "got {}", t.heading_deg);
    }

    #[test]
    fn parse_septa_trainview_parses_string_coords_and_delay() {
        let now = sample_now();
        let json = r#"[
            {
                "lat": "40.168812666667",
                "lon": "-74.791153666667",
                "trainno": "1721",
                "dest": "Trenton",
                "nextstop": "Trenton",
                "line": "Trenton",
                "heading": "21.57",
                "late": 3
            }
        ]"#;
        let trains = parse_septa_trainview_json(json, now);
        assert_eq!(trains.len(), 1);
        let t = &trains[0];
        assert_eq!(t.id, "us-septa:1721");
        assert_eq!(t.country, "US");
        assert_eq!(t.delay_secs, Some(180));
        assert!((t.heading_deg - 21.57).abs() < 0.05);
    }
}
