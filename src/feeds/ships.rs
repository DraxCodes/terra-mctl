//! Real-time maritime AIS vessel tracking:
//! 1. Digitraffic Finland public real-time AIS API (zero API key, Baltic/North Sea container/cargo/tanker fleet)
//! 2. AISStream.io global WebSocket AIS stream (free API key via --aisstream-key / AISSTREAM_API_KEY / Wallpaper Engine property)
//! 3. Smooth WGS-84 geodesic dead-reckoning by SOG (knots) and COG (degrees)

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::geodesy::dead_reckon;

#[derive(Debug, Clone)]
pub struct Ship {
    pub mmsi: u64,
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    /// Speed over ground in knots
    pub sog_knots: f64,
    /// Course over ground in degrees (0..360)
    pub cog_deg: f64,
    pub nav_status: u8,
    pub updated_utc: DateTime<Utc>,
    pub source: &'static str,
}

impl Ship {
    pub fn current_position(&self, now: DateTime<Utc>) -> (f64, f64) {
        let dt = (now - self.updated_utc).num_milliseconds() as f64 / 1000.0;
        let dt_clamped = dt.clamp(0.0, 120.0);
        let speed_mps = self.sog_knots * 0.514_444;
        dead_reckon(self.lat_deg, self.lon_deg, speed_mps, self.cog_deg, dt_clamped)
    }
}

/// Parse Digitraffic Finland `/api/ais/v1/locations` GeoJSON FeatureCollection.
pub fn parse_digitraffic_ais(json: &str) -> Vec<Ship> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let now = Utc::now();
    let mut out = Vec::with_capacity(features.len().min(6000));
    for feat in features {
        let mmsi = feat
            .get("mmsi")
            .and_then(|v| v.as_u64())
            .or_else(|| {
                feat.get("properties")
                    .and_then(|p| p.get("mmsi"))
                    .and_then(|v| v.as_u64())
            })
            .unwrap_or(0);
        if mmsi == 0 {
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
        let lon = coords[0].as_f64().unwrap_or(0.0);
        let lat = coords[1].as_f64().unwrap_or(0.0);
        if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
            continue;
        }
        let props = feat.get("properties");
        let sog_knots = props
            .and_then(|p| p.get("sog"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let cog_deg = props
            .and_then(|p| p.get("cog"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let nav_status = props
            .and_then(|p| p.get("navStat"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u8;

        out.push(Ship {
            mmsi,
            name: format!("MMSI {mmsi}"),
            lat_deg: lat,
            lon_deg: lon,
            sog_knots,
            cog_deg,
            nav_status,
            updated_utc: now,
            source: "DIGITRAFFIC-AIS",
        });
    }
    out
}

/// Parse a single AISStream.io WebSocket JSON message (`PositionReport`).
pub fn parse_aisstream_message(json: &str) -> Option<Ship> {
    let root: Value = serde_json::from_str(json).ok()?;
    let meta = root.get("MetaData")?;
    let mmsi = meta.get("MMSI").and_then(|v| v.as_u64())?;
    let name = meta
        .get("ShipName")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("MMSI {mmsi}"));
    let lat = meta.get("latitude").and_then(|v| v.as_f64())?;
    let lon = meta.get("longitude").and_then(|v| v.as_f64())?;
    if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }

    let pos_report = root
        .get("Message")
        .and_then(|m| m.get("PositionReport").or_else(|| m.get("StandardClassBPositionReport")));

    let sog_knots = pos_report
        .and_then(|p| p.get("Sog"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let cog_deg = pos_report
        .and_then(|p| p.get("Cog"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let nav_status = pos_report
        .and_then(|p| p.get("NavigationalStatus"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u8;

    Some(Ship {
        mmsi,
        name,
        lat_deg: lat,
        lon_deg: lon,
        sog_knots,
        cog_deg,
        nav_status,
        updated_utc: Utc::now(),
        source: "AISSTREAM-GLOBAL",
    })
}

pub fn digitraffic_url(relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!("{}/api/ships/digitraffic", relay.trim_end_matches('/'))
    } else {
        "https://meri.digitraffic.fi/api/ais/v1/locations".to_string()
    }
}

pub fn aisstream_subscription_json(api_key: &str) -> String {
    serde_json::json!({
        "APIKey": api_key,
        "BoundingBoxes": [[[-90.0, -180.0], [90.0, 180.0]]],
        "FilterMessageTypes": ["PositionReport", "StandardClassBPositionReport"]
    })
    .to_string()
}
