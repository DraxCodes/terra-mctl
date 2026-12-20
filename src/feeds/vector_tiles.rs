//! Native Pure-Rust Mapbox Vector Tile (MVT v2 `.pbf`) & PMTiles v3 Decoder for TERRA-MCTL.
//! Decodes OpenMapTiles / Protomaps vector geometry directly on background worker threads into
//! GPU-ready triangulated polygons (water, parks, aeroway aprons, architectural building footprints),
//! classified road/runway/rail polylines, and native vector typography labels (highway shields,
//! street names, neighborhoods, airports) — zero raster PNGs, zero 5x5 cutout seams, infinite sharpness!

use std::collections::HashMap;
use std::f64::consts::PI;
use std::io::Read;

use crate::geodesy::{geodetic_to_flat_vec2, geodetic_to_world_vec3};

/// Exact Web Mercator tile zoom level for vector tiles (`z = 7..=14`).
/// Note: OpenMapTiles `z = 14` tiles carry 4096x4096 sub-pixel coordinates (~0.58m precision),
/// including every building footprint, runway, taxiway, street, and label — so overzooming z=14
/// stays mathematically razor-sharp down to 0.8 km AGL with zero pixelation!
pub fn select_vector_zoom(alt_km: f64) -> u32 {
    if alt_km < 16.0 {
        14
    } else if alt_km < 38.0 {
        13
    } else if alt_km < 90.0 {
        12
    } else if alt_km < 210.0 {
        11
    } else if alt_km < 460.0 {
        10
    } else if alt_km < 950.0 {
        9
    } else {
        8
    }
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

/// Computes the seamless edge-to-edge set of visible `(z, tx, ty)` tiles covering the entire
/// viewport frustum (plus slight overscan) for either 3D Globe or 2D Flat projection.
pub fn visible_vector_tiles(
    lat_deg: f64,
    lon_deg: f64,
    alt_km: f64,
    aspect: f64,
) -> Vec<(u32, u32, u32)> {
    let z = select_vector_zoom(alt_km);
    let n = (1u32 << z) as i64;

    // 42 deg vertical FOV: half-height on ground ≈ alt_km * tan(21°) * overscan
    let half_h_km = (alt_km * 0.384 * 1.38).max(1.2);
    let half_w_km = half_h_km * aspect.clamp(0.75, 2.5);
    let half_lat = (half_h_km / 111.0).clamp(0.008, 12.0);
    let cos_lat = lat_deg.to_radians().cos().abs().max(0.18);
    let half_lon = (half_w_km / (111.0 * cos_lat)).clamp(0.012, 24.0);

    let (fx0, fy0) = lon_lat_to_tile_f(
        (lat_deg + half_lat).min(84.5),
        (lon_deg - half_lon).max(-179.9),
        z,
    );
    let (fx1, fy1) = lon_lat_to_tile_f(
        (lat_deg - half_lat).max(-84.5),
        (lon_deg + half_lon).min(179.9),
        z,
    );

    let (cx, cy) = lon_lat_to_tile_f(lat_deg, lon_deg, z);
    let tx0 = (fx0.floor() as i64).clamp(0, n - 1);
    let tx1 = (fx1.floor() as i64).clamp(0, n - 1);
    let ty0 = (fy0.floor() as i64).clamp(0, n - 1);
    let ty1 = (fy1.floor() as i64).clamp(0, n - 1);

    // Keep radius centered & capped cleanly (at most 5x5 = 25 tiles)
    let mut out = Vec::new();
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            out.push((z, tx as u32, ty as u32));
        }
    }
    // Sort center-outward using aspect-normalized distance so 16:9 widescreen fills edge-to-edge!
    let asp = aspect.clamp(0.75, 2.5);
    out.sort_by(|a, b| {
        let da = ((a.1 as f64 + 0.5 - cx) / asp).powi(2) + (a.2 as f64 + 0.5 - cy).powi(2);
        let db = ((b.1 as f64 + 0.5 - cx) / asp).powi(2) + (b.2 as f64 + 0.5 - cy).powi(2);
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    out.truncate(35);
    out
}

// ============================================================================
// GPU-READY DECODED VECTOR TILE GEOMETRY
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
    pub road_segs: Vec<VecSegInstance>,
    pub labels: Vec<VectorLabel>,
}

