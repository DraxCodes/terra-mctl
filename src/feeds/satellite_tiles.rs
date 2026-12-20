//! Non-blocking Multi-Zoom Satellite Imagery Tile Streamer & Local Disk Cache (`rcache`).
//! Streams open, cacheable global satellite mosaics (NASA GIBS Blue Marble `z0..z4` +
//! EOX Sentinel-2 Cloudless 2025 `z5..z14` + regional open USGS NAIP / IGN / Swisstopo `z15..z16`,
//! or optional client-direct Esri World Imagery at `z14..z16` without disk persistence) into
//! a 192-layer GPU `Texture2DArray` with an O(1) 512-slot hash table (8 KiB uniform).

use std::collections::{HashMap, HashSet, VecDeque};

use bytemuck::{Pod, Zeroable};

use crate::feeds::vector_tiles::{lon_lat_to_tile_f, viewport_tile_bounds};
use crate::geodesy::dead_reckon;

pub const SAT_TILE_PX: u32 = 256;
pub const SAT_ATLAS_LAYERS: usize = 192;
pub const SAT_HASH_SIZE: usize = 512;
pub const SAT_MAX_UPLOADS_PER_FRAME: usize = 6;
#[cfg(not(target_arch = "wasm32"))]
const MAX_CLIENT_RCACHE_BYTES: u64 = 1024 * 1024 * 1024; // 1.0 GiB bounded local LRU disk cache

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SatTileKey {
    pub z: u32,
    pub x: u32,
    pub y: u32,
}

pub struct DecodedSatTile {
    pub key: SatTileKey,
    pub rgba: Vec<u8>, // Always SAT_TILE_PX * SAT_TILE_PX * 4 (256x256 RGBA8)
    pub attribution: &'static str,
}

/// GPU uniform block bound at `@group(1) @binding(0)` of `earth.wgsl` (8,208 bytes — WebGL2/DX12/Metal safe!).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SatTileUniforms {
    /// `[sat_blend (0..1), max_zoom_loaded, is_hybrid (0/1), is_flight_view (0/1)]`
    pub params: [f32; 4],
    /// Open-addressing hash table: `[x, y, z, layer_plus_1]` (`layer_plus_1 == 0` -> empty).
    pub table: [[u32; 4]; SAT_HASH_SIZE],
}

impl Default for SatTileUniforms {
    fn default() -> Self {
        Self::zeroed()
    }
}

#[inline]
pub fn sat_tile_hash(z: u32, x: u32, y: u32) -> usize {
    let h = z
        .wrapping_mul(73_856_093)
        ^ x.wrapping_mul(19_349_663)
        ^ y.wrapping_mul(83_492_791);
    (h as usize) & (SAT_HASH_SIZE - 1)
}

#[derive(Debug, Clone)]
struct AtlasSlot {
    key: Option<SatTileKey>,
    pinned: bool,
    last_used: u64,
}

/// Manages GPU `Texture2DArray` slot allocation (16 pinned `z=2` Blue Marble slots + 176 LRU slots)
/// and builds the compact 512-entry O(1) GPU lookup table.
pub struct SatAtlasAllocator {
    slots: Vec<AtlasSlot>,
    key_to_layer: HashMap<SatTileKey, usize>,
    tick: u64,
    pub max_zoom_loaded: u32,
    pub table_dirty: bool,
}

impl Default for SatAtlasAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl SatAtlasAllocator {
    pub fn new() -> Self {
        Self {
            slots: (0..SAT_ATLAS_LAYERS)
                .map(|_| AtlasSlot {
                    key: None,
                    pinned: false,
                    last_used: 0,
                })
                .collect(),
            key_to_layer: HashMap::with_capacity(SAT_ATLAS_LAYERS),
            tick: 1,
            max_zoom_loaded: 0,
            table_dirty: true,
        }
    }

    pub fn contains(&self, key: SatTileKey) -> bool {
        self.key_to_layer.contains_key(&key)
    }

