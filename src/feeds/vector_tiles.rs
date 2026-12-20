//! Native Pure-Rust Mapbox Vector Tile (MVT v2 `.pbf`) & PMTiles v3 Decoder for TERRA-MCTL.
//! Decodes OpenMapTiles / Protomaps vector geometry directly on background worker threads into
//! GPU-ready triangulated polygons (water, parks, aeroway aprons, architectural building footprints),
//! classified road/runway/rail polylines, and native vector typography labels (highway shields,
//! street names, neighborhoods, airports) — zero raster PNGs, zero 5x5 cutout seams, infinite sharpness!

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::io::Read;
use std::sync::Arc;

use crate::geodesy::{geodetic_to_flat_vec2, geodetic_to_world_vec3, WGS84_A_KM};

/// Default bounded on-disk vector tile cache budget (512 MiB ≈ 25,000–40,000 gzipped `.pbf` tiles).
/// Keeps revisited metros, countries & flight corridors instant (<1 ms) without ever hoarding 130 GB!
pub const DEFAULT_DISK_VCACHE_MAX_BYTES: u64 = 512 * 1024 * 1024;
/// Hysteresis trim target when the disk cache exceeds `DEFAULT_DISK_VCACHE_MAX_BYTES`.
pub const DEFAULT_DISK_VCACHE_TRIM_BYTES: u64 = 420 * 1024 * 1024;
/// Default decoded RAM LRU cache capacity (640 tiles ≈ 50–85 MiB RAM).
/// Keeps visible tiles + 1-ring pan preload + parent/child zoom layers hot for 0 ms pan/zoom!
pub const DEFAULT_RAM_VTILE_CAPACITY: usize = 640;
/// Maximum GPU vector polygon vertices, road segments & 3D building extrusion vertices composed into a single viewport scene.
pub const MAX_SCENE_POLY_VERTS: usize = 650_000;
pub const MAX_SCENE_ROAD_SEGS: usize = 450_000;
pub const MAX_SCENE_BUILDING_VERTS: usize = 480_000;
/// Base elevation datum (meters above WGS-84 ellipsoid) for 3D extruded buildings (flush with satellite 3,430m datum).
pub const BUILDING_BASE_ALT_M: f64 = 3_435.0;
/// Number of back-to-front segment draw-order buckets.
pub const SEG_BUCKET_COUNT: usize = 9;

#[inline]
pub fn seg_draw_bucket(kind: u32) -> usize {
    match kind {
        8 => 0, // BuildingOutline
        7 => 1, // Waterway
        3 => 2, // MinorStreet
        4 => 3, // Rail
        2 => 4, // Secondary
        6 => 5, // Taxiway
        1 => 6, // TrunkPrimary
        5 => 7, // Runway
        _ => 8, // Motorway
    }
}

/// Latitude-aware Web Mercator zoom selector (`z = 6..=14`).
/// Targets ~3.5–4.8 tiles vertically (~6–9 tiles horizontally on 16:9), guaranteeing full edge-to-edge
/// viewport coverage (~24–64 tiles) at EVERY altitude from 0.8 km street level to 1,400 km regional view
/// and EVERY latitude from the equator to Scandinavia without rectangular center patches!
pub fn select_vector_zoom_for_lat(alt_km: f64, lat_deg: f64) -> u32 {
    let cos_lat = lat_deg.to_radians().cos().abs().max(0.18);
    // 42° vertical FOV -> ground height ≈ 0.768 * alt_km.
    // Targeting tile_km ≈ 0.215 * alt_km places ~3.6 tiles vertically and ~6.4 tiles horizontally at 16:9.
    let desired_tile_km = (alt_km.max(0.5) * 0.215).max(0.25);
    let z_f = (40_075.0167 * cos_lat / desired_tile_km).log2();
    (z_f.round() as i32).clamp(6, 14) as u32
}

/// Backwards-compatible mid-latitude zoom selector helper.
pub fn select_vector_zoom(alt_km: f64) -> u32 {
    select_vector_zoom_for_lat(alt_km, 45.0)
}

pub fn lon_lat_to_tile_f(lat_deg: f64, lon_deg: f64, z: u32) -> (f64, f64) {
    let n = (1u64 << z) as f64;
    let lat_clamped = lat_deg.clamp(-85.0511, 85.0511);
    let lat_rad = lat_clamped.to_radians();
    let fx = ((lon_deg + 180.0) / 360.0) * n;
    let fy = (1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / PI) * 0.5 * n;
    (fx.clamp(0.0, n - 1e-6), fy.clamp(0.0, n - 1e-6))
}

pub fn tile_x_to_lon(x: f64, z: u32) -> f64 {
    let n = (1u64 << z) as f64;
    (x / n) * 360.0 - 180.0
}

pub fn tile_y_to_lat(y: f64, z: u32) -> f64 {
    let n = (1u64 << z) as f64;
    (PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees()
}

/// Exact spherical ground arc half-extent (km) seen from `alt_km` at half-angle `half_angle_rad`.
/// Accounts for Earth curvature at high altitudes (300–1,400 km) so outer viewport corners stay filled!
#[inline]
fn spherical_ground_half_km(alt_km: f64, half_angle_rad: f64) -> f64 {
    let r = WGS84_A_KM + alt_km.max(0.5);
    let sin_alpha = ((r / WGS84_A_KM) * half_angle_rad.sin()).min(0.992);
    let psi = (sin_alpha.asin() - half_angle_rad).max(0.0);
    let curved = WGS84_A_KM * psi;
    let flat = alt_km.max(0.5) * half_angle_rad.tan();
    curved.max(flat)
}

/// Computes the viewport bounding box in continuous tile coordinates `(z, tx0, tx1, ty0, ty1, cx, cy)`.
pub(crate) fn viewport_tile_bounds(
    lat_deg: f64,
    lon_deg: f64,
    alt_km: f64,
    aspect: f64,
    overscan: f64,
) -> (u32, i64, i64, i64, i64, f64, f64) {
    let z = select_vector_zoom_for_lat(alt_km, lat_deg);
    let n = (1u32 << z) as i64;
    let asp = aspect.clamp(0.75, 2.6);

    let half_fov_y = 21.0_f64.to_radians();
    let half_fov_x = (half_fov_y.tan() * asp).atan();
    let half_h_km = (spherical_ground_half_km(alt_km, half_fov_y) * overscan).max(1.0);
    let half_w_km = (spherical_ground_half_km(alt_km, half_fov_x) * overscan).max(1.4);

    let half_lat = (half_h_km / 111.0).clamp(0.008, 18.0);
    let cos_lat = lat_deg.to_radians().cos().abs().max(0.18);
    let half_lon = (half_w_km / (111.0 * cos_lat)).clamp(0.012, 42.0);

    let (_, fy0) = lon_lat_to_tile_f((lat_deg + half_lat).min(84.5), lon_deg, z);
    let (_, fy1) = lon_lat_to_tile_f((lat_deg - half_lat).max(-84.5), lon_deg, z);
    let (cx, cy) = lon_lat_to_tile_f(lat_deg, lon_deg, z);

    // Continuous X range allows seamless wrapping across the ±180° antimeridian!
    let half_tiles_x = (half_lon / 360.0) * (n as f64);
    let tx0 = (cx - half_tiles_x).floor() as i64;
    let tx1 = (cx + half_tiles_x).floor() as i64;
    let ty0 = (fy0.floor() as i64).clamp(0, n - 1);
    let ty1 = (fy1.floor() as i64).clamp(0, n - 1);
    (z, tx0, tx1, ty0, ty1, cx, cy)
}

/// Computes the seamless edge-to-edge set of visible `(z, tx, ty)` tiles covering the entire
/// viewport frustum (plus slight overscan) for either 3D Globe or 2D Flat projection.
pub fn visible_vector_tiles(
    lat_deg: f64,
    lon_deg: f64,
    alt_km: f64,
    aspect: f64,
) -> Vec<(u32, u32, u32)> {
    let (z, tx0, tx1, ty0, ty1, cx, cy) = viewport_tile_bounds(lat_deg, lon_deg, alt_km, aspect, 1.24);
    let n = (1u32 << z) as i64;
    let asp = aspect.clamp(0.75, 2.6);

    let mut ranked: Vec<((u32, u32, u32), f64)> = Vec::new();
    let mut seen: HashSet<(u32, u32, u32)> = HashSet::new();
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let wx = tx.rem_euclid(n) as u32;
            let key = (z, wx, ty as u32);
            if seen.insert(key) {
                let d = ((tx as f64 + 0.5 - cx) / asp).powi(2) + (ty as f64 + 0.5 - cy).powi(2);
                ranked.push((key, d));
            }
        }
    }
    ranked.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    ranked.truncate(84);
    ranked.into_iter().map(|(k, _)| k).collect()
}