/// Active merged viewport vector scene ready for zero-copy GPU upload and crisp `egui` typography.
#[derive(Debug, Clone)]
pub struct VectorMapScene {
    pub valid: bool,
    pub zoom: u32,
    pub tile_count: usize,
    pub poly_verts: Vec<VecPolyVertex>,
    pub road_segs: Vec<VecSegInstance>,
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
            labels: Vec::new(),
            version: 0,
        }
    }
}

/// Composes the active visible tiles from RAM cache into a single GPU-ready `VectorMapScene`.
pub fn compose_vector_scene(
    visible_keys: &[(u32, u32, u32)],
    cache: &HashMap<(u32, u32, u32), DecodedVectorTile>,
    version: u64,
) -> VectorMapScene {
    let mut poly_verts = Vec::with_capacity(24_000);
    let mut road_segs = Vec::with_capacity(32_000);
    let mut labels = Vec::with_capacity(256);
    let mut tile_count = 0usize;
    let mut zoom = 0u32;

    for key in visible_keys {
        if let Some(tile) = cache.get(key) {
            tile_count += 1;
            zoom = tile.z;
            if poly_verts.len() + tile.poly_verts.len() <= 380_000 {
                poly_verts.extend_from_slice(&tile.poly_verts);
            }
            if road_segs.len() + tile.road_segs.len() <= 260_000 {
                road_segs.extend_from_slice(&tile.road_segs);
            }
            if labels.len() < 420 {
                labels.extend(tile.labels.iter().cloned());
            }
        }
    }

    // Sort segments back-to-front by kind priority (building outlines & minor streets first, motorways & runways on top!)
    road_segs.sort_by_key(|s| match s.kind {
        8 => 0u8,
        7 => 1,
        3 => 2,
        4 => 3,
        2 => 4,
        6 => 5,
        1 => 6,
        5 => 7,
        _ => 8,
    });

    // Deduplicate labels with identical text & nearby coordinates across tile boundaries
    labels.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.text.cmp(&b.text))
    });
    let mut deduped: Vec<VectorLabel> = Vec::with_capacity(labels.len().min(220));
    for lbl in labels {
        let too_close = deduped.iter().any(|d| {
            d.text.eq_ignore_ascii_case(&lbl.text)
                && (d.lat_deg - lbl.lat_deg).abs() < 0.04
                && (d.lon_deg - lbl.lon_deg).abs() < 0.06
        });
        if !too_close {
            deduped.push(lbl);
            if deduped.len() >= 200 {
                break;
            }
        }
    }

    VectorMapScene {
        valid: tile_count > 0,
        zoom,
        tile_count,
        poly_verts,
        road_segs,
        labels: deduped,
        version,
    }
}

// ============================================================================
// PURE-RUST MVT v2 PROTOBUF DECODER (ZERO HEAVY DEPENDENCIES)
// ============================================================================

#[derive(Debug, Clone)]
enum MvtVal {
    Str(String),
    Other,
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
                    return Some(MvtVal::Other);
                }
            }
            (3, 1) => {
                if r.pos + 8 <= r.buf.len() {
                    return Some(MvtVal::Other);
                }
            }
            (4, 0) | (5, 0) | (6, 0) | (7, 0) => {
                let _ = r.read_varint()?;
                return Some(MvtVal::Other);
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

/// Decodes a raw or gzip-compressed Mapbox Vector Tile (`.pbf`) into GPU-ready triangles, lines & labels!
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
                    &mut labels,
                );
            }
        } else if r.skip(wt).is_none() {
            break;
        }
    }

    Some(DecodedVectorTile {
        z,
        x: tx,
        y: ty,
        poly_verts,
        road_segs,
        labels,
    })
}

