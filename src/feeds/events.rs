//! Global live events, hazards, weather warnings, internet outages & GPS jamming parsers:
//! 1. USGS Earthquakes (`all_day.geojson`)
//! 2. USGS Elevated Volcanoes (`volcanoApi/elevated`)
//! 3. NASA EONET v3 Natural Events
//! 4. GDACS Global Disaster Alerts GeoJSON
//! 5. NOAA NWS Active Weather Warnings (inline Polygon/MultiPolygon)
//! 6. IODA Internet Outages (with embedded ~180-country ISO-2 centroid table)
//! 7. GPSJam H3 GNSS interference zones (`h3o::CellIndex` centroid decoding)
//! 8. Optional NASA FIRMS VIIRS thermal hotspots & ACLED conflict/explosion events

use std::cmp::Ordering;
use std::str::FromStr;

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use h3o::{CellIndex, LatLng};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Earthquake {
    pub id: String,
    pub title: String,
    pub place: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub depth_km: f64,
    pub magnitude: f32,
    pub time_utc: DateTime<Utc>,
    pub tsunami: bool,
    pub url: String,
    pub alert_level: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisasterKind {
    Wildfire,
    Volcano,
    Cyclone,
    Tsunami,
    Flood,
    Iceberg,
    ThermalHotspot,
    Conflict,
    Explosion,
    SevereStorm,
    Other,
}

impl DisasterKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wildfire => "WILDFIRE",
            Self::Volcano => "VOLCANO",
            Self::Cyclone => "CYCLONE",
            Self::Tsunami => "TSUNAMI",
            Self::Flood => "FLOOD",
            Self::Iceberg => "ICEBERG",
            Self::ThermalHotspot => "HOTSPOT",
            Self::Conflict => "CONFLICT",
            Self::Explosion => "EXPLOSION",
            Self::SevereStorm => "STORM",
            Self::Other => "EVENT",
        }
    }
}

#[derive(Debug, Clone)]
pub struct GlobalEvent {
    pub id: String,
    pub title: String,
    pub category: DisasterKind,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub severity: String,
    pub time_utc: DateTime<Utc>,
    pub source: String,
    pub summary: String,
    pub url: String,
    pub verified: bool,
}

#[derive(Debug, Clone)]
pub struct WeatherWarning {
    pub id: String,
    pub event: String,
    pub severity: String,
    pub area_desc: String,
    pub headline: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub polygons: Vec<Vec<(f64, f64)>>,
    pub sent_utc: Option<DateTime<Utc>>,
    pub expires_utc: Option<DateTime<Utc>>,
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct InternetOutage {
    pub id: String,
    pub entity_name: String,
    pub entity_code: String,
    pub entity_type: String,
    pub datasource: String,
    pub level: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub time_utc: DateTime<Utc>,
    pub drop_pct: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct GpsJamZone {
    pub hex_id: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub bad_ratio: f32,
    pub bad_count: u32,
    pub good_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationPrecision {
    Street,
    Landmark,
    City,
    Region,
    Country,
}

impl LocationPrecision {
    pub fn label(self) -> &'static str {
        match self {
            LocationPrecision::Street => "EXACT STREET",
            LocationPrecision::Landmark => "EXACT LANDMARK",
            LocationPrecision::City => "CITY CENTER",
            LocationPrecision::Region => "REGIONAL",
            LocationPrecision::Country => "COUNTRY LEVEL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewsItem {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub source: String,
    pub region_label: String,
    pub country_iso2: String,
    pub macro_region: String,
    pub cluster_id: u64,
    pub corroboration_count: u16,
    pub corroborating_sources: Vec<String>,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub anchor_lat: f64,
    pub anchor_lon: f64,
    pub importance: f32,
    pub lod_rank: u16,
    pub date_known: bool,
    pub location_precision: LocationPrecision,
    pub street_address: Option<String>,
    pub time_utc: DateTime<Utc>,
    pub url: String,
    pub is_military_related: bool,
    pub article_body: Option<String>,
    pub article_fetching: bool,
    pub geocode_attempted: bool,
}

#[derive(Debug, Clone)]
pub struct StreetLabel {
    pub name: String,
    pub kind: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
}

fn valid_lat_lon(lat: f64, lon: f64) -> bool {
    lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0
}

fn parse_iso_utc(s: &str) -> Option<DateTime<Utc>> {
    let trimmed = s.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S%.f") {
        return Some(dt.and_utc());
    }
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
        return Some(dt.and_utc());
    }
    if let Ok(d) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return Some(d.and_hms_opt(0, 0, 0)?.and_utc());
    }
    None
}

fn ring_centroid(ring: &[(f64, f64)]) -> Option<(f64, f64)> {
    if ring.is_empty() {
        return None;
    }
    let mut lat_sum = 0.0;
    let mut lon_sum = 0.0;
    let mut count = 0usize;
    for &(lat, lon) in ring {
        if valid_lat_lon(lat, lon) {
            lat_sum += lat;
            lon_sum += lon;
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    Some((lat_sum / count as f64, lon_sum / count as f64))
}

fn extract_geojson_point_or_centroid(geom: &Value) -> Option<(f64, f64)> {
    let gtype = geom.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let coords = geom.get("coordinates")?;
    match gtype {
        "Point" => {
            let arr = coords.as_array()?;
            if arr.len() < 2 {
                return None;
            }
            let lon = arr[0].as_f64()?;
            let lat = arr[1].as_f64()?;
            valid_lat_lon(lat, lon).then_some((lat, lon))
        }
        "Polygon" => {
            let outer = coords.as_array()?.first()?.as_array()?;
            let pts: Vec<(f64, f64)> = outer
                .iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((a.get(1)?.as_f64()?, a.first()?.as_f64()?))
                })
                .collect();
            ring_centroid(&pts)
        }
        "MultiPolygon" => {
            let outer = coords
                .as_array()?
                .first()?
                .as_array()?
                .first()?
                .as_array()?;
            let pts: Vec<(f64, f64)> = outer
                .iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((a.get(1)?.as_f64()?, a.first()?.as_f64()?))
                })
                .collect();
            ring_centroid(&pts)
        }
        "MultiPoint" | "LineString" => {
            let pts: Vec<(f64, f64)> = coords
                .as_array()?
                .iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((a.get(1)?.as_f64()?, a.first()?.as_f64()?))
                })
                .collect();
            ring_centroid(&pts)
        }
        _ => None,
    }
}

/// Parse USGS `all_day.geojson`, retaining earthquakes with `mag >= 1.8`, sorted descending
/// by magnitude then time.
pub fn parse_usgs_earthquakes(json: &str) -> Vec<Earthquake> {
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
        let Some(mag) = props.get("mag").and_then(|v| v.as_f64()).map(|m| m as f32) else {
            continue;
        };
        if !mag.is_finite() || mag < 1.8 {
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
        let Some(lon_deg) = coords[0].as_f64() else {
            continue;
        };
        let Some(lat_deg) = coords[1].as_f64() else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let depth_km = coords.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let time_ms = props.get("time").and_then(|v| v.as_i64()).unwrap_or(0);
        let time_utc = DateTime::from_timestamp_millis(time_ms).unwrap_or_else(Utc::now);
        let id = feat
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("eq_{time_ms}"));
        let place = props
            .get("place")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown location")
            .to_string();
        let title = props
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("M{mag:.1} - {place}"));
        let tsunami = props
            .get("tsunami")
            .map(|v| v.as_i64().unwrap_or(0) != 0 || v.as_bool().unwrap_or(false))
            .unwrap_or(false);
        let url = props
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let alert_level = props
            .get("alert")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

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
            alert_level,
        });
    }

    out.sort_by(|a, b| {
        b.magnitude
            .partial_cmp(&a.magnitude)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.time_utc.cmp(&a.time_utc))
    });
    out
}

