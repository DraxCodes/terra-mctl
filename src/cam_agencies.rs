//! Pure Rust adapters for official government & agency public camera feeds.
//!
//! Shared between the desktop/WASM client and the standalone `terra-relay`
//! collector. All parsers operate strictly on in-memory JSON payloads using
//! only `serde_json` and `chrono`, enforce exact HTTPS trusted-domain
//! allowlists, and emit only validated [`Camera`] records with official
//! attribution and no invented metadata.

use std::collections::HashSet;

use chrono::{DateTime, FixedOffset, NaiveDate, TimeZone};
use serde_json::Value;

use crate::worldcam::Camera;

const SLUG_DIGITRAFFIC_FI: &str = "digitraffic-fi";
const SLUG_QUEBEC511: &str = "quebec511";
const SLUG_GEONET_NZ: &str = "geonet-nz";
const SLUG_LTA_SG: &str = "lta-sg";

const URL_DIGITRAFFIC_FI: &str = "https://tie.digitraffic.fi/api/weathercam/v1/stations";
const URL_QUEBEC511: &str = "https://ws.mapserver.transports.gouv.qc.ca/swtq?service=wfs&version=2.0.0&request=getfeature&typename=ms:infos_cameras&outfile=Camera&srsname=EPSG:4326&outputformat=geojson";
const URL_GEONET_NZ: &str = "https://images.geonet.org.nz/volcano/cameras/all.json";
const URL_LTA_SG: &str = "https://api.data.gov.sg/v1/transport/traffic-images";

const TTL_CALTRANS_SECS: u64 = 300;
const TTL_DIGITRAFFIC_SECS: u64 = 600;
const TTL_QUEBEC511_SECS: u64 = 1800;
const TTL_GEONET_SECS: u64 = 600;
const TTL_LTA_SG_SECS: u64 = 60;

const DEFAULT_CALTRANS_INTERVAL_SECS: u32 = 300;
const DIGITRAFFIC_INTERVAL_SECS: u32 = 600;
const QUEBEC511_INTERVAL_SECS: u32 = 1800;
const GEONET_INTERVAL_SECS: u32 = 600;
const LTA_SG_INTERVAL_SECS: u32 = 60;

const CREDIT_CALTRANS: &str = "California Department of Transportation (Caltrans)";
const CREDIT_DIGITRAFFIC_FI: &str = "Fintraffic / Digitraffic (CC BY 4.0)";
const CREDIT_QUEBEC511: &str =
    "Ministère des Transports et de la Mobilité durable du Québec / Québec 511 (CC BY 4.0)";
const CREDIT_GEONET_NZ: &str = "GeoNet / GNS Science (CC BY 3.0 NZ)";
const CREDIT_LTA_SG: &str =
    "Land Transport Authority (LTA) Singapore / data.gov.sg (Singapore Open Data Licence)";

/// Returns `(slug, https_url, refresh_ttl_secs)` for all official agency camera feeds.
pub fn sources() -> Vec<(String, String, u64)> {
    let mut list = Vec::with_capacity(16);
    for district in 1u8..=12 {
        list.push((
            format!("caltrans-d{district:02}"),
            format!("https://cwwp2.dot.ca.gov/data/d{district}/cctv/cctvStatusD{district:02}.json"),
            TTL_CALTRANS_SECS,
        ));
    }
    list.push((
        SLUG_DIGITRAFFIC_FI.to_owned(),
        URL_DIGITRAFFIC_FI.to_owned(),
        TTL_DIGITRAFFIC_SECS,
    ));
    list.push((
        SLUG_QUEBEC511.to_owned(),
        URL_QUEBEC511.to_owned(),
        TTL_QUEBEC511_SECS,
    ));
    list.push((
        SLUG_GEONET_NZ.to_owned(),
        URL_GEONET_NZ.to_owned(),
        TTL_GEONET_SECS,
    ));
    list.push((
        SLUG_LTA_SG.to_owned(),
        URL_LTA_SG.to_owned(),
        TTL_LTA_SG_SECS,
    ));
    list
}

