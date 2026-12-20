use crate::{cam_agencies, cam_extra, worldcam::Camera};
use futures_util::{stream, StreamExt};
use reqwest::{Client, Url};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Semaphore};

const PROVIDER_CONCURRENCY: usize = 4;
const PROVIDER_RETRY: Duration = Duration::from_secs(30);
const MAX_FEED_BYTES: usize = 16 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 1024 * 1024;
const MAX_IMAGES: usize = 32;
const IMAGE_TTL: Duration = Duration::from_secs(30);

type Parse = fn(&str, &str) -> Vec<Camera>;

struct Provider {
    slug: String,
    url: String,
    ttl: Duration,
    parse: Parse,
    next_attempt: Instant,
    refreshing: bool,
    cameras: Vec<Camera>,
}

struct Catalog {
    providers: Vec<Provider>,
    json: Option<Arc<[u8]>>,
}

struct Image {
    url: Url,
    expires: Instant,
    bytes: Arc<[u8]>,
}

pub(super) struct Cameras {
    catalog: Mutex<Catalog>,
    provider_slots: Semaphore,
    image_client: Client,
    image_slots: Semaphore,
    images: Mutex<HashMap<String, Image>>,
}

pub(super) fn cameras() -> Result<&'static Cameras, &'static str> {
    static CAMERAS: OnceLock<Result<Cameras, reqwest::Error>> = OnceLock::new();
    CAMERAS
        .get_or_init(Cameras::new)
        .as_ref()
        .map_err(|_| "Camera client unavailable")
}

impl Cameras {
    fn new() -> Result<Self, reqwest::Error> {
        let now = Instant::now();
        let providers = [
            (cam_agencies::sources(), cam_agencies::parse as Parse),
            (cam_extra::sources(), cam_extra::parse as Parse),
            (
                crate::cam_pacific::sources(),
                crate::cam_pacific::parse as Parse,
            ),
        ]
        .into_iter()
        .flat_map(|(sources, parse)| {
            sources.into_iter().map(move |(slug, url, ttl)| Provider {
                slug,
                url,
                ttl: Duration::from_secs(ttl.max(30)),
                parse,
                next_attempt: now,
                refreshing: false,
                cameras: Vec::new(),
            })
        })
        .collect();

        Ok(Self {
            catalog: Mutex::new(Catalog {
                providers,
                json: None,
            }),
            provider_slots: Semaphore::new(PROVIDER_CONCURRENCY),
            image_client: Client::builder()
                .user_agent("TERRA-MCTL-Relay/0.2")
                .https_only(true)
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(8))
                .build()?,
            image_slots: Semaphore::new(4),
            images: Mutex::new(HashMap::new()),
        })
    }

    pub(super) async fn list(&'static self, client: &Client) -> Arc<[u8]> {
        let mut catalog = self.catalog.lock().await;
        let now = Instant::now();
        let jobs: Vec<_> = catalog
            .providers
            .iter_mut()
            .enumerate()
            .filter(|(_, provider)| !provider.refreshing && provider.next_attempt <= now)
            .map(|(index, provider)| {
                provider.refreshing = true;
                (
                    index,
                    provider.slug.clone(),
                    provider.url.clone(),
                    provider.parse,
                )
            })
            .collect();

        if !jobs.is_empty() {
            let client = client.clone();
            tokio::spawn(async move {
                stream::iter(jobs)
                    .for_each_concurrent(PROVIDER_CONCURRENCY, |(index, slug, url, parse)| {
                        let client = &client;
                        async move {
                            let Ok(_slot) = self.provider_slots.acquire().await else {
                                return;
                            };
                            let mut request = client.get(&url).timeout(Duration::from_secs(25));
                            if Url::parse(&url).ok().and_then(|url| {
                                url.host_str().map(|host| host == "tie.digitraffic.fi")
                            }) == Some(true)
                            {
                                request =
                                    request.header("Digitraffic-User", "TERRA-MCTL-Relay/0.2");
                            }
                            let result = async {
                                let bytes =
                                    read_bounded(request.send().await.ok()?, MAX_FEED_BYTES)
                                        .await?;
                                tokio::task::spawn_blocking(move || {
                                    let body = String::from_utf8_lossy(&bytes);
                                    let mut cameras = parse(&slug, &body);
                                    cameras.retain(Camera::valid);
                                    (!cameras.is_empty()).then_some(cameras)
                                })
                                .await
                                .ok()
                                .flatten()
                            }
                            .await;
                            let mut catalog = self.catalog.lock().await;
                            let provider = &mut catalog.providers[index];
                            provider.refreshing = false;
                            let updated = result.is_some();
                            let ttl = if let Some(cameras) = result {
                                provider.cameras = cameras;
                                provider.ttl
                            } else {
                                eprintln!("[cameras] {} refresh failed, retaining last successful records", provider.slug);
                                PROVIDER_RETRY.min(provider.ttl)
                            };
                            provider.next_attempt = Instant::now() + ttl;
                            if updated {
                                catalog.json = None;
                            }
                        }
                    })
                    .await;
            });
        }

        if let Some(json) = &catalog.json {
            return Arc::clone(json);
        }
        let mut ids = HashSet::new();
        let cameras: Vec<_> = catalog
            .providers
            .iter()
            .flat_map(|provider| &provider.cameras)
            .filter(|camera| ids.insert(&camera.id))
            .collect();
        let json: Arc<[u8]> = serde_json::to_vec(&cameras)
            .unwrap_or_else(|_| b"[]".to_vec())
            .into();
        catalog.json = Some(Arc::clone(&json));
        json
    }

    pub(super) async fn image(&self, id: &str) -> Result<Arc<[u8]>, u16> {
        let url = {
            let catalog = self.catalog.lock().await;
            catalog
                .providers
                .iter()
                .flat_map(|provider| &provider.cameras)
                .find(|camera| camera.id == id)
                .and_then(|camera| snapshot_url(&camera.image))
                .ok_or(404_u16)?
        };
        {
            let images = self.images.lock().await;
            if let Some(image) = images
                .get(id)
                .filter(|image| image.url == url && image.expires > Instant::now())
            {
                return Ok(Arc::clone(&image.bytes));
            }
        }
        let _slot = self.image_slots.try_acquire().map_err(|_| 503_u16)?;
        let response = self
            .image_client
            .get(url.clone())
            .send()
            .await
            .map_err(|_| 502_u16)?;
        let bytes: Arc<[u8]> = read_bounded(response, MAX_IMAGE_BYTES)
            .await
            .filter(|bytes| bytes.starts_with(&[0xff, 0xd8, 0xff]))
            .ok_or(502_u16)?
            .into();

        let mut images = self.images.lock().await;
        let now = Instant::now();
        images.retain(|_, image| image.expires > now);
        if images.len() >= MAX_IMAGES && !images.contains_key(id) {
            if let Some(oldest) = images
                .iter()
                .min_by_key(|(_, image)| image.expires)
                .map(|(id, _)| id.clone())
            {
                images.remove(&oldest);
            }
        }
        images.insert(
            id.to_owned(),
            Image {
                url,
                expires: now + IMAGE_TTL,
                bytes: Arc::clone(&bytes),
            },
        );
        Ok(bytes)
    }
}