/// Parse USGS Volcano Science Center elevated volcanoes API (`volcanoApi/elevated`).
pub fn parse_usgs_volcanoes(json: &str) -> Vec<GlobalEvent> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root
        .as_array()
        .or_else(|| root.get("data").and_then(|v| v.as_array()))
    else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in items {
        let lat_deg = item
            .get("latitude")
            .or_else(|| item.get("lat"))
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
        let lon_deg = item
            .get("longitude")
            .or_else(|| item.get("long"))
            .or_else(|| item.get("lon"))
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
        let (Some(lat_deg), Some(lon_deg)) = (lat_deg, lon_deg) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let id = item
            .get("vnum")
            .or_else(|| item.get("volcano_id"))
            .or_else(|| item.get("noticeId"))
            .and_then(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .unwrap_or_else(|| format!("volc_{lat_deg:.2}_{lon_deg:.2}"));
        let name = item
            .get("vName")
            .or_else(|| item.get("volcano_name"))
            .or_else(|| item.get("volcanoName"))
            .and_then(|v| v.as_str())
            .unwrap_or("Volcano");
        let alert = item
            .get("alert_level")
            .or_else(|| item.get("alertLevel"))
            .and_then(|v| v.as_str())
            .unwrap_or("ADVISORY");
        let color = item
            .get("color_code")
            .or_else(|| item.get("colorCode"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let obs = item
            .get("noticeSynopsis")
            .or_else(|| item.get("obs_fullname"))
            .or_else(|| item.get("observatory"))
            .or_else(|| item.get("obs"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let severity = if color.is_empty() {
            alert.to_string()
        } else {
            format!("{alert} / {color}")
        };
        let url = item
            .get("noticeUrl")
            .or_else(|| item.get("volcano_url"))
            .or_else(|| item.get("v_url"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let time_utc = item
            .get("sentUtc")
            .or_else(|| item.get("sent_utc"))
            .or_else(|| item.get("alertDate"))
            .or_else(|| item.get("notice_data"))
            .and_then(|v| v.as_str())
            .and_then(parse_iso_utc)
            .unwrap_or_else(Utc::now);

        out.push(GlobalEvent {
            id,
            title: name.to_string(),
            category: DisasterKind::Volcano,
            lat_deg,
            lon_deg,
            severity,
            time_utc,
            source: "USGS-VSC".to_string(),
            summary: obs.to_string(),
            url,
            verified: true,
        });
    }
    out
}

/// Parse NASA EONET v3 natural events JSON.
pub fn parse_nasa_eonet(json: &str) -> Vec<GlobalEvent> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(events) = root.get("events").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for ev in events {
        let Some(id) = ev.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let title = ev
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Natural Event")
            .to_string();
        let cat_id = ev
            .get("categories")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|c| c.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let category = match cat_id {
            "wildfires" => DisasterKind::Wildfire,
            "volcanoes" => DisasterKind::Volcano,
            "severeStorms" => DisasterKind::Cyclone,
            "seaLakeIce" => DisasterKind::Iceberg,
            "floods" => DisasterKind::Flood,
            _ => DisasterKind::Other,
        };
        let Some(geoms) = ev.get("geometry").and_then(|v| v.as_array()) else {
            continue;
        };
        let Some(latest) = geoms.last() else {
            continue;
        };
        let Some((lat_deg, lon_deg)) = extract_geojson_point_or_centroid(latest) else {
            continue;
        };
        let time_utc = latest
            .get("date")
            .and_then(|v| v.as_str())
            .and_then(parse_iso_utc)
            .unwrap_or_else(Utc::now);
        let mag_val = latest.get("magnitudeValue").and_then(|v| v.as_f64());
        let mag_unit = latest
            .get("magnitudeUnit")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let severity = match mag_val {
            Some(v) if !mag_unit.is_empty() => format!("{v:.1} {mag_unit}"),
            Some(v) => format!("{v:.1}"),
            None => category.label().to_string(),
        };
        let summary = ev
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let url = ev
            .get("link")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        out.push(GlobalEvent {
            id: id.to_string(),
            title,
            category,
            lat_deg,
            lon_deg,
            severity,
            time_utc,
            source: "NASA-EONET".to_string(),
            summary,
            url,
            verified: true,
        });
    }
    out
}

/// Parse GDACS `/SEARCH` GeoJSON features, skipping `EQ` entries (covered by USGS with higher precision).
pub fn parse_gdacs_geojson(json: &str) -> Vec<GlobalEvent> {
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
        let etype = props
            .get("eventtype")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_uppercase();
        if etype == "EQ" {
            continue;
        }
        let category = match etype.as_str() {
            "TC" => DisasterKind::Cyclone,
            "FL" => DisasterKind::Flood,
            "VO" => DisasterKind::Volcano,
            "WF" => DisasterKind::Wildfire,
            "DR" => DisasterKind::Other,
            _ => DisasterKind::Other,
        };
        let Some(geom) = feat.get("geometry") else {
            continue;
        };
        let Some((lat_deg, lon_deg)) = extract_geojson_point_or_centroid(geom) else {
            continue;
        };
        let event_id = props
            .get("eventid")
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        let id = if event_id.is_empty() {
            format!("gdacs_{etype}_{lat_deg:.2}_{lon_deg:.2}")
        } else {
            format!("gdacs_{etype}_{event_id}")
        };
        let title = props
            .get("name")
            .or_else(|| props.get("eventname"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("GDACS {etype}"));
        let severity = props
            .get("alertlevel")
            .and_then(|v| v.as_str())
            .unwrap_or("Green")
            .to_string();
        let summary = props
            .get("htmldescription")
            .or_else(|| props.get("description"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let url = props
            .get("url")
            .and_then(|u| {
                u.as_str()
                    .or_else(|| u.get("report").and_then(|r| r.as_str()))
            })
            .unwrap_or("")
            .to_string();
        let time_utc = props
            .get("datemodified")
            .or_else(|| props.get("fromdate"))
            .or_else(|| props.get("todate"))
            .and_then(|v| v.as_str())
            .and_then(parse_iso_utc)
            .unwrap_or_else(Utc::now);

        out.push(GlobalEvent {
            id,
            title,
            category,
            lat_deg,
            lon_deg,
            severity,
            time_utc,
            source: "GDACS".to_string(),
            summary,
            url,
            verified: true,
        });
    }
    out
}

/// Parse NOAA NWS active GeoJSON weather alerts that contain inline Polygon/MultiPolygon geometry.
/// Ring vertices are stored as `(lat, lon)` pairs.
pub fn parse_nws_alerts(json: &str) -> Vec<WeatherWarning> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for feat in features {
        let Some(geom) = feat.get("geometry").filter(|g| !g.is_null()) else {
            continue;
        };
        let gtype = geom.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let Some(coords) = geom.get("coordinates").and_then(|v| v.as_array()) else {
            continue;
        };

        let mut polygons: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut push_ring = |ring_val: &Value| {
            if let Some(arr) = ring_val.as_array() {
                let ring: Vec<(f64, f64)> = arr
                    .iter()
                    .filter_map(|p| {
                        let pair = p.as_array()?;
                        let lon = pair.first()?.as_f64()?;
                        let lat = pair.get(1)?.as_f64()?;
                        valid_lat_lon(lat, lon).then_some((lat, lon))
                    })
                    .collect();
                if ring.len() >= 3 {
                    polygons.push(ring);
                }
            }
        };

        match gtype {
            "Polygon" => {
                if let Some(outer) = coords.first() {
                    push_ring(outer);
                }
            }
            "MultiPolygon" => {
                for poly in coords {
                    if let Some(outer) = poly.as_array().and_then(|p| p.first()) {
                        push_ring(outer);
                    }
                }
            }
            _ => continue,
        }

        if polygons.is_empty() {
            continue;
        }
        let mut lat_sum = 0.0;
        let mut lon_sum = 0.0;
        let mut total = 0usize;
        for ring in &polygons {
            for &(lat, lon) in ring {
                lat_sum += lat;
                lon_sum += lon;
                total += 1;
            }
        }
        if total == 0 {
            continue;
        }
        let lat_deg = lat_sum / total as f64;
        let lon_deg = lon_sum / total as f64;

        let Some(props) = feat.get("properties") else {
            continue;
        };
        let id = props
            .get("id")
            .or_else(|| feat.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let event = props
            .get("event")
            .and_then(|v| v.as_str())
            .unwrap_or("Weather Alert")
            .to_string();
        let severity = props
            .get("severity")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string();
        let area_desc = props
            .get("areaDesc")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let headline = props
            .get("headline")
            .and_then(|v| v.as_str())
            .unwrap_or(&event)
            .to_string();
        let sent_utc = props
            .get("sent")
            .and_then(|v| v.as_str())
            .and_then(parse_iso_utc);
        let expires_utc = props
            .get("expires")
            .and_then(|v| v.as_str())
            .and_then(parse_iso_utc);
        let url = props
            .get("web")
            .or_else(|| props.get("@id"))
            .or_else(|| feat.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        out.push(WeatherWarning {
            id,
            event,
            severity,
            area_desc,
            headline,
            lat_deg,
            lon_deg,
            polygons,
            sent_utc,
            expires_utc,
            url,
        });
    }
    out
}

/// Parse IODA `/v2/outages/alerts` JSON, filtering out `"normal"` level alerts and resolving
/// ISO-2 country codes to real geographic centroids.
pub fn parse_ioda_outages(json: &str) -> Vec<InternetOutage> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root
        .get("data")
        .and_then(|v| v.as_array())
        .or_else(|| root.as_array())
    else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in items {
        let level = item
            .get("level")
            .and_then(|v| v.as_str())
            .unwrap_or("normal")
            .to_string();
        if level.eq_ignore_ascii_case("normal") {
            continue;
        }
        let entity = item.get("entity");
        let entity_code = entity
            .and_then(|e| e.get("code"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let entity_name = entity
            .and_then(|e| e.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or(&entity_code)
            .to_string();
        let entity_type = entity
            .and_then(|e| e.get("type"))
            .and_then(|v| v.as_str())
            .unwrap_or("country")
            .to_string();

        let cc_lookup = if entity_code.len() == 2 {
            entity_code.as_str()
        } else if let Some((prefix, _)) = entity_code.split_once('-') {
            prefix
        } else {
            entity_code.as_str()
        };
        let Some((lat_deg, lon_deg)) = country_centroid(cc_lookup) else {
            continue;
        };

        let datasource = item
            .get("datasource")
            .and_then(|v| v.as_str())
            .unwrap_or("ioda")
            .to_string();
        let time_s = item.get("time").and_then(|v| v.as_i64()).unwrap_or(0);
        let time_utc = DateTime::from_timestamp(time_s, 0).unwrap_or_else(Utc::now);
        let value = item.get("value").and_then(|v| v.as_f64());
        let history = item.get("historyValue").and_then(|v| v.as_f64());
        let drop_pct = match (value, history) {
            (Some(v), Some(h)) if h > 0.0 => {
                Some((((h - v) / h) * 100.0).clamp(0.0, 100.0) as f32)
            }
            _ => None,
        };
        let id = format!("ioda_{datasource}_{entity_code}_{time_s}");

        out.push(InternetOutage {
            id,
            entity_name,
            entity_code,
            entity_type,
            datasource,
            level,
            lat_deg,
            lon_deg,
            time_utc,
            drop_pct,
        });
    }
    out
}

/// Return the latest `YYYY-MM-DD` date string found in a GPSJam `manifest.csv`.
pub fn parse_gpsjam_manifest_latest(csv: &str) -> Option<String> {
    let mut latest: Option<String> = None;
    for line in csv.lines() {
        for token in line.split(|c: char| c == ',' || c.is_whitespace()) {
            let t = token.trim();
            if t.len() == 10
                && t.as_bytes()[4] == b'-'
                && t.as_bytes()[7] == b'-'
                && NaiveDate::parse_from_str(t, "%Y-%m-%d").is_ok()
            {
                if latest.as_deref().map_or(true, |cur| t > cur) {
                    latest = Some(t.to_string());
                }
            }
        }
    }
    latest
}

/// Parse GPSJam daily H3 CSV (`hex,count_good_aircraft,count_bad_aircraft`), decoding cell
/// centroids with `h3o`, filtering `bad_count >= 2 && bad_ratio >= 0.08`, and capping to the
/// top 1,500 highest-interference zones.
pub fn parse_gpsjam_h3_csv(csv: &str) -> Vec<GpsJamZone> {
    let mut out = Vec::new();
    for line in csv.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split(',');
        let Some(hex) = parts.next().map(str::trim) else {
            continue;
        };
        if hex.eq_ignore_ascii_case("hex") || hex.is_empty() {
            continue;
        }
        let Some(good_count) = parts.next().and_then(|s| s.trim().parse::<u32>().ok()) else {
            continue;
        };
        let Some(bad_count) = parts.next().and_then(|s| s.trim().parse::<u32>().ok()) else {
            continue;
        };
        if bad_count < 2 {
            continue;
        }
        let total = good_count.saturating_add(bad_count);
        if total == 0 {
            continue;
        }
        let bad_ratio = bad_count as f32 / total as f32;
        if bad_ratio < 0.08 {
            continue;
        }
        let Ok(cell) = CellIndex::from_str(hex) else {
            continue;
        };
        let ll = LatLng::from(cell);
        out.push(GpsJamZone {
            hex_id: hex.to_string(),
            lat_deg: ll.lat(),
            lon_deg: ll.lng(),
            bad_ratio,
            bad_count,
            good_count,
        });
    }

    out.sort_by(|a, b| {
        b.bad_ratio
            .partial_cmp(&a.bad_ratio)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.bad_count.cmp(&a.bad_count))
    });
    out.truncate(1500);
    out
}

/// Parse NASA FIRMS VIIRS CSV (`latitude,longitude,bright_ti4,...,acq_date,acq_time,confidence`).
pub fn parse_nasa_firms_csv(csv: &str) -> Vec<GlobalEvent> {
    let mut lines = csv.lines();
    let Some(header_line) = lines.next() else {
        return Vec::new();
    };
    let headers: Vec<String> = header_line
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let col = |name: &str| headers.iter().position(|h| h == name);

    let (Some(i_lat), Some(i_lon)) = (col("latitude"), col("longitude")) else {
        return Vec::new();
    };
    let i_bright = col("bright_ti4").or_else(|| col("brightness"));
    let i_date = col("acq_date");
    let i_time = col("acq_time");
    let i_conf = col("confidence");

    let mut out = Vec::new();
    for (idx, line) in lines.enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').collect();
        let Some(lat_deg) = cols.get(i_lat).and_then(|s| s.trim().parse::<f64>().ok()) else {
            continue;
        };
        let Some(lon_deg) = cols.get(i_lon).and_then(|s| s.trim().parse::<f64>().ok()) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let bright = i_bright
            .and_then(|i| cols.get(i))
            .and_then(|s| s.trim().parse::<f32>().ok());
        let conf = i_conf
            .and_then(|i| cols.get(i))
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let verified = !matches!(conf.as_str(), "l" | "low");
        // Skip low-confidence noise when full-planet VIIRS returns tens of thousands of detections
        if !verified {
            continue;
        }
        let date_str = i_date.and_then(|i| cols.get(i)).map(|s| s.trim());
        let time_str = i_time.and_then(|i| cols.get(i)).map(|s| s.trim());
        let time_utc = date_str
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            .map(|d| {
                let t = time_str
                    .and_then(|ts| {
                        let padded = format!("{ts:0>4}");
                        NaiveTime::parse_from_str(&padded, "%H%M").ok()
                    })
                    .unwrap_or_else(|| NaiveTime::from_hms_opt(0, 0, 0).unwrap());
                d.and_time(t).and_utc()
            })
            .unwrap_or_else(Utc::now);

        let severity = bright
            .map(|b| format!("{b:.0} K"))
            .unwrap_or_else(|| conf.to_ascii_uppercase());

        out.push(GlobalEvent {
            id: format!("firms_{idx}_{lat_deg:.3}_{lon_deg:.3}"),
            title: "VIIRS Thermal Hotspot".to_string(),
            category: DisasterKind::ThermalHotspot,
            lat_deg,
            lon_deg,
            severity,
            time_utc,
            source: "NASA-FIRMS".to_string(),
            summary: format!("Confidence: {}", if conf.is_empty() { "N/A" } else { &conf }),
            url: "https://firms.modaps.eosdis.nasa.gov/map/".to_string(),
            verified,
        });
    }
    // Keep the brightest / most severe thermal detections capped cleanly so global GPU entity budget stays healthy
    if out.len() > 3_500 {
        out.sort_by(|a, b| {
            let ba = a.severity.trim_end_matches(" K").parse::<f32>().unwrap_or(0.0);
            let bb = b.severity.trim_end_matches(" K").parse::<f32>().unwrap_or(0.0);
            bb.partial_cmp(&ba).unwrap_or(std::cmp::Ordering::Equal)
        });
        out.truncate(3_500);
    }
    out
}

/// Parse ACLED API JSON (`{ "data": [...] }`), mapping Battles/Explosions/Violence to
/// `DisasterKind::Conflict` or `DisasterKind::Explosion`.
pub fn parse_acled_json(json: &str) -> Vec<GlobalEvent> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.get("data").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in items {
        let lat_deg = item
            .get("latitude")
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
        let lon_deg = item
            .get("longitude")
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
        let (Some(lat_deg), Some(lon_deg)) = (lat_deg, lon_deg) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let id = item
            .get("event_id_cnty")
            .or_else(|| item.get("data_id"))
            .and_then(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .unwrap_or_else(|| format!("acled_{lat_deg:.3}_{lon_deg:.3}"));
        let etype = item
            .get("event_type")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let sub_type = item
            .get("sub_event_type")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let et_low = etype.to_ascii_lowercase();
        let sub_low = sub_type.to_ascii_lowercase();
        let category = if et_low.contains("explosion")
            || et_low.contains("remote violence")
            || sub_low.contains("shelling")
            || sub_low.contains("air/drone strike")
        {
            DisasterKind::Explosion
        } else if et_low.contains("battle")
            || et_low.contains("violence")
            || et_low.contains("riot")
            || et_low.contains("protest")
        {
            DisasterKind::Conflict
        } else {
            DisasterKind::Other
        };
        let location = item
            .get("location")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let country = item
            .get("country")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let title = if !location.is_empty() && !country.is_empty() {
            format!("{etype}: {location}, {country}")
        } else if !country.is_empty() {
            format!("{etype}: {country}")
        } else {
            etype.to_string()
        };
        let summary = item
            .get("notes")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let fatalities = item
            .get("fatalities")
            .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
            .unwrap_or(0);
        let severity = if fatalities > 0 {
            format!("{fatalities} fat.")
        } else {
            sub_type.to_string()
        };
        let time_utc = item
            .get("event_date")
            .and_then(|v| v.as_str())
            .and_then(parse_iso_utc)
            .unwrap_or_else(Utc::now);

        out.push(GlobalEvent {
            id,
            title,
            category,
            lat_deg,
            lon_deg,
            severity,
            time_utc,
            source: "ACLED".to_string(),
            summary,
            url: "https://acleddata.com/".to_string(),
            verified: true,
        });
    }
    out
}

/// Embedded ISO-3166-1 alpha-2 country centroid lookup table (~180 countries/territories).
pub(crate) fn country_centroid(code: &str) -> Option<(f64, f64)> {
    let c = code.trim().to_ascii_uppercase();
    let coords = match c.as_str() {
        "AD" => (42.55, 1.60), "AE" => (23.42, 53.85), "AF" => (33.94, 67.71),
        "AG" => (17.06, -61.80), "AL" => (41.15, 20.17), "AM" => (40.07, 45.04),
        "AO" => (-11.20, 17.87), "AR" => (-38.42, -63.62), "AT" => (47.52, 14.55),
        "AU" => (-25.27, 133.78), "AZ" => (40.14, 47.58), "BA" => (43.92, 17.68),
        "BB" => (13.19, -59.54), "BD" => (23.68, 90.36), "BE" => (50.50, 4.47),
        "BF" => (12.24, -1.56), "BG" => (42.73, 25.49), "BH" => (25.93, 50.64),
        "BI" => (-3.37, 29.92), "BJ" => (9.31, 2.32), "BN" => (4.54, 114.73),
        "BO" => (-16.29, -63.59), "BR" => (-14.24, -51.93), "BS" => (25.03, -77.40),
        "BT" => (27.51, 90.43), "BW" => (-22.33, 24.68), "BY" => (53.71, 27.95),
        "BZ" => (17.19, -88.50), "CA" => (56.13, -106.35), "CD" => (-4.04, 21.76),
        "CF" => (6.61, 20.94), "CG" => (-0.23, 15.83), "CH" => (46.82, 8.23),
        "CI" => (7.54, -5.55), "CL" => (-35.68, -71.54), "CM" => (7.37, 12.35),
        "CN" => (35.86, 104.20), "CO" => (4.57, -74.30), "CR" => (9.75, -83.75),
        "CU" => (21.52, -77.78), "CV" => (16.00, -24.01), "CY" => (35.13, 33.43),
        "CZ" => (49.82, 15.47), "DE" => (51.17, 10.45), "DJ" => (11.83, 42.59),
        "DK" => (56.26, 9.50), "DM" => (15.41, -61.37), "DO" => (18.74, -70.16),
        "DZ" => (28.03, 1.66), "EC" => (-1.83, -78.18), "EE" => (58.60, 25.01),
        "EG" => (26.82, 30.80), "ER" => (15.18, 39.78), "ES" => (40.46, -3.75),
        "ET" => (9.15, 40.49), "FI" => (61.92, 25.75), "FJ" => (-16.58, 179.41),
        "FR" => (46.23, 2.21), "GA" => (-0.80, 11.61), "GB" => (55.38, -3.44),
        "GD" => (12.26, -61.60), "GE" => (42.32, 43.36), "GH" => (7.95, -1.02),
        "GL" => (71.71, -42.60), "GM" => (13.44, -15.31), "GN" => (9.95, -9.70),
        "GQ" => (1.65, 10.27), "GR" => (39.07, 21.82), "GT" => (15.78, -90.23),
        "GW" => (11.80, -15.18), "GY" => (4.86, -58.93), "HK" => (22.40, 114.11),
        "HN" => (15.20, -86.24), "HR" => (45.10, 15.20), "HT" => (18.97, -72.29),
        "HU" => (47.16, 19.50), "ID" => (-0.79, 113.92), "IE" => (53.41, -8.24),
        "IL" => (31.05, 34.85), "IN" => (20.59, 78.96), "IQ" => (33.22, 43.68),
        "IR" => (32.43, 53.69), "IS" => (64.96, -19.02), "IT" => (41.87, 12.57),
        "JM" => (18.11, -77.30), "JO" => (30.59, 36.24), "JP" => (36.20, 138.25),
        "KE" => (-0.02, 37.91), "KG" => (41.20, 74.77), "KH" => (12.57, 104.99),
        "KP" => (40.34, 127.51), "KR" => (35.91, 127.77), "KW" => (29.31, 47.48),
        "KZ" => (48.02, 66.92), "LA" => (19.86, 102.50), "LB" => (33.85, 35.86),
        "LK" => (7.87, 80.77), "LR" => (6.43, -9.43), "LS" => (-29.61, 28.23),
        "LT" => (55.17, 23.88), "LU" => (49.82, 6.13), "LV" => (56.88, 24.60),
        "LY" => (26.34, 17.23), "MA" => (31.79, -7.09), "MD" => (47.41, 28.37),
        "ME" => (42.71, 19.37), "MG" => (-18.77, 46.87), "MK" => (41.61, 21.75),
        "ML" => (17.57, -4.00), "MM" => (21.91, 95.96), "MN" => (46.86, 103.85),
        "MO" => (22.20, 113.54), "MR" => (21.01, -10.94), "MT" => (35.94, 14.38),
        "MU" => (-20.35, 57.55), "MV" => (3.20, 73.22), "MW" => (-13.25, 34.30),
        "MX" => (23.63, -102.55), "MY" => (4.21, 101.98), "MZ" => (-18.67, 35.53),
        "NA" => (-22.96, 18.49), "NC" => (-20.90, 165.62), "NE" => (17.61, 8.08),
        "NG" => (9.08, 8.68), "NI" => (12.87, -85.21), "NL" => (52.13, 5.29),
        "NO" => (60.47, 8.47), "NP" => (28.39, 84.12), "NZ" => (-40.90, 174.89),
        "OM" => (21.51, 55.92), "PA" => (8.54, -80.78), "PE" => (-9.19, -75.02),
        "PG" => (-6.31, 143.96), "PH" => (12.88, 121.77), "PK" => (30.38, 69.35),
        "PL" => (51.92, 19.15), "PR" => (18.22, -66.59), "PS" => (31.95, 35.23),
        "PT" => (39.40, -8.22), "PY" => (-23.44, -58.44), "QA" => (25.35, 51.18),
        "RO" => (45.94, 24.97), "RS" => (44.02, 21.01), "RU" => (61.52, 105.32),
        "RW" => (-1.94, 29.87), "SA" => (23.89, 45.08), "SB" => (-9.65, 160.16),
        "SD" => (12.86, 30.22), "SE" => (60.13, 18.64), "SG" => (1.35, 103.82),
        "SI" => (46.15, 14.99), "SK" => (48.67, 19.70), "SL" => (8.46, -11.78),
        "SN" => (14.50, -14.45), "SO" => (5.15, 46.20), "SR" => (3.92, -56.03),
        "SS" => (6.88, 31.31), "SV" => (13.79, -88.90), "SY" => (34.80, 39.00),
        "SZ" => (-26.52, 31.47), "TD" => (15.45, 18.73), "TG" => (8.62, 0.82),
        "TH" => (15.87, 100.99), "TJ" => (38.86, 71.28), "TL" => (-8.87, 125.73),
        "TM" => (38.97, 59.56), "TN" => (33.89, 9.54), "TR" => (38.96, 35.24),
        "TT" => (10.69, -61.22), "TW" => (23.70, 120.96), "TZ" => (-6.37, 34.89),
        "UA" => (48.38, 31.17), "UG" => (1.37, 32.29), "US" => (37.09, -95.71),
        "UY" => (-32.52, -55.77), "UZ" => (41.38, 64.59), "VE" => (6.42, -66.59),
        "VN" => (14.06, 108.28), "VU" => (-15.38, 166.96), "YE" => (15.55, 48.52),
        "ZA" => (-30.56, 22.94), "ZM" => (-13.13, 27.85), "ZW" => (-19.02, 29.15),
        "XK" => (42.60, 20.90), "UK" => (55.38, -3.44),
        _ => return None,
    };
    Some(coords)
}

pub fn usgs_quakes_url() -> String {
    "https://earthquake.usgs.gov/earthquakes/feed/v1.0/summary/all_day.geojson".to_string()
}

pub fn usgs_volcanoes_url() -> String {
    "https://volcanoes.usgs.gov/vsc/api/volcanoApi/elevated".to_string()
}

pub fn nasa_eonet_url() -> String {
    "https://eonet.gsfc.nasa.gov/api/v3/events?status=open&limit=100".to_string()
}

pub fn gdacs_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/events/gdacs", r.trim_end_matches('/'))
    } else {
        "https://www.gdacs.org/gdacsapi/api/events/geteventlist/SEARCH?alertlevel=Green;Orange;Red&eventlist=TC;FL;VO;WF;DR".to_string()
    }
}

pub fn nws_alerts_url() -> String {
    "https://api.weather.gov/alerts/active?status=actual&severity=Extreme,Severe,Moderate".to_string()
}

pub fn nhc_storms_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/weather/nhc", r.trim_end_matches('/'))
    } else {
        "https://www.nhc.noaa.gov/CurrentStorms.json".to_string()
    }
}

pub fn tsunami_ntwc_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/ocean/tsunami-ntwc", r.trim_end_matches('/'))
    } else {
        "https://www.tsunami.gov/events/xml/PAAQAtom.xml".to_string()
    }
}

pub fn tsunami_ptwc_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/ocean/tsunami-ptwc", r.trim_end_matches('/'))
    } else {
        "https://www.tsunami.gov/events/xml/PHEBAtom.xml".to_string()
    }
}