/// Parses a raw JSON payload for `slug` into validated [`Camera`] records.
pub fn parse(slug: &str, body: &str) -> Vec<Camera> {
    if !is_supported_slug(slug) {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    if is_caltrans_slug(slug) {
        return parse_caltrans(slug, &root);
    }
    match slug {
        SLUG_DIGITRAFFIC_FI => parse_digitraffic_fi(slug, &root),
        SLUG_QUEBEC511 => parse_quebec511(slug, &root),
        SLUG_GEONET_NZ => parse_geonet_nz(slug, &root),
        SLUG_LTA_SG => parse_lta_sg(slug, &root),
        _ => Vec::new(),
    }
}

fn is_supported_slug(slug: &str) -> bool {
    is_caltrans_slug(slug)
        || matches!(
            slug,
            SLUG_DIGITRAFFIC_FI | SLUG_QUEBEC511 | SLUG_GEONET_NZ | SLUG_LTA_SG
        )
}

fn is_caltrans_slug(slug: &str) -> bool {
    let Some(rest) = slug.strip_prefix("caltrans-d") else {
        return false;
    };
    rest.len() == 2
        && rest.bytes().all(|b| b.is_ascii_digit())
        && matches!(rest.parse::<u8>(), Ok(1..=12))
}

fn parse_caltrans(slug: &str, root: &Value) -> Vec<Camera> {
    let Some(items) = root.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    let mut seen = HashSet::with_capacity(items.len());

    for item in items {
        let Some(cctv) = item.get("cctv") else {
            continue;
        };
        let in_service = match cctv.get("inService") {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s.trim().eq_ignore_ascii_case("true"),
            None | Some(Value::Null) => true,
            _ => false,
        };
        if !in_service {
            continue;
        }

        let Some(index) = value_as_id(cctv.get("index")) else {
            continue;
        };
        if !is_safe_token(&index) {
            continue;
        }

        let Some(location) = cctv.get("location") else {
            continue;
        };
        let (Some(lat), Some(lon)) = (
            value_as_f64(location.get("latitude")),
            value_as_f64(location.get("longitude")),
        ) else {
            continue;
        };
        if !valid_coords(lat, lon) {
            continue;
        }

        let location_name = caltrans_text(location.get("locationName"));
        let nearby_place = caltrans_text(location.get("nearbyPlace"));
        let route = caltrans_text(location.get("route"));
        let name = if !location_name.is_empty() {
            if !nearby_place.is_empty()
                && !location_name
                    .to_ascii_lowercase()
                    .contains(&nearby_place.to_ascii_lowercase())
            {
                format!("{location_name} ({nearby_place})")
            } else {
                location_name
            }
        } else if !route.is_empty() && !nearby_place.is_empty() {
            format!("{route} — {nearby_place}")
        } else if !nearby_place.is_empty() {
            nearby_place
        } else if !route.is_empty() {
            route
        } else {
            continue;
        };

        let image_data = cctv.get("imageData");
        let static_data = image_data.and_then(|d| d.get("static"));

        let image = static_data
            .and_then(|s| s.get("currentImageURL"))
            .and_then(Value::as_str)
            .filter(|s| !is_not_reported(s))
            .and_then(|u| {
                trusted_https_url(
                    u,
                    &["cwwp2.dot.ca.gov"],
                    false,
                    Some("/data/"),
                    &[".jpg", ".jpeg", ".png"],
                )
            })
            .unwrap_or_default();

        let hls = image_data
            .and_then(|d| d.get("streamingVideoURL"))
            .and_then(Value::as_str)
            .filter(|s| !is_not_reported(s))
            .and_then(|u| {
                trusted_https_url(
                    u,
                    &["wzmedia.dot.ca.gov"],
                    true,
                    Some("/"),
                    &[".m3u8"],
                )
            })
            .unwrap_or_default();

        if image.is_empty() && hls.is_empty() {
            continue;
        }

        // Caltrans CWWP2 currentImageUpdateFrequency is documented in minutes (1..=1440).
        let interval = static_data
            .and_then(|s| value_as_u32(s.get("currentImageUpdateFrequency")))
            .filter(|&mins| (1..=1440).contains(&mins))
            .map(|mins| mins.saturating_mul(60))
            .unwrap_or(DEFAULT_CALTRANS_INTERVAL_SECS);

        let captured = cctv
            .get("recordTimestamp")
            .and_then(|ts| value_as_i64(ts.get("recordEpoch")))
            .filter(|&epoch| epoch > 0);

        let cam = Camera {
            id: format!("{slug}:{index}"),
            name,
            provider: "Caltrans".to_owned(),
            country: "United States".to_owned(),
            category: "traffic".to_owned(),
            lat,
            lon,
            page: String::new(),
            image,
            hls,
            youtube: String::new(),
            credit: CREDIT_CALTRANS.to_owned(),
            interval,
            captured,
            bearing: None,
        };
        if cam.valid() && seen.insert(cam.id.clone()) {
            out.push(cam);
        }
    }

    out
}

fn parse_digitraffic_fi(slug: &str, root: &Value) -> Vec<Camera> {
    let feed_updated = root
        .get("dataUpdatedTime")
        .and_then(Value::as_str)
        .and_then(parse_rfc3339_epoch);
    let Some(features) = root.get("features").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for feature in features {
        let Some(props) = feature.get("properties") else {
            continue;
        };
        if let Some(status) = props.get("collectionStatus").and_then(Value::as_str) {
            if !status.trim().eq_ignore_ascii_case("GATHERING") {
                continue;
            }
        }
        let Some((lat, lon)) = geojson_lon_lat(feature) else {
            continue;
        };

        let station_name = props
            .get("name")
            .and_then(Value::as_str)
            .map(|s| clean_text(&s.replace('_', " ")))
            .unwrap_or_default();
        let station_updated = props
            .get("dataUpdatedTime")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_epoch)
            .or(feed_updated);

        let Some(presets) = props.get("presets").and_then(Value::as_array) else {
            continue;
        };

        for preset in presets {
            if preset.get("inCollection").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let Some(preset_id) = value_as_id(preset.get("id")) else {
                continue;
            };
            if !is_safe_token(&preset_id) {
                continue;
            }

            let image = match preset.get("imageUrl").and_then(Value::as_str) {
                Some(raw) if !raw.trim().is_empty() => {
                    let Some(valid) = trusted_https_url(
                        raw,
                        &["weathercam.digitraffic.fi"],
                        false,
                        Some("/"),
                        &[".jpg"],
                    ) else {
                        continue;
                    };
                    valid
                }
                _ => {
                    let candidate = format!("https://weathercam.digitraffic.fi/{preset_id}.jpg");
                    let Some(valid) = trusted_https_url(
                        &candidate,
                        &["weathercam.digitraffic.fi"],
                        false,
                        Some("/"),
                        &[".jpg"],
                    ) else {
                        continue;
                    };
                    valid
                }
            };

            let presentation = preset
                .get("presentationName")
                .and_then(Value::as_str)
                .map(clean_text)
                .unwrap_or_default();
            let name = if !station_name.is_empty() && !presentation.is_empty() {
                format!("{station_name} — {presentation}")
            } else if !presentation.is_empty() {
                presentation
            } else if !station_name.is_empty() {
                format!("{station_name} ({preset_id})")
            } else {
                preset_id.clone()
            };

            let captured = preset
                .get("measuredTime")
                .and_then(Value::as_str)
                .and_then(parse_rfc3339_epoch)
                .or(station_updated);

            let cam = Camera {
                id: format!("{slug}:{preset_id}"),
                name,
                provider: "Fintraffic Digitraffic".to_owned(),
                country: "Finland".to_owned(),
                category: "weather".to_owned(),
                lat,
                lon,
                page: String::new(),
                image,
                hls: String::new(),
                youtube: String::new(),
                credit: CREDIT_DIGITRAFFIC_FI.to_owned(),
                interval: DIGITRAFFIC_INTERVAL_SECS,
                captured,
                bearing: None,
            };
            if cam.valid() && seen.insert(cam.id.clone()) {
                out.push(cam);
            }
        }
    }

    out
}