async fn read_bounded(mut response: reqwest::Response, limit: usize) -> Option<Vec<u8>> {
    if !response.status().is_success()
        || response.content_length().is_some_and(|n| n > limit as u64)
    {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > limit - body.len() {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}

fn snapshot_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let prefix = match url.host_str()? {
        "www.vegagerdin.is" => "/vgdata/vefmyndavelar/",
        "webcams.transport.nsw.gov.au" => "/livetraffic-webcams/cameras/",
        "www.trafikoa.eus" => "/static/files/tr/camaras/",
        "www.bilbao.eus" => "/camarastrafico/",
        "www.vitoria-gasteiz.org"
            if url.path() == "/c11-01w/cameras" && url.query()?.starts_with("action=get&id=") =>
        {
            return Some(url)
        }
        "cctv.austinmobility.io" => "/image/",
        "atmsqf.iowadot.gov" => *[
            "/SNAPSHOTS/PUBLIC/",
            "/snapshots/public/",
            "/snapshots/Public/",
        ]
        .iter()
        .find(|p| url.path().starts_with(**p))?,
        "images.geonet.org.nz" => "/volcano/cameras/latest/",
        "www.drivebc.ca" => "/images/",
        "images.data.gov.sg" => "/api/traffic-images/",
        _ => return None,
    };
    (url.path().starts_with(prefix)
        && (url.path().ends_with(".jpg") || url.path().ends_with(".jpeg")))
    .then_some(url)
}

pub(super) fn image_id(query: &str) -> Option<String> {
    let mut url = Url::parse("https://localhost/").ok()?;
    url.set_query(Some(query));
    let mut pairs = url.query_pairs();
    let (key, value) = pairs.next()?;
    (key == "id" && !value.is_empty() && value.len() <= 512 && pairs.next().is_none())
        .then(|| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_require_an_exact_trusted_https_host() {
        assert!(
            snapshot_url("https://images.geonet.org.nz/volcano/cameras/latest/camera.jpg")
                .is_some()
        );
        assert!(snapshot_url(
            "https://images.data.gov.sg/api/traffic-images/camera.jpg?timestamp=1"
        )
        .is_some());
        for url in [
            "http://images.geonet.org.nz/volcano/cameras/latest/camera.jpg",
            "https://images.geonet.org.nz.evil.example/volcano/cameras/latest/camera.jpg",
            "https://images.geonet.org.nz@127.0.0.1/volcano/cameras/latest/camera.jpg",
            "https://user@images.geonet.org.nz/volcano/cameras/latest/camera.jpg",
            "https://images.geonet.org.nz:8443/volcano/cameras/latest/camera.jpg",
            "https://images.geonet.org.nz/volcano/cameras/latest/video.mp4",
            "https://images.geonet.org.nz/other/camera.jpg",
        ] {
            assert!(snapshot_url(url).is_none(), "{url}");
        }
    }

    #[test]
    fn image_route_accepts_only_one_encoded_id() {
        assert_eq!(
            image_id("id=geonet%3Awhakaari%2B1").as_deref(),
            Some("geonet:whakaari+1")
        );
        assert!(image_id("url=https://static.geonet.org.nz/").is_none());
        assert!(image_id("id=a&id=b").is_none());
    }
}