pub fn ioda_outages_url(now: DateTime<Utc>, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/events/ioda", r.trim_end_matches('/'))
    } else {
        let from = (now - chrono::Duration::hours(6)).timestamp();
        let until = now.timestamp();
        format!("https://api.ioda.inetintel.cc.gatech.edu/v2/outages/alerts?from={from}&until={until}&entityType=country")
    }
}

pub fn gpsjam_manifest_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/ew/gpsjam-manifest", r.trim_end_matches('/'))
    } else {
        "https://gpsjam.org/data/manifest.csv".to_string()
    }
}

pub fn gpsjam_day_url(date: &str, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/ew/gpsjam?date={date}", r.trim_end_matches('/'))
    } else {
        format!("https://gpsjam.org/data/{date}-h3_4.csv")
    }
}

pub fn nasa_firms_url(key: &str, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/events/firms?key={key}", r.trim_end_matches('/'))
    } else {
        format!("https://firms.modaps.eosdis.nasa.gov/api/area/csv/{key}/VIIRS_SNPP_NRT/world/1")
    }
}

pub fn acled_url(key: &str, email: &str, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/events/acled?key={key}&email={email}",
            r.trim_end_matches('/')
        )
    } else {
        format!("https://api.acleddata.com/acled/read?key={key}&email={email}&limit=250")
    }
}