fn parse_quebec511(slug: &str, root: &Value) -> Vec<Camera> {
    let Some(features) = root.get("features").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(features.len());
    let mut seen = HashSet::with_capacity(features.len());

    for feature in features {
        let Some(props) = feature.get("properties") else {
            continue;
        };
        let Some((lat, lon)) = geojson_lon_lat(feature) else {
            continue;
        };

        let Some(raw_id) = value_as_id(props.get("IDEcamera"))
            .or_else(|| value_as_id(feature.get("id")))
            .or_else(|| value_as_id(props.get("NumeroCamera")))
        else {
            continue;
        };
        if !is_safe_token(&raw_id) {
            continue;
        }

        let Some(raw_url) = props.get("URL_FLUX_DONNEE").and_then(Value::as_str) else {
            continue;
        };
        let Some(page) = trusted_https_url(
            raw_url,
            &["www.quebec511.info", "quebec511.info"],
            false,
            Some("/"),
            &[],
        ) else {
            continue;
        };

        let name = props
            .get("DescriptionLocalisationEn")
            .and_then(Value::as_str)
            .map(clean_text)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                props
                    .get("DescriptionLocalisationFr")
                    .and_then(Value::as_str)
                    .map(clean_text)
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                props
                    .get("NumeroCamera")
                    .and_then(Value::as_str)
                    .map(clean_text)
                    .filter(|s| !s.is_empty())
            });
        let Some(name) = name else {
            continue;
        };

        let cam = Camera {
            id: format!("{slug}:{raw_id}"),
            name,
            provider: "Quebec 511".to_owned(),
            country: "Canada".to_owned(),
            category: "traffic".to_owned(),
            lat,
            lon,
            page,
            image: String::new(),
            hls: String::new(),
            youtube: String::new(),
            credit: CREDIT_QUEBEC511.to_owned(),
            interval: QUEBEC511_INTERVAL_SECS,
            captured: None,
            bearing: None,
        };
        if cam.valid() && seen.insert(cam.id.clone()) {
            out.push(cam);
        }
    }

    out
}

fn parse_geonet_nz(slug: &str, root: &Value) -> Vec<Camera> {
    let collections: Vec<&Value> = match root {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![root],
        _ => return Vec::new(),
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for collection in collections {
        let Some(features) = collection.get("features").and_then(Value::as_array) else {
            continue;
        };

        for feature in features {
            let Some(props) = feature.get("properties") else {
                continue;
            };
            let Some(raw_id) = value_as_id(feature.get("id")) else {
                continue;
            };
            if !is_safe_token(&raw_id) {
                continue;
            }

            // GeoNet volcano/cameras/all.json stores coordinates in [lat, lon] order.
            let Some(coords) = feature
                .get("geometry")
                .and_then(|g| g.get("coordinates"))
                .and_then(Value::as_array)
            else {
                continue;
            };
            let (Some(lat), Some(lon)) =
                (value_as_f64(coords.first()), value_as_f64(coords.get(1)))
            else {
                continue;
            };
            if !valid_coords(lat, lon) {
                continue;
            }

            let raw_img = props
                .get("latest-image-large")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    props
                        .get("latest-image-medium")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                });
            let Some(raw_img) = raw_img else {
                continue;
            };
            let Some(image) = resolve_geonet_image(raw_img) else {
                continue;
            };

            let Some(name) = props
                .get("title")
                .and_then(Value::as_str)
                .map(clean_text)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };

            let captured = props
                .get("latest-timestamp")
                .and_then(Value::as_str)
                .and_then(parse_geonet_timestamp);

            let bearing = value_as_f64(props.get("azimuth"))
                .filter(|az| az.is_finite() && (-360.0..=360.0).contains(az))
                .map(|az| az.rem_euclid(360.0));

            let page = format!("https://www.geonet.org.nz/volcano/cameras/{raw_id}");

            let cam = Camera {
                id: format!("{slug}:{raw_id}"),
                name,
                provider: "GeoNet".to_owned(),
                country: "New Zealand".to_owned(),
                category: "hazard".to_owned(),
                lat,
                lon,
                page,
                image,
                hls: String::new(),
                youtube: String::new(),
                credit: CREDIT_GEONET_NZ.to_owned(),
                interval: GEONET_INTERVAL_SECS,
                captured,
                bearing,
            };
            if cam.valid() && seen.insert(cam.id.clone()) {
                out.push(cam);
            }
        }
    }

    out
}

