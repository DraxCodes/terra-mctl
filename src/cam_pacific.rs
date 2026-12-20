//! Public highway camera adapters for the Pacific region.

use std::collections::HashSet;

use chrono::DateTime;
use serde_json::Value;

use crate::worldcam::Camera;

const DRIVEBC_SLUG: &str = "drivebc";
const DRIVEBC_ORIGIN: &str = "https://www.drivebc.ca";
const DRIVEBC_FEED: &str = "https://www.drivebc.ca/api/webcams/";
const DRIVEBC_TTL: u32 = 300;
const DRIVEBC_CREDIT: &str =
    "DriveBC / Province of British Columbia. Contains information licensed under the Open Government Licence – British Columbia.";

/// Returns source slugs, feed URLs and refresh intervals in seconds.
pub fn sources() -> Vec<(String, String, u64)> {
    vec![(
        DRIVEBC_SLUG.to_owned(),
        DRIVEBC_FEED.to_owned(),
        u64::from(DRIVEBC_TTL),
    )]
}

pub fn parse(slug: &str, body: &str) -> Vec<Camera> {
    if slug != DRIVEBC_SLUG {
        return Vec::new();
    }
    let Ok(rows) = serde_json::from_str::<Vec<Value>>(body) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    rows.iter()
        .filter_map(drivebc_camera)
        .filter(|camera| seen.insert(camera.id.clone()))
        .collect()
}

fn drivebc_camera(row: &Value) -> Option<Camera> {
    if row["should_appear"].as_bool() != Some(true) || row["location"]["type"] != "Point" {
        return None;
    }
    let id = row["id"].as_u64().filter(|id| *id > 0)?;
    let name = row["name_override"]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .or_else(|| row["name"].as_str().map(str::trim))?;
    let coords = &row["location"]["coordinates"];
    let lon = coords[0].as_f64()?;
    let lat = coords[1].as_f64()?;
    let image_path = format!("/images/{id}.jpg");
    // The catalogue licenses ministry cameras. Other credits can identify
    // shared ownership or restrictions. Their DriveBC page retains that credit.
    // Catalogue: https://catalogue.data.gov.bc.ca/dataset/bc-highwaycams
    let ministry_image = row["dbc_mark"] == "DriveBC.ca"
        && row["credit"]
            .as_str()
            .is_some_and(|credit| credit.trim().is_empty());
    let image_available = ministry_image
        && row["is_on"].as_bool() == Some(true)
        && row["marked_stale"].as_bool() == Some(false)
        && row["links"]["imageDisplay"]
            .as_str()
            .is_some_and(|link| link.split('?').next() == Some(image_path.as_str()));
    let image = if image_available {
        format!("{DRIVEBC_ORIGIN}{image_path}")
    } else {
        String::new()
    };
    let captured = image_available
        .then(|| {
            DateTime::parse_from_rfc3339(row["last_update_modified"].as_str()?)
                .ok()
                .map(|timestamp| timestamp.timestamp())
        })
        .flatten();
    let bearing = match row["orientation"].as_str().unwrap_or_default() {
        "N" => Some(0.0),
        "NE" => Some(45.0),
        "E" => Some(90.0),
        "SE" => Some(135.0),
        "S" => Some(180.0),
        "SW" => Some(225.0),
        "W" => Some(270.0),
        "NW" => Some(315.0),
        _ => None,
    };
    let interval = row["update_period_mean"]
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .unwrap_or(DRIVEBC_TTL);
    let camera = Camera {
        id: format!("{DRIVEBC_SLUG}-{id}"),
        name: name.to_owned(),
        provider: "DriveBC".to_owned(),
        country: "Canada".to_owned(),
        category: "traffic".to_owned(),
        lat,
        lon,
        page: format!("{DRIVEBC_ORIGIN}/cameras/{id}"),
        image,
        hls: String::new(),
        youtube: String::new(),
        credit: if ministry_image {
            DRIVEBC_CREDIT.to_owned()
        } else {
            "DriveBC · See the camera page for image credits".to_owned()
        },
        interval,
        captured,
        bearing,
    };
    camera.valid().then_some(camera)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        json!({
            "id": 837,
            "name": "Hwy 99 at 16 Avenue - S",
            "name_override": "",
            "dbc_mark": "DriveBC.ca",
            "credit": "",
            "location": {"type": "Point", "coordinates": [-122.768898, 49.030987]},
            "orientation": "S",
            "should_appear": true,
            "is_on": true,
            "marked_stale": false,
            "last_update_modified": "2026-12-20T12:23:40-07:00",
            "update_period_mean": 774,
            "links": {"imageDisplay": "/images/837.jpg?t=1797794641"}
        })
    }

    #[test]
    fn parses_drivebc_ministry_camera_and_deduplicates() {
        let row = fixture();
        let body = json!([row, row]).to_string();
        let cameras = parse(DRIVEBC_SLUG, &body);
        assert_eq!(cameras.len(), 1);
        let camera = &cameras[0];
        assert_eq!(camera.id, "drivebc-837");
        assert_eq!(camera.page, "https://www.drivebc.ca/cameras/837");
        assert_eq!(camera.image, "https://www.drivebc.ca/images/837.jpg");
        assert_eq!((camera.lat, camera.lon), (49.030987, -122.768898));
        assert_eq!(camera.bearing, Some(180.0));
        assert_eq!(camera.interval, 774);
        assert_eq!(camera.captured, Some(1797794620));
        assert_eq!(camera.credit, DRIVEBC_CREDIT);
    }

    #[test]
    fn uses_provider_page_for_unlicensed_stale_or_untrusted_images() {
        let mut shared = fixture();
        shared["credit"] = json!("Images provided by a partner");
        let mut stale = fixture();
        stale["marked_stale"] = json!(true);
        let mut untrusted = fixture();
        untrusted["links"]["imageDisplay"] = json!("https://www.drivebc.ca.example/images/837.jpg");
        for row in [shared, stale, untrusted] {
            let camera = drivebc_camera(&row).unwrap();
            assert_eq!(camera.page, "https://www.drivebc.ca/cameras/837");
            assert!(camera.image.is_empty());
            assert_eq!(camera.captured, None);
        }
    }

    #[test]
    fn rejects_hidden_or_malformed_records() {
        let mut hidden = fixture();
        hidden["should_appear"] = json!(false);
        let mut bad_coords = fixture();
        bad_coords["location"]["coordinates"] = json!([-122.0, 99.0]);
        let mut bad_id = fixture();
        bad_id["id"] = json!("837/../../elsewhere");
        assert!(parse(
            DRIVEBC_SLUG,
            &json!([hidden, bad_coords, bad_id]).to_string()
        )
        .is_empty());
        assert!(parse(DRIVEBC_SLUG, "invalid").is_empty());
        assert!(parse("nzta", &json!([fixture()]).to_string()).is_empty());
    }
}