/// Parse NOAA NHC `CurrentStorms.json` active tropical cyclones.
pub fn parse_nhc_current_storms(json: &str) -> Vec<GlobalEvent> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(storms) = root.get("activeStorms").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for s in storms {
        let lat_deg = s
            .get("latitudeNumeric")
            .or_else(|| s.get("lat"))
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let lon_deg = s
            .get("longitudeNumeric")
            .or_else(|| s.get("lon"))
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let (Some(lat_deg), Some(lon_deg)) = (lat_deg, lon_deg) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let id = s
            .get("id")
            .and_then(|v| v.as_str())
            .map(|x| format!("nhc_{x}"))
            .unwrap_or_else(|| format!("nhc_{lat_deg:.2}_{lon_deg:.2}"));
        let name = s
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Tropical Cyclone");
        let cls = s
            .get("classification")
            .and_then(|v| v.as_str())
            .unwrap_or("TC");
        let intensity_kt = s
            .get("intensity")
            .and_then(|v| v.as_str().and_then(|x| x.parse::<u32>().ok()).or_else(|| v.as_u64().map(|n| n as u32)));
        let pressure_mb = s
            .get("pressure")
            .and_then(|v| v.as_str().and_then(|x| x.parse::<u32>().ok()).or_else(|| v.as_u64().map(|n| n as u32)));
        let severity = match (intensity_kt, pressure_mb) {
            (Some(kt), Some(mb)) => format!("{cls} · {kt} kt · {mb} mb"),
            (Some(kt), None) => format!("{cls} · {kt} kt"),
            _ => cls.to_string(),
        };
        let movement = s
            .get("movementDir")
            .and_then(|v| v.as_u64())
            .map(|d| format!("Heading {d}°"))
            .unwrap_or_default();
        let time_utc = s
            .get("lastUpdate")
            .and_then(|v| v.as_str())
            .and_then(parse_iso_utc)
            .unwrap_or_else(Utc::now);
        let url = s
            .get("publicAdvisory")
            .and_then(|a| a.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("https://www.nhc.noaa.gov/")
            .to_string();

        out.push(GlobalEvent {
            id,
            title: format!("{cls} {name}"),
            category: DisasterKind::Cyclone,
            lat_deg,
            lon_deg,
            severity,
            time_utc,
            source: "NOAA-NHC".to_string(),
            summary: movement,
            url,
            verified: true,
        });
    }
    out
}

pub(crate) fn extract_xml_tag_text<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start_idx = xml.find(&open)?;
    let after_open = xml[start_idx + open.len()..].find('>')?;
    let body_start = start_idx + open.len() + after_open + 1;
    let end_rel = xml[body_start..].find(&close)?;
    Some(xml[body_start..body_start + end_rel].trim())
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

/// Parse NOAA NTWC / PTWC Tsunami Atom XML feeds (`PAAQAtom.xml`, `PHEBAtom.xml`).
pub fn parse_tsunami_atom_xml(xml: &str, center: &str) -> Vec<GlobalEvent> {
    let mut out = Vec::new();
    let feed_title = extract_xml_tag_text(xml, "title").unwrap_or("Tsunami Bulletin");
    let mut cursor = 0usize;

    while let Some(rel) = xml[cursor..].find("<entry") {
        let entry_start = cursor + rel;
        let Some(end_rel) = xml[entry_start..].find("</entry>") else {
            break;
        };
        let entry = &xml[entry_start..entry_start + end_rel + "</entry>".len()];
        cursor = entry_start + end_rel + "</entry>".len();

        let lat_deg = extract_xml_tag_text(entry, "geo:lat")
            .and_then(|s| s.parse::<f64>().ok());
        let lon_deg = extract_xml_tag_text(entry, "geo:long")
            .or_else(|| extract_xml_tag_text(entry, "geo:lon"))
            .and_then(|s| s.parse::<f64>().ok());
        let (Some(lat_deg), Some(lon_deg)) = (lat_deg, lon_deg) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let region = extract_xml_tag_text(entry, "title").unwrap_or("Ocean Basin");
        let id = extract_xml_tag_text(entry, "id")
            .map(|s| format!("tsunami_{center}_{s}"))
            .unwrap_or_else(|| format!("tsunami_{center}_{lat_deg:.2}_{lon_deg:.2}"));
        let time_utc = extract_xml_tag_text(entry, "updated")
            .and_then(parse_iso_utc)
            .unwrap_or_else(Utc::now);
        let raw_summary = extract_xml_tag_text(entry, "summary").unwrap_or("");
        let clean_summary = strip_html_tags(raw_summary);

        let low = format!("{feed_title} {clean_summary}").to_ascii_lowercase();
        let severity = if low.contains("warning") && !low.contains("no tsunami danger") {
            "WARNING".to_string()
        } else if low.contains("advisory") {
            "ADVISORY".to_string()
        } else if low.contains("watch") {
            "WATCH".to_string()
        } else {
            "INFORMATION".to_string()
        };

        let url = entry
            .find("href=\"https://www.tsunami.gov/")
            .and_then(|i| {
                let rest = &entry[i + 6..];
                let end = rest.find('"')?;
                Some(rest[..end].to_string())
            })
            .unwrap_or_else(|| "https://www.tsunami.gov/".to_string());

        out.push(GlobalEvent {
            id,
            title: format!("Tsunami ({center}): {region}"),
            category: DisasterKind::Tsunami,
            lat_deg,
            lon_deg,
            severity,
            time_utc,
            source: format!("NOAA-{center}"),
            summary: clean_summary.chars().take(240).collect(),
            url,
            verified: true,
        });
    }
    out
}

