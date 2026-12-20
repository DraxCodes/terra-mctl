//! Additional zero-key, legally reusable public open-data traffic camera adapters.
//!
//! Shared between `terra-relay` and the desktop/WASM client (`std`, `serde_json`, `chrono` only).
//!
//! Verified sources and licenses:
//! - `tfl`: Transport for London JamCams — Open Government Licence v2.0 / TfL Open Data Terms
//!   (<https://tfl.gov.uk/corporate/terms-and-conditions/transport-data-service>)
//! - `hk`: Hong Kong Transport Department Traffic Snapshot Images — DATA.GOV.HK Terms of Use
//!   (<https://data.gov.hk/en/terms-and-conditions>)
//! - `nsw`: Transport for NSW Live Traffic Cameras — CC BY 4.0 Australia
//!   (<https://opendata.transport.nsw.gov.au/>)
//! - `euskadi`: Open Data Euskadi / Trafikoa — CC BY 4.0
//!   (<https://opendata.euskadi.eus/legal-information/>)
//! - `bilbao`: Ayuntamiento de Bilbao Traffic Cameras — CC BY 4.0
//!   (<https://www.bilbao.eus/opendata/es/catalogo/dato-camaras-trafico>)
//! - `vitoria`: Ayuntamiento de Vitoria-Gasteiz via Open Data Euskadi Traffic API — CC BY 4.0
//!   (<https://opendata.euskadi.eus/legal-information/>)
//! - `iceland`: Vegagerdin (Icelandic Road and Coastal Administration) — Open Data
//!   (<https://gagnaveita.vegagerdin.is/>)
//! - `austin`: City of Austin Transportation & Public Works Open Data — Public Domain
//!   (<https://data.austintexas.gov/d/b4k4-adkb>)
//! - `iowa`: Iowa Department of Transportation Traffic Cameras — Public Domain
//!   (<https://data.iowadot.gov/>)

use crate::worldcam::Camera;
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime};
use serde_json::Value;
use std::collections::HashSet;

const TFL_URL: &str = "https://api.tfl.gov.uk/Place/Type/JamCam";
const HK_URL: &str =
    "https://static.data.gov.hk/td/traffic-snapshot-images/code/Traffic_Camera_Locations_En.xml";
const NSW_URL: &str = "https://portal.data.nsw.gov.au/arcgis/rest/services/Hosted/TfNSW_Traffic_Cameras_Public/FeatureServer/0/query?where=1%3D1&outFields=*&resultRecordCount=1000&outSR=4326&f=geojson";
const EUSKADI_URL: &str = "https://opendata.euskadi.eus/contenidos/ds_localizaciones/camaras_trafico/opendata/camaras-trafico.geojson";
const BILBAO_URL: &str = "https://www.bilbao.eus/aytoonline/srvDatasetCamaras?formato=geojson";
const VITORIA_URL: &str = "https://api.euskadi.eus/traffic/v1.0/cameras/bySource/6";
const ICELAND_URL: &str = "https://gagnaveita.vegagerdin.is/api/vefmyndavelar2014_1";
const AUSTIN_URL: &str = "https://data.austintexas.gov/resource/b4k4-adkb.json?%24limit=2000";
const IOWA_URL: &str = "https://services.arcgis.com/8lRhdTsQyJpO52F1/arcgis/rest/services/Traffic_Cameras_View/FeatureServer/0/query?where=1%3D1&outFields=*&resultRecordCount=2000&outSR=4326&f=geojson";

/// Returns `(slug, https_url, refresh_ttl_seconds)` for each verified open camera catalogue.
pub fn sources() -> Vec<(String, String, u64)> {
    vec![
        ("tfl".into(), TFL_URL.into(), 300),
        ("hk".into(), HK_URL.into(), 3600),
        ("nsw".into(), NSW_URL.into(), 1800),
        ("euskadi".into(), EUSKADI_URL.into(), 1800),
        ("bilbao".into(), BILBAO_URL.into(), 1800),
        ("vitoria".into(), VITORIA_URL.into(), 1800),
        ("iceland".into(), ICELAND_URL.into(), 1800),
        ("austin".into(), AUSTIN_URL.into(), 1800),
        ("iowa".into(), IOWA_URL.into(), 900),
    ]
}

/// Parses a catalogue response body for the given `slug` into validated [`Camera`] records.
pub fn parse(slug: &str, body: &str) -> Vec<Camera> {
    let raw = match slug {
        "tfl" => parse_tfl(body),
        "hk" => parse_hk(body),
        "nsw" => parse_nsw(body),
        "euskadi" => parse_euskadi(body),
        "bilbao" => parse_bilbao(body),
        "vitoria" => parse_vitoria(body),
        "iceland" => parse_iceland(body),
        "austin" => parse_austin(body),
        "iowa" => parse_iowa(body),
        _ => return Vec::new(),
    };
    dedup_valid(raw)
}

fn dedup_valid(cameras: Vec<Camera>) -> Vec<Camera> {
    let mut seen = HashSet::with_capacity(cameras.len());
    cameras
        .into_iter()
        .filter(|cam| cam.valid() && valid_coords(cam.lat, cam.lon) && seen.insert(cam.id.clone()))
        .collect()
}

fn valid_coords(lat: f64, lon: f64) -> bool {
    lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
        && (lat.abs() > 1e-6 || lon.abs() > 1e-6)
}