    pub fn touch(&mut self, key: SatTileKey) {
        self.tick = self.tick.wrapping_add(1);
        if let Some(&layer) = self.key_to_layer.get(&key) {
            self.slots[layer].last_used = self.tick;
        }
    }

    /// Allocate or reuse a GPU `Texture2DArray` layer for `key`.
    /// `z == 2` global Blue Marble tiles are pinned in slots `0..16` so global coverage never evicts!
    /// Returns `(layer_index, evicted_key_if_any)`.
    pub fn insert(&mut self, key: SatTileKey) -> (usize, Option<SatTileKey>) {
        self.tick = self.tick.wrapping_add(1);
        if let Some(&existing) = self.key_to_layer.get(&key) {
            self.slots[existing].last_used = self.tick;
            return (existing, None);
        }

        let pinned = key.z <= 2;
        let search_range = if pinned {
            0..16
        } else {
            16..SAT_ATLAS_LAYERS
        };

        // Pick first empty slot, otherwise LRU unpinned slot
        let mut chosen = search_range.start;
        let mut oldest = u64::MAX;
        for idx in search_range {
            if self.slots[idx].key.is_none() {
                chosen = idx;
                break;
            }
            if !self.slots[idx].pinned && self.slots[idx].last_used < oldest {
                oldest = self.slots[idx].last_used;
                chosen = idx;
            }
        }

        let evicted = self.slots[chosen].key.take();
        if let Some(old_key) = evicted {
            self.key_to_layer.remove(&old_key);
        }
        self.slots[chosen] = AtlasSlot {
            key: Some(key),
            pinned,
            last_used: self.tick,
        };
        self.key_to_layer.insert(key, chosen);
        self.max_zoom_loaded = self
            .slots
            .iter()
            .filter_map(|s| s.key.map(|k| k.z))
            .max()
            .unwrap_or(0);
        self.table_dirty = true;
        (chosen, evicted)
    }

    pub fn loaded_count(&self) -> usize {
        self.key_to_layer.len()
    }

    /// Build the 512-entry open-addressing hash table for `earth.wgsl`.
    pub fn build_uniforms(
        &self,
        sat_blend: f32,
        is_hybrid: bool,
        is_flight_view: bool,
    ) -> SatTileUniforms {
        let mut u = SatTileUniforms {
            params: [
                sat_blend,
                self.max_zoom_loaded as f32,
                if is_hybrid { 1.0 } else { 0.0 },
                if is_flight_view { 1.0 } else { 0.0 },
            ],
            table: [[0; 4]; SAT_HASH_SIZE],
        };
        for (layer, slot) in self.slots.iter().enumerate() {
            let Some(k) = slot.key else { continue };
            let start = sat_tile_hash(k.z, k.x, k.y);
            for probe in 0..SAT_HASH_SIZE {
                let idx = (start + probe) & (SAT_HASH_SIZE - 1);
                if u.table[idx][3] == 0 {
                    u.table[idx] = [k.x, k.y, k.z, (layer as u32) + 1];
                    break;
                }
            }
        }
        u
    }
}

/// Shared non-blocking satellite tile queue held in `TelemetryState`.
#[derive(Default)]
pub struct SatelliteTileQueue {
    pub inflight: HashSet<SatTileKey>,
    pub resident: HashSet<SatTileKey>,
    pub failed: HashSet<SatTileKey>,
    pub ready_uploads: VecDeque<DecodedSatTile>,
    pub active_attribution: String,
    pub last_plan_key: Option<(u32, i32, i32, bool)>,
    pub disk_swept_once: bool,
}

/// Select the ideal satellite tile zoom level for orbital/regional viewing altitude.
pub fn select_sat_zoom(alt_km: f64, allow_highres: bool) -> u32 {
    let max_z = if allow_highres { 16 } else { 14 };
    if alt_km > 6_000.0 {
        2
    } else if alt_km > 2_500.0 {
        4
    } else if alt_km > 900.0 {
        6
    } else if alt_km > 320.0 {
        8
    } else if alt_km > 110.0 {
        10
    } else if alt_km > 35.0 {
        11
    } else if alt_km > 12.0 {
        12
    } else if alt_km > 4.0 {
        13.min(max_z)
    } else if alt_km > 1.8 {
        14.min(max_z)
    } else {
        15.min(max_z)
    }
}