pub fn bbc_world_rss_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/news/bbc", r.trim_end_matches('/'))
    } else {
        "https://feeds.bbci.co.uk/news/world/rss.xml".to_string()
    }
}

pub fn aljazeera_rss_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/news/aljazeera", r.trim_end_matches('/'))
    } else {
        "https://www.aljazeera.com/xml/rss/all.xml".to_string()
    }
}

pub fn dw_world_rss_url() -> &'static str {
    "https://rss.dw.com/xml/rss-en-world"
}

pub fn france24_rss_url() -> &'static str {
    "https://www.france24.com/en/rss"
}

pub fn guardian_world_rss_url() -> &'static str {
    "https://www.theguardian.com/world/rss"
}

pub fn npr_world_rss_url() -> &'static str {
    "https://feeds.npr.org/1004/rss.xml"
}

pub fn abc_au_world_rss_url() -> &'static str {
    "https://www.abc.net.au/news/feed/51120/rss.xml"
}

pub fn un_news_rss_url() -> &'static str {
    "https://news.un.org/feed/subscribe/en/news/all/rss.xml"
}

pub fn photon_reverse_url(lat: f64, lon: f64, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/geo/streets?lat={lat:.4}&lon={lon:.4}", r.trim_end_matches('/'))
    } else {
        format!("https://photon.komoot.io/reverse?lon={lon:.4}&lat={lat:.4}&limit=10")
    }
}

pub(crate) fn clean_xml_cdata(s: &str) -> String {
    let t = s.trim();
    let inner = t
        .strip_prefix("<![CDATA[")
        .and_then(|x| x.strip_suffix("]]>"))
        .unwrap_or(t);
    decode_html_entities_clean(&strip_html_tags(inner))
}

pub(crate) fn contains_word_phrase(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let nlen = needle.len();
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let right_idx = abs + nlen;
        let right_ok = right_idx >= bytes.len() || !bytes[right_idx].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// Match headline/description against a global geopolitical & city-first gazetteer with word boundaries.
fn geolocate_news_text(text: &str) -> Option<(&'static str, f64, f64)> {
    let low = text.to_ascii_lowercase();
    // Cities & maritime chokepoints FIRST, then countries/regions!
    const GAZETTEER: &[(&str, &str, f64, f64)] = &[
        // Cities & strategic zones
        ("kyiv", "Kyiv, Ukraine", 50.45, 30.52), ("kharkiv", "Kharkiv, Ukraine", 49.99, 36.23),
        ("odesa", "Odesa, Ukraine", 46.48, 30.72), ("crimea", "Crimea", 45.30, 34.40),
        ("gaza", "Gaza", 31.50, 34.47), ("jerusalem", "Jerusalem", 31.77, 35.21),
        ("tel aviv", "Tel Aviv, Israel", 32.09, 34.78), ("beirut", "Beirut, Lebanon", 33.89, 35.50),
        ("damascus", "Damascus, Syria", 33.51, 36.28), ("tehran", "Tehran, Iran", 35.69, 51.39),
        ("hormuz", "Strait of Hormuz", 26.57, 56.25), ("red sea", "Red Sea", 20.0, 38.5),
        ("suez", "Suez Canal", 30.45, 32.35), ("bab el-mandeb", "Bab el-Mandeb", 12.60, 43.33),
        ("beijing", "Beijing, China", 39.90, 116.41), ("shanghai", "Shanghai, China", 31.23, 121.47),
        ("hong kong", "Hong Kong", 22.32, 114.17), ("taipei", "Taipei, Taiwan", 25.03, 121.57),
        ("south china sea", "South China Sea", 14.5, 114.5), ("taiwan strait", "Taiwan Strait", 24.0, 119.5),
        ("moscow", "Moscow, Russia", 55.76, 37.62), ("st petersburg", "St Petersburg", 59.93, 30.34),
        ("pyongyang", "Pyongyang, DPRK", 39.04, 125.76), ("seoul", "Seoul, S. Korea", 37.57, 126.98),
        ("tokyo", "Tokyo, Japan", 35.68, 139.65), ("delhi", "New Delhi, India", 28.61, 77.21),
        ("mumbai", "Mumbai, India", 19.08, 72.88), ("kabul", "Kabul, Afghanistan", 34.56, 69.21),
        ("islamabad", "Islamabad, Pakistan", 33.69, 73.05), ("bangkok", "Bangkok, Thailand", 13.76, 100.50),
        ("singapore", "Singapore", 1.35, 103.82), ("manila", "Manila, Philippines", 14.60, 120.98),
        ("jakarta", "Jakarta, Indonesia", -6.21, 106.85), ("sydney", "Sydney, Australia", -33.87, 151.21),
        ("london", "London, UK", 51.51, -0.13), ("paris", "Paris, France", 48.86, 2.35),
        ("berlin", "Berlin, Germany", 52.52, 13.41), ("brussels", "Brussels / NATO", 50.85, 4.35),
        ("rome", "Rome, Italy", 41.90, 12.50), ("madrid", "Madrid, Spain", 40.42, -3.70),
        ("warsaw", "Warsaw, Poland", 52.23, 21.01), ("istanbul", "Istanbul, Turkey", 41.01, 28.98),
        ("ankara", "Ankara, Turkey", 39.93, 32.86), ("athens", "Athens, Greece", 37.98, 23.73),
        ("black sea", "Black Sea", 43.4, 34.3), ("baltic sea", "Baltic Sea", 58.0, 20.0),
        ("cairo", "Cairo, Egypt", 30.04, 31.24), ("khartoum", "Khartoum, Sudan", 15.50, 32.56),
        ("nairobi", "Nairobi, Kenya", -1.29, 36.82), ("lagos", "Lagos, Nigeria", 6.52, 3.38),
        ("johannesburg", "Johannesburg, SA", -26.20, 28.05), ("kinshasa", "Kinshasa, DRC", -4.44, 15.27),
        ("pentagon", "Pentagon, US", 38.87, -77.05), ("washington", "Washington DC", 38.91, -77.04),
        ("new york", "New York, US", 40.71, -74.01), ("california", "California, US", 36.78, -119.42),
        ("texas", "Texas, US", 31.97, -99.90), ("florida", "Florida, US", 27.99, -81.76),
        ("panama canal", "Panama Canal", 9.08, -79.68), ("bogota", "Bogota, Colombia", 4.71, -74.07),
        ("lima", "Lima, Peru", -12.05, -77.04), ("santiago", "Santiago, Chile", -33.45, -70.67),
        ("buenos aires", "Buenos Aires", -34.60, -58.38), ("sao paulo", "Sao Paulo, Brazil", -23.55, -46.63),
        // Countries & regions
        ("ukraine", "Ukraine", 48.38, 31.17), ("israel", "Israel", 31.05, 34.85),
        ("lebanon", "Lebanon", 33.85, 35.86), ("syria", "Syria", 34.80, 39.00),
        ("iran", "Iran", 32.43, 53.69), ("yemen", "Yemen", 15.55, 48.52),
        ("sudan", "Sudan", 15.50, 32.56), ("taiwan", "Taiwan", 23.70, 120.96),
        ("china", "China", 35.86, 104.20), ("russia", "Russia", 55.76, 37.62),
        ("north korea", "North Korea", 40.34, 127.51), ("south korea", "South Korea", 37.57, 126.98),
        ("japan", "Japan", 36.20, 138.25), ("india", "India", 20.59, 78.96),
        ("pakistan", "Pakistan", 30.38, 69.35), ("afghanistan", "Afghanistan", 33.94, 67.71),
        ("bangladesh", "Bangladesh", 23.68, 90.36), ("sri lanka", "Sri Lanka", 7.87, 80.77),
        ("myanmar", "Myanmar", 21.91, 95.96), ("thailand", "Thailand", 15.87, 100.99),
        ("vietnam", "Vietnam", 14.06, 108.28), ("malaysia", "Malaysia", 4.21, 101.98),
        ("philippines", "Philippines", 12.88, 121.77), ("indonesia", "Indonesia", -0.79, 113.92),
        ("australia", "Australia", -25.27, 133.78), ("new zealand", "New Zealand", -40.90, 174.89),
        ("united kingdom", "United Kingdom", 54.0, -2.0), ("britain", "United Kingdom", 54.0, -2.0),
        ("uk", "United Kingdom", 54.0, -2.0), ("ireland", "Ireland", 53.41, -8.24),
        ("france", "France", 46.23, 2.21), ("germany", "Germany", 51.17, 10.45),
        ("italy", "Italy", 41.87, 12.57), ("spain", "Spain", 40.46, -3.75),
        ("portugal", "Portugal", 39.40, -8.22), ("poland", "Poland", 51.92, 19.15),
        ("turkey", "Turkey", 38.96, 35.24), ("greece", "Greece", 39.07, 21.82),
        ("sweden", "Sweden", 60.13, 18.64), ("finland", "Finland", 61.92, 25.75),
        ("norway", "Norway", 60.47, 8.47), ("netherlands", "Netherlands", 52.13, 5.29),
        ("egypt", "Egypt", 26.82, 30.80), ("morocco", "Morocco", 31.79, -7.09),
        ("algeria", "Algeria", 28.03, 1.66), ("tunisia", "Tunisia", 33.89, 9.54),
        ("libya", "Libya", 26.34, 17.23), ("nigeria", "Nigeria", 9.08, 8.68),
        ("ghana", "Ghana", 7.95, -1.02), ("kenya", "Kenya", -0.02, 37.91),
        ("ethiopia", "Ethiopia", 9.15, 40.49), ("south africa", "South Africa", -30.56, 22.94),
        ("somalia", "Somalia", 5.15, 46.20), ("congo", "DR Congo", -4.04, 21.76),
        ("mali", "Mali", 17.57, -4.00), ("niger", "Niger", 17.61, 8.08),
        ("united states", "United States", 38.91, -77.04), ("u.s.", "United States", 38.91, -77.04),
        ("us", "United States", 38.91, -77.04), ("america", "United States", 38.91, -77.04),
        ("canada", "Canada", 56.13, -106.35), ("mexico", "Mexico", 23.63, -102.55),
        ("cuba", "Cuba", 21.52, -77.78), ("haiti", "Haiti", 18.97, -72.29),
        ("brazil", "Brazil", -14.24, -51.93), ("argentina", "Argentina", -38.42, -63.62),
        ("chile", "Chile", -35.68, -71.54), ("peru", "Peru", -9.19, -75.02),
        ("ecuador", "Ecuador", -1.83, -78.18), ("venezuela", "Venezuela", 6.42, -66.59),
        ("colombia", "Colombia", 4.57, -74.30), ("kazakhstan", "Kazakhstan", 48.02, 66.92),
        ("uzbekistan", "Uzbekistan", 41.38, 64.59), ("georgia", "Georgia", 42.32, 43.36),
        ("armenia", "Armenia", 40.07, 45.04), ("azerbaijan", "Azerbaijan", 40.14, 47.58),
        ("greenland", "Greenland", 71.71, -42.60), ("arctic", "Arctic", 78.0, 15.0),
        ("nato", "NATO / Brussels", 50.85, 4.35), ("baltic", "Baltic Sea", 57.5, 19.5),
        ("iraq", "Iraq", 33.22, 43.68), ("saudi", "Saudi Arabia", 23.89, 45.08),
        ("qatar", "Qatar", 25.35, 51.18), ("uae", "UAE", 23.42, 53.85),
    ];
    for &(needle, label, lat, lon) in GAZETTEER {
        if contains_word_phrase(&low, needle) {
            return Some((label, lat, lon));
        }
    }
    None
}

/// Parse RSS 2.0 XML news items (BBC World, Al Jazeera, DW, France 24, Guardian) and correlate geographically.
pub fn parse_geolocated_news_rss(xml: &str, source: &str) -> Vec<NewsItem> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    let mut idx = 0usize;

    while let Some(rel) = xml[cursor..].find("<item") {
        let start = cursor + rel;
        let Some(end_rel) = xml[start..].find("</item>") else { break };
        let item = &xml[start..start + end_rel + "</item>".len()];
        cursor = start + end_rel + "</item>".len();

        let title = extract_xml_tag_text(item, "title")
            .map(clean_xml_cdata)
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let summary = extract_xml_tag_text(item, "description")
            .map(clean_xml_cdata)
            .unwrap_or_default();
        let combined = format!("{title} {summary}");
        let Some((region, lat_deg, lon_deg)) = geolocate_news_text(&combined) else {
            continue;
        };
        let url = extract_xml_tag_text(item, "link")
            .map(clean_xml_cdata)
            .unwrap_or_default();
        // Skip video-only / photo-gallery / live-blog stub URLs that carry no full written editorial article
        let url_low = url.to_ascii_lowercase();
        if url_low.contains("/video/")
            || url_low.contains("/videos/")
            || url_low.contains("/gallery/")
            || url_low.contains("/program/")
            || url_low.contains("/av/")
            || url_low.contains("/podcasts/")
        {
            continue;
        }
        let parsed_pub_date = extract_xml_tag_text(item, "pubDate")
            .map(clean_xml_cdata)
            .and_then(|s| DateTime::parse_from_rfc2822(s.trim()).ok())
            .map(|dt| dt.with_timezone(&Utc));
        let date_known = parsed_pub_date.is_some();
        let time_utc = parsed_pub_date.unwrap_or_else(|| Utc::now() - chrono::Duration::hours(12));
        let low = combined.to_ascii_lowercase();
        let is_military_related = [
            "military", "troop", "navy", "warship", "missile", "strike", "exercise", "drill",
            "nato", "army", "air force", "drone", "carrier", "defense", "defence", "deployment",
            "fighter jet", "artillery", "ceasefire", "soldier", "submarine", "nuclear",
        ]
        .iter()
        .any(|kw| low.contains(kw));

        // Extract full article text immediately if the RSS feed embeds `<content:encoded>` or rich multi-paragraph `<description>` (SubTel, NPR, Guardian)!
        let inline_article_body = extract_xml_tag_text(item, "content:encoded")
            .or_else(|| {
                let raw_desc = extract_xml_tag_text(item, "description")?;
                if raw_desc.len() >= 450 && raw_desc.contains("<p") {
                    Some(raw_desc)
                } else {
                    None
                }
            })
            .and_then(|raw_html| {
                let unwrapped = raw_html
                    .trim()
                    .strip_prefix("<![CDATA[")
                    .and_then(|x| x.strip_suffix("]]>"))
                    .unwrap_or(raw_html);
                extract_article_body_from_html(unwrapped)
            });

        idx += 1;

        // Classify initial gazetteer precision (city/chokepoint vs country)
        let init_prec = if region.contains(',') || region.contains("Canal") || region.contains("Strait") {
            LocationPrecision::City
        } else {
            LocationPrecision::Country
        };

        let init_lat = lat_deg.clamp(-85.0, 85.0);
        let init_lon = lon_deg.clamp(-179.5, 179.5);
        out.push(NewsItem {
            id: format!("news_{source}_{idx}"),
            title,
            summary: summary.chars().take(900).collect(),
            source: source.to_string(),
            region_label: region.to_string(),
            country_iso2: String::new(),
            macro_region: "GLOBAL".to_string(),
            cluster_id: 0,
            corroboration_count: 1,
            corroborating_sources: Vec::new(),
            lat_deg: init_lat,
            lon_deg: init_lon,
            anchor_lat: init_lat,
            anchor_lon: init_lon,
            importance: if is_military_related { 1.5 } else { 1.0 },
            lod_rank: 0,
            date_known,
            location_precision: init_prec,
            street_address: None,
            time_utc,
            url,
            is_military_related,
            article_body: inline_article_body,
            article_fetching: false,
            geocode_attempted: false,
        });
        if out.len() >= 22 {
            break;
        }
    }
    out
}