/// Strict HTTPS media URL validator: exact host, no userinfo/port/whitespace/control chars,
/// required path prefix, no `..` traversal, and allowed file extension (if non-empty).
fn valid_https_media(
    url: &str,
    expected_host: &str,
    path_prefix: &str,
    allowed_exts: &[&str],
) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty()
        || url.contains(char::is_whitespace)
        || url.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return false;
    }
    let Some(slash) = rest.find('/') else {
        return false;
    };
    let authority = &rest[..slash];
    if authority != expected_host {
        return false;
    }
    let path_and_more = &rest[slash..];
    let path = path_and_more
        .split(['?', '#'])
        .next()
        .unwrap_or(path_and_more);
    if !path.starts_with(path_prefix) || path.len() <= path_prefix.len() {
        return false;
    }
    if path.contains('\\') || path.split('/').any(|seg| seg == "..") {
        return false;
    }
    if allowed_exts.is_empty() {
        return true;
    }
    let lower = path.to_ascii_lowercase();
    allowed_exts.iter().any(|ext| lower.ends_with(ext))
}

/// Validates a Vitoria-Gasteiz camera endpoint (`https://www.vitoria-gasteiz.org/c11-01w/cameras?action=get&id=...`).
fn valid_vitoria_image(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://www.vitoria-gasteiz.org/c11-01w/cameras?") else {
        return false;
    };
    if rest.is_empty()
        || url.contains(char::is_whitespace)
        || url.bytes().any(|b| b < 0x20 || b == 0x7f)
        || rest.contains('#')
    {
        return false;
    }
    let mut has_action = false;
    let mut has_id = false;
    for pair in rest.split('&') {
        if pair == "action=get" {
            has_action = true;
        } else if let Some(id) = pair.strip_prefix("id=") {
            if !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                has_id = true;
            }
        }
    }
    has_action && has_id
}

fn clean_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch);
        } else if ch.is_whitespace() || ch == '/' {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn parse_f64(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .filter(|v| v.is_finite())
}

fn parse_geojson_point(feature: &Value) -> Option<(f64, f64)> {
    let coords = feature.get("geometry")?.get("coordinates")?.as_array()?;
    if coords.len() < 2 {
        return None;
    }
    let lon = parse_f64(&coords[0])?;
    let lat = parse_f64(&coords[1])?;
    valid_coords(lat, lon).then_some((lat, lon))
}

fn parse_rfc3339_epoch(raw: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(raw.trim())
        .ok()
        .map(|dt| dt.timestamp())
}

fn parse_cardinal_bearing(raw: &str) -> Option<f64> {
    let norm: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let deg = match norm.as_str() {
        "n" | "north" | "nb" | "northbound" => 0.0,
        "nne" | "northnortheast" => 22.5,
        "ne" | "northeast" => 45.0,
        "ene" | "eastnortheast" => 67.5,
        "e" | "east" | "eb" | "eastbound" => 90.0,
        "ese" | "eastsoutheast" => 112.5,
        "se" | "southeast" => 135.0,
        "sse" | "southsoutheast" => 157.5,
        "s" | "south" | "sb" | "southbound" => 180.0,
        "ssw" | "southsouthwest" => 202.5,
        "sw" | "southwest" => 225.0,
        "wsw" | "westsouthwest" => 247.5,
        "w" | "west" | "wb" | "westbound" => 270.0,
        "wnw" | "westnorthwest" => 292.5,
        "nw" | "northwest" => 315.0,
        "nnw" | "northnorthwest" => 337.5,
        _ => return None,
    };
    Some(deg)
}

/// Strips an optional JSONP wrapper such as `jsonCallback(...)` from open-data GeoJSON feeds.
fn strip_jsonp(body: &str) -> &str {
    let trimmed = body.trim().trim_start_matches('\u{feff}');
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return trimmed;
    }
    if let Some(open) = trimmed.find('(') {
        let prefix = trimmed[..open].trim();
        let valid_ident = !prefix.is_empty()
            && prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'$');
        if valid_ident {
            let after_open = &trimmed[open + 1..];
            let without_semi = after_open.trim_end().trim_end_matches(';').trim_end();
            if let Some(inner) = without_semi.strip_suffix(')') {
                return inner.trim();
            }
        }
    }
    trimmed
}

// ---------------------------------------------------------------------------
// 1. Transport for London (TfL) JamCams — United Kingdom
// ---------------------------------------------------------------------------

