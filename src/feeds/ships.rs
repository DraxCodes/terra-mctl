//! Real-time maritime AIS vessel tracking & classification:
//! 1. Digitraffic Finland public real-time AIS locations + vessel static metadata (type, dimensions, draught, destination, IMO)
//! 2. Open Waters AIS & AISStream.io global WebSocket streams (`PositionReport` + `ShipStaticData`)
//! 3. Vessel class distinction (Military/Naval, Fishing, Passenger, Cargo, Tanker, Special) + MMSI Flag-State MID lookup

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::geodesy::dead_reckon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShipCategory {
    Military,
    Fishing,
    Passenger,
    Cargo,
    Tanker,
    Special,
    Other,
}

impl ShipCategory {
    pub fn from_ais_type(code: u8) -> Self {
        match code {
            30 => Self::Fishing,
            35 | 55 => Self::Military, // Military Ops (35) & Law Enforcement / Coast Guard (55)
            60..=69 => Self::Passenger,
            70..=79 => Self::Cargo,
            80..=89 => Self::Tanker,
            31..=34 | 36..=39 | 50..=54 | 56..=59 => Self::Special,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Military => "MILITARY / NAVAL",
            Self::Fishing => "FISHING VESSEL",
            Self::Passenger => "PASSENGER / FERRY",
            Self::Cargo => "CARGO / CONTAINER",
            Self::Tanker => "TANKER",
            Self::Special => "SPECIAL / WORKBOAT",
            Self::Other => "MERCHANT VESSEL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShipStaticMeta {
    pub mmsi: u64,
    pub name: String,
    pub callsign: String,
    pub imo: Option<u64>,
    pub destination: String,
    pub ship_type: u8,
    pub draught_m: Option<f32>,
    pub length_m: Option<u16>,
    pub beam_m: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct Ship {
    pub mmsi: u64,
    pub name: String,
    pub callsign: String,
    pub imo: Option<u64>,
    pub destination: String,
    pub ship_type: u8,
    pub category: ShipCategory,
    pub flag_country: &'static str,
    pub draught_m: Option<f32>,
    pub length_m: Option<u16>,
    pub beam_m: Option<u16>,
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

    pub fn apply_static_meta(&mut self, meta: &ShipStaticMeta) {
        if !meta.name.is_empty() {
            self.name = meta.name.clone();
        }
        if !meta.callsign.is_empty() {
            self.callsign = meta.callsign.clone();
        }
        if meta.imo.is_some() {
            self.imo = meta.imo;
        }
        if !meta.destination.is_empty() {
            self.destination = meta.destination.clone();
        }
        if meta.ship_type > 0 {
            self.ship_type = meta.ship_type;
            self.category = ShipCategory::from_ais_type(meta.ship_type);
        }
        if meta.draught_m.is_some() {
            self.draught_m = meta.draught_m;
        }
        if meta.length_m.is_some() {
            self.length_m = meta.length_m;
        }
        if meta.beam_m.is_some() {
            self.beam_m = meta.beam_m;
        }
        // Fallback: nav_status 7 = Engaged in fishing
        if self.nav_status == 7 && self.category == ShipCategory::Other {
            self.category = ShipCategory::Fishing;
        }
    }

    pub fn nav_status_label(&self) -> &'static str {
        match self.nav_status {
            0 => "Underway (Engine)",
            1 => "At Anchor",
            2 => "Not Under Command",
            3 => "Restricted Maneuverability",
            4 => "Constrained by Draught",
            5 => "Moored",
            6 => "Aground",
            7 => "Engaged in Fishing",
            8 => "Underway (Sailing)",
            11 | 12 => "Towing",
            14 => "AIS-SART / Distress",
            _ => "Status Undefined",
        }
    }
}

/// Resolve ITU Maritime Identification Digits (first 3 digits of 9-digit MMSI) to flag state.
pub fn mmsi_flag_country(mmsi: u64) -> &'static str {
    let mid = (mmsi / 1_000_000) as u32;
    match mid {
        201 => "Albania", 205 => "Belgium", 207 => "Bulgaria", 209 | 210 | 212 => "Cyprus",
        211 | 218 => "Germany", 215 => "Malta", 219 | 220 => "Denmark", 224 | 225 => "Spain",
        226..=228 => "France", 229 | 248 | 249 | 256 => "Malta", 230 => "Finland",
        231 => "Faroe Islands", 232..=235 => "United Kingdom", 236 => "Gibraltar",
        237 | 239..=241 => "Greece", 238 => "Croatia", 244..=246 => "Netherlands",
        247 => "Italy", 250 => "Ireland", 251 => "Iceland", 255 => "Portugal (Madeira)",
        257..=259 => "Norway", 261 => "Poland", 263 => "Portugal", 264 => "Romania",
        265 | 266 => "Sweden", 269 => "Switzerland", 271 => "Turkey", 272 => "Ukraine",
        273 => "Russia", 275 => "Latvia", 276 => "Estonia", 277 => "Lithuania",
        304 | 305 => "Antigua & Barbuda", 306 => "Curacao", 308 | 309 | 311 => "Bahamas",
        310 => "Bermuda", 312 => "Belize", 314 => "Barbados", 316 => "Canada",
        319 => "Cayman Islands", 338 | 366..=369 => "United States", 345 => "Mexico",
        351..=357 | 370..=374 => "Panama", 375..=377 => "St. Vincent & Grenadines",
        412..=414 => "China", 416 => "Taiwan", 419 => "India", 422 => "Iran",
        428 => "Israel", 431 | 432 => "Japan", 440 | 441 => "South Korea",
        470 => "UAE", 477 => "Hong Kong", 503 => "Australia", 512 => "New Zealand",
        525 => "Indonesia", 533 => "Malaysia", 538 => "Marshall Islands",
        548 => "Philippines", 563..=566 => "Singapore", 567 => "Thailand",
        574 => "Vietnam", 636 | 637 => "Liberia", 710 => "Brazil", 725 => "Chile",
        _ => "International",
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

        let category = if nav_status == 7 {
            ShipCategory::Fishing
        } else {
            ShipCategory::Other
        };

        out.push(Ship {
            mmsi,
            name: format!("MMSI {mmsi}"),
            callsign: String::new(),
            imo: None,
            destination: String::new(),
            ship_type: 0,
            category,
            flag_country: mmsi_flag_country(mmsi),
            draught_m: None,
            length_m: None,
            beam_m: None,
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

/// Parse Digitraffic Finland `/api/ais/v1/vessels` static metadata array.
pub fn parse_digitraffic_vessels_meta(json: &str) -> Vec<ShipStaticMeta> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(arr) = root.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        let Some(mmsi) = v.get("mmsi").and_then(|x| x.as_u64()).filter(|&m| m > 0) else {
            continue;
        };
        let name = v
            .get("name")
            .and_then(|x| x.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let callsign = v
            .get("callSign")
            .and_then(|x| x.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let destination = v
            .get("destination")
            .and_then(|x| x.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let imo = v.get("imo").and_then(|x| x.as_u64()).filter(|&n| n > 0);
        let ship_type = v.get("shipType").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
        let draught_m = v
            .get("draught")
            .and_then(|x| x.as_f64())
            .filter(|&d| d > 0.0)
            .map(|d| (d / 10.0) as f32);
        let ref_a = v.get("referencePointA").and_then(|x| x.as_u64()).unwrap_or(0);
        let ref_b = v.get("referencePointB").and_then(|x| x.as_u64()).unwrap_or(0);
        let ref_c = v.get("referencePointC").and_then(|x| x.as_u64()).unwrap_or(0);
        let ref_d = v.get("referencePointD").and_then(|x| x.as_u64()).unwrap_or(0);
        let length_m = (ref_a + ref_b > 0).then_some((ref_a + ref_b).min(500) as u16);
        let beam_m = (ref_c + ref_d > 0).then_some((ref_c + ref_d).min(120) as u16);

        out.push(ShipStaticMeta {
            mmsi,
            name,
            callsign,
            imo,
            destination,
            ship_type,
            draught_m,
            length_m,
            beam_m,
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

    let category = if nav_status == 7 {
        ShipCategory::Fishing
    } else {
        ShipCategory::Other
    };

    Some(Ship {
        mmsi,
        name,
        callsign: String::new(),
        imo: None,
        destination: String::new(),
        ship_type: 0,
        category,
        flag_country: mmsi_flag_country(mmsi),
        draught_m: None,
        length_m: None,
        beam_m: None,
        lat_deg: lat,
        lon_deg: lon,
        sog_knots,
        cog_deg,
        nav_status,
        updated_utc: Utc::now(),
        source: "AISSTREAM-GLOBAL",
    })
}

/// Parse AISStream.io `ShipStaticData` message for rich vessel classification & dimensions.
pub fn parse_aisstream_static(json: &str) -> Option<ShipStaticMeta> {
    let root: Value = serde_json::from_str(json).ok()?;
    let meta = root.get("MetaData")?;
    let mmsi = meta.get("MMSI").and_then(|v| v.as_u64())?;
    let sd = root.get("Message")?.get("ShipStaticData")?;
    let name = sd
        .get("Name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let callsign = sd
        .get("CallSign")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let destination = sd
        .get("Destination")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let imo = sd.get("ImoNumber").and_then(|v| v.as_u64()).filter(|&n| n > 0);
    let ship_type = sd.get("Type").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
    let draught_m = sd
        .get("MaximumStaticDraught")
        .and_then(|v| v.as_f64())
        .filter(|&d| d > 0.0)
        .map(|d| d as f32);
    let dim = sd.get("Dimension");
    let a = dim.and_then(|d| d.get("A")).and_then(|v| v.as_u64()).unwrap_or(0);
    let b = dim.and_then(|d| d.get("B")).and_then(|v| v.as_u64()).unwrap_or(0);
    let c = dim.and_then(|d| d.get("C")).and_then(|v| v.as_u64()).unwrap_or(0);
    let d = dim.and_then(|d| d.get("D")).and_then(|v| v.as_u64()).unwrap_or(0);
    let length_m = (a + b > 0).then_some((a + b).min(500) as u16);
    let beam_m = (c + d > 0).then_some((c + d).min(120) as u16);

    Some(ShipStaticMeta {
        mmsi,
        name,
        callsign,
        imo,
        destination,
        ship_type,
        draught_m,
        length_m,
        beam_m,
    })
}

pub fn relay_global_ships_url(relay_url: &str) -> String {
    format!("{}/api/ships/global", relay_url.trim_end_matches('/'))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayShipWire {
    pub m: u64,
    #[serde(default)]
    pub n: String,
    #[serde(default)]
    pub cs: String,
    #[serde(default)]
    pub imo: Option<u64>,
    #[serde(default)]
    pub d: String,
    #[serde(default)]
    pub st: u8,
    #[serde(default)]
    pub dr: Option<f32>,
    #[serde(default)]
    pub ln: Option<u16>,
    #[serde(default)]
    pub bm: Option<u16>,
    pub la: f64,
    pub lo: f64,
    #[serde(default)]
    pub sog: f64,
    #[serde(default)]
    pub cog: f64,
    #[serde(default)]
    pub nav: u8,
    pub ts: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct RelayGlobalShipsResponse {
    source: String,
    ships: Vec<RelayShipWire>,
}

/// Parse `terra-relay` `/api/ships/global` unified snapshot into live `Ship` structs.
pub fn parse_relay_global_ships(json: &str) -> Option<(String, Vec<Ship>)> {
    let parsed: RelayGlobalShipsResponse = serde_json::from_str(json).ok()?;
    let mut out = Vec::with_capacity(parsed.ships.len());
    for w in parsed.ships {
        if !w.la.is_finite() || !w.lo.is_finite() || w.la.abs() > 90.0 || w.lo.abs() > 180.0 {
            continue;
        }
        let updated_utc = DateTime::<Utc>::from_timestamp(w.ts, 0).unwrap_or_else(Utc::now);
        out.push(Ship {
            mmsi: w.m,
            name: w.n,
            callsign: w.cs,
            imo: w.imo,
            destination: w.d,
            ship_type: w.st,
            category: ShipCategory::from_ais_type(w.st),
            flag_country: mmsi_flag_country(w.m),
            draught_m: w.dr,
            length_m: w.ln,
            beam_m: w.bm,
            lat_deg: w.la,
            lon_deg: w.lo,
            sog_knots: w.sog,
            cog_deg: w.cog,
            nav_status: w.nav,
            updated_utc,
            source: "TERRA-RELAY-AIS",
        });
    }
    Some((parsed.source, out))
}

pub fn digitraffic_url(relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!("{}/api/ships/digitraffic", relay.trim_end_matches('/'))
    } else {
        "https://meri.digitraffic.fi/api/ais/v1/locations".to_string()
    }
}

pub fn digitraffic_vessels_url(relay_url: Option<&str>) -> String {
    if let Some(relay) = relay_url {
        format!("{}/api/ships/digitraffic-meta", relay.trim_end_matches('/'))
    } else {
        "https://meri.digitraffic.fi/api/ais/v1/vessels".to_string()
    }
}

pub fn aisstream_subscription_json(api_key: &str) -> String {
    serde_json::json!({
        "APIKey": api_key,
        "BoundingBoxes": [[[-90.0, -180.0], [90.0, 180.0]]],
        "FilterMessageTypes": ["PositionReport", "StandardClassBPositionReport", "ShipStaticData"]
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_digitraffic_meta_and_ship_categories() {
        assert_eq!(ShipCategory::from_ais_type(30), ShipCategory::Fishing);
        assert_eq!(ShipCategory::from_ais_type(35), ShipCategory::Military);
        assert_eq!(ShipCategory::from_ais_type(80), ShipCategory::Tanker);
        assert_eq!(mmsi_flag_country(230999000), "Finland");
        assert_eq!(mmsi_flag_country(235001234), "United Kingdom");

        let meta_json = r#"[{"mmsi":273458830,"name":"SGV-FLOT","callSign":"UBSB","destination":"RU KGD","draught":36,"imo":8033089,"shipType":30,"referencePointA":90,"referencePointB":29,"referencePointC":8,"referencePointD":5}]"#;
        let metas = parse_digitraffic_vessels_meta(meta_json);
        assert_eq!(metas.len(), 1);
        assert_eq!(metas[0].length_m, Some(119));
        assert_eq!(metas[0].beam_m, Some(13));
        assert_eq!(metas[0].draught_m, Some(3.6));
    }
}
