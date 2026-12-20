use crate::worldcam::Camera;
use serde_json::Value;
use std::time::Duration;

fn parse(value: &Value, provider: &str, country: &str, host: &str) -> Vec<Camera> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let id = v.get("Id")?.as_i64()?;
            let lat = v.get("Latitude")?.as_f64()?;
            let lon = v.get("Longitude")?.as_f64()?;
            let page = v
                .get("Views")?
                .as_array()?
                .iter()
                .filter_map(|x| x.get("Url")?.as_str())
                .find(|url| {
                    url.starts_with(&format!("https://{host}/map/Cctv/"))
                        && !url.contains(char::is_whitespace)
                })?;
            let name = v
                .get("Location")
                .filter(|l| l.as_str().is_some_and(|s| !s.is_empty()))
                .or_else(|| v.get("Roadway"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("Traffic camera");
            let camera = Camera {
                id: format!("{provider}-{id}"),
                name: name.to_owned(),
                provider: provider.to_owned(),
                country: country.to_owned(),
                category: "traffic".into(),
                lat,
                lon,
                page: page.to_owned(),
                credit: provider.to_owned(),
                interval: 1800,
                ..Default::default()
            };
            camera.valid().then_some(camera)
        })
        .collect()
}

pub async fn load(client: &reqwest::Client) -> Vec<Camera> {
    let mut result = Vec::new();
    for (env, host, provider, country) in [
        ("TERRA_511GA_KEY", "511ga.org", "511ga", "United States"),
        (
            "TERRA_511_ALBERTA_KEY",
            "511.alberta.ca",
            "511alberta",
            "Canada",
        ),
    ] {
        let Ok(key) = std::env::var(env) else {
            continue;
        };
        if key.is_empty() {
            continue;
        }
        let response = client
            .get(format!("https://{host}/api/v2/get/cameras"))
            .query(&[("key", key.as_str()), ("format", "json")])
            .timeout(Duration::from_secs(15))
            .send()
            .await;
        let Ok(mut response) = response else { continue };
        if !response.status().is_success() || response.url().host_str() != Some(host) {
            continue;
        }
        let mut body = Vec::new();
        let mut valid = true;
        while let Ok(Some(chunk)) = response.chunk().await {
            if body.len() + chunk.len() > 8 * 1024 * 1024 {
                valid = false;
                break;
            }
            body.extend_from_slice(&chunk);
        }
        if valid {
            if let Ok(json) = serde_json::from_slice::<Value>(&body) {
                result.extend(parse(&json, provider, country, host));
            }
        }
    }
    result
}

// Windy requires a user-initiated local search. Do not redispatch via the relay,
// persist tokenized URLs or attempt to inventory its worldwide collection.
pub async fn windy(
    client: &reqwest::Client,
    key: String,
    focus: (f64, f64),
) -> Option<Vec<Camera>> {
    let mut response = client
        .get("https://api.windy.com/webcams/api/v3/webcams")
        .header("x-windy-api-key", key)
        .query(&[
            ("nearby", format!("{:.4},{:.4},100", focus.0, focus.1)),
            ("limit", "30".into()),
            ("include", "location,images,urls".into()),
        ])
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > 1024 * 1024 {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    let json: Value = serde_json::from_slice(&body).ok()?;
    Some(
        json.get("webcams")?
            .as_array()?
            .iter()
            .filter_map(windy_camera)
            .collect(),
    )
}

fn windy_camera(v: &Value) -> Option<Camera> {
    let id = v.get("webcamId")?.as_u64()?;
    let loc = v.get("location")?;
    let url = v.pointer("/urls/detail")?.as_str()?;
    if !url.starts_with("https://www.windy.com/") && !url.starts_with("https://windy.com/") {
        return None;
    }
    let image = ["preview", "thumbnail", "icon"]
        .iter()
        .find_map(|size| v.pointer(&format!("/images/current/{size}"))?.as_str())
        .filter(|s| s.starts_with("https://images-webcams.windy.com/"))
        .unwrap_or_default();
    let cam = Camera {
        id: format!("windy-{id}"),
        name: v.get("title")?.as_str()?.into(),
        lat: loc.get("latitude")?.as_f64()?,
        lon: loc.get("longitude")?.as_f64()?,
        country: loc.get("country")?.as_str()?.into(),
        category: "weather".into(),
        page: url.into(),
        image: image.into(),
        interval: 600,
        provider: "Windy".into(),
        credit: "Webcams provided by Windy.com".into(),
        captured: v
            .get("lastUpdatedOn")
            .and_then(Value::as_str)
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|t| t.timestamp()),
        ..Default::default()
    };
    cam.valid().then_some(cam)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windy_uses_only_supplied_media() {
        let v = serde_json::json!({"webcamId":42,"title":"Summit","location":{"country":"Italy","latitude":45.0,"longitude":12.1},"urls":{"detail":"https://www.windy.com/webcams/42"},"images":{"current":{"thumbnail":"https://images-webcams.windy.com/example.jpg"}}});
        let camera = windy_camera(&v).unwrap();
        assert_eq!(camera.id, "windy-42");
        assert!(camera.image.ends_with("example.jpg"));
    }
    #[test]
    fn documented_camera_view() {
        let value = serde_json::json!([{ "Id": 186, "Roadway": "I-85", "Latitude": 33.7, "Longitude": -84.4, "Views": [{"Url": "https://511ga.org/map/Cctv/186"}] }]);
        let cameras = parse(&value, "511ga", "United States", "511ga.org");
        assert_eq!(cameras.len(), 1);
        assert_eq!(cameras[0].id, "511ga-186");
        assert!(parse(&value, "511alberta", "Canada", "511.alberta.ca").is_empty());
    }
}