fn parse_lta_sg(slug: &str, root: &Value) -> Vec<Camera> {
    let Some(items) = root.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for item in items.iter().rev() {
        let item_captured = item
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_epoch);
        let Some(cameras) = item.get("cameras").and_then(Value::as_array) else {
            continue;
        };

        for cam_obj in cameras {
            let Some(camera_id) = value_as_id(cam_obj.get("camera_id")) else {
                continue;
            };
            if !is_safe_token(&camera_id) {
                continue;
            }

            let Some(loc) = cam_obj.get("location") else {
                continue;
            };
            let (Some(lat), Some(lon)) = (
                value_as_f64(loc.get("latitude")),
                value_as_f64(loc.get("longitude")),
            ) else {
                continue;
            };
            if !valid_coords(lat, lon) {
                continue;
            }

            let Some(raw_img) = cam_obj.get("image").and_then(Value::as_str) else {
                continue;
            };
            let Some(image) = trusted_https_url(
                raw_img,
                &["images.data.gov.sg"],
                false,
                Some("/api/traffic-images/"),
                &[".jpg"],
            ) else {
                continue;
            };

            let captured = cam_obj
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(parse_rfc3339_epoch)
                .or(item_captured);

            let cam = Camera {
                id: format!("{slug}:{camera_id}"),
                name: format!("Singapore Traffic Camera {camera_id}"),
                provider: "LTA Singapore".to_owned(),
                country: "Singapore".to_owned(),
                category: "traffic".to_owned(),
                lat,
                lon,
                page: String::new(),
                image,
                hls: String::new(),
                youtube: String::new(),
                credit: CREDIT_LTA_SG.to_owned(),
                interval: LTA_SG_INTERVAL_SECS,
                captured,
                bearing: None,
            };
            if cam.valid() && seen.insert(cam.id.clone()) {
                out.push(cam);
            }
        }
    }

    out
}

fn resolve_geonet_image(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let candidate = if trimmed.contains("://") || trimmed.starts_with("//") {
        trimmed.to_owned()
    } else if trimmed.starts_with("latest/") {
        format!("https://images.geonet.org.nz/volcano/cameras/{trimmed}")
    } else {
        return None;
    };
    trusted_https_url(
        &candidate,
        &["images.geonet.org.nz"],
        false,
        Some("/volcano/cameras/latest/"),
        &[".jpg"],
    )
}

fn geojson_lon_lat(feature: &Value) -> Option<(f64, f64)> {
    let coords = feature
        .get("geometry")
        .and_then(|g| g.get("coordinates"))
        .and_then(Value::as_array)?;
    let lon = value_as_f64(coords.first())?;
    let lat = value_as_f64(coords.get(1))?;
    valid_coords(lat, lon).then_some((lat, lon))
}

fn valid_coords(lat: f64, lon: f64) -> bool {
    lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
        && !(lat == 0.0 && lon == 0.0)
}

fn trusted_https_url(
    raw: &str,
    allowed_hosts: &[&str],
    allow_port_443: bool,
    required_prefix: Option<&str>,
    required_exts: &[&str],
) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with("https://")
        || trimmed.contains('\\')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }

    let rest = &trimmed["https://".len()..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let tail = &rest[authority_end..];

    if authority.is_empty() || authority.contains('@') {
        return None;
    }

    let host = match authority.split_once(':') {
        Some((h, port)) => {
            if !allow_port_443 || port != "443" {
                return None;
            }
            h
        }
        None => authority,
    };

    if !allowed_hosts
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
    {
        return None;
    }

    let path = tail.split(['?', '#']).next().unwrap_or("");
    if !path.starts_with('/') || path.split('/').any(|seg| seg == "..") {
        return None;
    }

    let lower_path = path.to_ascii_lowercase();
    if lower_path.contains("%2e") || lower_path.contains("%2f") || lower_path.contains("%5c") {
        return None;
    }

    if let Some(prefix) = required_prefix {
        if !path.starts_with(prefix) {
            return None;
        }
    }

    if !required_exts.is_empty() && !required_exts.iter().any(|ext| lower_path.ends_with(ext)) {
        return None;
    }

    Some(trimmed.to_owned())
}

fn parse_rfc3339_epoch(raw: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(raw.trim())
        .ok()
        .map(|dt| dt.timestamp())
}