/// Deterministically spaces out overlapping news pins across ALL merged feeds in a clean golden-angle
/// spiral so two headlines in the same country or city NEVER stack on the same pixel and remain
/// individually clickable! Maritime/sea pins keep a tighter radius so they stay over water.
pub fn spread_overlapping_news_pins(items: &mut [NewsItem]) {
    let mut placed: Vec<(f64, f64)> = Vec::with_capacity(items.len());
    const GOLDEN_ANGLE: f64 = 2.399_963_229_728_653; // ~137.508°

    for item in items.iter_mut() {
        let base_lat = item.lat_deg;
        let base_lon = item.lon_deg;
        let is_maritime = is_maritime_region(&item.region_label) || item.source == "SUBTEL-CABLE";
        let min_sep = if is_maritime { 0.42_f64 } else { 0.72_f64 };
        let step_r = if is_maritime { 0.36_f64 } else { 0.58_f64 };
        let cos_lat = base_lat.to_radians().cos().abs().max(0.25);

        let mut cand_lat = base_lat;
        let mut cand_lon = base_lon;
        for ring in 0..24usize {
            let collides = placed.iter().any(|&(pl, po)| {
                let dlat = cand_lat - pl;
                let dlon = (cand_lon - po) * cos_lat;
                (dlat * dlat + dlon * dlon).sqrt() < min_sep
            });
            if !collides {
                break;
            }
            let r = step_r * ((ring + 1) as f64).sqrt();
            let ang = (ring as f64 + 1.0) * GOLDEN_ANGLE;
            cand_lat = (base_lat + r * ang.sin()).clamp(-84.5, 84.5);
            cand_lon = (base_lon + (r * ang.cos()) / cos_lat).clamp(-179.5, 179.5);
        }
        item.lat_deg = cand_lat;
        item.lon_deg = cand_lon;
        placed.push((cand_lat, cand_lon));
    }
}

/// Returns `true` if a region label describes a sea, ocean, strait, canal, or maritime zone
/// (which should NEVER be land-geocoded onto an arbitrary coastal town!).
/// Uses word-boundary matching so names like "Seattle" or "Chelsea" never match "sea".
pub fn is_maritime_region(region: &str) -> bool {
    let low = region.to_ascii_lowercase();
    ["sea", "ocean", "strait", "canal", "gulf", "channel", "mandeb", "arctic"]
        .iter()
        .any(|kw| contains_word_phrase(&low, kw))
}

/// Extracts a specific street, road, avenue, square, landmark, station, hospital, or district phrase
/// from a news headline + summary so Photon can pin breaking events down to the exact street.
pub fn extract_specific_location_query(title: &str, summary: &str, region: &str) -> String {
    let combined = format!("{title}. {summary}");
    const STREET_MARKERS: &[&str] = &[
        "Street", "Road", "Avenue", "Boulevard", "Square", "Plaza", "Bridge", "Airport",
        "Station", "Hospital", "University", "Embassy", "Port", "Harbor", "Harbour",
        "Market", "District", "Neighborhood", "Neighbourhood", "Quarter", "Suburb",
        "Highway", "Motorway", "Freeway", "Park", "Beach", "Cathedral", "Mosque",
        "Synagogue", "Palace", "Parliament", "Base", "Refinery", "Plant",
    ];
    let words: Vec<&str> = combined.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        let clean = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'');
        if STREET_MARKERS.iter().any(|&m| clean.eq_ignore_ascii_case(m)) {
            let start = i.saturating_sub(2);
            let mut phrase = Vec::new();
            for tok in &words[start..=i] {
                let t = tok.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'');
                if !t.is_empty()
                    && (t.chars().next().is_some_and(|c| c.is_uppercase() || c.is_ascii_digit())
                        || t.eq_ignore_ascii_case("of")
                        || t.eq_ignore_ascii_case("de")
                        || t.eq_ignore_ascii_case("la")
                        || t.eq_ignore_ascii_case("st"))
                {
                    phrase.push(t);
                } else {
                    phrase.clear();
                }
            }
            if phrase.len() >= 2 {
                return format!("{}, {region}", phrase.join(" "));
            }
        }
    }
    region.to_string()
}

pub fn photon_search_url(query: &str, bias_lat: Option<f64>, bias_lon: Option<f64>) -> String {
    let encoded: String = query
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            b' ' => "+".to_string(),
            other => format!("%{:02X}", other),
        })
        .collect();
    if let (Some(la), Some(lo)) = (bias_lat, bias_lon) {
        format!("https://photon.komoot.io/api/?q={encoded}&lat={la:.4}&lon={lo:.4}&limit=3")
    } else {
        format!("https://photon.komoot.io/api/?q={encoded}&limit=3")
    }
}