/// Plan prioritized satellite tiles for either Orbital/2D mode OR forward-looking Cockpit/Chase view.
/// Always includes the 16 global `z=2` NASA Blue Marble tiles first so zero green voids ever appear!
pub fn plan_satellite_tiles(
    lat_deg: f64,
    lon_deg: f64,
    alt_km: f64,
    aspect: f64,
    flight_heading_deg: Option<f64>,
    allow_highres: bool,
) -> Vec<SatTileKey> {
    let mut out = Vec::with_capacity(96);
    let mut seen = HashSet::with_capacity(128);
    let mut push_tile = |z: u32, x: i64, y: i64| {
        let n = 1i64 << z;
        if y < 0 || y >= n {
            return;
        }
        let wx = x.rem_euclid(n) as u32;
        let k = SatTileKey {
            z,
            x: wx,
            y: y as u32,
        };
        if seen.insert(k) {
            out.push(k);
        }
    };

    // 1. Always pin global z=2 NASA Blue Marble (16 tiles -> instant 100% planetary & horizon cover!)
    for y in 0..4 {
        for x in 0..4 {
            push_tile(2, x, y);
        }
    }

    let push_ring = |lat: f64, lon: f64, z: u32, rx: i64, ry: i64, push: &mut dyn FnMut(u32, i64, i64)| {
        let (fx, fy) = lon_lat_to_tile_f(lat, lon, z);
        let cx = fx.floor() as i64;
        let cy = fy.floor() as i64;
        // Center-out spiral order so tiles directly under gaze load first
        let mut ring: Vec<(i64, i64, i64)> = Vec::new();
        for dy in -ry..=ry {
            for dx in -rx..=rx {
                ring.push((dx * dx + dy * dy, cx + dx, cy + dy));
            }
        }
        ring.sort_by_key(|t| t.0);
        for (_, tx, ty) in ring {
            push(z, tx, ty);
        }
    };

    if let Some(hdg_deg) = flight_heading_deg {
        // Forward-looking 3-tier cockpit/chase cone:
        // Tier A (near nose + belly): high detail
        // Tier B (mid-distance ~25-45 km ahead): medium detail
        // Tier C (far horizon ~90-140 km ahead): broad regional detail
        let alt_m = (alt_km * 1000.0).max(50.0);
        let z_near: u32 = if alt_m < 1_800.0 {
            if allow_highres { 14 } else { 13 }
        } else if alt_m < 5_000.0 {
            12
        } else {
            11
        };
        let z_mid = (z_near.saturating_sub(2)).clamp(8, 10);
        let z_far = 7u32;

        let (near_lat, near_lon) = dead_reckon(lat_deg, lon_deg, 1_000.0, hdg_deg, 4.0); // +4 km ahead
        let (mid_lat, mid_lon) = dead_reckon(lat_deg, lon_deg, 1_000.0, hdg_deg, 32.0); // +32 km ahead
        let (far_lat, far_lon) = dead_reckon(lat_deg, lon_deg, 1_000.0, hdg_deg, 110.0); // +110 km ahead

        // Coarse backdrop first, then mid, then crisp near-field
        push_ring(far_lat, far_lon, z_far, 2, 2, &mut push_tile);
        push_ring(mid_lat, mid_lon, z_mid, 2, 2, &mut push_tile);
        push_ring(near_lat, near_lon, z_near, 2, 2, &mut push_tile);
        push_ring(lat_deg, lon_deg, z_near, 1, 1, &mut push_tile);
        return out;
    }

    // Standard Orbital / 2D Map viewport planning
    let z_hi = select_sat_zoom(alt_km, allow_highres);
    if z_hi > 2 {
        // Coarse parent ring for zero-flash transitions
        if z_hi >= 6 {
            let z_parent = (z_hi - 2).max(4);
            push_ring(lat_deg, lon_deg, z_parent, 2, 2, &mut push_tile);
        }
        let (_, tx0, tx1, ty0, ty1, cx, cy) =
            viewport_tile_bounds(lat_deg, lon_deg, alt_km.max(1.0), aspect, 1.15);
        // Clamp tile bounds around center if zoom differs from vector zoom
        let (fx, fy) = lon_lat_to_tile_f(lat_deg, lon_deg, z_hi);
        let tcx = fx.floor() as i64;
        let tcy = fy.floor() as i64;
        let span_x = ((tx1 - tx0) / 2).clamp(2, 4);
        let span_y = ((ty1 - ty0) / 2).clamp(2, 3);
        let _ = (cx, cy);
        push_ring(lat_deg, lon_deg, z_hi, span_x, span_y, &mut push_tile);
        let _ = (tcx, tcy);
    }

    out
}

