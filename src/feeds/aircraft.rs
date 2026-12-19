//! Real-time ADS-B aircraft tracking from OpenSky Network & ADSB.lol
//! with smooth WGS-84 geodesic dead-reckoning between API refreshes.

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::geodesy::dead_reckon;

#[derive(Debug, Clone)]
pub struct Aircraft {
    pub icao24: String,
    pub callsign: String,
    pub origin_country: String,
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
}

impl Aircraft {
    /// Current dead-reckoned position `(lat_deg, lon_deg, alt_m)` at `now`.
    pub fn current_position(&self, now: DateTime<Utc>) -> (f64, f64, f64) {
        if self.on_ground {
            return (self.lat_deg, self.lon_deg, self.alt_m.max(50.0));
        }
        let dt = (now - self.updated_utc).num_milliseconds() as f64 / 1000.0;
        let dt_clamped = dt.clamp(0.0, 45.0);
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

        out.push(Aircraft {
            icao24,
            callsign,
            origin_country,
            lat_deg: lat,
            lon_deg: lon,
            alt_m: alt_m.max(50.0),
            velocity_mps,
            heading_deg,
            vertical_rate_mps,
            squawk,
            on_ground,
            updated_utc: now,
            source: "OPENSKY",
        });
    }
    out
}

/// Parse ADSB.lol / airplanes.live `readsb` v2 JSON (`{"ac": [...]}`).
pub fn parse_adsblol_v2(json: &str, source_tag: &'static str) -> Vec<Aircraft> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(ac_list) = root.get("ac").and_then(|v| v.as_array()) else {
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

        // ADSB.lol altitudes are in feet ("ground" if on ground); ground speed `gs` in knots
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

        let aircraft_type = ac
            .get("t")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        out.push(Aircraft {
            icao24,
            callsign,
            origin_country: aircraft_type,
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
        });
    }
    out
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