/// Parses a Photon search GeoJSON response into `(lat, lon, formatted_address, precision)`.
pub fn parse_photon_search_pin(json: &str) -> Option<(f64, f64, String, LocationPrecision)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let feats = root.get("features")?.as_array()?;
    let feat = feats.first()?;
    let coords = feat.pointer("/geometry/coordinates")?.as_array()?;
    let lon = coords.first()?.as_f64()?;
    let lat = coords.get(1)?.as_f64()?;
    if !valid_lat_lon(lat, lon) {
        return None;
    }
    let props = feat.get("properties")?;
    let ptype = props.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let osm_key = props.get("osm_key").and_then(|v| v.as_str()).unwrap_or("");
    let name = props.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let street = props.get("street").and_then(|v| v.as_str()).unwrap_or("");
    let housenumber = props.get("housenumber").and_then(|v| v.as_str()).unwrap_or("");
    let city = props
        .get("city")
        .or_else(|| props.get("district"))
        .or_else(|| props.get("county"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let country = props.get("country").and_then(|v| v.as_str()).unwrap_or("");

    let precision = if ptype == "house" || ptype == "street" || !street.is_empty() || osm_key == "highway" {
        LocationPrecision::Street
    } else if osm_key == "amenity" || osm_key == "building" || osm_key == "aeroway" || osm_key == "railway" {
        LocationPrecision::Landmark
    } else if ptype == "city" || ptype == "district" || ptype == "locality" {
        LocationPrecision::City
    } else if ptype == "state" || ptype == "county" {
        LocationPrecision::Region
    } else {
        LocationPrecision::Country
    };

    let mut parts: Vec<String> = Vec::new();
    if !housenumber.is_empty() && !street.is_empty() {
        parts.push(format!("{housenumber} {street}"));
    } else if !street.is_empty() {
        parts.push(street.to_string());
    }
    if !name.is_empty() && !parts.iter().any(|p| p.eq_ignore_ascii_case(name)) {
        parts.push(name.to_string());
    }
    if !city.is_empty() && !parts.iter().any(|p| p.eq_ignore_ascii_case(city)) {
        parts.push(city.to_string());
    }
    if !country.is_empty() && !parts.iter().any(|p| p.eq_ignore_ascii_case(country)) {
        parts.push(country.to_string());
    }
    let addr = if parts.is_empty() {
        format!("{lat:.5}°, {lon:.5}°")
    } else {
        parts.join(", ")
    };
    Some((lat, lon, addr, precision))
}

fn strip_tag_block(input: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find(&open) {
        let start = cursor + rel;
        out.push_str(&input[cursor..start]);
        if let Some(end_rel) = lower[start..].find(&close) {
            cursor = start + end_rel + close.len();
        } else {
            cursor = input.len();
            break;
        }
    }
    if cursor < input.len() {
        out.push_str(&input[cursor..]);
    }
    out
}

pub(crate) fn decode_html_entities_clean(s: &str) -> String {
    let base = s
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&rsquo;", "'")
        .replace("&lsquo;", "'")
        .replace("&rdquo;", "\"")
        .replace("&ldquo;", "\"")
        .replace("&hellip;", "…")
        .replace("&#x27;", "'")
        .replace("&#x2019;", "'")
        .replace("&#x2018;", "'")
        .replace("&#x201C;", "\"")
        .replace("&#x201D;", "\"")
        .replace("&#x2014;", "—")
        .replace("&#8217;", "'")
        .replace("&#8216;", "'")
        .replace("&#8220;", "\"")
        .replace("&#8221;", "\"")
        .replace("&#8211;", "–")
        .replace("&#8212;", "—");
    // Also decode any remaining numeric `&#NNN;` / `&#xHHH;` entities
    let mut out = String::with_capacity(base.len());
    let mut rest = base.as_str();
    while let Some(amp) = rest.find("&#") {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 2..];
        if let Some(semi) = after.find(';') {
            if semi <= 8 {
                let code = &after[..semi];
                let ch_opt = if let Some(hex) = code.strip_prefix('x').or_else(|| code.strip_prefix('X')) {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                } else {
                    code.parse::<u32>().ok().and_then(char::from_u32)
                };
                if let Some(ch) = ch_opt {
                    out.push(ch);
                    rest = &after[semi + 1..];
                    continue;
                }
            }
        }
        out.push_str("&#");
        rest = after;
    }
    out.push_str(rest);
    out
}

fn extract_paragraphs_from_slice(slice: &str) -> Vec<String> {
    let low_slice = slice.to_ascii_lowercase();
    let mut paragraphs: Vec<String> = Vec::new();
    let mut cursor = 0usize;
    while let Some(p_rel) = low_slice[cursor..].find("<p") {
        let p_abs = cursor + p_rel;
        // Guard against `<pre`, `<picture`, `<path`, `<param`
        if let Some(next_b) = low_slice.as_bytes().get(p_abs + 2) {
            if !matches!(next_b, b'>' | b' ' | b'\t' | b'\n' | b'\r') {
                cursor = p_abs + 2;
                continue;
            }
        }
        let Some(gt_rel) = low_slice[p_abs..].find('>') else { break };
        let body_start = p_abs + gt_rel + 1;
        let Some(end_rel) = low_slice[body_start..].find("</p>") else { break };
        let raw_p = &slice[body_start..body_start + end_rel];
        cursor = body_start + end_rel + 4;

        let cleaned = decode_html_entities_clean(&strip_html_tags(raw_p));
        let compact = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        let low_c = compact.to_ascii_lowercase();
        if compact.len() < 42
            || low_c.contains("cookie")
            || low_c.contains("subscribe to")
            || low_c.contains("sign up for")
            || low_c.contains("all rights reserved")
            || low_c.contains("privacy policy")
            || low_c.contains("javascript is disabled")
            || low_c.contains("enable javascript")
            || low_c.contains("bbc is not responsible for the content of external sites")
            || low_c.contains("follow us on")
        {
            continue;
        }
        if !paragraphs.iter().any(|existing| existing == &compact) {
            paragraphs.push(compact);
        }
        if paragraphs.len() >= 22 {
            break;
        }
    }
    paragraphs
}

/// Extracts structured JSON-LD `"articleBody"` when publishers embed it in `<script type="application/ld+json">`.
fn extract_jsonld_article_body(raw_html: &str) -> Option<String> {
    let lower = raw_html.to_ascii_lowercase();
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find("ld+json") {
        let pos = cursor + rel;
        let Some(gt) = lower[pos..].find('>') else { break };
        let start = pos + gt + 1;
        let Some(end_rel) = lower[start..].find("</script>") else { break };
        let json_txt = raw_html[start..start + end_rel].trim();
        cursor = start + end_rel + 9;
        if let Ok(val) = serde_json::from_str::<Value>(json_txt) {
            let find_body = |v: &Value| -> Option<String> {
                if let Some(s) = v.get("articleBody").and_then(|x| x.as_str()) {
                    return Some(s.to_string());
                }
                if let Some(arr) = v.get("@graph").and_then(|x| x.as_array()) {
                    for node in arr {
                        if let Some(s) = node.get("articleBody").and_then(|x| x.as_str()) {
                            return Some(s.to_string());
                        }
                    }
                }
                if let Some(arr) = v.as_array() {
                    for node in arr {
                        if let Some(s) = node.get("articleBody").and_then(|x| x.as_str()) {
                            return Some(s.to_string());
                        }
                    }
                }
                None
            };
            if let Some(body) = find_body(&val) {
                let cleaned = decode_html_entities_clean(&strip_html_tags(&body));
                let paras: Vec<String> = cleaned
                    .split('\n')
                    .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                    .filter(|l| l.len() >= 35)
                    .take(22)
                    .collect();
                let joined = paras.join("\n\n");
                if joined.len() >= 240 {
                    return Some(joined);
                }
            }
        }
    }
    None
}

/// Clean native HTML-to-Article-Body extractor for TERRA-MCTL's styled Article Reader modal.
/// 4-stage extraction: JSON-LD `articleBody` -> richest `<article>` block (never fooled by empty sidebar cards!)
/// -> `<main>` -> full stripped `<body>` — guarantees full text across BBC, Al Jazeera, DW, France 24,
/// The Guardian, NPR, ABC AU, UN News & SubTel Forum!
pub fn extract_article_body_from_html(html: &str) -> Option<String> {
    // Stage A: Structured JSON-LD articleBody (before stripping <script>)
    let jsonld_body = extract_jsonld_article_body(html);

    // Strip non-editorial chrome tags
    let mut cleaned = strip_tag_block(html, "script");
    for tag in ["style", "svg", "noscript", "nav", "footer", "aside", "figcaption", "form"] {
        cleaned = strip_tag_block(&cleaned, tag);
    }
    let lower = cleaned.to_ascii_lowercase();

    // Stage B: Inspect ALL <article> blocks and pick the one with the richest editorial text!
    let mut best_paras: Vec<String> = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find("<article") {
        let a_start = cursor + rel;
        let a_end = lower[a_start..]
            .find("</article>")
            .map(|e| a_start + e)
            .unwrap_or(cleaned.len());
        let cand = extract_paragraphs_from_slice(&cleaned[a_start..a_end]);
        let cand_chars: usize = cand.iter().map(|s| s.len()).sum();
        let best_chars: usize = best_paras.iter().map(|s| s.len()).sum();
        if cand_chars > best_chars {
            best_paras = cand;
        }
        cursor = (a_end + 10).min(cleaned.len());
    }

    // Stage C: Fallback to <main> if <article> wasn't used or only held short cards (Al Jazeera, NPR, UN News!)
    let best_chars: usize = best_paras.iter().map(|s| s.len()).sum();
    if best_paras.len() < 2 || best_chars < 260 {
        if let Some(m_start) = lower.find("<main") {
            let m_end = lower[m_start..]
                .find("</main>")
                .map(|e| m_start + e)
                .unwrap_or(cleaned.len());
            let main_paras = extract_paragraphs_from_slice(&cleaned[m_start..m_end]);
            let main_chars: usize = main_paras.iter().map(|s| s.len()).sum();
            if main_chars > best_chars {
                best_paras = main_paras;
            }
        }
    }

    // Stage D: Fallback to full stripped page body (SubTel Forum / WordPress / custom layouts)
    let best_chars: usize = best_paras.iter().map(|s| s.len()).sum();
    if best_paras.len() < 2 || best_chars < 220 {
        let full_paras = extract_paragraphs_from_slice(&cleaned);
        let full_chars: usize = full_paras.iter().map(|s| s.len()).sum();
        if full_chars > best_chars {
            best_paras = full_paras;
        }
    }

    let html_body = if best_paras.len() >= 2 || best_paras.first().is_some_and(|p| p.len() >= 140) {
        Some(best_paras.join("\n\n"))
    } else {
        None
    };

    // Return whichever extracted body is richer (HTML paragraphs vs JSON-LD)
    match (html_body, jsonld_body) {
        (Some(h), Some(j)) => Some(if h.len() >= j.len() { h } else { j }),
        (Some(h), None) => Some(h),
        (None, Some(j)) => Some(j),
        (None, None) => None,
    }
}