fn parse_tfl(body: &str) -> Vec<Camera> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(raw_id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let suffix = raw_id.strip_prefix("JamCams_").unwrap_or(raw_id);
        let Some(stable) = clean_id(suffix) else {
            continue;
        };
        let Some(name_raw) = item.get("commonName").and_then(Value::as_str) else {
            continue;
        };
        let name = clean_text(name_raw);
        if name.is_empty() {
            continue;
        }
        let (Some(lat), Some(lon)) = (
            item.get("lat").and_then(parse_f64),
            item.get("lon").and_then(parse_f64),
        ) else {
            continue;
        };
        if !valid_coords(lat, lon) {
            continue;
        }
        let Some(props) = item.get("additionalProperties").and_then(Value::as_array) else {
            continue;
        };

        let mut available = false;
        let mut image = String::new();
        let mut captured = None;
        let mut bearing = None;

        for prop in props {
            let key = prop.get("key").and_then(Value::as_str).unwrap_or("");
            let val = prop.get("value").and_then(Value::as_str).unwrap_or("");
            match key {
                "available" => {
                    available = val.eq_ignore_ascii_case("true");
                }
                "imageUrl" => {
                    if valid_https_media(
                        val,
                        "s3-eu-west-1.amazonaws.com",
                        "/jamcams.tfl.gov.uk/",
                        &[".jpg", ".jpeg"],
                    ) {
                        image = val.to_owned();
                        if let Some(mod_ts) = prop.get("modified").and_then(Value::as_str) {
                            captured = parse_rfc3339_epoch(mod_ts);
                        }
                    }
                }
                "view" => {
                    bearing = parse_cardinal_bearing(val);
                }
                _ => {}
            }
        }

        if !available || image.is_empty() {
            continue;
        }

        out.push(Camera {
            id: format!("tfl-{stable}"),
            name,
            provider: "TfL JamCams".into(),
            country: "United Kingdom".into(),
            category: "traffic".into(),
            lat,
            lon,
            page: "https://tfl.gov.uk/traffic/status/".into(),
            image,
            hls: String::new(),
            youtube: String::new(),
            credit: "Powered by TfL Open Data (OGL v2.0)".into(),
            interval: 180,
            captured,
            bearing,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 2. Hong Kong Transport Department Traffic Snapshot Images — Hong Kong
// ---------------------------------------------------------------------------

fn parse_hk(body: &str) -> Vec<Camera> {
    let mut out = Vec::new();
    let mut rest = body.trim_start_matches('\u{feff}');
    while let Some(start) = rest.find("<image>") {
        let after_start = &rest[start + "<image>".len()..];
        let Some(end) = after_start.find("</image>") else {
            break;
        };
        let block = &after_start[..end];
        rest = &after_start[end + "</image>".len()..];

        let Some(key_raw) = xml_tag_text(block, "key") else {
            continue;
        };
        let Some(stable) = clean_id(&key_raw) else {
            continue;
        };
        let Some(desc_raw) = xml_tag_text(block, "description") else {
            continue;
        };
        let desc = clean_text(&desc_raw);
        let district = xml_tag_text(block, "district")
            .map(|s| clean_text(&s))
            .unwrap_or_default();
        let name = if desc.is_empty() { district } else { desc };
        if name.is_empty() {
            continue;
        }
        let (Some(lat), Some(lon)) = (
            xml_tag_text(block, "latitude").and_then(|s| s.trim().parse::<f64>().ok()),
            xml_tag_text(block, "longitude").and_then(|s| s.trim().parse::<f64>().ok()),
        ) else {
            continue;
        };
        if !valid_coords(lat, lon) {
            continue;
        }
        let Some(url) = xml_tag_text(block, "url") else {
            continue;
        };
        let url = url.trim();
        if !valid_https_media(url, "tdcctv.data.one.gov.hk", "/", &[".jpg", ".jpeg"]) {
            continue;
        }

        out.push(Camera {
            id: format!("hk-{stable}"),
            name,
            provider: "Hong Kong Transport Department".into(),
            country: "Hong Kong".into(),
            category: "traffic".into(),
            lat,
            lon,
            page: "https://data.gov.hk/en-data/dataset/hk-td-tis_1-traffic-snapshot-images".into(),
            image: url.to_owned(),
            hls: String::new(),
            youtube: String::new(),
            credit:
                "Traffic Snapshot Images — Transport Department, HKSAR Government (DATA.GOV.HK)"
                    .into(),
            interval: 120,
            captured: None,
            bearing: None,
        });
    }
    out
}

fn xml_tag_text(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = block.find(&open)? + open.len();
    let end = block[start..].find(&close)? + start;
    Some(xml_unescape(&block[start..end]))
}

fn xml_unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// 3. Transport for NSW Live Traffic Cameras — Australia
// ---------------------------------------------------------------------------

fn parse_nsw(body: &str) -> Vec<Camera> {
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(features.len());
    for feature in features {
        let Some((lat, lon)) = parse_geojson_point(feature) else {
            continue;
        };
        let Some(props) = feature.get("properties") else {
            continue;
        };
        let Some(raw_id) = props.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(stable) = clean_id(raw_id) else {
            continue;
        };
        let Some(title) = props.get("title").and_then(Value::as_str) else {
            continue;
        };
        let name = clean_text(title);
        if name.is_empty() {
            continue;
        }
        let href = props.get("href").and_then(Value::as_str).unwrap_or("");
        if !valid_https_media(
            href,
            "webcams.transport.nsw.gov.au",
            "/livetraffic-webcams/cameras/",
            &[".jpeg", ".jpg"],
        ) {
            continue;
        }
        let bearing = props
            .get("direction")
            .and_then(Value::as_str)
            .and_then(parse_cardinal_bearing);

        out.push(Camera {
            id: format!("nsw-{stable}"),
            name,
            provider: "Transport for NSW".into(),
            country: "Australia".into(),
            category: "traffic".into(),
            lat,
            lon,
            page: "https://www.livetraffic.com/".into(),
            image: href.to_owned(),
            hls: String::new(),
            youtube: String::new(),
            credit: "Live Traffic Cameras © Transport for NSW, CC BY, www.livetraffic.com".into(),
            interval: 60,
            captured: None,
            bearing,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 4. Open Data Euskadi / Trafikoa — Spain (Basque Country)
// ---------------------------------------------------------------------------

fn parse_euskadi(body: &str) -> Vec<Camera> {
    let Ok(root) = serde_json::from_str::<Value>(strip_jsonp(body)) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(features.len());
    for feature in features {
        let Some((lat, lon)) = parse_geojson_point(feature) else {
            continue;
        };
        let Some(props) = feature.get("properties") else {
            continue;
        };
        let raw_id = props
            .get("index")
            .and_then(json_scalar_string)
            .or_else(|| feature.get("id").and_then(json_scalar_string));
        let Some(stable) = raw_id.as_deref().and_then(clean_id) else {
            continue;
        };
        let title = props
            .get("title")
            .and_then(Value::as_str)
            .map(clean_text)
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let road = props
            .get("road")
            .and_then(Value::as_str)
            .map(clean_text)
            .unwrap_or_default();
        let name = if road.is_empty() {
            title
        } else {
            format!("{road} · {title}")
        };
        let raw_img = props
            .get("url cam")
            .or_else(|| props.get("urlCam"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let image = if valid_https_media(
            raw_img,
            "www.trafikoa.eus",
            "/static/files/tr/camaras/",
            &[".jpg", ".jpeg"],
        ) {
            raw_img.to_owned()
        } else {
            continue;
        };

        out.push(Camera {
            id: format!("euskadi-{stable}"),
            name,
            provider: "Open Data Euskadi".into(),
            country: "Spain".into(),
            category: "traffic".into(),
            lat,
            lon,
            page: "https://www.trafikoa.eus/".into(),
            image,
            hls: String::new(),
            youtube: String::new(),
            credit: "Open Data Euskadi — Gobierno Vasco (CC BY 4.0)".into(),
            interval: 180,
            captured: None,
            bearing: None,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 5. Ayuntamiento de Bilbao Traffic Cameras — Spain
// ---------------------------------------------------------------------------

fn parse_bilbao(body: &str) -> Vec<Camera> {
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(features.len());
    for feature in features {
        let Some((lat, lon)) = parse_geojson_point(feature) else {
            continue;
        };
        let Some(props) = feature.get("properties") else {
            continue;
        };
        let raw_id = props
            .get("ID")
            .or_else(|| props.get("Camid"))
            .and_then(json_scalar_string);
        let Some(stable) = raw_id.as_deref().and_then(clean_id) else {
            continue;
        };
        let name = props
            .get("Nombre")
            .or_else(|| props.get("Texto_SPA"))
            .and_then(Value::as_str)
            .map(clean_text)
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let raw_url = props.get("URL").and_then(Value::as_str).unwrap_or("");
        if !valid_https_media(
            raw_url,
            "www.bilbao.eus",
            "/camarastrafico/",
            &[".jpg", ".jpeg"],
        ) {
            continue;
        }
        let bearing = props
            .get("Rotacion_SPA")
            .and_then(parse_f64)
            .filter(|&deg| (0.0..=360.0).contains(&deg) && deg > 0.0)
            .map(|deg| deg % 360.0);

        out.push(Camera {
            id: format!("bilbao-{stable}"),
            name,
            provider: "Bilbao Open Data".into(),
            country: "Spain".into(),
            category: "traffic".into(),
            lat,
            lon,
            page: "https://www.bilbao.eus/opendata/es/catalogo/dato-camaras-trafico".into(),
            image: raw_url.to_owned(),
            hls: String::new(),
            youtube: String::new(),
            credit: "Ayuntamiento de Bilbao Open Data (CC BY 4.0)".into(),
            interval: 60,
            captured: None,
            bearing,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 6. Vitoria-Gasteiz via Open Data Euskadi Traffic API — Spain
// ---------------------------------------------------------------------------

fn parse_vitoria(body: &str) -> Vec<Camera> {
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(cameras) = root.get("cameras").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(cameras.len());
    for cam in cameras {
        let raw_id = cam.get("cameraId").and_then(json_scalar_string);
        let Some(stable) = raw_id.as_deref().and_then(clean_id) else {
            continue;
        };
        let name = cam
            .get("cameraName")
            .and_then(Value::as_str)
            .map(clean_text)
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let (Some(lat), Some(lon)) = (
            cam.get("latitude").and_then(parse_f64),
            cam.get("longitude").and_then(parse_f64),
        ) else {
            continue;
        };
        if !valid_coords(lat, lon) {
            continue;
        }
        let raw_url = cam.get("urlImage").and_then(Value::as_str).unwrap_or("");
        if !valid_vitoria_image(raw_url) {
            continue;
        }

        out.push(Camera {
            id: format!("vitoria-{stable}"),
            name,
            provider: "Open Data Euskadi / Vitoria-Gasteiz".into(),
            country: "Spain".into(),
            category: "traffic".into(),
            lat,
            lon,
            page: "https://opendata.euskadi.eus/".into(),
            image: raw_url.to_owned(),
            hls: String::new(),
            youtube: String::new(),
            credit: "Open Data Euskadi — Ayuntamiento de Vitoria-Gasteiz (CC BY 4.0)".into(),
            interval: 180,
            captured: None,
            bearing: None,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 7. Vegagerdin (Icelandic Road and Coastal Administration) — Iceland
// ---------------------------------------------------------------------------

fn parse_iceland(body: &str) -> Vec<Camera> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let raw_url = item.get("Slod").and_then(Value::as_str).unwrap_or("");
        if !valid_https_media(
            raw_url,
            "www.vegagerdin.is",
            "/vgdata/vefmyndavelar/",
            &[".jpg", ".jpeg"],
        ) {
            continue;
        }
        let stem = raw_url
            .rsplit('/')
            .next()
            .and_then(|file| file.rsplit_once('.').map(|(s, _)| s))
            .and_then(clean_id);
        let fallback_id = item
            .get("Maelist_nr")
            .and_then(json_scalar_string)
            .and_then(|s| clean_id(&s));
        let Some(stable) = stem.or(fallback_id) else {
            continue;
        };
        let skyring = item
            .get("Skyring")
            .and_then(Value::as_str)
            .map(clean_text)
            .unwrap_or_default();
        let myndavel = item
            .get("Myndavel")
            .and_then(Value::as_str)
            .map(clean_text)
            .unwrap_or_default();
        let name = if !skyring.is_empty() {
            skyring
        } else {
            myndavel
        };
        if name.is_empty() {
            continue;
        }
        let (Some(lat), Some(lon)) = (
            item.get("Breidd").and_then(parse_f64),
            item.get("Lengd").and_then(parse_f64),
        ) else {
            continue;
        };
        if !valid_coords(lat, lon) {
            continue;
        }

        out.push(Camera {
            id: format!("iceland-{stable}"),
            name,
            provider: "Vegagerdin".into(),
            country: "Iceland".into(),
            category: "traffic".into(),
            lat,
            lon,
            page: "https://www.vegagerdin.is/".into(),
            image: raw_url.to_owned(),
            hls: String::new(),
            youtube: String::new(),
            credit: "Vegagerdin — Icelandic Road and Coastal Administration Open Data".into(),
            interval: 600,
            captured: None,
            bearing: None,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 8. City of Austin Mobility Traffic Cameras — United States
// ---------------------------------------------------------------------------

fn parse_austin(body: &str) -> Vec<Camera> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let status = item
            .get("camera_status")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !status.eq_ignore_ascii_case("TURNED_ON") {
            continue;
        }
        let raw_id = item.get("camera_id").and_then(json_scalar_string);
        let Some(stable) = raw_id.as_deref().and_then(clean_id) else {
            continue;
        };
        let name = item
            .get("location_name")
            .and_then(Value::as_str)
            .map(clean_text)
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let Some(coords) = item
            .get("location")
            .and_then(|loc| loc.get("coordinates"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        if coords.len() < 2 {
            continue;
        }
        let (Some(lon), Some(lat)) = (parse_f64(&coords[0]), parse_f64(&coords[1])) else {
            continue;
        };
        if !valid_coords(lat, lon) {
            continue;
        }
        let raw_img = item
            .get("screenshot_address")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !valid_https_media(
            raw_img,
            "cctv.austinmobility.io",
            "/image/",
            &[".jpg", ".jpeg"],
        ) {
            continue;
        }

        out.push(Camera {
            id: format!("austin-{stable}"),
            name,
            provider: "Austin Mobility".into(),
            country: "United States".into(),
            category: "traffic".into(),
            lat,
            lon,
            page: "https://data.austintexas.gov/d/b4k4-adkb".into(),
            image: raw_img.to_owned(),
            hls: String::new(),
            youtube: String::new(),
            credit: "City of Austin Transportation & Public Works Open Data (Public Domain)".into(),
            interval: 300,
            captured: None,
            bearing: None,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 9. Iowa Department of Transportation Traffic Cameras — United States
// ---------------------------------------------------------------------------

fn parse_iowa(body: &str) -> Vec<Camera> {
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(features) = root.get("features").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(features.len());
    for feature in features {
        let Some((lat, lon)) = parse_geojson_point(feature) else {
            continue;
        };
        let Some(props) = feature.get("properties") else {
            continue;
        };
        let raw_id = props
            .get("COMMON_ID")
            .or_else(|| props.get("device_id"))
            .or_else(|| props.get("FID"))
            .and_then(json_scalar_string);
        let Some(stable) = raw_id.as_deref().and_then(clean_id) else {
            continue;
        };
        let name = props
            .get("Desc_")
            .or_else(|| props.get("ImageName"))
            .and_then(Value::as_str)
            .map(clean_text)
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let raw_img = props.get("ImageURL").and_then(Value::as_str).unwrap_or("");
        let image = if [
            "/SNAPSHOTS/PUBLIC/",
            "/snapshots/public/",
            "/snapshots/Public/",
        ]
        .iter()
        .any(|prefix| valid_https_media(raw_img, "atmsqf.iowadot.gov", prefix, &[".jpeg", ".jpg"]))
        {
            raw_img.to_owned()
        } else {
            String::new()
        };
        let raw_hls = props.get("VideoURL").and_then(Value::as_str).unwrap_or("");
        let hls = if valid_https_media(raw_hls, "video.iowadot.gov", "/hls/", &[".m3u8"]) {
            raw_hls.to_owned()
        } else {
            String::new()
        };
        if image.is_empty() && hls.is_empty() {
            continue;
        }
        let captured = parse_iowa_timestamp(
            props.get("UpdateDate").and_then(Value::as_i64),
            props.get("UpdateTime").and_then(Value::as_i64),
            props.get("UTCoffset").and_then(Value::as_i64),
        );

        // Several RWIS angles share both device_id and COMMON_ID. The snapshot
        // filename distinguishes individual views and survives FID renumbering.
        let angle = image
            .rsplit('/')
            .next()
            .and_then(|s| s.split('.').next())
            .and_then(clean_id);
        let id = angle.map_or_else(
            || format!("iowa-{stable}"),
            |file| format!("iowa-{stable}-{file}"),
        );
        out.push(Camera {
            id,
            name,
            provider: "Iowa DOT".into(),
            country: "United States".into(),
            category: "traffic".into(),
            lat,
            lon,
            page: "https://www.511ia.org/".into(),
            image,
            hls,
            youtube: String::new(),
            credit: "Iowa Department of Transportation Open Data (Public Domain)".into(),
            interval: 120,
            captured,
            bearing: None,
        });
    }
    out
}

/// Parses Iowa DOT `UpdateDate` (YYYYMMDD), `UpdateTime` (HHMMSS), and `UTCoffset` (e.g. `-600` for `-06:00`).
fn parse_iowa_timestamp(
    date: Option<i64>,
    time: Option<i64>,
    utc_offset: Option<i64>,
) -> Option<i64> {
    let d = date?;
    let t = time?;
    if d < 19700101 || !(0..=235959).contains(&t) {
        return None;
    }
    let year = (d / 10000) as i32;
    let month = ((d / 100) % 100) as u32;
    let day = (d % 100) as u32;
    let hour = (t / 10000) as u32;
    let min = ((t / 100) % 100) as u32;
    let sec = (t % 100) as u32;
    let naive_date = NaiveDate::from_ymd_opt(year, month, day)?;
    let naive_time = NaiveTime::from_hms_opt(hour, min, sec)?;
    let local_epoch = NaiveDateTime::new(naive_date, naive_time)
        .and_utc()
        .timestamp();
    let offset_hhmm = utc_offset.unwrap_or(0);
    let sign = if offset_hhmm < 0 { -1 } else { 1 };
    let abs = offset_hhmm.abs();
    let off_hours = abs / 100;
    let off_mins = abs % 100;
    if off_hours > 14 || off_mins >= 60 {
        return None;
    }
    let offset_secs = sign * (off_hours * 3600 + off_mins * 60);
    Some(local_epoch - offset_secs)
}

fn json_scalar_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_have_unique_slugs_https_urls_and_positive_ttls() {
        let list = sources();
        assert!(list.len() >= 9);
        let mut slugs = HashSet::new();
        for (slug, url, ttl) in list {
            assert!(!slug.is_empty());
            assert!(slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
            assert!(slugs.insert(slug.clone()), "duplicate slug: {slug}");
            assert!(
                url.starts_with("https://"),
                "non-HTTPS url for {slug}: {url}"
            );
            assert!(!url.contains(char::is_whitespace));
            assert!(ttl >= 60, "ttl too small for {slug}: {ttl}");
        }
    }

    #[test]
    fn strict_media_host_validation_blocks_spoofing_and_traversal() {
        assert!(valid_https_media(
            "https://s3-eu-west-1.amazonaws.com/jamcams.tfl.gov.uk/00002.00865.jpg",
            "s3-eu-west-1.amazonaws.com",
            "/jamcams.tfl.gov.uk/",
            &[".jpg"]
        ));
        for bad in [
            "http://s3-eu-west-1.amazonaws.com/jamcams.tfl.gov.uk/a.jpg",
            "https://s3-eu-west-1.amazonaws.com.evil.test/jamcams.tfl.gov.uk/a.jpg",
            "https://user@s3-eu-west-1.amazonaws.com/jamcams.tfl.gov.uk/a.jpg",
            "https://s3-eu-west-1.amazonaws.com:443/jamcams.tfl.gov.uk/a.jpg",
            "https://s3-eu-west-1.amazonaws.com/other-bucket/a.jpg",
            "https://s3-eu-west-1.amazonaws.com/jamcams.tfl.gov.uk/../secret.jpg",
            "https://s3-eu-west-1.amazonaws.com/jamcams.tfl.gov.uk/video.mp4",
            "https://s3-eu-west-1.amazonaws.com/jamcams.tfl.gov.uk/a b.jpg",
        ] {
            assert!(
                !valid_https_media(
                    bad,
                    "s3-eu-west-1.amazonaws.com",
                    "/jamcams.tfl.gov.uk/",
                    &[".jpg"]
                ),
                "expected reject: {bad}"
            );
        }
    }

    #[test]
    fn parses_tfl_jamcams_and_skips_unavailable_or_untrusted() {
        let body = r#"[
            {
                "id": "JamCams_00002.00865",
                "commonName": "A406 Billet Upass E",
                "lat": 51.60067,
                "lon": -0.01594,
                "additionalProperties": [
                    {"key": "available", "value": "true", "modified": "2026-12-16T16:15:32.727Z"},
                    {"key": "imageUrl", "value": "https://s3-eu-west-1.amazonaws.com/jamcams.tfl.gov.uk/00002.00865.jpg", "modified": "2026-12-16T16:15:32.727Z"},
                    {"key": "view", "value": "West"}
                ]
            },
            {
                "id": "JamCams_00002.00866",
                "commonName": "Offline Cam",
                "lat": 51.5,
                "lon": -0.1,
                "additionalProperties": [
                    {"key": "available", "value": "false"},
                    {"key": "imageUrl", "value": "https://s3-eu-west-1.amazonaws.com/jamcams.tfl.gov.uk/00002.00866.jpg"}
                ]
            },
            {
                "id": "JamCams_00002.00867",
                "commonName": "Evil Host Cam",
                "lat": 51.5,
                "lon": -0.1,
                "additionalProperties": [
                    {"key": "available", "value": "true"},
                    {"key": "imageUrl", "value": "https://evil.example/00002.00867.jpg"}
                ]
            }
        ]"#;
        let cams = parse("tfl", body);
        assert_eq!(cams.len(), 1);
        assert_eq!(cams[0].id, "tfl-00002.00865");
        assert_eq!(cams[0].country, "United Kingdom");
        assert_eq!(cams[0].category, "traffic");
        assert_eq!(cams[0].interval, 180);
        assert_eq!(cams[0].captured, Some(1797437732));
        assert_eq!(cams[0].bearing, Some(270.0));
    }

    #[test]
    fn parses_hong_kong_xml_with_bom_and_entities() {
        let body = "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<image-list>
    <image>
        <key>H429F</key>
        <region>Hong Kong Island</region>
        <district>Southern</district>
        <description>Aberdeen Praya Rd &amp; Fish Market [H429F]</description>
        <latitude>22.24845</latitude>
        <longitude>114.1505</longitude>
        <url>https://tdcctv.data.one.gov.hk/H429F.JPG</url>
    </image>
    <image>
        <key>BAD1</key>
        <description>Untrusted</description>
        <latitude>22.25</latitude>
        <longitude>114.15</longitude>
        <url>https://evil.example/BAD1.JPG</url>
    </image>
</image-list>";
        let cams = parse("hk", body);
        assert_eq!(cams.len(), 1);
        assert_eq!(cams[0].id, "hk-H429F");
        assert_eq!(cams[0].name, "Aberdeen Praya Rd & Fish Market [H429F]");
        assert_eq!(cams[0].country, "Hong Kong");
        assert_eq!(cams[0].category, "traffic");
        assert_eq!(cams[0].interval, 120);
        assert_eq!(cams[0].image, "https://tdcctv.data.one.gov.hk/H429F.JPG");
    }

    #[test]
    fn parses_nsw_geojson_with_credit_and_direction() {
        let body = r#"{
            "type": "FeatureCollection",
            "features": [
                {
                    "type": "Feature",
                    "properties": {
                        "id": "023651ee-389c-4677-978e-d39b6c24c1e7",
                        "title": "5 Ways (Miranda)",
                        "direction": "N-W",
                        "href": "https://webcams.transport.nsw.gov.au/livetraffic-webcams/cameras/5_ways_miranda.jpeg"
                    },
                    "geometry": {"type": "Point", "coordinates": [151.10533, -34.02977]}
                },
                {
                    "type": "Feature",
                    "properties": {
                        "id": "bad-host",
                        "title": "Bad",
                        "href": "https://data.livetraffic.com/other.jpeg"
                    },
                    "geometry": {"type": "Point", "coordinates": [151.1, -34.0]}
                }
            ]
        }"#;
        let cams = parse("nsw", body);
        assert_eq!(cams.len(), 1);
        assert_eq!(cams[0].id, "nsw-023651ee-389c-4677-978e-d39b6c24c1e7");
        assert_eq!(cams[0].country, "Australia");
        assert_eq!(cams[0].category, "traffic");
        assert_eq!(cams[0].bearing, Some(315.0));
        assert_eq!(
            cams[0].credit,
            "Live Traffic Cameras © Transport for NSW, CC BY, www.livetraffic.com"
        );
    }

    #[test]
    fn parses_euskadi_jsonp_bilbao_and_vitoria() {
        let euskadi_body = r#"jsonCallback({
            "type": "FeatureCollection",
            "features": [{
                "id": 1,
                "type": "Feature",
                "geometry": {"type": "Point", "coordinates": [-2.673754, 43.18725]},
                "properties": {
                    "index": "1",
                    "title": "Iurreta",
                    "url cam": "https://www.trafikoa.eus/static/files/tr/camaras/819.jpg",
                    "road": "A-8"
                }
            }]
        });"#;
        let e_cams = parse("euskadi", euskadi_body);
        assert_eq!(e_cams.len(), 1);
        assert_eq!(e_cams[0].id, "euskadi-1");
        assert_eq!(e_cams[0].name, "A-8 · Iurreta");
        assert_eq!(e_cams[0].country, "Spain");

        let bilbao_body = r#"{
            "type": "FeatureCollection",
            "features": [{
                "type": "Feature",
                "properties": {
                    "ID": "3886",
                    "Nombre": "BERNAOLA ASC TER-3",
                    "Rotacion_SPA": "20.5",
                    "URL": "https://www.bilbao.eus/camarastrafico/codec0169/snap_c1.jpg"
                },
                "geometry": {"type": "Point", "coordinates": [-2.955568, 43.272688]}
            }]
        }"#;
        let b_cams = parse("bilbao", bilbao_body);
        assert_eq!(b_cams.len(), 1);
        assert_eq!(b_cams[0].id, "bilbao-3886");
        assert_eq!(b_cams[0].bearing, Some(20.5));
        assert_eq!(b_cams[0].country, "Spain");

        let vitoria_body = r#"{
            "cameras": [{
                "cameraId": "11",
                "cameraName": "Michelín Fija 1 - Boulevard",
                "urlImage": "https://www.vitoria-gasteiz.org/c11-01w/cameras?action=get&id=CAM11",
                "latitude": "42.86489",
                "longitude": "-2.66452"
            }]
        }"#;
        let v_cams = parse("vitoria", vitoria_body);
        assert_eq!(v_cams.len(), 1);
        assert_eq!(v_cams[0].id, "vitoria-11");
        assert_eq!(v_cams[0].country, "Spain");
    }

    #[test]
    fn parses_iceland_austin_and_iowa() {
        let iceland_body = r#"[
            {
                "Maelist_nr": 7001,
                "Myndavel": "Hellisheiði",
                "Skyring": "Hellisheiði séð til vesturs",
                "Slod": "https://www.vegagerdin.is/vgdata/vefmyndavelar/hellisheidi_1.jpg",
                "Breidd": 64.018296,
                "Lengd": -21.342636
            },
            {
                "Maelist_nr": 7001,
                "Myndavel": "Hellisheiði",
                "Skyring": "Hellisheiði séð til austurs",
                "Slod": "https://www.vegagerdin.is/vgdata/vefmyndavelar/hellisheidi_2.jpg",
                "Breidd": 64.018296,
                "Lengd": -21.342636
            }
        ]"#;
        let ice = parse("iceland", iceland_body);
        assert_eq!(ice.len(), 2);
        assert_eq!(ice[0].id, "iceland-hellisheidi_1");
        assert_eq!(ice[1].id, "iceland-hellisheidi_2");
        assert_eq!(ice[0].country, "Iceland");

        let austin_body = r#"[
            {
                "camera_id": "229",
                "location_name": " BEN WHITE BLVD / LAMAR BLVD ",
                "camera_status": "TURNED_ON",
                "screenshot_address": "https://cctv.austinmobility.io/image/229.jpg",
                "location": {"type": "Point", "coordinates": [-97.796661, 30.233683]}
            },
            {
                "camera_id": "230",
                "location_name": "Disabled Cam",
                "camera_status": "TURNED_OFF",
                "screenshot_address": "https://cctv.austinmobility.io/image/230.jpg",
                "location": {"type": "Point", "coordinates": [-97.79, 30.23]}
            }
        ]"#;
        let aus = parse("austin", austin_body);
        assert_eq!(aus.len(), 1);
        assert_eq!(aus[0].id, "austin-229");
        assert_eq!(aus[0].name, "BEN WHITE BLVD / LAMAR BLVD");
        assert_eq!(aus[0].country, "United States");

        let iowa_body = r#"{
            "type": "FeatureCollection",
            "features": [{
                "type": "Feature",
                "geometry": {"type": "Point", "coordinates": [-93.638628, 41.649275]},
                "properties": {
                    "COMMON_ID": "DMTV100",
                    "Desc_": "DM - I-35/80 @ MM 134.54",
                    "UpdateDate": 20261220,
                    "UpdateTime": 64258,
                    "UTCoffset": -600,
                    "ImageURL": "https://atmsqf.iowadot.gov/SNAPSHOTS/PUBLIC/Metro/dmtv100hd.jpeg",
                    "VideoURL": "https://video.iowadot.gov/hls/ankeny/dmtv100lb/playlist.m3u8"
                }
            }]
        }"#;
        let ia = parse("iowa", iowa_body);
        assert_eq!(ia.len(), 1);
        assert_eq!(ia[0].id, "iowa-DMTV100-dmtv100hd");
        for prefix in ["snapshots/public", "snapshots/Public"] {
            let body = iowa_body.replace("SNAPSHOTS/PUBLIC", prefix);
            let other = parse("iowa", &body.replace("dmtv100hd", "dmtv100side"));
            assert_ne!(ia[0].id, other[0].id);
            assert!(other[0].image.contains(prefix));
        }
        assert_eq!(ia[0].country, "United States");
        assert_eq!(
            ia[0].image,
            "https://atmsqf.iowadot.gov/SNAPSHOTS/PUBLIC/Metro/dmtv100hd.jpeg"
        );
        assert_eq!(
            ia[0].hls,
            "https://video.iowadot.gov/hls/ankeny/dmtv100lb/playlist.m3u8"
        );
        // 2026-12-20 06:42:58 UTC-06:00 == 2026-12-20 12:42:58 UTC == 1797770578
        assert_eq!(ia[0].captured, Some(1797770578));
    }

    #[test]
    fn unknown_slug_and_malformed_inputs_return_empty() {
        assert!(parse("unknown", "{}").is_empty());
        assert!(parse("tfl", "not json").is_empty());
        assert!(parse("hk", "<broken>").is_empty());
        assert!(parse("nsw", "{}").is_empty());
        assert!(parse("euskadi", "jsonCallback(bad)").is_empty());
    }
}