/// Parses GeoNet volcano camera timestamps such as `" 8:10 am (NZDT) 21 Dec 2026"`
/// or RFC 3339 strings into Unix epoch seconds.
fn parse_geonet_timestamp(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if let Some(epoch) = parse_rfc3339_epoch(trimmed) {
        return Some(epoch);
    }

    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.len() != 6 {
        return None;
    }

    let (hour_str, min_str) = tokens[0].split_once(':')?;
    let hour12: u32 = hour_str.parse().ok()?;
    let minute: u32 = min_str.parse().ok()?;
    if !(1..=12).contains(&hour12) || minute > 59 {
        return None;
    }

    let hour24 = match tokens[1].to_ascii_lowercase().as_str() {
        "am" => {
            if hour12 == 12 {
                0
            } else {
                hour12
            }
        }
        "pm" => {
            if hour12 == 12 {
                12
            } else {
                hour12 + 12
            }
        }
        _ => return None,
    };

    let offset_secs = match tokens[2].to_ascii_uppercase().as_str() {
        "(NZDT)" => 13 * 3600,
        "(NZST)" => 12 * 3600,
        "(UTC)" | "(GMT)" => 0,
        _ => return None,
    };

    let day: u32 = tokens[3].parse().ok()?;
    let month: u32 = match tokens[4].to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i32 = tokens[5].parse().ok()?;

    let naive = NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(hour24, minute, 0)?;
    let offset = FixedOffset::east_opt(offset_secs)?;
    offset
        .from_local_datetime(&naive)
        .single()
        .map(|dt| dt.timestamp())
}