/// Parse Photon Komoot reverse-geocoder GeoJSON into local street/neighborhood labels.
pub fn parse_photon_reverse_streets(json: &str) -> Vec<StreetLabel> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(feats) = root.get("features").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for f in feats {
        let Some(coords) = f
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(|c| c.as_array())
        else {
            continue;
        };
        if coords.len() < 2 { continue; }
        let lon_deg = coords[0].as_f64().unwrap_or(0.0);
        let lat_deg = coords[1].as_f64().unwrap_or(0.0);
        if !valid_lat_lon(lat_deg, lon_deg) { continue; }
        let Some(p) = f.get("properties") else { continue };
        let name = p
            .get("street")
            .or_else(|| p.get("name"))
            .or_else(|| p.get("district"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(name) = name else { continue };
        if !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        let kind = p
            .get("osm_value")
            .or_else(|| p.get("type"))
            .and_then(|v| v.as_str())
            .unwrap_or("street")
            .to_string();
        out.push(StreetLabel {
            name: name.to_string(),
            kind,
            lat_deg,
            lon_deg,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usgs_earthquakes_filters_and_sorts() {
        let json = r#"{
            "features": [
                {"id":"a","properties":{"mag":1.2,"place":"Tiny","time":1700000000000,"tsunami":0,"url":""},"geometry":{"coordinates":[10.0,20.0,5.0]}},
                {"id":"b","properties":{"mag":4.5,"place":"Mid","time":1700000001000,"tsunami":0,"url":"https://e/b","alert":"green"},"geometry":{"coordinates":[120.0,15.0,30.0]}},
                {"id":"c","properties":{"mag":6.8,"place":"Big","time":1700000002000,"tsunami":1,"url":"https://e/c","alert":"orange"},"geometry":{"coordinates":[140.0,35.0,25.0]}}
            ]
        }"#;
        let quakes = parse_usgs_earthquakes(json);
        assert_eq!(quakes.len(), 2);
        assert_eq!(quakes[0].id, "c");
        assert!(quakes[0].tsunami);
        assert_eq!(quakes[1].id, "b");
    }

    #[test]
    fn parses_nws_polygon_centroid_and_lat_lon_swap() {
        let json = r#"{
            "features": [
                {"id":"null-geom","geometry":null,"properties":{"event":"Flood Watch"}},
                {"id":"poly-1","geometry":{"type":"Polygon","coordinates":[[[-100.0,30.0],[-98.0,30.0],[-98.0,32.0],[-100.0,32.0],[-100.0,30.0]]]},"properties":{"event":"Tornado Warning","severity":"Extreme","areaDesc":"Central TX","headline":"Tornado Warning"}}
            ]
        }"#;
        let alerts = parse_nws_alerts(json);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].event, "Tornado Warning");
        assert_eq!(alerts[0].polygons.len(), 1);
        assert!((alerts[0].polygons[0][0].0 - 30.0).abs() < 1e-6);
        assert!((alerts[0].polygons[0][0].1 - (-100.0)).abs() < 1e-6);
        assert!((alerts[0].lat_deg - 30.8).abs() < 1e-6);
    }

    #[test]
    fn parses_ioda_and_gpsjam() {
        let ioda = r#"{"data":[
            {"entity":{"code":"US","name":"United States","type":"country"},"datasource":"bgp","level":"normal","time":1700000000},
            {"entity":{"code":"IR","name":"Iran","type":"country"},"datasource":"bgp","level":"critical","time":1700000100,"value":40.0,"historyValue":100.0}
        ]}"#;
        let outages = parse_ioda_outages(ioda);
        assert_eq!(outages.len(), 1);
        assert_eq!(outages[0].entity_code, "IR");
        assert_eq!(outages[0].drop_pct, Some(60.0));

        let manifest = "date,count\n2026-12-17,1000\n2026-12-19,1200\n2026-12-18,1100\n";
        assert_eq!(parse_gpsjam_manifest_latest(manifest).as_deref(), Some("2026-12-19"));

        let cell_a = LatLng::new(48.1, 11.5).unwrap().to_cell(h3o::Resolution::Four);
        let cell_b = LatLng::new(50.0, 20.0).unwrap().to_cell(h3o::Resolution::Four);
        let csv = format!("hex,count_good_aircraft,count_bad_aircraft\n{cell_a},10,5\n{cell_b},50,1\n");
        let zones = parse_gpsjam_h3_csv(&csv);
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].bad_count, 5);
        assert!((zones[0].lat_deg - 48.1).abs() < 1.0);
        assert!((zones[0].lon_deg - 11.5).abs() < 1.0);
    }

    #[test]
    fn parses_eonet_gdacs_volcanoes_firms_acled() {
        let eonet = r#"{"events":[{"id":"E1","title":"Big Fire","categories":[{"id":"wildfires"}],"geometry":[{"date":"2026-12-19T12:00:00Z","type":"Point","coordinates":[-120.5,38.2]}]}]}"#;
        let evs = parse_nasa_eonet(eonet);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].category, DisasterKind::Wildfire);

        let gdacs = r#"{"features":[
            {"geometry":{"type":"Point","coordinates":[120.0,15.0]},"properties":{"eventtype":"EQ","eventid":1,"name":"Skip EQ"}},
            {"geometry":{"type":"Point","coordinates":[125.0,14.0]},"properties":{"eventtype":"TC","eventid":2,"name":"Typhoon Test","alertlevel":"Red"}}
        ]}"#;
        let g = parse_gdacs_geojson(gdacs);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].category, DisasterKind::Cyclone);

        let volc = r#"[{"vnum":"311120","vName":"Great Sitkin","lat":52.0765,"long":-176.1109,"alertLevel":"WATCH","colorCode":"ORANGE","sentUtc":"2026-12-18 20:19:40","noticeSynopsis":"Slow eruption of lava","noticeUrl":"https://volcanoes.usgs.gov/test"}]"#;
        let v = parse_usgs_volcanoes(volc);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].category, DisasterKind::Volcano);
        assert_eq!(v[0].title, "Great Sitkin");
        assert!((v[0].lon_deg - (-176.1109)).abs() < 1e-4);

        let nhc = r#"{"activeStorms":[{"id":"al052026","name":"HELENE","classification":"HU","intensity":"105","pressure":"958","latitudeNumeric":26.4,"longitudeNumeric":-84.2,"movementDir":15}]}"#;
        let storms = parse_nhc_current_storms(nhc);
        assert_eq!(storms.len(), 1);
        assert_eq!(storms[0].category, DisasterKind::Cyclone);
        assert!(storms[0].severity.contains("105 kt"));

        let tsunami_xml = r#"<feed><title>Tsunami Warning</title><entry><id>urn:1</id><title>Kuril Islands</title><updated>2026-12-18T13:05:56Z</updated><geo:lat>43.800</geo:lat><geo:long>147.700</geo:long><summary><div>Preliminary Magnitude 7.2</div></summary><link href="https://www.tsunami.gov/test.txt"/></entry></feed>"#;
        let ts = parse_tsunami_atom_xml(tsunami_xml, "NTWC");
        assert_eq!(ts.len(), 1);
        assert_eq!(ts[0].category, DisasterKind::Tsunami);
        assert_eq!(ts[0].severity, "WARNING");

        let firms = "latitude,longitude,bright_ti4,acq_date,acq_time,confidence\n35.1,-118.2,340.5,2026-12-19,0830,h\n";
        let f = parse_nasa_firms_csv(firms);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].category, DisasterKind::ThermalHotspot);

        let acled = r#"{"data":[{"event_id_cnty":"ABC1","event_type":"Explosions/Remote violence","sub_event_type":"Shelling","event_date":"2026-12-19","latitude":"48.5","longitude":"37.8","location":"Test","country":"Ukraine","fatalities":"2"}]}"#;
        let a = parse_acled_json(acled);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].category, DisasterKind::Explosion);
    }

    #[test]
    fn parses_geolocated_news_and_photon_streets() {
        let rss = r#"<rss><channel>
            <item>
                <title><![CDATA[NATO naval exercise begins in Baltic Sea near Finland]]></title>
                <description><![CDATA[Joint maritime drills with frigates and aircraft.]]></description>
                <link>https://www.bbc.co.uk/news/world-europe-123</link>
                <pubDate>Sat, 19 Dec 2026 12:00:00 GMT</pubDate>
            </item>
            <item>
                <title>Trade talks open in Tokyo</title>
                <description>Ministers discuss semiconductors.</description>
                <link>https://www.bbc.co.uk/news/world-asia-456</link>
                <pubDate>Sat, 19 Dec 2026 11:00:00 GMT</pubDate>
            </item>
        </channel></rss>"#;
        let items = parse_geolocated_news_rss(rss, "BBC-WORLD");
        assert_eq!(items.len(), 2);
        assert!(items[0].is_military_related);
        assert_eq!(items[0].region_label, "Baltic Sea");
        assert!(!items[1].is_military_related);
        assert_eq!(items[1].region_label, "Tokyo, Japan");

        let photon = r#"{"features":[
            {"geometry":{"coordinates":[-0.1276,51.5072]},"properties":{"street":"Whitehall","district":"Westminster","city":"London"}},
            {"geometry":{"coordinates":[-0.1280,51.5080]},"properties":{"name":"Trafalgar Square","city":"London"}}
        ]}"#;
        let streets = parse_photon_reverse_streets(photon);
        assert_eq!(streets.len(), 2);
        assert_eq!(streets[0].name, "Whitehall");
        assert_eq!(streets[1].name, "Trafalgar Square");
    }

    #[test]
    fn article_extractor_handles_empty_sidebar_article_cards_and_pin_spreading() {
        // Simulates Al Jazeera / NPR / UN News where a tiny <article> card appears before <main>
        let html = r#"<html><body>
            <article class="promo"><span>Related story</span></article>
            <main>
                <p>Police deployed across central Paris on Saturday as thousands of demonstrators marched along major boulevards calling for economic reforms.</p>
                <p>Interior ministry officials confirmed that public transit lines resumed normal operations later in the evening after peaceful dispersal.</p>
            </main>
        </body></html>"#;
        let body = extract_article_body_from_html(html).expect("should fall back to <main> paragraphs");
        assert!(body.contains("Police deployed across central Paris"));
        assert!(body.contains("Interior ministry officials confirmed"));

        // Verify stacked UK pins spread apart cleanly with zero overlap
        let rss = r#"<rss><channel>
            <item><title>UK defense budget review announced</title><description>London officials outline plans.</description><link>https://www.bbc.co.uk/news/1</link></item>
            <item><title>UK rail strike talks continue</title><description>Britain commuters face delays.</description><link>https://www.theguardian.com/uk/2</link></item>
            <item><title>UK video clip</title><description>Watch highlights.</description><link>https://www.france24.com/en/video/3</link></item>
        </channel></rss>"#;
        let mut items = parse_geolocated_news_rss(rss, "TEST");
        assert_eq!(items.len(), 2, "video stub URL must be skipped");
        items[1].lat_deg = items[0].lat_deg;
        items[1].lon_deg = items[0].lon_deg;
        spread_overlapping_news_pins(&mut items);
        let dist = ((items[0].lat_deg - items[1].lat_deg).powi(2)
            + (items[0].lon_deg - items[1].lon_deg).powi(2))
        .sqrt();
        assert!(dist >= 0.4, "overlapping pins must spread apart cleanly, got {dist}");
        assert!(is_maritime_region("Baltic Sea"));
        assert!(!is_maritime_region("London, UK"));
    }
}