/// Computes a prioritized background preload wave around the visible frustum:
/// 1. 1-tile perimeter ring around the viewport (biased toward current camera pan velocity!)
/// 2. Parent zoom (`z - 1`) tiles covering the viewport (0 ms zoom-out & seamless overzoom fallback!)
/// 3. Next zoom-in (`z + 1`) center tiles around focus (0 ms zoom-in!)
pub fn preload_vector_tiles(
    visible: &[(u32, u32, u32)],
    lat_deg: f64,
    lon_deg: f64,
    alt_km: f64,
    aspect: f64,
    pan_dlat: f64,
    pan_dlon: f64,
) -> Vec<(u32, u32, u32)> {
    let (z, tx0, tx1, ty0, ty1, cx, cy) = viewport_tile_bounds(lat_deg, lon_deg, alt_km, aspect, 1.24);
    let n = (1u32 << z) as i64;
    let visible_set: HashSet<(u32, u32, u32)> = visible.iter().copied().collect();
    let mut out: Vec<(u32, u32, u32)> = Vec::with_capacity(64);
    let mut added: HashSet<(u32, u32, u32)> = visible_set.clone();

    // 1. 1-tile perimeter ring around viewport, prioritized in the direction of camera motion
    let pan_mag = (pan_dlat * pan_dlat + pan_dlon * pan_dlon).sqrt();
    let (bias_x, bias_y) = if pan_mag > 1e-5 {
        // In Web Mercator tile coords: +lon -> +x, +lat -> -y
        ((pan_dlon / pan_mag) * 1.4, (-pan_dlat / pan_mag) * 1.4)
    } else {
        (0.0, 0.0)
    };
    let r_tx0 = tx0 - 1;
    let r_tx1 = tx1 + 1;
    let r_ty0 = (ty0 - 1).max(0);
    let r_ty1 = (ty1 + 1).min(n - 1);
    let mut ring: Vec<((u32, u32, u32), f64)> = Vec::new();
    for ty in r_ty0..=r_ty1 {
        for tx in r_tx0..=r_tx1 {
            if ty >= ty0 && ty <= ty1 && tx >= tx0 && tx <= tx1 {
                continue;
            }
            let wx = tx.rem_euclid(n) as u32;
            let key = (z, wx, ty as u32);
            if !visible_set.contains(&key) {
                let score = (tx as f64 + 0.5 - (cx + bias_x)).powi(2)
                    + (ty as f64 + 0.5 - (cy + bias_y)).powi(2);
                ring.push((key, score));
            }
        }
    }
    ring.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    for (k, _) in ring.into_iter().take(34) {
        if added.insert(k) {
            out.push(k);
        }
    }

    // 2. Parent zoom (z - 1) tiles for instant zoom-out & fallback coverage
    if z > 6 {
        let pz = z - 1;
        for &(_, x, y) in visible {
            let pk = (pz, x / 2, y / 2);
            if added.insert(pk) {
                out.push(pk);
            }
        }
    }

    // 3. Center next zoom-in (z + 1) tiles (4x3 around focus) for instant zoom-in!
    if z < 14 {
        let cz = z + 1;
        let cn = (1u32 << cz) as i64;
        let (fcx, fcy) = lon_lat_to_tile_f(lat_deg, lon_deg, cz);
        let base_x = fcx.floor() as i64;
        let base_y = fcy.floor() as i64;
        let mut children: Vec<((u32, u32, u32), f64)> = Vec::with_capacity(12);
        for dy in -1..=1 {
            for dx in -2..=1 {
                let cy_i = (base_y + dy).clamp(0, cn - 1);
                let cx_i = (base_x + dx).rem_euclid(cn);
                let d = (base_x as f64 + dx as f64 + 0.5 - fcx).powi(2)
                    + (cy_i as f64 + 0.5 - fcy).powi(2);
                children.push(((cz, cx_i as u32, cy_i as u32), d));
            }
        }
        children.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        for (k, _) in children.into_iter().take(12) {
            if added.insert(k) {
                out.push(k);
            }
        }
    }

    out
}

// ============================================================================
// GPU-READY DECODED VECTOR TILE GEOMETRY + TRUE RAM LRU CACHE
// ============================================================================

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct VecPolyVertex {
    pub pos_globe: [f32; 3],
    pub pos_flat: [f32; 2],
    /// 0=Water, 1=Park, 2=AerowayApron, 3=Building
    pub kind: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct VecSegInstance {
    pub pos_globe_a: [f32; 3],
    pub pos_globe_b: [f32; 3],
    pub pos_flat_a: [f32; 2],
    pub pos_flat_b: [f32; 2],
    /// 0=Motorway, 1=TrunkPrimary, 2=Secondary, 3=MinorStreet, 4=Rail, 5=Runway, 6=Taxiway, 7=Waterway, 8=BuildingOutline
    pub kind: u32,
    pub half_width_px: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct VecBuildingVertex {
    pub pos_globe: [f32; 3],
    pub normal: [f32; 3],
    pub pos_flat: [f32; 2],
    /// Wall vertices: 0.38 (street-level base AO) .. 0.88 (eave); Roof vertices: 1.15 (> 1.0 flags roof)
    pub shade: f32,
}

/// Lightweight 3D building extrusion mesh (roof + exterior walls with outward normals & AO gradient)
/// stored directly inside each z13/z14 `DecodedVectorTile`.
#[derive(Debug, Clone, Default)]
pub struct BuildingExtrusionMesh {
    pub vertices: Vec<VecBuildingVertex>,
    pub building_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorLabelKind {
    HighwayShield,
    Aerodrome,
    Place,
    StreetName,
}

#[derive(Debug, Clone)]
pub struct VectorLabel {
    pub text: String,
    pub kind: VectorLabelKind,
    pub priority: u8, // lower = higher priority
    pub lat_deg: f64,
    pub lon_deg: f64,
}

#[derive(Debug, Clone)]
pub struct DecodedVectorTile {
    pub z: u32,
    pub x: u32,
    pub y: u32,
    pub poly_verts: Vec<VecPolyVertex>,
    /// Pre-sorted back-to-front by `seg_draw_bucket(kind)` at decode time (off main thread!)
    pub road_segs: Vec<VecSegInstance>,
    /// Slice `(start, end)` inside `road_segs` for each of the 9 priority buckets -> O(N) zero-sort compose!
    pub seg_buckets: [(usize, usize); SEG_BUCKET_COUNT],
    /// 3D extruded architectural building geometry (populated at z13/z14).
    pub buildings: BuildingExtrusionMesh,
    pub labels: Vec<VectorLabel>,
}

/// True O(1)-touch RAM LRU cache holding `Arc<DecodedVectorTile>` for zero-copy off-lock scene composition.
#[derive(Debug)]
pub struct VectorTileRamCache {
    entries: HashMap<(u32, u32, u32), (u64, Arc<DecodedVectorTile>)>,
    tick: u64,
    max_tiles: usize,
    pub ram_hits: u64,
    pub disk_hits: u64,
    pub net_fetches: u64,
    pub preloads_stored: u64,
}

impl VectorTileRamCache {
    pub fn new(max_tiles: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(max_tiles.min(1024)),
            tick: 0,
            max_tiles: max_tiles.max(64),
            ram_hits: 0,
            disk_hits: 0,
            net_fetches: 0,
            preloads_stored: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains_key(&self, key: &(u32, u32, u32)) -> bool {
        self.entries.contains_key(key)
    }

    pub fn get_touch(&mut self, key: &(u32, u32, u32)) -> Option<Arc<DecodedVectorTile>> {
        if let Some((t, arc)) = self.entries.get_mut(key) {
            self.tick = self.tick.wrapping_add(1);
            *t = self.tick;
            Some(Arc::clone(arc))
        } else {
            None
        }
    }

    pub fn get_peek(&self, key: &(u32, u32, u32)) -> Option<Arc<DecodedVectorTile>> {
        self.entries.get(key).map(|(_, arc)| Arc::clone(arc))
    }

    pub fn insert(&mut self, key: (u32, u32, u32), tile: Arc<DecodedVectorTile>) {
        self.tick = self.tick.wrapping_add(1);
        self.entries.insert(key, (self.tick, tile));
        if self.entries.len() > self.max_tiles {
            self.evict_oldest_batch();
        }
    }

    /// Snapshots all available tiles for `visible_keys` (including seamless parent/child fallback tiles
    /// for any key not yet loaded!) in microseconds so scene composition runs 100% OFF-LOCK!
    pub fn snapshot_for_viewport(
        &mut self,
        visible_keys: &[(u32, u32, u32)],
    ) -> (Vec<Arc<DecodedVectorTile>>, usize) {
        let mut selected: Vec<Arc<DecodedVectorTile>> = Vec::with_capacity(visible_keys.len());
        let mut used_fallback: HashSet<(u32, u32, u32)> = HashSet::new();
        let mut exact_hits = 0usize;

        for &key in visible_keys {
            if let Some(tile) = self.get_touch(&key) {
                exact_hits += 1;
                selected.push(tile);
                continue;
            }
            // Seamless overzoom fallback: check parent (z-1) and grandparent (z-2)
            let mut found_fallback = false;
            if key.0 > 6 {
                let p1 = (key.0 - 1, key.1 / 2, key.2 / 2);
                if let Some(tile) = self.get_touch(&p1) {
                    if used_fallback.insert(p1) {
                        selected.push(tile);
                    }
                    found_fallback = true;
                } else if key.0 > 7 {
                    let p2 = (key.0 - 2, key.1 / 4, key.2 / 4);
                    if let Some(tile) = self.get_touch(&p2) {
                        if used_fallback.insert(p2) {
                            selected.push(tile);
                        }
                        found_fallback = true;
                    }
                }
            }
            // Seamless underzoom fallback (when zooming OUT): reuse already-cached children (z+1)
            if !found_fallback && key.0 < 14 {
                let cz = key.0 + 1;
                for dy in 0..=1u32 {
                    for dx in 0..=1u32 {
                        let ck = (cz, key.1 * 2 + dx, key.2 * 2 + dy);
                        if let Some(tile) = self.get_touch(&ck) {
                            if used_fallback.insert(ck) {
                                selected.push(tile);
                            }
                        }
                    }
                }
            }
        }
        (selected, exact_hits)
    }

    fn evict_oldest_batch(&mut self) {
        let target_len = (self.max_tiles * 85) / 100;
        let to_remove = self.entries.len().saturating_sub(target_len);
        if to_remove == 0 {
            return;
        }
        let mut ages: Vec<((u32, u32, u32), u64)> =
            self.entries.iter().map(|(&k, &(t, _))| (k, t)).collect();
        ages.select_nth_unstable_by_key(to_remove, |&(_, t)| t);
        for (k, _) in ages.into_iter().take(to_remove) {
            self.entries.remove(&k);
        }
    }
}

/// Active merged viewport vector scene ready for zero-copy GPU upload and crisp `egui` typography.
#[derive(Debug, Clone)]
pub struct VectorMapScene {
    pub valid: bool,
    pub zoom: u32,
    pub tile_count: usize,
    pub poly_verts: Vec<VecPolyVertex>,
    pub road_segs: Vec<VecSegInstance>,
    pub building_verts: Vec<VecBuildingVertex>,
    pub labels: Vec<VectorLabel>,
    pub version: u64,
}

impl VectorMapScene {
    pub fn empty() -> Self {
        Self {
            valid: false,
            zoom: 0,
            tile_count: 0,
            poly_verts: Vec::new(),
            road_segs: Vec::new(),
            building_verts: Vec::new(),
            labels: Vec::new(),
            version: 0,
        }
    }
}

/// Zero-sort O(N) off-lock viewport scene composer!
/// Merges exact visible tiles + any parent/child fallbacks using pre-sorted segment buckets.
pub fn compose_vector_scene_from_tiles(
    tiles: &[Arc<DecodedVectorTile>],
    target_zoom: u32,
    version: u64,
) -> VectorMapScene {
    let est_poly: usize = tiles
        .iter()
        .map(|t| t.poly_verts.len())
        .sum::<usize>()
        .min(MAX_SCENE_POLY_VERTS);
    let est_segs: usize = tiles
        .iter()
        .map(|t| t.road_segs.len())
        .sum::<usize>()
        .min(MAX_SCENE_ROAD_SEGS);
    let est_bldg: usize = tiles
        .iter()
        .map(|t| t.buildings.vertices.len())
        .sum::<usize>()
        .min(MAX_SCENE_BUILDING_VERTS);

    let mut poly_verts = Vec::with_capacity(est_poly);
    let mut road_segs = Vec::with_capacity(est_segs);
    let mut building_verts = Vec::with_capacity(est_bldg);
    let mut labels = Vec::with_capacity(320);

    for tile in tiles {
        let avail_poly = MAX_SCENE_POLY_VERTS.saturating_sub(poly_verts.len());
        if avail_poly >= tile.poly_verts.len() {
            poly_verts.extend_from_slice(&tile.poly_verts);
        }
        let avail_bldg = MAX_SCENE_BUILDING_VERTS.saturating_sub(building_verts.len());
        if avail_bldg >= tile.buildings.vertices.len() {
            building_verts.extend_from_slice(&tile.buildings.vertices);
        } else if avail_bldg >= 3 {
            let take = (avail_bldg / 3) * 3;
            building_verts.extend_from_slice(&tile.buildings.vertices[..take]);
        }
        if labels.len() < 560 {
            labels.extend(tile.labels.iter().cloned());
        }
    }

    // Allocate segment budget TOP-DOWN from highest visual importance (Motorways -> Runways -> Primary ->
    // Taxiways -> Secondary -> Rail -> Minor -> Waterways -> BuildingOutlines) so dense megacities like
    // Tokyo NEVER starve highways/streets due to building hairline outlines, while STILL emitting in
    // exact back-to-front draw order (buckets 0..9)!
    let mut bucket_totals = [0usize; SEG_BUCKET_COUNT];
    for tile in tiles {
        for bucket in 0..SEG_BUCKET_COUNT {
            let (s, e) = tile.seg_buckets[bucket];
            if s < e && e <= tile.road_segs.len() {
                bucket_totals[bucket] += e - s;
            }
        }
    }
    let mut bucket_quotas = [0usize; SEG_BUCKET_COUNT];
    let mut remaining_segs = MAX_SCENE_ROAD_SEGS;
    for bucket in (0..SEG_BUCKET_COUNT).rev() {
        let alloc = bucket_totals[bucket].min(remaining_segs);
        bucket_quotas[bucket] = alloc;
        remaining_segs -= alloc;
    }

    // Merge segments back-to-front by precomputed bucket ranges (ZERO O(N log N) sorting!)
    for bucket in 0..SEG_BUCKET_COUNT {
        let mut left = bucket_quotas[bucket];
        if left == 0 {
            continue;
        }
        for tile in tiles {
            let (s, e) = tile.seg_buckets[bucket];
            if s >= e || e > tile.road_segs.len() {
                continue;
            }
            let slice = &tile.road_segs[s..e];
            let take = slice.len().min(left);
            road_segs.extend_from_slice(&slice[..take]);
            left -= take;
            if left == 0 {
                break;
            }
        }
    }

    // Deduplicate labels with identical text & nearby coordinates across tile boundaries
    labels.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.text.cmp(&b.text))
    });
    let mut deduped: Vec<VectorLabel> = Vec::with_capacity(labels.len().min(260));
    for lbl in labels {
        let too_close = deduped.iter().any(|d| {
            d.text.eq_ignore_ascii_case(&lbl.text)
                && (d.lat_deg - lbl.lat_deg).abs() < 0.04
                && (d.lon_deg - lbl.lon_deg).abs() < 0.06
        });
        if !too_close {
            deduped.push(lbl);
            if deduped.len() >= 240 {
                break;
            }
        }
    }

    VectorMapScene {
        valid: !tiles.is_empty(),
        zoom: target_zoom,
        tile_count: tiles.len(),
        poly_verts,
        road_segs,
        building_verts,
        labels: deduped,
        version,
    }
}

/// Convenience helper for composing directly from a `VectorTileRamCache`.
pub fn compose_vector_scene(
    visible_keys: &[(u32, u32, u32)],
    cache: &mut VectorTileRamCache,
    version: u64,
) -> VectorMapScene {
    let target_zoom = visible_keys.first().map(|k| k.0).unwrap_or(0);
    let (tiles, _) = cache.snapshot_for_viewport(visible_keys);
    compose_vector_scene_from_tiles(&tiles, target_zoom, version)
}

// ============================================================================
// PURE-RUST MVT v2 PROTOBUF DECODER (ZERO HEAVY DEPENDENCIES)
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MvtVal {
    Str(String),
    Float(f32),
    Double(f64),
    Int(i64),
    UInt(u64),
    SInt(i64),
    Bool(bool),
}

impl MvtVal {
    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            MvtVal::Float(v) => v.is_finite().then_some(*v as f64),
            MvtVal::Double(v) => v.is_finite().then_some(*v),
            MvtVal::Int(v) => Some(*v as f64),
            MvtVal::UInt(v) => Some(*v as f64),
            MvtVal::SInt(v) => Some(*v as f64),
            MvtVal::Str(s) => s
                .trim()
                .trim_end_matches('m')
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite()),
            MvtVal::Bool(_) => None,
        }
    }
}

