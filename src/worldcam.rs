//! Camera interchange format shared by the standalone relay and all clients.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub country: String,
    pub category: String,
    pub lat: f64,
    pub lon: f64,
    pub page: String,
    pub image: String,
    pub hls: String,
    pub youtube: String,
    pub credit: String,
    pub interval: u32,
    pub captured: Option<i64>,
    pub bearing: Option<f64>,
}

impl Camera {
    pub fn valid(&self) -> bool {
        !self.id.trim().is_empty()
            && !self.name.trim().is_empty()
            && !self.provider.trim().is_empty()
            && (-90.0..=90.0).contains(&self.lat)
            && (-180.0..=180.0).contains(&self.lon)
            && [&self.page, &self.image, &self.hls].iter().all(|s| {
                s.is_empty() || (s.starts_with("https://") && !s.contains(char::is_whitespace))
            })
            && (self.youtube.is_empty()
                || (self.youtube.len() == 11
                    && self
                        .youtube
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))))
            && ![&self.page, &self.image, &self.hls, &self.youtube]
                .iter()
                .all(|s| s.is_empty())
    }
}