/// Resolve tile URL, cacheability, cache prefix, and attribution for a satellite tile.
/// Open sources (NASA GIBS, EOX Sentinel-2, USGS NAIP, IGN, Swisstopo) route through `terra-relay`
/// NVMe cache when configured and cache locally in `rcache\`. Esri opt-in is strictly client-direct
/// with zero disk persistence.
pub fn resolve_sat_tile_source(
    key: SatTileKey,
    relay_url: Option<&str>,
    esri_opt_in: bool,
) -> (String, bool, &'static str, &'static str) {
    let SatTileKey { z, x, y } = key;

    // Optional client-direct high-res Esri World Imagery at z13..z16 (NEVER server/disk cached!)
    if esri_opt_in && z >= 13 {
        return (
            format!(
                "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}"
            ),
            false,
            "esri",
            "Esri, Maxar, Earthstar Geographics",
        );
    }

    if let Some(rbase) = relay_url {
        let base = rbase.trim_end_matches('/');
        let attr = if z <= 4 {
            "NASA GIBS Blue Marble"
        } else if z <= 13 {
            "EOxCloudless 2025 (Sentinel-2)"
        } else {
            "EOxCloudless / USGS / IGN / swisstopo"
        };
        return (
            format!("{base}/api/sat/auto/{z}/{x}/{y}"),
            true,
            "auto",
            attr,
        );
    }

    // Direct client open-source routing (100% open & cacheable!)
    if z <= 4 {
        return (
            format!(
                "https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/BlueMarble_NextGeneration/default/GoogleMapsCompatible_Level8/{z}/{y}/{x}.jpeg"
            ),
            true,
            "gibs",
            "NASA GIBS Blue Marble",
        );
    }

    let n = (1u32 << z) as f64;
    let lon_deg = ((x as f64 + 0.5) / n) * 360.0 - 180.0;
    let lat_rad = (std::f64::consts::PI * (1.0 - 2.0 * (y as f64 + 0.5) / n))
        .sinh()
        .atan();
    let lat_deg = lat_rad.to_degrees();

    if z >= 14 && (24.0..=50.0).contains(&lat_deg) && (-125.5..=-66.5).contains(&lon_deg) {
        return (
            format!(
                "https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer/tile/{z}/{y}/{x}"
            ),
            true,
            "usgs",
            "USGS National Map / NAIP",
        );
    }
    if z >= 14 && (45.8..=47.85).contains(&lat_deg) && (5.95..=10.55).contains(&lon_deg) {
        return (
            format!(
                "https://wmts.geo.admin.ch/1.0.0/ch.swisstopo.swissimage/default/current/3857/{z}/{x}/{y}.jpeg"
            ),
            true,
            "swisstopo",
            "swisstopo SWISSIMAGE",
        );
    }

    (
        format!(
            "https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless-2025_3857/default/g/{z}/{y}/{x}.jpg"
        ),
        true,
        "s2",
        "EOxCloudless 2025 (Sentinel-2)",
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn rcache_dir() -> std::path::PathBuf {
    let base = crate::config::app_cache_dir()
        .unwrap_or_else(|| std::env::temp_dir().join("terra-mctl"));
    let dir = base.join("rcache");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[cfg(not(target_arch = "wasm32"))]
pub fn sweep_client_rcache_budget() {
    let dir = rcache_dir();
    let mut files: Vec<(std::path::PathBuf, u64, std::time::SystemTime)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for ent in rd.flatten() {
            if let Ok(meta) = ent.metadata() {
                if meta.is_file() {
                    files.push((
                        ent.path(),
                        meta.len(),
                        meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                    ));
                }
            }
        }
    }
    let mut total: u64 = files.iter().map(|(_, sz, _)| *sz).sum();
    if total > MAX_CLIENT_RCACHE_BYTES {
        let target = (MAX_CLIENT_RCACHE_BYTES * 85) / 100;
        files.sort_by_key(|(_, _, mt)| *mt);
        for (p, sz, _) in files {
            if total <= target {
                break;
            }
            if std::fs::remove_file(&p).is_ok() {
                total = total.saturating_sub(sz);
            }
        }
    }
}

/// Decode JPEG/PNG bytes into a uniform `256×256` RGBA8 buffer on a worker thread.
pub fn decode_sat_tile_rgba(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = if img.width() == SAT_TILE_PX && img.height() == SAT_TILE_PX {
        img.to_rgba8()
    } else {
        img.resize_exact(
            SAT_TILE_PX,
            SAT_TILE_PX,
            image::imageops::FilterType::Triangle,
        )
        .to_rgba8()
    };
    Some(rgba.into_raw())
}

/// Non-blocking viewport + cockpit forward-cone satellite tile request trigger.
#[allow(clippy::too_many_arguments)]
pub fn request_satellite_tiles(
    state: crate::feeds::SharedTelemetry,
    lat_deg: f64,
    lon_deg: f64,
    alt_km: f64,
    aspect: f64,
    flight_heading_deg: Option<f64>,
    relay_url: Option<String>,
    esri_opt_in: bool,
) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let planned = plan_satellite_tiles(
            lat_deg,
            lon_deg,
            alt_km,
            aspect,
            flight_heading_deg,
            esri_opt_in,
        );
        let to_fetch: Vec<SatTileKey> = {
            let Ok(mut g) = state.lock() else { return };
            if !g.sat_tiles.disk_swept_once {
                g.sat_tiles.disk_swept_once = true;
                crate::feeds::shared_bg_runtime().spawn_blocking(sweep_client_rcache_budget);
            }
            let inflight_now = g.sat_tiles.inflight.len();
            if inflight_now >= 12 {
                return;
            }
            let budget = (12 - inflight_now).min(8);
            let mut batch = Vec::with_capacity(budget);
            for k in planned {
                if batch.len() >= budget {
                    break;
                }
                if g.sat_tiles.resident.contains(&k)
                    || g.sat_tiles.inflight.contains(&k)
                    || g.sat_tiles.failed.contains(&k)
                {
                    continue;
                }
                g.sat_tiles.inflight.insert(k);
                batch.push(k);
            }
            batch
        };

        if to_fetch.is_empty() {
            return;
        }

        for key in to_fetch {
            let st = state.clone();
            let r_url = relay_url.clone();
            crate::feeds::shared_bg_runtime().spawn(async move {
                let (url, cacheable, prefix, attr) =
                    resolve_sat_tile_source(key, r_url.as_deref(), esri_opt_in);
                let disk_path =
                    rcache_dir().join(format!("{prefix}_{}_{}_{}.jpg", key.z, key.x, key.y));

                // 1. Instant local NVMe/SSD rcache hit (zero network latency!)
                let mut raw_bytes: Option<Vec<u8>> = if cacheable {
                    std::fs::read(&disk_path).ok().filter(|b| b.len() > 200)
                } else {
                    None
                };

                // 2. Network fetch on cache miss
                if raw_bytes.is_none() {
                    let client = crate::feeds::shared_http_client();
                    if let Ok(resp) = client
                        .get(&url)
                        .timeout(std::time::Duration::from_secs(9))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(b) = resp.bytes().await {
                                if b.len() > 200 {
                                    let vec = b.to_vec();
                                    if cacheable {
                                        let _ = std::fs::write(&disk_path, &vec);
                                    }
                                    raw_bytes = Some(vec);
                                }
                            }
                        }
                    }
                }

                // 3. Decode JPEG/PNG strictly off the render thread
                let decoded = match raw_bytes {
                    Some(bytes) => tokio::task::spawn_blocking(move || decode_sat_tile_rgba(&bytes))
                        .await
                        .ok()
                        .flatten(),
                    None => None,
                };

                if let Ok(mut g) = st.lock() {
                    g.sat_tiles.inflight.remove(&key);
                    if let Some(rgba) = decoded {
                        g.sat_tiles.resident.insert(key);
                        g.sat_tiles.active_attribution = attr.to_string();
                        g.sat_tiles.ready_uploads.push_back(DecodedSatTile {
                            key,
                            rgba,
                            attribution: attr,
                        });
                    } else {
                        g.sat_tiles.failed.insert(key);
                    }
                }
            });
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = (state, lat_deg, lon_deg, alt_km, aspect, flight_heading_deg, relay_url, esri_opt_in);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sat_atlas_pins_global_z2_and_builds_o1_hash_table() {
        let mut alloc = SatAtlasAllocator::new();
        for y in 0..4 {
            for x in 0..4 {
                let (layer, _) = alloc.insert(SatTileKey { z: 2, x, y });
                assert!(layer < 16, "z=2 must stay pinned in 0..16");
            }
        }
        // Insert 200 high-zoom tiles — z=2 tiles must NEVER be evicted!
        for i in 0..200u32 {
            let (layer, _) = alloc.insert(SatTileKey { z: 12, x: i, y: 100 });
            assert!(layer >= 16);
        }
        for y in 0..4 {
            for x in 0..4 {
                assert!(alloc.contains(SatTileKey { z: 2, x, y }));
            }
        }
        let u = alloc.build_uniforms(1.0, true, false);
        assert_eq!(u.params[0], 1.0);
        assert_eq!(u.params[2], 1.0);
        // Verify O(1) hash probe locates pinned tile (2, 1, 2)
        let start = sat_tile_hash(2, 1, 2);
        let mut found = false;
        for probe in 0..SAT_HASH_SIZE {
            let entry = u.table[(start + probe) & (SAT_HASH_SIZE - 1)];
            if entry[3] == 0 {
                break;
            }
            if entry[0] == 1 && entry[1] == 2 && entry[2] == 2 {
                found = true;
                break;
            }
        }
        assert!(found, "hash table must resolve pinned z=2 tile");
    }

    #[test]
    fn cockpit_plan_includes_global_z2_and_forward_horizon_tiers() {
        let tiles = plan_satellite_tiles(53.35, -2.27, 3.0, 16.0 / 9.0, Some(90.0), false);
        assert!(tiles.iter().any(|t| t.z == 2));
        assert!(tiles.iter().any(|t| t.z == 7));
        assert!(tiles.iter().any(|t| t.z >= 11));
        assert!(tiles.len() <= 140);
        // Verify exact non-swapped Web Mercator coordinates for Manchester (53.35°N, -2.27°E):
        // At z=12: x = floor((-2.27+180)/360 * 4096) = 2022, y = 1326
        assert!(
            tiles.iter().any(|t| t.z == 12 && (t.x as i64 - 2022).abs() <= 2 && (t.y as i64 - 1326).abs() <= 2),
            "Manchester z=12 tile must be centered around (2022, 1326), not swapped lat/lon!"
        );
    }

    #[test]
    fn decode_sat_tile_rgba_supports_jpeg_payloads() {
        let mut buf = Vec::new();
        let img = image::RgbImage::from_pixel(16, 16, image::Rgb([40, 110, 65]));
        let mut cursor = std::io::Cursor::new(&mut buf);
        img.write_to(&mut cursor, image::ImageFormat::Jpeg)
            .expect("encode test jpeg");
        let rgba = decode_sat_tile_rgba(&buf).expect("decode jpeg satellite tile");
        assert_eq!(rgba.len(), (SAT_TILE_PX * SAT_TILE_PX * 4) as usize);
        assert_eq!(rgba[3], 255);
    }
}