#[inline]
fn zigzag64(n: u64) -> i64 {
    ((n >> 1) as i64) ^ (-((n & 1) as i64))
}

struct ProtoReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> ProtoReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn eof(&self) -> bool {
        self.pos >= self.buf.len()
    }

    fn read_varint(&mut self) -> Option<u64> {
        let mut out = 0u64;
        let mut shift = 0u32;
        while self.pos < self.buf.len() {
            let b = self.buf[self.pos];
            self.pos += 1;
            out |= ((b & 0x7F) as u64) << shift;
            if b & 0x80 == 0 {
                return Some(out);
            }
            shift += 7;
            if shift >= 64 {
                return None;
            }
        }
        None
    }

    fn read_bytes(&mut self) -> Option<&'a [u8]> {
        let len = self.read_varint()? as usize;
        if self.pos + len > self.buf.len() {
            return None;
        }
        let s = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Some(s)
    }

    fn skip(&mut self, wire_type: u64) -> Option<()> {
        match wire_type {
            0 => {
                self.read_varint()?;
                Some(())
            }
            1 => {
                self.pos = self.pos.checked_add(8)?;
                (self.pos <= self.buf.len()).then_some(())
            }
            2 => {
                self.read_bytes()?;
                Some(())
            }
            5 => {
                self.pos = self.pos.checked_add(4)?;
                (self.pos <= self.buf.len()).then_some(())
            }
            _ => None,
        }
    }
}

#[inline]
fn zigzag(n: u32) -> i32 {
    ((n >> 1) as i32) ^ (-((n & 1) as i32))
}

fn read_packed_u32(bytes: &[u8]) -> Vec<u32> {
    let mut r = ProtoReader::new(bytes);
    let mut out = Vec::new();
    while !r.eof() {
        if let Some(v) = r.read_varint() {
            out.push(v as u32);
        } else {
            break;
        }
    }
    out
}

fn parse_mvt_value(bytes: &[u8]) -> Option<MvtVal> {
    let mut r = ProtoReader::new(bytes);
    while !r.eof() {
        let tag = r.read_varint()?;
        let field = tag >> 3;
        let wt = tag & 7;
        match (field, wt) {
            (1, 2) => {
                let s = r.read_bytes()?;
                return Some(MvtVal::Str(String::from_utf8_lossy(s).into_owned()));
            }
            (2, 5) => {
                if r.pos + 4 <= r.buf.len() {
                    let v = f32::from_le_bytes(r.buf[r.pos..r.pos + 4].try_into().ok()?);
                    return Some(MvtVal::Float(v));
                }
                return None;
            }
            (3, 1) => {
                if r.pos + 8 <= r.buf.len() {
                    let v = f64::from_le_bytes(r.buf[r.pos..r.pos + 8].try_into().ok()?);
                    return Some(MvtVal::Double(v));
                }
                return None;
            }
            (4, 0) => {
                let v = r.read_varint()?;
                return Some(MvtVal::Int(v as i64));
            }
            (5, 0) => {
                let v = r.read_varint()?;
                return Some(MvtVal::UInt(v));
            }
            (6, 0) => {
                let v = r.read_varint()?;
                return Some(MvtVal::SInt(zigzag64(v)));
            }
            (7, 0) => {
                let v = r.read_varint()?;
                return Some(MvtVal::Bool(v != 0));
            }
            _ => r.skip(wt)?,
        }
    }
    None
}

/// Decodes MVT geometry commands into rings/polylines in tile-local pixel coordinates `(x, y)`.
fn decode_mvt_geometry(cmds: &[u32]) -> Vec<Vec<(f64, f64)>> {
    let mut paths: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    let mut x = 0i32;
    let mut y = 0i32;
    let mut i = 0usize;
    while i < cmds.len() {
        let cmd_int = cmds[i];
        i += 1;
        let id = cmd_int & 0x7;
        let count = (cmd_int >> 3) as usize;
        match id {
            1 => {
                // MoveTo
                if !cur.is_empty() {
                    paths.push(std::mem::take(&mut cur));
                }
                for _ in 0..count {
                    if i + 1 >= cmds.len() {
                        break;
                    }
                    x += zigzag(cmds[i]);
                    y += zigzag(cmds[i + 1]);
                    i += 2;
                    cur.push((x as f64, y as f64));
                }
            }
            2 => {
                // LineTo
                for _ in 0..count {
                    if i + 1 >= cmds.len() {
                        break;
                    }
                    x += zigzag(cmds[i]);
                    y += zigzag(cmds[i + 1]);
                    i += 2;
                    cur.push((x as f64, y as f64));
                }
            }
            7 => {
                // ClosePath
                if !cur.is_empty() {
                    paths.push(std::mem::take(&mut cur));
                }
            }
            _ => break,
        }
    }
    if !cur.is_empty() {
        paths.push(cur);
    }
    paths
}

fn signed_area(ring: &[(f64, f64)]) -> f64 {
    let mut a = 0.0;
    let n = ring.len();
    for i in 0..n {
        let (x0, y0) = ring[i];
        let (x1, y1) = ring[(i + 1) % n];
        a += x0 * y1 - x1 * y0;
    }
    a * 0.5
}