fn decode_mvt_layer(
    z: u32,
    tx: u32,
    ty: u32,
    bytes: &[u8],
    poly_verts: &mut Vec<VecPolyVertex>,
    road_segs: &mut Vec<VecSegInstance>,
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

    for fbytes in feature_slices {
        let mut fr = ProtoReader::new(fbytes);
        let mut geom_type = 0u64;
        let mut tags: Vec<u32> = Vec::new();
        let mut geom_cmds: Vec<u32> = Vec::new();
        while !fr.eof() {
            let Some(tag) = fr.read_varint() else { break };
            let field = tag >> 3;
            let wt = tag & 7;
            match (field, wt) {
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

        // Fast property lookup helper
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
                // Elevation layers (3D meters above WGS-84 sea level, safely above land_vb 3200m & below borders 3800m)
                let alt_m = match pkind {
                    0 => 3_320.0, // Water
                    1 => 3_305.0, // Subtle dark parks
                    2 => 3_350.0, // Airport aprons/runway polygons
                    _ => 3_390.0, // Architectural buildings
                };

                // Group outer rings (CCW in MVT screen coords -> positive signed area) with holes
                let mut cur_outer: Option<Vec<(f64, f64)>> = None;
                let mut cur_holes: Vec<Vec<(f64, f64)>> = Vec::new();

                let flush_poly =
                    |outer: &[(f64, f64)],
                     holes: &[Vec<(f64, f64)>],
                     pverts: &mut Vec<VecPolyVertex>,
                     rsegs: &mut Vec<VecSegInstance>| {
                        if outer.len() < 3 {
                            return;
                        }
                        let clipped_outer = clip_ring_to_tile(outer, extent);
                        if clipped_outer.len() < 3 {
                            return;
                        }
                        let mut flat_xy: Vec<f64> = Vec::with_capacity(clipped_outer.len() * 2);
                        let mut hole_indices: Vec<usize> = Vec::new();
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
                            }
                        }
                        if let Ok(tris) = earcutr::earcut(&flat_xy, &hole_indices, 2) {
                            let n_pts = flat_xy.len() / 2;
                            let mut geo_pts = Vec::with_capacity(n_pts);
                            for idx in 0..n_pts {
                                let (la, lo) = to_geo(flat_xy[idx * 2], flat_xy[idx * 2 + 1]);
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
                            // Crisp architectural CAD hairline outline for buildings & airport aprons!
                            if (pkind == 3 || pkind == 2) && outer.len() <= 24 {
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
                            flush_poly(&prev, &cur_holes, poly_verts, road_segs);
                            cur_holes.clear();
                        }
                        cur_outer = Some(ring);
                    } else if cur_outer.is_some() {
                        cur_holes.push(ring);
                    }
                }
                if let Some(prev) = cur_outer {
                    flush_poly(&prev, &cur_holes, poly_verts, road_segs);
                }
            }
            "transportation" | "roads" | "aeroway" | "waterway" if geom_type == 2 => {
                let (lkind, width_px, alt_m) = match name.as_str() {
                    "aeroway" => match class {
                        "runway" => (5u32, 3.6_f32, 3_470.0),
                        "taxiway" => (6u32, 1.35_f32, 3_455.0),
                        _ => continue,
                    },
                    "waterway" => (7u32, 1.15_f32, 3_340.0),
                    _ => match class {
                        "runway" => (5u32, 3.6_f32, 3_470.0),
                        "taxiway" => (6u32, 1.35_f32, 3_455.0),
                        "motorway" | "motorway_link" => (0u32, 2.55_f32, 3_520.0),
                        "trunk" | "primary" | "highway" => (1u32, 1.85_f32, 3_500.0),
                        "secondary" | "tertiary" | "major_road" | "medium_road" => {
                            (2u32, 1.25_f32, 3_480.0)
                        }
                        "minor" | "service" | "residential" | "unclassified" | "minor_road"
                            if z >= 12 =>
                        {
                            (3u32, 0.72_f32, 3_445.0)
                        }
                        "rail" | "transit" => (4u32, 0.90_f32, 3_460.0),
                        _ if pmap_kind == "highway" => (0u32, 2.55_f32, 3_520.0),
                        _ if pmap_kind == "major_road" => (1u32, 1.85_f32, 3_500.0),
                        _ if pmap_kind == "medium_road" => (2u32, 1.25_f32, 3_480.0),
                        _ if pmap_kind == "rail" => (4u32, 0.90_f32, 3_460.0),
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
// LOCAL SSD VECTOR TILE CACHE (`.pbf`, 30-day TTL — instant offline revisit!)
// ============================================================================

#[cfg(not(target_arch = "wasm32"))]
pub fn disk_vtile_path(z: u32, x: u32, y: u32) -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache")))?;
    Some(
        base.join("terra-mctl")
            .join("vcache")
            .join(format!("{z}_{x}_{y}.pbf")),
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_disk_vtile(z: u32, x: u32, y: u32) -> Option<Vec<u8>> {
    let path = disk_vtile_path(z, x, y)?;
    std::fs::read(path).ok()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_disk_vtile(z: u32, x: u32, y: u32, pbf_bytes: &[u8]) {
    if let Some(path) = disk_vtile_path(z, x, y) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, pbf_bytes);
    }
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
        let tiles = visible_vector_tiles(53.3537, -2.2750, 3.2, 16.0 / 9.0);
        assert!(!tiles.is_empty());
        assert_eq!(tiles[0].0, 14);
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
}