fn value_as_f64(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn value_as_i64(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn value_as_u32(value: Option<&Value>) -> Option<u32> {
    match value? {
        Value::Number(n) => u32::try_from(n.as_u64()?).ok(),
        Value::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    }
}

fn value_as_id(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn is_not_reported(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Not Reported")
}

fn caltrans_text(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .filter(|s| !is_not_reported(s))
        .map(clean_text)
        .unwrap_or_default()
}

fn clean_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for word in raw.split_whitespace() {
        let filtered: String = word.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&filtered);
    }
    out
}

fn is_safe_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 64
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_cover_all_agencies_and_12_caltrans_districts() {
        let srcs = sources();
        assert_eq!(srcs.len(), 16);

        let mut slugs = HashSet::new();
        for (slug, url, ttl) in &srcs {
            assert!(!slug.is_empty());
            assert!(
                slug.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "slug should be short lowercase token: {slug}"
            );
            assert!(slugs.insert(slug.clone()), "duplicate slug: {slug}");
            assert!(url.starts_with("https://"), "non-HTTPS source: {url}");
            assert!(!url.contains(char::is_whitespace), "whitespace in URL: {url}");
            assert!(*ttl >= 30, "TTL too low for {slug}: {ttl}");
        }

        for d in 1u8..=12 {
            let expected_slug = format!("caltrans-d{d:02}");
            let expected_url =
                format!("https://cwwp2.dot.ca.gov/data/d{d}/cctv/cctvStatusD{d:02}.json");
            assert!(
                srcs.iter()
                    .any(|(s, u, _)| s == &expected_slug && u == &expected_url),
                "missing Caltrans district {d}"
            );
        }
        assert!(slugs.contains("digitraffic-fi"));
        assert!(slugs.contains("quebec511"));
        assert!(slugs.contains("geonet-nz"));
        assert!(slugs.contains("lta-sg"));
    }

    #[test]
    fn caltrans_parses_jpeg_and_https_hls_and_rejects_untrusted_or_inactive() {
        let body = r#"{
          "data": [
            {
              "cctv": {
                "index": "1",
                "recordTimestamp": { "recordEpoch": "1769206788" },
                "location": {
                  "district": "4",
                  "locationName": "TV102 -- I-580 : West of SR-24",
                  "nearbyPlace": "Oakland",
                  "longitude": "-122.27291",
                  "latitude": "37.82539"
                },
                "inService": "true",
                "imageData": {
                  "streamingVideoURL": "https://wzmedia.dot.ca.gov/D4/W580_JWO_24_IC.stream/playlist.m3u8",
                  "static": {
                    "currentImageUpdateFrequency": "5",
                    "currentImageURL": "https://cwwp2.dot.ca.gov/data/d4/cctv/image/tv102i580westofsr24/tv102i580westofsr24.jpg"
                  }
                }
              }
            },
            {
              "cctv": {
                "index": "1417",
                "recordTimestamp": { "recordEpoch": "1758576881" },
                "location": {
                  "district": "8",
                  "locationName": "I-10: W/O EAGLE MOUNTAIN RD",
                  "nearbyPlace": "DESERT CENTER",
                  "longitude": "-115.466289",
                  "latitude": "33.699537"
                },
                "inService": "true",
                "imageData": {
                  "streamingVideoURL": "http://wzmedia.dot.ca.gov/D8/LB-8_10_389.stream/playlist.m3u8",
                  "static": {
                    "currentImageUpdateFrequency": "3",
                    "currentImageURL": "https://cwwp2.dot.ca.gov/data/d8/cctv/image/cam1417/cam1417.jpg"
                  }
                }
              }
            },
            {
              "cctv": {
                "index": "2001",
                "location": {
                  "locationName": "Port 443 HLS Camera",
                  "nearbyPlace": "",
                  "longitude": "-118.25",
                  "latitude": "34.05"
                },
                "inService": "true",
                "imageData": {
                  "streamingVideoURL": "https://wzmedia.dot.ca.gov:443/D7/CAM.stream/playlist.m3u8",
                  "static": {
                    "currentImageUpdateFrequency": "Not Reported",
                    "currentImageURL": "https://evil.example/data/d7/spoof.jpg"
                  }
                }
              }
            },
            {
              "cctv": {
                "index": "193",
                "location": {
                  "locationName": "Out of Service Cam",
                  "longitude": "-124.185733",
                  "latitude": "41.752119"
                },
                "inService": "false",
                "imageData": {
                  "streamingVideoURL": "",
                  "static": {
                    "currentImageUpdateFrequency": "5",
                    "currentImageURL": "https://cwwp2.dot.ca.gov/data/d1/cctv/image/off/off.jpg"
                  }
                }
              }
            },
            {
              "cctv": {
                "index": "999",
                "location": {
                  "locationName": "Untrusted Both",
                  "longitude": "-122.0",
                  "latitude": "37.5"
                },
                "inService": "true",
                "imageData": {
                  "streamingVideoURL": "https://wzmedia.dot.ca.gov.evil.example/D4/a.m3u8",
                  "static": {
                    "currentImageURL": "https://cwwp2.dot.ca.gov@evil.example/data/a.jpg"
                  }
                }
              }
            }
          ]
        }"#;

        let cams = parse("caltrans-d04", body);
        assert_eq!(cams.len(), 3);

        let c0 = &cams[0];
        assert_eq!(c0.id, "caltrans-d04:1");
        assert_eq!(c0.name, "TV102 -- I-580 : West of SR-24 (Oakland)");
        assert_eq!(c0.provider, "Caltrans");
        assert_eq!(c0.country, "United States");
        assert_eq!(c0.category, "traffic");
        assert!((c0.lat - 37.82539).abs() < 1e-6);
        assert!((c0.lon - -122.27291).abs() < 1e-6);
        assert_eq!(
            c0.image,
            "https://cwwp2.dot.ca.gov/data/d4/cctv/image/tv102i580westofsr24/tv102i580westofsr24.jpg"
        );
        assert_eq!(
            c0.hls,
            "https://wzmedia.dot.ca.gov/D4/W580_JWO_24_IC.stream/playlist.m3u8"
        );
        assert_eq!(c0.interval, 300);
        assert_eq!(c0.captured, Some(1769206788));
        assert!(c0.credit.contains("Caltrans"));
        assert!(c0.valid());

        // Plain HTTP HLS is rejected while valid JPEG is preserved.
        let c1 = &cams[1];
        assert_eq!(c1.id, "caltrans-d04:1417");
        assert!(c1.hls.is_empty());
        assert_eq!(
            c1.image,
            "https://cwwp2.dot.ca.gov/data/d8/cctv/image/cam1417/cam1417.jpg"
        );
        assert_eq!(c1.interval, 180);

        // Explicit :443 HTTPS HLS is accepted while untrusted image is rejected.
        let c2 = &cams[2];
        assert_eq!(c2.id, "caltrans-d04:2001");
        assert!(c2.image.is_empty());
        assert_eq!(
            c2.hls,
            "https://wzmedia.dot.ca.gov:443/D7/CAM.stream/playlist.m3u8"
        );
        assert_eq!(c2.interval, 300);
    }

    #[test]
    fn digitraffic_fi_parses_station_presets_and_filters_inactive_or_untrusted() {
        let body = r#"{
          "type": "FeatureCollection",
          "dataUpdatedTime": "2026-12-20T16:00:47Z",
          "features": [
            {
              "type": "Feature",
              "id": "C01503",
              "geometry": { "type": "Point", "coordinates": [23.996160, 60.053740, 0.0] },
              "properties": {
                "id": "C01503",
                "name": "kt51_Inkoo",
                "collectionStatus": "GATHERING",
                "dataUpdatedTime": "2026-12-20T15:25:34Z",
                "presets": [
                  { "id": "C0150301", "inCollection": true },
                  { "id": "C0150302", "inCollection": false },
                  { "id": "C0150309", "inCollection": true, "presentationName": "Road Surface" },
                  { "id": "C0150399", "inCollection": true, "imageUrl": "https://evil.example/C0150399.jpg" }
                ]
              }
            },
            {
              "type": "Feature",
              "id": "C99999",
              "geometry": { "type": "Point", "coordinates": [24.0, 60.1, 0.0] },
              "properties": {
                "id": "C99999",
                "name": "Offline_Station",
                "collectionStatus": "REMOVED_TEMPORARILY",
                "presets": [
                  { "id": "C9999901", "inCollection": true }
                ]
              }
            }
          ]
        }"#;

        let cams = parse("digitraffic-fi", body);
        assert_eq!(cams.len(), 2);

        assert_eq!(cams[0].id, "digitraffic-fi:C0150301");
        assert_eq!(cams[0].name, "kt51 Inkoo (C0150301)");
        assert_eq!(cams[0].provider, "Fintraffic Digitraffic");
        assert_eq!(cams[0].country, "Finland");
        assert_eq!(cams[0].category, "weather");
        assert!((cams[0].lat - 60.053740).abs() < 1e-6);
        assert!((cams[0].lon - 23.996160).abs() < 1e-6);
        assert_eq!(cams[0].image, "https://weathercam.digitraffic.fi/C0150301.jpg");
        assert!(cams[0].page.is_empty());
        assert!(cams[0].hls.is_empty());
        assert_eq!(cams[0].interval, 600);
        assert_eq!(cams[0].captured, Some(1797780334));
        assert!(cams[0].credit.contains("CC BY 4.0"));
        assert!(cams[0].valid());

        assert_eq!(cams[1].id, "digitraffic-fi:C0150309");
        assert_eq!(cams[1].name, "kt51 Inkoo — Road Surface");
        assert_eq!(cams[1].image, "https://weathercam.digitraffic.fi/C0150309.jpg");
    }

    #[test]
    fn quebec511_emits_page_only_and_rejects_untrusted_domains() {
        let body = r#"{
          "type": "FeatureCollection",
          "features": [
            {
              "type": "Feature",
              "id": 3887,
              "properties": {
                "IDEcamera": "3887",
                "NumeroCamera": "Q28901",
                "DescriptionLocalisationFr": "Route 289 à la hauteur du chemin du Mont-Bleu",
                "DescriptionLocalisationEn": "Route 289 at chemin du Mont-Bleu (Pohénégamook)",
                "DateDebutDiffusion": "2020/12/11",
                "URL_FLUX_DONNEE": "https://www.quebec511.info/Carte/Fenetres/FenetreVideo.html?id=3887"
              },
              "geometry": { "type": "Point", "coordinates": [-69.39384, 47.54148] }
            },
            {
              "type": "Feature",
              "id": 3920,
              "properties": {
                "IDEcamera": "3920",
                "DescriptionLocalisationFr": "Route 148 (direction est)",
                "DescriptionLocalisationEn": "",
                "URL_FLUX_DONNEE": "https://www.quebec511.info/Carte/Fenetres/FenetreVideo.html?id=3920"
              },
              "geometry": { "type": "Point", "coordinates": [-75.77414, 45.43274] }
            },
            {
              "type": "Feature",
              "id": 9001,
              "properties": {
                "IDEcamera": "9001",
                "DescriptionLocalisationEn": "Spoofed Host",
                "URL_FLUX_DONNEE": "https://evil.example/Carte/Fenetres/FenetreVideo.html?id=9001"
              },
              "geometry": { "type": "Point", "coordinates": [-73.5, 45.5] }
            },
            {
              "type": "Feature",
              "id": 9002,
              "properties": {
                "IDEcamera": "9002",
                "DescriptionLocalisationEn": "Plain HTTP",
                "URL_FLUX_DONNEE": "http://www.quebec511.info/Carte/Fenetres/FenetreVideo.html?id=9002"
              },
              "geometry": { "type": "Point", "coordinates": [-73.6, 45.6] }
            }
          ]
        }"#;

        let cams = parse("quebec511", body);
        assert_eq!(cams.len(), 2);

        let c0 = &cams[0];
        assert_eq!(c0.id, "quebec511:3887");
        assert_eq!(c0.name, "Route 289 at chemin du Mont-Bleu (Pohénégamook)");
        assert_eq!(c0.provider, "Quebec 511");
        assert_eq!(c0.country, "Canada");
        assert_eq!(c0.category, "traffic");
        assert!((c0.lat - 47.54148).abs() < 1e-6);
        assert!((c0.lon - -69.39384).abs() < 1e-6);
        assert_eq!(
            c0.page,
            "https://www.quebec511.info/Carte/Fenetres/FenetreVideo.html?id=3887"
        );
        assert!(c0.image.is_empty());
        assert!(c0.hls.is_empty());
        assert!(c0.youtube.is_empty());
        assert_eq!(c0.captured, None);
        assert_eq!(c0.interval, 1800);
        assert!(c0.credit.contains("CC BY 4.0"));
        assert!(c0.valid());

        assert_eq!(cams[1].id, "quebec511:3920");
        assert_eq!(cams[1].name, "Route 148 (direction est)");
    }

    #[test]
    fn geonet_parses_feature_collection_array_lat_lon_dedup_and_timestamps() {
        let body = r#"[
          {
            "type": "FeatureCollection",
            "features": [
              {
                "type": "Feature",
                "id": "ngauruhoe",
                "geometry": { "type": "Point", "coordinates": [-39.16732, 175.48055] },
                "properties": {
                  "title": "Ngauruhoe from West",
                  "azimuth": 84,
                  "latest-image-large": "latest/ngauruhoe.jpg",
                  "latest-image-medium": "latest/m-ngauruhoe.jpg",
                  "latest-timestamp": " 8:10 am (NZDT) 21 Dec 2026"
                }
              },
              {
                "type": "Feature",
                "id": "ngauruhoetongariro",
                "geometry": { "type": "Point", "coordinates": [-39.29642, 175.7663] },
                "properties": {
                  "title": "Ngauruhoe & Tongariro from South East",
                  "azimuth": 331,
                  "latest-image-large": "latest/ngauruhoetongariro.jpg",
                  "latest-timestamp": "12:05 am (NZST) 15 Jul 2026"
                }
              }
            ]
          },
          {
            "type": "FeatureCollection",
            "features": [
              {
                "type": "Feature",
                "id": "ngauruhoetongariro",
                "geometry": { "type": "Point", "coordinates": [-39.29642, 175.7663] },
                "properties": {
                  "title": "Ngauruhoe & Tongariro from South East",
                  "azimuth": 331,
                  "latest-image-large": "latest/ngauruhoetongariro.jpg",
                  "latest-timestamp": "12:05 am (NZST) 15 Jul 2026"
                }
              },
              {
                "type": "Feature",
                "id": "raoulisland",
                "geometry": { "type": "Point", "coordinates": [-29.267332, -177.907235] },
                "properties": {
                  "title": "Raoul Island",
                  "azimuth": 270,
                  "latest-image-large": "latest/raoulisland.jpg",
                  "latest-timestamp": " 1:45 pm (NZST) 15 Jul 2026"
                }
              },
              {
                "type": "Feature",
                "id": "spoofed",
                "geometry": { "type": "Point", "coordinates": [-38.0, 176.0] },
                "properties": {
                  "title": "Spoofed Volcano",
                  "latest-image-large": "https://evil.example/volcano/cameras/latest/spoofed.jpg"
                }
              },
              {
                "type": "Feature",
                "id": "traversal",
                "geometry": { "type": "Point", "coordinates": [-38.0, 176.0] },
                "properties": {
                  "title": "Path Traversal",
                  "latest-image-large": "latest/../secret.jpg"
                }
              }
            ]
          }
        ]"#;

        let cams = parse("geonet-nz", body);
        assert_eq!(cams.len(), 3);

        let c0 = &cams[0];
        assert_eq!(c0.id, "geonet-nz:ngauruhoe");
        assert_eq!(c0.name, "Ngauruhoe from West");
        assert_eq!(c0.provider, "GeoNet");
        assert_eq!(c0.country, "New Zealand");
        assert_eq!(c0.category, "hazard");
        assert!((c0.lat - -39.16732).abs() < 1e-6);
        assert!((c0.lon - 175.48055).abs() < 1e-6);
        assert_eq!(
            c0.image,
            "https://images.geonet.org.nz/volcano/cameras/latest/ngauruhoe.jpg"
        );
        assert_eq!(c0.page, "https://www.geonet.org.nz/volcano/cameras/ngauruhoe");
        assert_eq!(c0.bearing, Some(84.0));
        assert_eq!(c0.captured, Some(1797793800));
        assert_eq!(c0.interval, 600);
        assert!(c0.credit.contains("CC BY 3.0 NZ"));
        assert!(c0.valid());

        // Deduplicated and NZST midnight parsed correctly.
        assert_eq!(cams[1].id, "geonet-nz:ngauruhoetongariro");
        assert_eq!(cams[1].captured, Some(1784030700));
        assert_eq!(cams[1].bearing, Some(331.0));

        // Antimeridian coordinates preserved in [lat, lon] order and pm timestamp parsed.
        assert_eq!(cams[2].id, "geonet-nz:raoulisland");
        assert!((cams[2].lat - -29.267332).abs() < 1e-6);
        assert!((cams[2].lon - -177.907235).abs() < 1e-6);
        assert_eq!(cams[2].captured, Some(1784079900));

        // Noon edge case check.
        assert_eq!(
            parse_geonet_timestamp("12:30 pm (NZDT) 21 Dec 2026"),
            Some(1797809400)
        );
    }

    #[test]
    fn singapore_lta_parses_traffic_images_and_rejects_untrusted_domains() {
        let body = r#"{
          "items": [
            {
              "timestamp": "2026-12-21T03:15:38+08:00",
              "cameras": [
                {
                  "timestamp": "2026-12-21T02:51:17+08:00",
                  "image": "https://images.data.gov.sg/api/traffic-images/2026/12/7853d855-7633-4d16-976a-0a63925c395c.jpg",
                  "location": { "latitude": 1.447023728, "longitude": 103.7716543 },
                  "camera_id": "2701"
                },
                {
                  "timestamp": "2026-12-21T02:51:17+08:00",
                  "image": "https://images.data.gov.sg.evil.example/api/traffic-images/2026/12/bad.jpg",
                  "location": { "latitude": 1.35, "longitude": 103.82 },
                  "camera_id": "2702"
                },
                {
                  "timestamp": "2026-12-21T02:51:17+08:00",
                  "image": "http://images.data.gov.sg/api/traffic-images/2026/12/http.jpg",
                  "location": { "latitude": 1.36, "longitude": 103.83 },
                  "camera_id": "2703"
                }
              ]
            }
          ]
        }"#;

        let cams = parse("lta-sg", body);
        assert_eq!(cams.len(), 1);

        let c0 = &cams[0];
        assert_eq!(c0.id, "lta-sg:2701");
        assert_eq!(c0.name, "Singapore Traffic Camera 2701");
        assert_eq!(c0.provider, "LTA Singapore");
        assert_eq!(c0.country, "Singapore");
        assert_eq!(c0.category, "traffic");
        assert!((c0.lat - 1.447023728).abs() < 1e-6);
        assert!((c0.lon - 103.7716543).abs() < 1e-6);
        assert_eq!(
            c0.image,
            "https://images.data.gov.sg/api/traffic-images/2026/12/7853d855-7633-4d16-976a-0a63925c395c.jpg"
        );
        assert!(c0.page.is_empty());
        assert!(c0.hls.is_empty());
        assert_eq!(c0.interval, 60);
        assert_eq!(c0.captured, Some(1797792677));
        assert!(c0.credit.contains("LTA"));
        assert!(c0.credit.contains("data.gov.sg"));
        assert!(c0.valid());
    }

    #[test]
    fn rejects_unknown_slugs_and_malformed_json() {
        assert!(parse("caltrans-d00", r#"{"data":[]}"#).is_empty());
        assert!(parse("caltrans-d13", r#"{"data":[]}"#).is_empty());
        assert!(parse("unknown", r#"{"data":[]}"#).is_empty());
        assert!(parse("caltrans-d04", "{not valid json").is_empty());
        assert!(parse("geonet-nz", "").is_empty());
    }
}