/// Sutherland-Hodgman clip of a polygon ring to the exact tile bounds `[0, extent] x [0, extent]`.
/// Eliminates double-blended buffer overlap seams between adjacent MVT tiles!
fn clip_ring_to_tile(ring: &[(f64, f64)], extent: f64) -> Vec<(f64, f64)> {
    fn clip_edge(
        pts: &[(f64, f64)],
        inside: impl Fn((f64, f64)) -> bool,
        intersect: impl Fn((f64, f64), (f64, f64)) -> (f64, f64),
    ) -> Vec<(f64, f64)> {
        if pts.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(pts.len() + 4);
        let mut s = *pts.last().unwrap();
        let mut s_in = inside(s);
        for &e in pts {
            let e_in = inside(e);
            if e_in {
                if !s_in {
                    out.push(intersect(s, e));
                }
                out.push(e);
            } else if s_in {
                out.push(intersect(s, e));
            }
            s = e;
            s_in = e_in;
        }
        out
    }

    let p = clip_edge(
        ring,
        |q| q.0 >= 0.0,
        |a, b| {
            let t = ((0.0 - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
            (0.0, a.1 + t * (b.1 - a.1))
        },
    );
    let p = clip_edge(
        &p,
        |q| q.0 <= extent,
        |a, b| {
            let t = ((extent - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
            (extent, a.1 + t * (b.1 - a.1))
        },
    );
    let p = clip_edge(
        &p,
        |q| q.1 >= 0.0,
        |a, b| {
            let t = ((0.0 - a.1) / (b.1 - a.1)).clamp(0.0, 1.0);
            (a.0 + t * (b.0 - a.0), 0.0)
        },
    );
    clip_edge(
        &p,
        |q| q.1 <= extent,
        |a, b| {
            let t = ((extent - a.1) / (b.1 - a.1)).clamp(0.0, 1.0);
            (a.0 + t * (b.0 - a.0), extent)
        },
    )
}

/// Clean OSM / Protomaps road/runway shield tags: take first token before `;`, trim,
/// and filter out 5+ digit purely-numeric municipal road IDs (e.g. Sydney `2000182`).
fn clean_road_shield(raw: &str) -> Option<&str> {
    let tok = raw.split(';').next()?.trim();
    if tok.is_empty() || tok.len() > 8 {
        return None;
    }
    if tok.len() >= 5 && tok.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(tok)
}

/// Returns `true` when an edge lies directly on one of the 4 tile clip borders (`0` or `extent`),
/// so 3D building extrusion suppresses artificial vertical seam walls between adjacent tiles.
#[inline]
fn is_tile_border_edge(a: (f64, f64), b: (f64, f64), extent: f64) -> bool {
    const EPS: f64 = 0.5;
    (a.0 <= EPS && b.0 <= EPS)
        || (a.0 >= extent - EPS && b.0 >= extent - EPS)
        || (a.1 <= EPS && b.1 <= EPS)
        || (a.1 >= extent - EPS && b.1 >= extent - EPS)
}

/// Resolves `(min_height_m, top_height_m)` for a building from MVT metadata:
/// `render_height` -> `height` -> `building:levels * 3.5m` -> deterministic low-rise `7..14 m` by footprint area.
pub fn resolve_building_heights(
    render_height: Option<f64>,
    height: Option<f64>,
    levels: Option<f64>,
    render_min_height: Option<f64>,
    min_height: Option<f64>,
    area_m2: f64,
    feature_id: Option<u64>,
) -> (f64, f64) {
    let raw_top = render_height
        .filter(|&h| h > 0.5)
        .or_else(|| height.filter(|&h| h > 0.5))
        .or_else(|| levels.filter(|&l| l > 0.0).map(|l| l * 3.5))
        .unwrap_or_else(|| {
            let area_t = ((area_m2 - 80.0) / 1_400.0).clamp(0.0, 1.0);
            let h_seed = feature_id
                .unwrap_or_else(|| (area_m2.max(0.0) * 13.7) as u64)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let jitter = ((h_seed >> 48) as f64) / 65535.0; // 0..1
            (7.0 + area_t * 5.5 + jitter * 1.5).clamp(7.0, 14.0)
        });
    let top_h = raw_top.clamp(3.0, 850.0);
    let raw_min = render_min_height
        .or(min_height)
        .filter(|&h| h >= 0.0)
        .unwrap_or(0.0);
    let min_h = raw_min.clamp(0.0, (top_h - 2.0).max(0.0));
    (min_h, top_h)
}

/// Decodes a raw or gzip-compressed Mapbox Vector Tile (`.pbf`) into GPU-ready triangles, lines, 3D buildings & labels!
pub fn decode_mvt_tile(z: u32, tx: u32, ty: u32, raw_bytes: &[u8]) -> Option<DecodedVectorTile> {
    let owned_uncompressed: Vec<u8>;
    let data: &[u8] = if raw_bytes.len() >= 2 && raw_bytes[0] == 0x1F && raw_bytes[1] == 0x8B {
        let mut dec = flate2::read::GzDecoder::new(raw_bytes);
        let mut buf = Vec::with_capacity(raw_bytes.len() * 3);
        dec.read_to_end(&mut buf).ok()?;
        owned_uncompressed = buf;
        &owned_uncompressed
    } else {
        raw_bytes
    };

    let mut poly_verts: Vec<VecPolyVertex> = Vec::with_capacity(2048);
    let mut road_segs: Vec<VecSegInstance> = Vec::with_capacity(2048);
    let mut buildings = BuildingExtrusionMesh::default();
    let mut labels: Vec<VectorLabel> = Vec::with_capacity(32);

    let mut r = ProtoReader::new(data);
    while !r.eof() {
        let Some(tag) = r.read_varint() else { break };
        let field = tag >> 3;
        let wt = tag & 7;
        if field == 3 && wt == 2 {
            if let Some(layer_bytes) = r.read_bytes() {
                decode_mvt_layer(
                    z,
                    tx,
                    ty,
                    layer_bytes,
                    &mut poly_verts,
                    &mut road_segs,
                    &mut buildings,
                    &mut labels,
                );
            }
        } else if r.skip(wt).is_none() {
            break;
        }
    }

    // Pre-sort segments into back-to-front draw-order buckets ONCE on the background decode worker
    // so viewport scene composition is pure O(N) memcpy with zero sorting!
    road_segs.sort_by_key(|s| seg_draw_bucket(s.kind));
    let mut seg_buckets = [(0usize, 0usize); SEG_BUCKET_COUNT];
    let mut cursor = 0usize;
    for b in 0..SEG_BUCKET_COUNT {
        let start = cursor;
        while cursor < road_segs.len() && seg_draw_bucket(road_segs[cursor].kind) == b {
            cursor += 1;
        }
        seg_buckets[b] = (start, cursor);
    }

    Some(DecodedVectorTile {
        z,
        x: tx,
        y: ty,
        poly_verts,
        road_segs,
        seg_buckets,
        buildings,
        labels,
    })
}

#[allow(clippy::too_many_arguments)]
fn decode_mvt_layer(
    z: u32,
    tx: u32,
    ty: u32,
    bytes: &[u8],
    poly_verts: &mut Vec<VecPolyVertex>,
    road_segs: &mut Vec<VecSegInstance>,
    buildings: &mut BuildingExtrusionMesh,
    labels: &mut Vec<VectorLabel>,
) {
    let mut name = String::new();
    let mut extent = 4096.0_f64;
    let mut keys: Vec<String> = Vec::new();
    let mut values: Vec<Option<MvtVal>> = Vec::new();
    let mut feature_slices: Vec<&[u8]> = Vec::new();

    let mut r = ProtoReader::new(bytes);
    while !r.eof() {
        let Some(tag) = r.read_varint() else { break };
        let field = tag >> 3;
        let wt = tag & 7;
        match (field, wt) {
            (1, 2) => {
                if let Some(b) = r.read_bytes() {
                    name = String::from_utf8_lossy(b).into_owned();
                }
            }
            (2, 2) => {
                if let Some(b) = r.read_bytes() {
                    feature_slices.push(b);
                }
            }
            (3, 2) => {
                if let Some(b) = r.read_bytes() {
                    keys.push(String::from_utf8_lossy(b).into_owned());
                }
            }
            (4, 2) => {
                if let Some(b) = r.read_bytes() {
                    values.push(parse_mvt_value(b));
                }
            }
            (5, 0) => {
                if let Some(v) = r.read_varint() {
                    extent = (v as f64).max(256.0);
                }
            }
            _ => {
                if r.skip(wt).is_none() {
                    break;
                }
            }
        }
    }

    // Filter to the high-value tactical cartography layers in BOTH OpenMapTiles & Protomaps v4!
    let wanted = matches!(
        name.as_str(),
        "water"
            | "waterway"
            | "park"
            | "landcover"
            | "landuse"
            | "aeroway"
            | "building"
            | "buildings"
            | "transportation"
            | "roads"
            | "transportation_name"
            | "aerodrome_label"
            | "place"
            | "places"
            | "pois"
    );
    if !wanted {
        return;
    }

    let to_geo = |gx: f64, gy: f64| -> (f64, f64) {
        let lon = tile_x_to_lon(tx as f64 + gx / extent, z);
        let lat = tile_y_to_lat(ty as f64 + gy / extent, z);
        (lat, lon)
    };

    let tile_mid_lat = tile_y_to_lat(ty as f64 + 0.5, z);
    let tile_meters = 40_075_016.686 * tile_mid_lat.to_radians().cos().abs().max(0.1) / ((1u64 << z) as f64);
    let meters_per_extent = tile_meters / extent;

    for fbytes in feature_slices {
        let mut fr = ProtoReader::new(fbytes);
        let mut feature_id: Option<u64> = None;
        let mut geom_type = 0u64;
        let mut tags: Vec<u32> = Vec::new();
        let mut geom_cmds: Vec<u32> = Vec::new();
        while !fr.eof() {
            let Some(tag) = fr.read_varint() else { break };
            let field = tag >> 3;
            let wt = tag & 7;
            match (field, wt) {
                (1, 0) => {
                    feature_id = fr.read_varint();
                }
                (2, 2) => {
                    if let Some(b) = fr.read_bytes() {
                        tags = read_packed_u32(b);
                    }
                }
                (3, 0) => {
                    geom_type = fr.read_varint().unwrap_or(0);
                }
                (4, 2) => {
                    if let Some(b) = fr.read_bytes() {
                        geom_cmds = read_packed_u32(b);
                    }
                }
                _ => {
                    if fr.skip(wt).is_none() {
                        break;
                    }
                }
            }
        }
        if geom_cmds.is_empty() {
            continue;
        }

        // Fast string & numeric property lookup helpers
        let get_str = |wanted_key: &str| -> Option<&str> {
            for pair in tags.chunks_exact(2) {
                let ki = pair[0] as usize;
                let vi = pair[1] as usize;
                if keys.get(ki).is_some_and(|k| k == wanted_key) {
                    if let Some(Some(MvtVal::Str(s))) = values.get(vi) {
                        return Some(s.as_str());
                    }
                }
            }
            None
        };
        let get_num = |wanted_key: &str| -> Option<f64> {
            for pair in tags.chunks_exact(2) {
                let ki = pair[0] as usize;
                let vi = pair[1] as usize;
                if keys.get(ki).is_some_and(|k| k == wanted_key) {
                    if let Some(Some(val)) = values.get(vi) {
                        return val.as_f64();
                    }
                }
            }
            None
        };

        let class = get_str("class")
            .or_else(|| get_str("kind_detail"))
            .or_else(|| get_str("kind"))
            .unwrap_or("");
        let pmap_kind = get_str("kind").unwrap_or("");
        let subclass = get_str("subclass").unwrap_or("");
        let paths = decode_mvt_geometry(&geom_cmds);
        if paths.is_empty() {
            continue;
        }

        match name.as_str() {
            "water" | "park" | "landcover" | "landuse" | "aeroway" | "building" | "buildings"
                if geom_type == 3 =>
            {
                let poly_kind_opt = match name.as_str() {
                    "water" => Some(0u32),
                    "park" => Some(1u32),
                    "landcover" if matches!(class, "wood" | "grass" | "wetland" | "forest") => {
                        Some(1u32)
                    }
                    "landuse" if matches!(class, "aerodrome" | "runway" | "taxiway" | "apron") || pmap_kind == "aerodrome" => {
                        Some(2u32)
                    }
                    "landuse" if matches!(class, "park" | "cemetery" | "stadium" | "pitch" | "forest" | "wood" | "grass" | "meadow" | "golf_course") => {
                        Some(1u32)
                    }
                    "aeroway" => Some(2u32),
                    "building" | "buildings" if z >= 13 => Some(3u32),
                    _ => None,
                };
                let Some(pkind) = poly_kind_opt else {
                    continue;
                };
                // Pre-extract numeric building height metadata once per building feature
                let bldg_render_h = if pkind == 3 { get_num("render_height") } else { None };
                let bldg_h = if pkind == 3 { get_num("height") } else { None };
                let bldg_levels = if pkind == 3 {
                    get_num("building:levels").or_else(|| get_num("levels"))
                } else {
                    None
                };
                let bldg_render_min_h = if pkind == 3 { get_num("render_min_height") } else { None };
                let bldg_min_h = if pkind == 3 { get_num("min_height") } else { None };

                // Elevation layers (3D meters above WGS-84 sea level, safely above land_vb 3200m & below borders 3800m)
                let alt_m = match pkind {
                    0 => 3_320.0, // Water
                    1 => 3_305.0, // Subtle dark parks
                    2 => 3_350.0, // Airport aprons/runway polygons
                    _ => 3_390.0, // Architectural buildings
                };

                // Group outer rings (CW in MVT screen coords -> positive signed area) with holes
                let mut cur_outer: Option<Vec<(f64, f64)>> = None;
                let mut cur_holes: Vec<Vec<(f64, f64)>> = Vec::new();

                let flush_poly =
                    |outer: &[(f64, f64)],
                     holes: &[Vec<(f64, f64)>],
                     pverts: &mut Vec<VecPolyVertex>,
                     rsegs: &mut Vec<VecSegInstance>,
                     bmesh: &mut BuildingExtrusionMesh| {
                        if outer.len() < 3 {
                            return;
                        }
                        let clipped_outer = clip_ring_to_tile(outer, extent);
                        if clipped_outer.len() < 3 {
                            return;
                        }
                        let mut flat_xy: Vec<f64> = Vec::with_capacity(clipped_outer.len() * 2);
                        let mut hole_indices: Vec<usize> = Vec::new();
                        let mut clipped_holes: Vec<Vec<(f64, f64)>> = Vec::with_capacity(holes.len());
                        for &(gx, gy) in &clipped_outer {
                            flat_xy.push(gx);
                            flat_xy.push(gy);
                        }
                        for h in holes {
                            let ch = clip_ring_to_tile(h, extent);
                            if ch.len() >= 3 {
                                hole_indices.push(flat_xy.len() / 2);
                                for &(gx, gy) in &ch {
                                    flat_xy.push(gx);
                                    flat_xy.push(gy);
                                }
                                clipped_holes.push(ch);
                            }
                        }
                        if let Ok(tris) = earcutr::earcut(&flat_xy, &hole_indices, 2) {
                            let n_pts = flat_xy.len() / 2;
                            let mut geo_ll = Vec::with_capacity(n_pts);
                            let mut geo_pts = Vec::with_capacity(n_pts);
                            for idx in 0..n_pts {
                                let (la, lo) = to_geo(flat_xy[idx * 2], flat_xy[idx * 2 + 1]);
                                geo_ll.push((la, lo));
                                let pg = geodetic_to_world_vec3(la, lo, alt_m).to_array();
                                let pf = geodetic_to_flat_vec2(la, lo).to_array();
                                geo_pts.push(VecPolyVertex {
                                    pos_globe: pg,
                                    pos_flat: pf,
                                    kind: pkind,
                                });
                            }
                            for tri in tris.chunks_exact(3) {
                                pverts.push(geo_pts[tri[0]]);
                                pverts.push(geo_pts[tri[1]]);
                                pverts.push(geo_pts[tri[2]]);
                            }

                            // Extrude 3D architectural building mesh (roof + outward-normal walls with base AO,
                            // suppressing artificial walls along tile clip borders!)
                            if pkind == 3 && (z == 13 || z == 14) {
                                let area_px2 = signed_area(&clipped_outer).abs();
                                let area_m2 = area_px2 * meters_per_extent * meters_per_extent;
                                if area_m2 >= 18.0 {
                                    let (min_h, top_h) = resolve_building_heights(
                                        bldg_render_h,
                                        bldg_h,
                                        bldg_levels,
                                        bldg_render_min_h,
                                        bldg_min_h,
                                        area_m2,
                                        feature_id,
                                    );
                                    let base_alt = BUILDING_BASE_ALT_M + min_h;
                                    let roof_alt = BUILDING_BASE_ALT_M + top_h;

                                    // 1) Roof triangles (outward normal = local geodetic up, shade = 1.15)
                                    let mut roof_verts = Vec::with_capacity(n_pts);
                                    for idx in 0..n_pts {
                                        let (la, lo) = geo_ll[idx];
                                        let pg = geodetic_to_world_vec3(la, lo, roof_alt);
                                        let nrm = pg.normalize_or_zero();
                                        roof_verts.push(VecBuildingVertex {
                                            pos_globe: pg.to_array(),
                                            normal: nrm.to_array(),
                                            pos_flat: geo_pts[idx].pos_flat,
                                            shade: 1.15,
                                        });
                                    }
                                    for tri in tris.chunks_exact(3) {
                                        let v0 = roof_verts[tri[0]];
                                        let mut v1 = roof_verts[tri[1]];
                                        let mut v2 = roof_verts[tri[2]];
                                        let p0 = glam::Vec3::from_array(v0.pos_globe);
                                        let p1 = glam::Vec3::from_array(v1.pos_globe);
                                        let p2 = glam::Vec3::from_array(v2.pos_globe);
                                        let up = glam::Vec3::from_array(v0.normal);
                                        if (p1 - p0).cross(p2 - p0).dot(up) < 0.0 {
                                            std::mem::swap(&mut v1, &mut v2);
                                        }
                                        bmesh.vertices.push(v0);
                                        bmesh.vertices.push(v1);
                                        bmesh.vertices.push(v2);
                                    }

                                    // 2) Extruded exterior walls (outer ring + any courtyard holes),
                                    // strictly skipping edges along tile clip borders (0 or extent)!
                                    let mut emit_ring_walls = |ring: &[(f64, f64)], is_outer: bool| {
                                        let rlen = ring.len();
                                        if rlen < 3 {
                                            return;
                                        }
                                        // Ensure expected sign: outer ring positive, hole negative
                                        let area = signed_area(ring);
                                        let flip_nrm = if is_outer { area < 0.0 } else { area > 0.0 };
                                        for i in 0..rlen {
                                            let a = ring[i];
                                            let b = ring[(i + 1) % rlen];
                                            if (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4 {
                                                continue;
                                            }
                                            if is_tile_border_edge(a, b, extent) {
                                                continue;
                                            }
                                            let (la_a, lo_a) = to_geo(a.0, a.1);
                                            let (la_b, lo_b) = to_geo(b.0, b.1);
                                            let a_bot = geodetic_to_world_vec3(la_a, lo_a, base_alt);
                                            let b_bot = geodetic_to_world_vec3(la_b, lo_b, base_alt);
                                            let a_top = geodetic_to_world_vec3(la_a, lo_a, roof_alt);
                                            let b_top = geodetic_to_world_vec3(la_b, lo_b, roof_alt);
                                            let up = (a_bot + b_bot).normalize_or_zero();
                                            let edge = b_bot - a_bot;
                                            let mut nrm = up.cross(edge);
                                            if flip_nrm {
                                                nrm = -nrm;
                                            }
                                            let nrm_len = nrm.length();
                                            if nrm_len < 1e-10 {
                                                continue;
                                            }
                                            let nrm_arr = (nrm / nrm_len).to_array();
                                            let pf_a = geodetic_to_flat_vec2(la_a, lo_a).to_array();
                                            let pf_b = geodetic_to_flat_vec2(la_b, lo_b).to_array();

                                            let va_bot = VecBuildingVertex {
                                                pos_globe: a_bot.to_array(),
                                                normal: nrm_arr,
                                                pos_flat: pf_a,
                                                shade: 0.38, // base street-level AO
                                            };
                                            let vb_bot = VecBuildingVertex {
                                                pos_globe: b_bot.to_array(),
                                                normal: nrm_arr,
                                                pos_flat: pf_b,
                                                shade: 0.38,
                                            };
                                            let va_top = VecBuildingVertex {
                                                pos_globe: a_top.to_array(),
                                                normal: nrm_arr,
                                                pos_flat: pf_a,
                                                shade: 0.88, // upper eave
                                            };
                                            let vb_top = VecBuildingVertex {
                                                pos_globe: b_top.to_array(),
                                                normal: nrm_arr,
                                                pos_flat: pf_b,
                                                shade: 0.88,
                                            };
                                            // Two outward-facing CCW wall triangles
                                            if flip_nrm {
                                                bmesh.vertices.extend_from_slice(&[
                                                    va_bot, vb_bot, vb_top,
                                                    va_bot, vb_top, va_top,
                                                ]);
                                            } else {
                                                bmesh.vertices.extend_from_slice(&[
                                                    vb_bot, va_bot, va_top,
                                                    vb_bot, va_top, vb_top,
                                                ]);
                                            }
                                        }
                                    };

                                    emit_ring_walls(&clipped_outer, true);
                                    for ch in &clipped_holes {
                                        emit_ring_walls(ch, false);
                                    }
                                    bmesh.building_count = bmesh.building_count.saturating_add(1);
                                }
                            }

                            // Crisp architectural CAD hairline outline for buildings (z>=14) & airport aprons!
                            if ((pkind == 3 && z >= 14) || pkind == 2) && outer.len() <= 24 {
                                let ol_kind = if pkind == 2 { 6u32 } else { 8u32 };
                                let ol_alt = alt_m + 18.0;
                                for i in 0..outer.len() {
                                    let (la0, lo0) = to_geo(outer[i].0, outer[i].1);
                                    let (la1, lo1) =
                                        to_geo(outer[(i + 1) % outer.len()].0, outer[(i + 1) % outer.len()].1);
                                    rsegs.push(VecSegInstance {
                                        pos_globe_a: geodetic_to_world_vec3(la0, lo0, ol_alt).to_array(),
                                        pos_globe_b: geodetic_to_world_vec3(la1, lo1, ol_alt).to_array(),
                                        pos_flat_a: geodetic_to_flat_vec2(la0, lo0).to_array(),
                                        pos_flat_b: geodetic_to_flat_vec2(la1, lo1).to_array(),
                                        kind: ol_kind,
                                        half_width_px: if pkind == 2 { 0.85 } else { 0.55 },
                                    });
                                }
                            }
                        }
                    };

                for ring in paths {
                    if ring.len() < 3 {
                        continue;
                    }
                    if signed_area(&ring) > 0.0 {
                        if let Some(prev) = cur_outer.take() {
                            flush_poly(&prev, &cur_holes, poly_verts, road_segs, buildings);
                            cur_holes.clear();
                        }
                        cur_outer = Some(ring);
                    } else if cur_outer.is_some() {
                        cur_holes.push(ring);
                    }
                }
                if let Some(prev) = cur_outer {
                    flush_poly(&prev, &cur_holes, poly_verts, road_segs, buildings);
                }
            }
            "transportation" | "roads" | "aeroway" | "waterway" if geom_type == 2 => {
                let (lkind, width_px, alt_m) = match name.as_str() {
                    "aeroway" => match class {
                        "runway" if z >= 9 => (5u32, 3.6_f32, 3_470.0),
                        "taxiway" if z >= 11 => (6u32, 1.35_f32, 3_455.0),
                        _ => continue,
                    },
                    "waterway" if z >= 8 => (7u32, 1.15_f32, 3_340.0),
                    "waterway" => continue,
                    _ => match class {
                        "runway" if z >= 9 => (5u32, 3.6_f32, 3_470.0),
                        "taxiway" if z >= 11 => (6u32, 1.35_f32, 3_455.0),
                        "motorway" | "motorway_link" => (0u32, 2.55_f32, 3_520.0),
                        "trunk" | "primary" | "highway" => (1u32, 1.85_f32, 3_500.0),
                        "secondary" if z >= 8 => (2u32, 1.25_f32, 3_480.0),
                        "tertiary" | "medium_road" if z >= 10 => (2u32, 1.15_f32, 3_480.0),
                        "major_road" => (1u32, 1.80_f32, 3_500.0),
                        "minor" | "service" | "residential" | "unclassified" | "minor_road"
                            if z >= 12 =>
                        {
                            (3u32, 0.72_f32, 3_445.0)
                        }
                        "rail" | "transit" if z >= 6 => (4u32, 1.15_f32, 3_465.0),
                        _ if pmap_kind == "highway" => (0u32, 2.55_f32, 3_520.0),
                        _ if pmap_kind == "major_road" => (1u32, 1.85_f32, 3_500.0),
                        _ if pmap_kind == "medium_road" && z >= 10 => (2u32, 1.25_f32, 3_480.0),
                        _ if pmap_kind == "rail" && z >= 6 => (4u32, 1.15_f32, 3_465.0),
                        _ => continue,
                    },
                };

                // Protomaps v4 stores road shields (`ref`) & street names directly on `roads` features!
                if name == "roads" {
                    if let Some(first_path) = paths.first().filter(|p| !p.is_empty()) {
                        let mid = first_path[first_path.len() / 2];
                        let (la, lo) = to_geo(mid.0, mid.1);
                        if let Some(ref_code) = get_str("ref").and_then(clean_road_shield) {
                            let pri = if lkind == 0 { 1 } else if lkind == 1 { 2 } else { 4 };
                            labels.push(VectorLabel {
                                text: ref_code.to_string(),
                                kind: VectorLabelKind::HighwayShield,
                                priority: pri,
                                lat_deg: la,
                                lon_deg: lo,
                            });
                        } else if z >= 13 && lkind <= 3 {
                            if let Some(nm) = get_str("name:en")
                                .or_else(|| get_str("name"))
                                .filter(|s| !s.is_empty() && s.len() <= 28)
                            {
                                labels.push(VectorLabel {
                                    text: nm.to_string(),
                                    kind: VectorLabelKind::StreetName,
                                    priority: if lkind <= 2 { 5 } else { 7 },
                                    lat_deg: la,
                                    lon_deg: lo,
                                });
                            }
                        }
                    }
                }

                for path in paths {
                    for seg in path.windows(2) {
                        let (la0, lo0) = to_geo(seg[0].0, seg[0].1);
                        let (la1, lo1) = to_geo(seg[1].0, seg[1].1);
                        road_segs.push(VecSegInstance {
                            pos_globe_a: geodetic_to_world_vec3(la0, lo0, alt_m).to_array(),
                            pos_globe_b: geodetic_to_world_vec3(la1, lo1, alt_m).to_array(),
                            pos_flat_a: geodetic_to_flat_vec2(la0, lo0).to_array(),
                            pos_flat_b: geodetic_to_flat_vec2(la1, lo1).to_array(),
                            kind: lkind,
                            half_width_px: width_px,
                        });
                    }
                }
            }
            "transportation_name" => {
                let Some(path) = paths.first() else { continue };
                let mid = path[path.len() / 2];
                let (la, lo) = to_geo(mid.0, mid.1);
                if let Some(ref_code) = get_str("ref").and_then(clean_road_shield) {
                    let pri = match class {
                        "motorway" => 1,
                        "trunk" | "primary" => 2,
                        _ => 4,
                    };
                    labels.push(VectorLabel {
                        text: ref_code.to_string(),
                        kind: VectorLabelKind::HighwayShield,
                        priority: pri,
                        lat_deg: la,
                        lon_deg: lo,
                    });
                } else if z >= 13 {
                    if let Some(nm) = get_str("name:en")
                        .or_else(|| get_str("name"))
                        .filter(|s| !s.is_empty() && s.len() <= 28)
                    {
                        labels.push(VectorLabel {
                            text: nm.to_string(),
                            kind: VectorLabelKind::StreetName,
                            priority: if matches!(class, "primary" | "secondary" | "tertiary") {
                                5
                            } else {
                                7
                            },
                            lat_deg: la,
                            lon_deg: lo,
                        });
                    }
                }
            }
            "aerodrome_label" | "pois" => {
                if name == "pois" && pmap_kind != "aerodrome" && class != "aerodrome" {
                    continue;
                }
                let Some(pt) = paths.first().and_then(|p| p.first()) else {
                    continue;
                };
                let (la, lo) = to_geo(pt.0, pt.1);
                if let Some(nm) = get_str("name:en").or_else(|| get_str("name")) {
                    let iata = get_str("iata").unwrap_or("");
                    let txt = if !iata.is_empty() {
                        format!("{nm} ({iata})")
                    } else {
                        nm.to_string()
                    };
                    labels.push(VectorLabel {
                        text: txt,
                        kind: VectorLabelKind::Aerodrome,
                        priority: 0,
                        lat_deg: la,
                        lon_deg: lo,
                    });
                }
            }
            "place" | "places" => {
                let Some(pt) = paths.first().and_then(|p| p.first()) else {
                    continue;
                };
                let (la, lo) = to_geo(pt.0, pt.1);
                if let Some(nm) = get_str("name:en").or_else(|| get_str("name")) {
                    let pri = match class {
                        "city" => 0,
                        "town" => 2,
                        "suburb" | "quarter" => 3,
                        "neighbourhood" | "village" => 5,
                        _ => if subclass == "suburb" { 3 } else { 6 },
                    };
                    labels.push(VectorLabel {
                        text: nm.to_string(),
                        kind: VectorLabelKind::Place,
                        priority: pri,
                        lat_deg: la,
                        lon_deg: lo,
                    });
                }
            }
            _ => {}
        }
    }
}

// ============================================================================
// NATIVE PMTILES v3 READER (LOCAL FILE OR HTTP RANGE REQUESTS)
// ============================================================================

#[derive(Debug, Clone)]
pub struct PmtilesHeader {
    pub root_dir_offset: u64,
    pub root_dir_length: u64,
    pub leaf_dirs_offset: u64,
    pub leaf_dirs_length: u64,
    pub tile_data_offset: u64,
    pub tile_data_length: u64,
    pub internal_compression: u8, // 1=None, 2=Gzip
    pub tile_compression: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct PmtilesEntry {
    pub tile_id: u64,
    pub offset: u64,
    pub length: u32,
    pub run_length: u32,
}

pub fn parse_pmtiles_v3_header(buf: &[u8]) -> Option<PmtilesHeader> {
    if buf.len() < 127 || &buf[0..7] != b"PMTiles" || buf[7] != 3 {
        return None;
    }
    let u64le = |off: usize| -> u64 {
        u64::from_le_bytes(buf[off..off + 8].try_into().unwrap_or([0; 8]))
    };
    Some(PmtilesHeader {
        root_dir_offset: u64le(8),
        root_dir_length: u64le(16),
        leaf_dirs_offset: u64le(40),
        leaf_dirs_length: u64le(48),
        tile_data_offset: u64le(56),
        tile_data_length: u64le(64),
        internal_compression: buf[97],
        tile_compression: buf[98],
    })
}

/// Exact PMTiles v3 Hilbert-curve tile ID from `(z, x, y)`.
pub fn pmtiles_zxy_to_id(z: u32, x: u32, y: u32) -> u64 {
    if z == 0 {
        return 0;
    }
    let mut base = 0u64;
    for level in 0..z {
        base += 1u64 << (2 * level);
    }
    let n = 1u64 << z;
    let mut rx: u64;
    let mut ry: u64;
    let mut d = 0u64;
    let mut tx = x as u64;
    let mut ty = y as u64;
    let mut s = n / 2;
    while s > 0 {
        rx = u64::from((tx & s) > 0);
        ry = u64::from((ty & s) > 0);
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                tx = (n - 1).wrapping_sub(tx);
                ty = (n - 1).wrapping_sub(ty);
            }
            std::mem::swap(&mut tx, &mut ty);
        }
        s /= 2;
    }
    base + d
}

pub fn decode_pmtiles_directory(raw: &[u8], internal_compression: u8) -> Option<Vec<PmtilesEntry>> {
    let owned: Vec<u8>;
    let data: &[u8] = if internal_compression == 2 || (raw.len() >= 2 && raw[0] == 0x1F && raw[1] == 0x8B) {
        let mut dec = flate2::read::GzDecoder::new(raw);
        let mut buf = Vec::new();
        dec.read_to_end(&mut buf).ok()?;
        owned = buf;
        &owned
    } else {
        raw
    };
    let mut r = ProtoReader::new(data);
    let num = r.read_varint()? as usize;
    let mut entries = Vec::with_capacity(num);
    let mut last_id = 0u64;
    for _ in 0..num {
        last_id = last_id.wrapping_add(r.read_varint()?);
        entries.push(PmtilesEntry {
            tile_id: last_id,
            offset: 0,
            length: 0,
            run_length: 0,
        });
    }
    for e in &mut entries {
        e.run_length = r.read_varint()? as u32;
    }
    for e in &mut entries {
        e.length = r.read_varint()? as u32;
    }
    for i in 0..num {
        let v = r.read_varint()?;
        if v == 0 && i > 0 {
            entries[i].offset = entries[i - 1].offset + entries[i - 1].length as u64;
        } else {
            entries[i].offset = v.saturating_sub(1);
        }
    }
    Some(entries)
}

pub fn find_pmtiles_entry(entries: &[PmtilesEntry], tile_id: u64) -> Option<PmtilesEntry> {
    if entries.is_empty() {
        return None;
    }
    let mut lo = 0usize;
    let mut hi = entries.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if entries[mid].tile_id <= tile_id {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let idx = lo.checked_sub(1)?;
    let e = entries[idx];
    if e.run_length == 0 || tile_id < e.tile_id + e.run_length as u64 {
        Some(e)
    } else {
        None
    }
}

// ============================================================================
// LOCAL BOUNDED SSD VECTOR TILE CACHE (Gzipped `.pbf`, 512 MiB LRU cap!)
// ============================================================================

#[cfg(not(target_arch = "wasm32"))]
static DISK_VTILE_WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(not(target_arch = "wasm32"))]
pub fn disk_vcache_root() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache")))?;
    Some(base.join("terra-mctl").join("vcache"))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn disk_vtile_path(z: u32, x: u32, y: u32) -> Option<std::path::PathBuf> {
    Some(
        disk_vcache_root()?
            .join(z.to_string())
            .join(format!("{x}_{y}.pbf")),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn legacy_disk_vtile_path(z: u32, x: u32, y: u32) -> Option<std::path::PathBuf> {
    Some(disk_vcache_root()?.join(format!("{z}_{x}_{y}.pbf")))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_disk_vtile(z: u32, x: u32, y: u32) -> Option<Vec<u8>> {
    if let Some(path) = disk_vtile_path(z, x, y) {
        if let Ok(bytes) = std::fs::read(&path) {
            return Some(bytes);
        }
    }
    // Seamless backwards-compat read from legacy flat vcache layout
    if let Some(legacy) = legacy_disk_vtile_path(z, x, y) {
        if let Ok(bytes) = std::fs::read(&legacy) {
            return Some(bytes);
        }
    }
    None
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_disk_vtile(z: u32, x: u32, y: u32, pbf_bytes: &[u8]) {
    let Some(path) = disk_vtile_path(z, x, y) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Store gzip-compressed on SSD (~3-4x smaller -> 512 MiB holds ~30,000-40,000 vector tiles!).
    // Empty tiles (ocean) are stored as 0-byte markers so ocean panning stays instant!
    let already_gz = pbf_bytes.len() >= 2 && pbf_bytes[0] == 0x1F && pbf_bytes[1] == 0x8B;
    let compressed: Vec<u8>;
    let to_write: &[u8] = if !pbf_bytes.is_empty() && !already_gz {
        use std::io::Write;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        if enc.write_all(pbf_bytes).is_ok() {
            if let Ok(gz) = enc.finish() {
                compressed = gz;
                &compressed
            } else {
                pbf_bytes
            }
        } else {
            pbf_bytes
        }
    } else {
        pbf_bytes
    };

    // Atomic-ish write via temp file to avoid partial reads by concurrent workers
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, to_write).is_ok() {
        let _ = std::fs::rename(&tmp, &path).or_else(|_| std::fs::write(&path, to_write));
    }

    // Periodically enforce the 512 MiB LRU ceiling on SSD without blocking every single write
    let writes = DISK_VTILE_WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if writes % 400 == 0 {
        if let Some(root) = disk_vcache_root() {
            let _ = enforce_disk_vcache_budget_at(
                &root,
                DEFAULT_DISK_VCACHE_MAX_BYTES,
                DEFAULT_DISK_VCACHE_TRIM_BYTES,
            );
        }
    }
}

/// Bounded LRU disk cache sweeper: deletes oldest `.pbf` files ONLY when total size exceeds `max_bytes`,
/// trimming back down to `trim_to_bytes`. Safe to call from any background worker!
#[cfg(not(target_arch = "wasm32"))]
pub fn enforce_disk_vcache_budget_at(
    root: &std::path::Path,
    max_bytes: u64,
    trim_to_bytes: u64,
) -> (usize, u64) {
    let mut files: Vec<(std::path::PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total_bytes = 0u64;

    fn scan_dir(
        dir: &std::path::Path,
        out: &mut Vec<(std::path::PathBuf, u64, std::time::SystemTime)>,
        total: &mut u64,
    ) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                scan_dir(&path, out, total);
            } else if meta.is_file() {
                let len = meta.len();
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                *total = total.saturating_add(len);
                out.push((path, len, mtime));
            }
        }
    }

    scan_dir(root, &mut files, &mut total_bytes);
    if total_bytes <= max_bytes {
        return (0, total_bytes);
    }

    files.sort_by_key(|(_, _, mtime)| *mtime);
    let mut removed = 0usize;
    for (path, len, _) in files {
        if total_bytes <= trim_to_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total_bytes = total_bytes.saturating_sub(len);
            removed += 1;
        }
    }
    (removed, total_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pmtiles_hilbert_ids_and_viewport_tiles_work() {
        assert_eq!(pmtiles_zxy_to_id(0, 0, 0), 0);
        assert_eq!(pmtiles_zxy_to_id(1, 0, 0), 1);
        assert_eq!(pmtiles_zxy_to_id(1, 0, 1), 2);
        assert_eq!(pmtiles_zxy_to_id(1, 1, 1), 3);
        assert_eq!(pmtiles_zxy_to_id(1, 1, 0), 4);

        // Manchester Airport close zoom (3.2 km): crisp z=14
        let man = visible_vector_tiles(53.3537, -2.2750, 3.2, 16.0 / 9.0);
        assert!(!man.is_empty());
        assert_eq!(man[0].0, 14);

        // Sheffield mid zoom (28 km): z=12 covers full 16:9 viewport cleanly (no rectangular center cutout!)
        let shef = visible_vector_tiles(53.3811, -1.4701, 28.0, 16.0 / 9.0);
        assert_eq!(shef[0].0, 12);
        assert!(shef.len() >= 24 && shef.len() <= 84);

        // UK regional overview (750 km): z=7 covers all of UK + Ireland edge-to-edge!
        let uk = visible_vector_tiles(53.5, -2.0, 750.0, 16.0 / 9.0);
        assert_eq!(uk[0].0, 7);
        assert!(uk.len() >= 20 && uk.len() <= 84);
    }

    #[test]
    fn preload_planner_includes_ring_parent_and_children() {
        let vis = visible_vector_tiles(53.3811, -1.4701, 28.0, 16.0 / 9.0);
        let z = vis[0].0;
        let pre = preload_vector_tiles(&vis, 53.3811, -1.4701, 28.0, 16.0 / 9.0, 0.0, 0.05);
        assert!(pre.iter().any(|k| k.0 == z), "missing same-zoom perimeter ring");
        assert!(pre.iter().any(|k| k.0 == z - 1), "missing parent zoom-out preload");
        assert!(pre.iter().any(|k| k.0 == z + 1), "missing child zoom-in preload");
        for k in &pre {
            assert!(!vis.contains(k), "preload should not duplicate visible tiles");
        }
    }

    #[test]
    fn ram_lru_and_parent_child_fallback_work() {
        let mut cache = VectorTileRamCache::new(64);
        let mk_tile = |z: u32, x: u32, y: u32| {
            Arc::new(DecodedVectorTile {
                z,
                x,
                y,
                poly_verts: Vec::new(),
                road_segs: Vec::new(),
                seg_buckets: [(0, 0); SEG_BUCKET_COUNT],
                buildings: BuildingExtrusionMesh::default(),
                labels: Vec::new(),
            })
        };
        // Insert parent tile (11, 100, 200) and verify child (12, 200, 400) seamlessly falls back to parent!
        cache.insert((11, 100, 200), mk_tile(11, 100, 200));
        let (snap, exact) = cache.snapshot_for_viewport(&[(12, 200, 400), (12, 201, 400)]);
        assert_eq!(exact, 0);
        assert_eq!(snap.len(), 1, "both children should deduplicate to 1 parent fallback tile");
        assert_eq!((snap[0].z, snap[0].x, snap[0].y), (11, 100, 200));

        // Insert exact child -> should now report exact hit!
        cache.insert((12, 200, 400), mk_tile(12, 200, 400));
        let (snap2, exact2) = cache.snapshot_for_viewport(&[(12, 200, 400)]);
        assert_eq!(exact2, 1);
        assert_eq!(snap2.len(), 1);
        assert_eq!((snap2[0].z, snap2[0].x, snap2[0].y), (12, 200, 400));

        // Eviction test: inserting >64 tiles trims oldest batch cleanly without nuking recent tiles
        for i in 0..80u32 {
            cache.insert((12, 1000 + i, 500), mk_tile(12, 1000 + i, 500));
        }
        assert!(cache.len() <= 64);
        assert!(cache.contains_key(&(12, 1079, 500)));
    }

    #[test]
    fn disk_vcache_budget_sweeper_trims_oldest_files() {
        let tmp = std::env::temp_dir().join(format!(
            "terra_vcache_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let zdir = tmp.join("12");
        std::fs::create_dir_all(&zdir).unwrap();
        for i in 0..10u32 {
            std::fs::write(zdir.join(format!("{i}_0.pbf")), vec![42u8; 1024]).unwrap();
        }
        let (removed, remaining) = enforce_disk_vcache_budget_at(&tmp, 6 * 1024, 4 * 1024);
        assert!(removed >= 6);
        assert!(remaining <= 4 * 1024);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn decodes_minimal_mvt_line_geometry() {
        // MoveTo(10, 20), LineTo(+30, -10)
        let cmds = [
            (1u32 << 3) | 1,
            (10u32 << 1),
            (20u32 << 1),
            (1u32 << 3) | 2,
            (30u32 << 1),
            ((-10i32 << 1) ^ (-10i32 >> 31)) as u32,
        ];
        let paths = decode_mvt_geometry(&cmds);
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0], vec![(10.0, 20.0), (40.0, 10.0)]);
    }

    // Minimal protobuf encoder helpers for synthetic MVT v2 building tests
    fn push_varint(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn push_tag_bytes(out: &mut Vec<u8>, field: u64, data: &[u8]) {
        push_varint(out, (field << 3) | 2);
        push_varint(out, data.len() as u64);
        out.extend_from_slice(data);
    }

    fn encode_mvt_val_float(v: f32) -> Vec<u8> {
        let mut b = Vec::new();
        push_varint(&mut b, (2 << 3) | 5);
        b.extend_from_slice(&v.to_le_bytes());
        b
    }

    fn encode_mvt_val_double(v: f64) -> Vec<u8> {
        let mut b = Vec::new();
        push_varint(&mut b, (3 << 3) | 1);
        b.extend_from_slice(&v.to_le_bytes());
        b
    }

    fn encode_mvt_val_int(v: i64) -> Vec<u8> {
        let mut b = Vec::new();
        push_varint(&mut b, (4 << 3) | 0);
        push_varint(&mut b, v as u64);
        b
    }

    fn encode_mvt_val_uint(v: u64) -> Vec<u8> {
        let mut b = Vec::new();
        push_varint(&mut b, (5 << 3) | 0);
        push_varint(&mut b, v);
        b
    }

    fn encode_mvt_val_sint(v: i64) -> Vec<u8> {
        let mut b = Vec::new();
        push_varint(&mut b, (6 << 3) | 0);
        let zz = ((v << 1) ^ (v >> 63)) as u64;
        push_varint(&mut b, zz);
        b
    }

    fn encode_mvt_val_bool(v: bool) -> Vec<u8> {
        let mut b = Vec::new();
        push_varint(&mut b, (7 << 3) | 0);
        push_varint(&mut b, u64::from(v));
        b
    }

    fn encode_mvt_rect_cmds(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<u8> {
        let zz = |d: i32| -> u32 { ((d << 1) ^ (d >> 31)) as u32 };
        let cmds = [
            (1u32 << 3) | 1,
            zz(x0),
            zz(y0),
            (3u32 << 3) | 2,
            zz(x1 - x0),
            zz(0),
            zz(0),
            zz(y1 - y0),
            zz(x0 - x1),
            zz(0),
            (1u32 << 3) | 7,
        ];
        let mut packed = Vec::new();
        for c in cmds {
            push_varint(&mut packed, c as u64);
        }
        packed
    }

    fn build_test_building_tile(
        keys: &[&str],
        vals: &[Vec<u8>],
        features: &[(u64, &[(u32, u32)], (i32, i32, i32, i32))],
    ) -> Vec<u8> {
        let mut layer = Vec::new();
        push_tag_bytes(&mut layer, 1, b"building");
        for &(fid, tag_pairs, (x0, y0, x1, y1)) in features {
            let mut feat = Vec::new();
            push_varint(&mut feat, (1 << 3) | 0);
            push_varint(&mut feat, fid);
            let mut packed_tags = Vec::new();
            for &(k, v) in tag_pairs {
                push_varint(&mut packed_tags, k as u64);
                push_varint(&mut packed_tags, v as u64);
            }
            push_tag_bytes(&mut feat, 2, &packed_tags);
            push_varint(&mut feat, (3 << 3) | 0);
            push_varint(&mut feat, 3); // Polygon
            let geom = encode_mvt_rect_cmds(x0, y0, x1, y1);
            push_tag_bytes(&mut feat, 4, &geom);
            push_tag_bytes(&mut layer, 2, &feat);
        }
        for k in keys {
            push_tag_bytes(&mut layer, 3, k.as_bytes());
        }
        for v in vals {
            push_tag_bytes(&mut layer, 4, v);
        }
        push_varint(&mut layer, (5 << 3) | 0);
        push_varint(&mut layer, 4096);

        let mut tile = Vec::new();
        push_tag_bytes(&mut tile, 3, &layer);
        tile
    }

    #[test]
    fn parses_all_mvt_numeric_value_types_and_resolves_building_heights() {
        assert_eq!(parse_mvt_value(&encode_mvt_val_float(48.5)), Some(MvtVal::Float(48.5)));
        assert_eq!(parse_mvt_value(&encode_mvt_val_double(124.75)), Some(MvtVal::Double(124.75)));
        assert_eq!(parse_mvt_value(&encode_mvt_val_int(32)), Some(MvtVal::Int(32)));
        assert_eq!(parse_mvt_value(&encode_mvt_val_uint(64)), Some(MvtVal::UInt(64)));
        assert_eq!(parse_mvt_value(&encode_mvt_val_sint(-12)), Some(MvtVal::SInt(-12)));
        assert_eq!(parse_mvt_value(&encode_mvt_val_bool(true)), Some(MvtVal::Bool(true)));

        // Priority: render_height > height > levels*3.5 > fallback 7..14m
        assert_eq!(
            resolve_building_heights(Some(120.0), Some(80.0), Some(10.0), Some(10.0), None, 400.0, Some(1)),
            (10.0, 120.0)
        );
        assert_eq!(
            resolve_building_heights(None, Some(55.0), Some(10.0), None, Some(5.0), 400.0, Some(2)),
            (5.0, 55.0)
        );
        assert_eq!(
            resolve_building_heights(None, None, Some(6.0), None, None, 400.0, Some(3)),
            (0.0, 21.0)
        );
        let (fb_min, fb_top) = resolve_building_heights(None, None, None, None, None, 320.0, Some(42));
        assert_eq!(fb_min, 0.0);
        assert!((7.0..=14.0).contains(&fb_top), "fallback height {fb_top} must lie in 7..=14 m");
    }

    #[test]
    fn building_extrusion_generates_valid_outward_normals_and_suppresses_tile_border_walls() {
        // 1) Fully interior building with numeric render_height=85.0 (double) and min_height=5.0 (uint)
        let keys = ["render_height", "min_height", "building:levels"];
        let vals = [
            encode_mvt_val_double(85.0),
            encode_mvt_val_uint(5),
            encode_mvt_val_int(8),
        ];
        let pbf_interior = build_test_building_tile(
            &keys,
            &vals,
            &[(101, &[(0, 0), (1, 1)], (1000, 1000, 1400, 1400))],
        );
        let tile = decode_mvt_tile(14, 8185, 5448, &pbf_interior).expect("decode interior building tile");
        assert_eq!(tile.buildings.building_count, 1);
        // 2 roof triangles (6 verts) + 4 interior walls * 2 tris (24 verts) = 30 vertices
        assert_eq!(tile.buildings.vertices.len(), 30);

        let roof_verts: Vec<&VecBuildingVertex> =
            tile.buildings.vertices.iter().filter(|v| v.shade > 1.0).collect();
        let wall_verts: Vec<&VecBuildingVertex> =
            tile.buildings.vertices.iter().filter(|v| v.shade <= 1.0).collect();
        assert_eq!(roof_verts.len(), 6);
        assert_eq!(wall_verts.len(), 24);

        // Compute building centroid on globe to verify every wall normal points strictly OUTWARD!
        let mut centroid = glam::Vec3::ZERO;
        for v in &wall_verts {
            centroid += glam::Vec3::from_array(v.pos_globe);
        }
        centroid /= wall_verts.len() as f32;

        for v in &roof_verts {
            let p = glam::Vec3::from_array(v.pos_globe);
            let n = glam::Vec3::from_array(v.normal);
            assert!((n.length() - 1.0).abs() < 1e-4, "roof normal must be unit length");
            assert!(n.dot(p.normalize()) > 0.999, "roof normal must point radially outward");
        }
        for v in &wall_verts {
            let p = glam::Vec3::from_array(v.pos_globe);
            let n = glam::Vec3::from_array(v.normal);
            assert!((n.length() - 1.0).abs() < 1e-4, "wall normal must be unit length");
            assert!(n.dot(p.normalize()).abs() < 0.02, "wall normal must be tangent to globe");
            assert!(
                n.dot(p - centroid) > 0.0,
                "wall normal must point outward away from building interior"
            );
        }

        // 2) Building crossing the East tile border (x1 = 4200 > 4096):
        // Clipping produces a boundary edge at x == 4096; ONLY the 3 non-border walls (18 verts) may be emitted!
        let pbf_border = build_test_building_tile(
            &keys,
            &vals,
            &[(202, &[(2, 2)], (3800, 1000, 4200, 1400))],
        );
        let tile_b = decode_mvt_tile(14, 8185, 5448, &pbf_border).expect("decode border-clipped building");
        assert_eq!(tile_b.buildings.building_count, 1);
        let wall_b_count = tile_b.buildings.vertices.iter().filter(|v| v.shade <= 1.0).count();
        assert_eq!(
            wall_b_count, 18,
            "tile clip boundary edge at x=extent must NOT emit an artificial seam wall (expected 3 walls = 18 verts, got {wall_b_count})"
        );

        // Verify compose_vector_scene_from_tiles forwards building_verts into VectorMapScene
        let scene = compose_vector_scene_from_tiles(&[Arc::new(tile)], 14, 1);
        assert_eq!(scene.building_verts.len(), 30);
    }
}
