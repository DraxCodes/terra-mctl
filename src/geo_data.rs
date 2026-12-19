//! Real-world geospatial geometry builder for TERRA-MCTL:
//! - Natural Earth 50m (or 10m) Land Polygons (earcut + adaptive geodesic subdivision)
//! - Natural Earth Coastlines & Country Borders
//! - TeleGeography v3 Submarine Fiber-Optic Internet Cables & Landing Stations
//! - Tier-1 Internet Exchange Points (IXPs) & Major Deep-Sea Container Ports
//! - Global Maritime Shipping Lanes (geodesic corridors)
//! - Tactical Lat/Lon Graticule

use bytemuck::{Pod, Zeroable};
use serde_json::Value;

use crate::geodesy::{geodetic_to_flat_vec2, geodetic_to_world_vec3};

pub const LAND_GEOJSON: &[u8] = include_bytes!("../assets/geo/land.geojson");
pub const COASTLINE_GEOJSON: &[u8] = include_bytes!("../assets/geo/coastline.geojson");
pub const BORDERS_GEOJSON: &[u8] = include_bytes!("../assets/geo/borders.geojson");
pub const CABLES_GEOJSON: &[u8] = include_bytes!("../assets/geo/submarine_cables.geojson");
pub const LANDING_POINTS_GEOJSON: &[u8] = include_bytes!("../assets/geo/landing_points.geojson");
pub const STATIONS_FALLBACK_JSON: &str = include_str!("../assets/geo/stations_fallback.json");

/// Vertex for Earth ocean sphere & triangulated continent surface.
/// Stores both 3D WGS-84 position and 2D flat MCTL projection so morphing happens at 60-144 FPS on GPU.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SurfaceVertex {
    pub pos_globe: [f32; 3],
    pub normal_globe: [f32; 3],
    pub pos_flat: [f32; 2],
    /// lon_deg, lat_deg (for procedural shaders, Matrix grid, nightlight falloff)
    pub lon_lat: [f32; 2],
    /// 0.0 = ocean, 1.0 = land continent
    pub surface_kind: f32,
    pub _pad: f32,
}

/// Vertex for crisp GPU vector lines (coastlines, borders, graticule, shipping lanes, submarine cables, orbits).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct LineVertex {
    pub pos_globe: [f32; 3],
    pub pos_flat: [f32; 2],
    /// Cumulative distance / phase parameter along the polyline (drives optical cable pulses & dash patterns)
    pub phase: f32,
    /// Layer category:
    /// 0 = graticule minor, 1 = graticule major/equator, 2 = country border,
    /// 3 = coastline, 4 = shipping lane, 5 = submarine cable,
    /// 6 = satellite orbit track, 7 = ISS/selected orbit highlight, 8 = footprint ring, 9 = altitude stalk
    pub kind: u32,
    /// Per-feature variation seed (0..1) for subtle color/pulse phase diversity
    pub seed: f32,
}

#[derive(Debug, Clone)]
pub struct LandingStation {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub is_ixp: bool,
    pub pos_globe: [f32; 3],
    pub pos_flat: [f32; 2],
}

#[derive(Debug, Clone)]
pub struct CableInfo {
    pub name: String,
    pub anchor_lat: f64,
    pub anchor_lon: f64,
    pub pos_globe: [f32; 3],
    pub pos_flat: [f32; 2],
    pub length_km: f32,
    pub capacity_tbps: f32,
    pub fiber_pairs: u8,
    pub rfs_year: u16,
    pub owners: &'static str,
    pub redundancy_peers: u16,
    pub is_capacity_known: bool,
    pub capacity_norm: f32,
}

#[derive(Debug, Clone)]
pub struct MapLabel {
    pub name: &'static str,
    pub lat: f64,
    pub lon: f64,
    pub pos_globe: [f32; 3],
    pub pos_flat: [f32; 2],
    /// 0 = Country, 1 = Major World Capital / Megacity, 2 = Regional City
    pub tier: u8,
}

pub struct GeoDataset {
    pub ocean_vertices: Vec<SurfaceVertex>,
    pub ocean_indices: Vec<u32>,
    pub land_vertices: Vec<SurfaceVertex>,
    pub land_indices: Vec<u32>,
    pub coastline_vertices: Vec<LineVertex>,
    pub border_vertices: Vec<LineVertex>,
    pub graticule_vertices: Vec<LineVertex>,
    pub shipping_lane_vertices: Vec<LineVertex>,
    pub cable_vertices: Vec<LineVertex>,
    pub landing_stations: Vec<LandingStation>,
    pub cables: Vec<CableInfo>,
    pub map_labels: Vec<MapLabel>,
}

impl GeoDataset {
    pub fn build_embedded() -> Self {
        let (ocean_vertices, ocean_indices) = build_wgs84_ocean_sphere(128, 64);
        let (land_vertices, land_indices) = build_land_mesh(LAND_GEOJSON);
        let coastline_vertices = build_geojson_lines(COASTLINE_GEOJSON, 3, 4_200.0);
        let border_vertices = build_geojson_lines(BORDERS_GEOJSON, 2, 3_800.0);
        let graticule_vertices = build_graticule();
        let shipping_lane_vertices = build_shipping_lanes();
        let (cable_vertices, cables) = build_submarine_cables(CABLES_GEOJSON);
        let landing_stations = build_landing_stations(LANDING_POINTS_GEOJSON);
        let map_labels = build_map_labels();

        log::info!(
            "GeoDataset ready: ocean_tris={}, land_tris={}, coast_segs={}, border_segs={}, cable_segs={}, cables={}, stations={}, labels={}",
            ocean_indices.len() / 3,
            land_indices.len() / 3,
            coastline_vertices.len() / 2,
            border_vertices.len() / 2,
            cable_vertices.len() / 2,
            cables.len(),
            landing_stations.len(),
            map_labels.len(),
        );

        Self {
            ocean_vertices,
            ocean_indices,
            land_vertices,
            land_indices,
            coastline_vertices,
            border_vertices,
            graticule_vertices,
            shipping_lane_vertices,
            cable_vertices,
            landing_stations,
            cables,
            map_labels,
        }
    }
}

fn build_wgs84_ocean_sphere(lon_segs: usize, lat_segs: usize) -> (Vec<SurfaceVertex>, Vec<u32>) {
    let mut verts = Vec::with_capacity((lon_segs + 1) * (lat_segs + 1));
    let mut indices = Vec::with_capacity(lon_segs * lat_segs * 6);

    for iy in 0..=lat_segs {
        let v = iy as f64 / lat_segs as f64;
        let lat = -90.0 + v * 180.0;
        for ix in 0..=lon_segs {
            let u = ix as f64 / lon_segs as f64;
            let lon = -180.0 + u * 360.0;
            let p = geodetic_to_world_vec3(lat, lon, 0.0);
            let n = p.normalize();
            let flat = geodetic_to_flat_vec2(lat, lon);
            verts.push(SurfaceVertex {
                pos_globe: p.to_array(),
                normal_globe: n.to_array(),
                pos_flat: flat.to_array(),
                lon_lat: [lon as f32, lat as f32],
                surface_kind: 0.0,
                _pad: 0.0,
            });
        }
    }

    let stride = (lon_segs + 1) as u32;
    for iy in 0..lat_segs as u32 {
        for ix in 0..lon_segs as u32 {
            let a = iy * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            // Counter-clockwise when viewed from outside (+X/+Y/-Z)
            indices.extend_from_slice(&[a, b, d, a, d, c]);
        }
    }
    (verts, indices)
}

/// Triangulate Natural Earth land polygons using earcutr, then adaptively subdivide
/// any triangle edge longer than `MAX_EDGE_DEG` so continents hug the 3D WGS-84 ellipsoid tightly.
fn build_land_mesh(bytes: &[u8]) -> (Vec<SurfaceVertex>, Vec<u32>) {
    let mut verts: Vec<SurfaceVertex> = Vec::with_capacity(90_000);
    let mut indices: Vec<u32> = Vec::with_capacity(180_000);

    let root: Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(e) => {
            log::error!("Failed to parse land.geojson: {e}");
            return (verts, indices);
        }
    };

    let Some(features) = root.get("features").and_then(|v| v.as_array()) else {
        return (verts, indices);
    };

    for feat in features {
        let Some(geom) = feat.get("geometry") else { continue };
        let gtype = geom.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let Some(coords) = geom.get("coordinates").and_then(|v| v.as_array()) else {
            continue;
        };

        match gtype {
            "Polygon" => triangulate_polygon(coords, &mut verts, &mut indices),
            "MultiPolygon" => {
                for poly in coords {
                    if let Some(rings) = poly.as_array() {
                        triangulate_polygon(rings, &mut verts, &mut indices);
                    }
                }
            }
            _ => {}
        }
    }

    (verts, indices)
}

fn triangulate_polygon(rings: &[Value], verts: &mut Vec<SurfaceVertex>, indices: &mut Vec<u32>) {
    let mut flat_coords: Vec<f64> = Vec::new();
    let mut hole_indices: Vec<usize> = Vec::new();

    for (ring_idx, ring_val) in rings.iter().enumerate() {
        let Some(ring) = ring_val.as_array() else { continue };
        if ring.len() < 3 {
            continue;
        }
        if ring_idx > 0 {
            hole_indices.push(flat_coords.len() / 2);
        }
        // Drop closing duplicate vertex if present
        let count = if ring.len() > 3 && ring.first() == ring.last() {
            ring.len() - 1
        } else {
            ring.len()
        };
        for pt in &ring[..count] {
            if let Some(arr) = pt.as_array() {
                if arr.len() >= 2 {
                    let lon = arr[0].as_f64().unwrap_or(0.0);
                    let lat = arr[1].as_f64().unwrap_or(0.0);
                    flat_coords.push(lon);
                    flat_coords.push(lat);
                }
            }
        }
    }

    if flat_coords.len() < 6 {
        return;
    }

    let Ok(tri_indices) = earcutr::earcut(&flat_coords, &hole_indices, 2) else {
        return;
    };

    // Recursively subdivide large triangles so they conform smoothly to WGS-84 curvature
    let mut work_stack: Vec<([f64; 2], [f64; 2], [f64; 2], u8)> = Vec::with_capacity(64);
    for tri in tri_indices.chunks_exact(3) {
        let a = [flat_coords[tri[0] * 2], flat_coords[tri[0] * 2 + 1]];
        let b = [flat_coords[tri[1] * 2], flat_coords[tri[1] * 2 + 1]];
        let c = [flat_coords[tri[2] * 2], flat_coords[tri[2] * 2 + 1]];
        work_stack.push((a, b, c, 0));

        while let Some((p0, p1, p2, depth)) = work_stack.pop() {
            let d01 = edge_len_deg(p0, p1);
            let d12 = edge_len_deg(p1, p2);
            let d20 = edge_len_deg(p2, p0);
            let max_d = d01.max(d12).max(d20);
            if max_d > 1.8 && depth < 9 {
                // Split longest edge to avoid sliver triangles and eliminate T-junction gaps gracefully
                if d01 >= d12 && d01 >= d20 {
                    let m = [(p0[0] + p1[0]) * 0.5, (p0[1] + p1[1]) * 0.5];
                    work_stack.push((p0, m, p2, depth + 1));
                    work_stack.push((m, p1, p2, depth + 1));
                } else if d12 >= d01 && d12 >= d20 {
                    let m = [(p1[0] + p2[0]) * 0.5, (p1[1] + p2[1]) * 0.5];
                    work_stack.push((p0, p1, m, depth + 1));
                    work_stack.push((p0, m, p2, depth + 1));
                } else {
                    let m = [(p2[0] + p0[0]) * 0.5, (p2[1] + p0[1]) * 0.5];
                    work_stack.push((p0, p1, m, depth + 1));
                    work_stack.push((m, p1, p2, depth + 1));
                }
            } else {
                // Ensure consistent CCW winding in (lon, lat) -> outward normal on sphere
                let cross = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
                let base = verts.len() as u32;
                let (v0, v1, v2) = if cross >= 0.0 {
                    (p0, p1, p2)
                } else {
                    (p0, p2, p1)
                };
                verts.push(make_land_vertex(v0[0], v0[1]));
                verts.push(make_land_vertex(v1[0], v1[1]));
                verts.push(make_land_vertex(v2[0], v2[1]));
                indices.extend_from_slice(&[base, base + 1, base + 2]);
            }
        }
    }
}

#[inline]
fn edge_len_deg(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dl = a[0] - b[0];
    let dp = a[1] - b[1];
    (dl * dl + dp * dp).sqrt()
}

#[inline]
fn make_land_vertex(lon: f64, lat: f64) -> SurfaceVertex {
    // Lift land by 3.2km above WGS-84 reference ellipsoid so subdivided triangle interiors never dip beneath the ocean mesh
    let p = geodetic_to_world_vec3(lat, lon, 3_200.0);
    let n = p.normalize();
    let flat = geodetic_to_flat_vec2(lat, lon);
    SurfaceVertex {
        pos_globe: p.to_array(),
        normal_globe: n.to_array(),
        pos_flat: flat.to_array(),
        lon_lat: [lon as f32, lat as f32],
        surface_kind: 1.0,
        _pad: 0.0,
    }
}

fn build_geojson_lines(bytes: &[u8], kind: u32, alt_m: f64) -> Vec<LineVertex> {
    let mut out = Vec::with_capacity(60_000);
    let Ok(root) = serde_json::from_slice::<Value>(bytes) else {
        return out;
    };
    let Some(features) = root.get("features").and_then(|v| v.as_array()) else {
        return out;
    };

    for (idx, feat) in features.iter().enumerate() {
        let seed = ((idx as f32 * 0.618_034) % 1.0).abs();
        let Some(geom) = feat.get("geometry") else { continue };
        let gtype = geom.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let Some(coords) = geom.get("coordinates").and_then(|v| v.as_array()) else {
            continue;
        };
        match gtype {
            "LineString" => push_linestring(coords, kind, alt_m, seed, &mut out),
            "MultiLineString" => {
                for line in coords {
                    if let Some(arr) = line.as_array() {
                        push_linestring(arr, kind, alt_m, seed, &mut out);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Curated public design-capacity specs `(capacity_tbps, fiber_pairs, rfs_year, owners)` for major global trunks.
fn lookup_known_cable_spec(name: &str) -> Option<(f32, u8, u16, &'static str)> {
    let n = name.to_ascii_lowercase();
    let spec = if n.contains("amitie") || n.contains("amitié") {
        (400.0, 16, 2023, "Meta, Microsoft, Amazon, Orange, Vodafone")
    } else if n.contains("grace hopper") {
        (340.0, 16, 2022, "Google")
    } else if n.contains("bifrost") {
        (260.0, 12, 2025, "Meta, Keppel, Telin")
    } else if n.contains("echo") && !n.contains("echoes") {
        (144.0, 12, 2023, "Google, Meta")
    } else if n.contains("dunant") {
        (250.0, 12, 2021, "Google, Orange")
    } else if n.contains("marea") {
        (200.0, 8, 2018, "Microsoft, Meta, Telxius")
    } else if n.contains("peace cable") || n == "peace" {
        (192.0, 12, 2022, "PEACE Cable International (Hengtong)")
    } else if n.contains("2africa") {
        (180.0, 16, 2024, "Meta, China Mobile, MTN, Orange, STC, Vodafone")
    } else if n.contains("equiano") {
        (144.0, 12, 2023, "Google")
    } else if n.contains("plcn") || n.contains("pacific light") {
        (144.0, 6, 2022, "Google, Meta")
    } else if n.contains("sea-me-we 6") {
        (126.0, 10, 2025, "Singtel, Orange, Microsoft, Bharti Airtel, Telin")
    } else if n.contains("havfrue") || n.contains("aec-2") {
        (108.0, 6, 2020, "Google, Meta, Aqua Comms, Bulk")
    } else if n.contains("ellalink") {
        (100.0, 4, 2021, "EllaLink Consortium")
    } else if n.contains("curie") {
        (72.0, 4, 2019, "Google")
    } else if n.contains("monet") {
        (64.0, 6, 2017, "Google, Algar, Antel, Angola Cables")
    } else if n.contains("faster") {
        (60.0, 6, 2016, "Google, KDDI, Singtel, China Mobile, Global Transit")
    } else if n.contains("jupiter") {
        (60.0, 5, 2020, "Amazon, Meta, NTT, PCCW, PLDT, SoftBank")
    } else if n.contains("aae-1") {
        (40.0, 5, 2017, "AAE-1 Consortium (19 Global Carriers)")
    } else if n.contains("sea-me-we 5") {
        (38.0, 3, 2016, "SEA-ME-WE 5 Consortium")
    } else if n.contains("apollo") {
        (32.0, 4, 2003, "Vodafone")
    } else if n.contains("hibernia") || n.contains("aec-1") {
        (60.0, 6, 2015, "GTT / Aqua Comms")
    } else if n.contains("southern cross next") {
        (72.0, 4, 2022, "Spark NZ, Telstra, Singtel Optus, Verizon")
    } else if n.contains("indigo") {
        (36.0, 2, 2019, "Google, AARNet, Indosat, Singtel, SubPartners, Telstra")
    } else if n.contains("sjc2") {
        (144.0, 8, 2024, "China Mobile, Meta, KDDI, Singtel, Chunghwa")
    } else if n.contains("firmina") {
        (180.0, 12, 2024, "Google")
    } else {
        return None;
    };
    Some(spec)
}

fn estimate_linestring_km(pts: &[Value]) -> f32 {
    let mut km = 0.0_f64;
    let mut prev: Option<(f64, f64)> = None;
    for pt in pts {
        let Some(arr) = pt.as_array() else { continue };
        if arr.len() < 2 { continue; }
        let lon = arr[0].as_f64().unwrap_or(0.0);
        let lat = arr[1].as_f64().unwrap_or(0.0);
        if let Some((plon, plat)) = prev {
            if (lon - plon).abs() < 170.0 {
                let dlat = (lat - plat).to_radians();
                let dlon = (lon - plon).to_radians();
                let a = (dlat * 0.5).sin().powi(2)
                    + plat.to_radians().cos() * lat.to_radians().cos() * (dlon * 0.5).sin().powi(2);
                km += 2.0 * 6371.0 * a.sqrt().min(1.0).asin();
            }
        }
        prev = Some((lon, lat));
    }
    km as f32
}

fn build_submarine_cables(bytes: &[u8]) -> (Vec<LineVertex>, Vec<CableInfo>) {
    let mut out = Vec::with_capacity(80_000);
    let mut infos = Vec::with_capacity(750);
    let Ok(root) = serde_json::from_slice::<Value>(bytes) else {
        return (out, infos);
    };
    let Some(features) = root.get("features").and_then(|v| v.as_array()) else {
        return (out, infos);
    };

    for feat in features {
        let props = feat.get("properties");
        let name = props
            .and_then(|p| p.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("Submarine Fiber System")
            .to_string();

        let Some(geom) = feat.get("geometry") else { continue };
        let gtype = geom.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let Some(coords) = geom.get("coordinates").and_then(|v| v.as_array()) else {
            continue;
        };

        let length_km = match gtype {
            "LineString" => estimate_linestring_km(coords),
            "MultiLineString" => coords
                .iter()
                .filter_map(|l| l.as_array())
                .map(|a| estimate_linestring_km(a))
                .sum(),
            _ => 0.0,
        };

        let (capacity_tbps, fiber_pairs, rfs_year, owners, is_known) =
            if let Some((cap, fp, yr, own)) = lookup_known_cable_spec(&name) {
                (cap, fp, yr, own, true)
            } else if length_km > 6_000.0 {
                (48.0, 6, 2019, "International Consortium (Inferred Trunk)", false)
            } else if length_km > 1_500.0 {
                (24.0, 4, 2017, "Regional Subsea Consortium (Inferred)", false)
            } else {
                (8.0, 2, 2015, "Domestic / Coastal Fiber Link (Inferred)", false)
            };

        // Normalized capacity (0.12..1.0) drives optical pulse speed & luminance in lines.wgsl!
        let capacity_norm = ((capacity_tbps.ln() - 1.5) / 4.5).clamp(0.12, 1.0);

        if let Some(anchor) = props.and_then(|p| p.get("coordinates")).and_then(|v| v.as_array()) {
            if anchor.len() >= 2 {
                let alon = anchor[0].as_f64().unwrap_or(0.0);
                let alat = anchor[1].as_f64().unwrap_or(0.0);
                infos.push(CableInfo {
                    name,
                    anchor_lon: alon,
                    anchor_lat: alat,
                    pos_globe: geodetic_to_world_vec3(alat, alon, 4_300.0).to_array(),
                    pos_flat: geodetic_to_flat_vec2(alat, alon).to_array(),
                    length_km,
                    capacity_tbps,
                    fiber_pairs,
                    rfs_year,
                    owners,
                    redundancy_peers: 0,
                    is_capacity_known: is_known,
                    capacity_norm,
                });
            }
        }

        // Lift submarine cables slightly (900m) for crisp visibility over ocean/coast at planetary scale
        match gtype {
            "LineString" => push_linestring(coords, 5, 900.0, capacity_norm, &mut out),
            "MultiLineString" => {
                for line in coords {
                    if let Some(arr) = line.as_array() {
                        push_linestring(arr, 5, 900.0, capacity_norm, &mut out);
                    }
                }
            }
            _ => {}
        }
    }

    // Infer corridor redundancy / fallback peer count (cables anchored within ~3.5° of each other)
    let len = infos.len();
    for i in 0..len {
        let (la, lo) = (infos[i].anchor_lat, infos[i].anchor_lon);
        let mut peers = 0u16;
        for j in 0..len {
            if i == j { continue; }
            if (infos[j].anchor_lat - la).abs() < 3.5 && (infos[j].anchor_lon - lo).abs() < 4.5 {
                peers = peers.saturating_add(1);
            }
        }
        infos[i].redundancy_peers = peers;
    }

    (out, infos)
}

fn build_map_labels() -> Vec<MapLabel> {
    let entries: &[(&str, f64, f64, u8)] = &[
        // Tier 0: Major Sovereign Countries (clean overview cartography)
        ("UNITED STATES", 39.5, -98.5, 0), ("CANADA", 58.0, -106.0, 0), ("MEXICO", 23.6, -102.5, 0),
        ("BRAZIL", -11.5, -51.9, 0), ("ARGENTINA", -35.5, -64.0, 0), ("CHILE", -31.0, -71.0, 0),
        ("COLOMBIA", 4.5, -74.0, 0), ("PERU", -9.2, -75.0, 0), ("VENEZUELA", 6.5, -66.5, 0),
        ("GREENLAND", 72.0, -42.0, 0), ("UNITED KINGDOM", 54.5, -2.5, 0), ("IRELAND", 53.3, -8.2, 0),
        ("FRANCE", 46.6, 2.2, 0), ("SPAIN", 40.3, -3.7, 0), ("PORTUGAL", 39.5, -8.1, 0),
        ("GERMANY", 51.2, 10.4, 0), ("ITALY", 42.5, 12.6, 0), ("POLAND", 52.0, 19.3, 0),
        ("UKRAINE", 49.0, 31.4, 0), ("NORWAY", 61.5, 8.5, 0), ("SWEDEN", 62.0, 16.0, 0),
        ("FINLAND", 63.0, 26.0, 0), ("ICELAND", 64.9, -18.8, 0), ("TURKEY", 39.0, 35.2, 0),
        ("GREECE", 39.0, 22.0, 0), ("ROMANIA", 45.9, 25.0, 0), ("RUSSIA", 62.0, 96.0, 0),
        ("KAZAKHSTAN", 48.0, 67.0, 0), ("CHINA", 35.8, 104.2, 0), ("MONGOLIA", 46.8, 103.8, 0),
        ("INDIA", 21.5, 79.0, 0), ("PAKISTAN", 30.4, 69.3, 0), ("IRAN", 32.4, 53.7, 0),
        ("IRAQ", 33.2, 43.7, 0), ("SAUDI ARABIA", 24.0, 45.0, 0), ("EGYPT", 26.8, 30.8, 0),
        ("LIBYA", 27.0, 17.2, 0), ("ALGERIA", 28.0, 2.6, 0), ("MOROCCO", 31.8, -7.1, 0),
        ("NIGERIA", 9.1, 8.7, 0), ("ETHIOPIA", 9.1, 40.5, 0), ("KENYA", 0.2, 37.9, 0),
        ("DR CONGO", -3.0, 23.0, 0), ("ANGOLA", -11.2, 17.9, 0), ("SOUTH AFRICA", -29.0, 24.5, 0),
        ("MADAGASCAR", -19.0, 46.8, 0), ("SUDAN", 15.5, 30.2, 0), ("SOMALIA", 5.2, 46.2, 0),
        ("YEMEN", 15.6, 48.5, 0), ("OMAN", 21.5, 56.0, 0), ("AFGHANISTAN", 33.9, 67.7, 0),
        ("THAILAND", 15.8, 101.0, 0), ("VIETNAM", 15.8, 107.8, 0), ("MYANMAR", 21.5, 96.0, 0),
        ("INDONESIA", -2.0, 117.0, 0), ("MALAYSIA", 4.2, 102.0, 0), ("PHILIPPINES", 12.8, 122.0, 0),
        ("JAPAN", 36.2, 138.2, 0), ("SOUTH KOREA", 36.5, 127.8, 0), ("NORTH KOREA", 40.3, 127.5, 0),
        ("TAIWAN", 23.7, 121.0, 0), ("AUSTRALIA", -25.3, 134.0, 0), ("NEW ZEALAND", -41.5, 173.0, 0),
        ("PAPUA NEW GUINEA", -6.3, 144.0, 0),
        // Tier 1: Global Megacities & Capitals
        ("LONDON", 51.5074, -0.1278, 1), ("NEW YORK", 40.7128, -74.0060, 1),
        ("WASHINGTON DC", 38.9072, -77.0369, 1), ("LOS ANGELES", 34.0522, -118.2437, 1),
        ("CHICAGO", 41.8781, -87.6298, 1), ("SAN FRANCISCO", 37.7749, -122.4194, 1),
        ("TORONTO", 43.6532, -79.3832, 1), ("MEXICO CITY", 19.4326, -99.1332, 1),
        ("SAO PAULO", -23.5505, -46.6333, 1), ("BUENOS AIRES", -34.6037, -58.3816, 1),
        ("PARIS", 48.8566, 2.3522, 1), ("BERLIN", 52.5200, 13.4050, 1),
        ("MADRID", 40.4168, -3.7038, 1), ("ROME", 41.9028, 12.4964, 1),
        ("AMSTERDAM", 52.3676, 4.9041, 1), ("FRANKFURT", 50.1109, 8.6821, 1),
        ("KYIV", 50.4501, 30.5234, 1), ("MOSCOW", 55.7558, 37.6173, 1),
        ("ISTANBUL", 41.0082, 28.9784, 1), ("CAIRO", 30.0444, 31.2357, 1),
        ("DUBAI", 25.2048, 55.2708, 1), ("RIYADH", 24.7136, 46.6753, 1),
        ("TEHRAN", 35.6892, 51.3890, 1), ("MUMBAI", 19.0760, 72.8777, 1),
        ("NEW DELHI", 28.6139, 77.2090, 1), ("SINGAPORE", 1.3521, 103.8198, 1),
        ("BANGKOK", 13.7563, 100.5018, 1), ("HONG KONG", 22.3193, 114.1694, 1),
        ("BEIJING", 39.9042, 116.4074, 1), ("SHANGHAI", 31.2304, 121.4737, 1),
        ("TAIPEI", 25.0330, 121.5654, 1), ("SEOUL", 37.5665, 126.9780, 1),
        ("TOKYO", 35.6762, 139.6503, 1), ("SYDNEY", -33.8688, 151.2093, 1),
        ("AUCKLAND", -36.8485, 174.7633, 1), ("JOHANNESBURG", -26.2041, 28.0473, 1),
        ("LAGOS", 6.5244, 3.3792, 1), ("NAIROBI", -1.2921, 36.8219, 1),
        // Tier 2: Regional Hubs
        ("MIAMI", 25.7617, -80.1918, 2), ("SEATTLE", 47.6062, -122.3321, 2),
        ("HOUSTON", 29.7604, -95.3698, 2), ("DENVER", 39.7392, -104.9903, 2),
        ("VANCOUVER", 49.2827, -123.1207, 2), ("BOGOTA", 4.7110, -74.0721, 2),
        ("LIMA", -12.0464, -77.0428, 2), ("SANTIAGO", -33.4489, -70.6693, 2),
        ("LISBON", 38.7223, -9.1393, 2), ("DUBLIN", 53.3498, -6.2603, 2),
        ("STOCKHOLM", 59.3293, 18.0686, 2), ("OSLO", 59.9139, 10.7522, 2),
        ("HELSINKI", 60.1699, 24.9384, 2), ("WARSAW", 52.2297, 21.0122, 2),
        ("ATHENS", 37.9838, 23.7275, 2), ("TEL AVIV", 32.0853, 34.7818, 2),
        ("DOHA", 25.2854, 51.5310, 2), ("BENGALURU", 12.9716, 77.5946, 2),
        ("JAKARTA", -6.2088, 106.8456, 2), ("MANILA", 14.5995, 120.9842, 2),
        ("OSAKA", 34.6937, 135.5023, 2), ("MELBOURNE", -37.8136, 144.9631, 2),
        ("PERTH", -31.9505, 115.8605, 2), ("CAPE TOWN", -33.9249, 18.4241, 2),
        ("HONOLULU", 21.3069, -157.8583, 2), ("ANCHORAGE", 61.2181, -149.9003, 2),
        ("REYKJAVIK", 64.1466, -21.9426, 2),
    ];

    entries
        .iter()
        .map(|&(name, lat, lon, tier)| MapLabel {
            name,
            lat,
            lon,
            pos_globe: geodetic_to_world_vec3(lat, lon, 4_500.0).to_array(),
            pos_flat: geodetic_to_flat_vec2(lat, lon).to_array(),
            tier,
        })
        .collect()
}

fn push_linestring(
    pts: &[Value],
    kind: u32,
    alt_m: f64,
    seed: f32,
    out: &mut Vec<LineVertex>,
) {
    let mut prev: Option<(f64, f64)> = None;
    let mut phase = 0.0f32;

    for pt in pts {
        let Some(arr) = pt.as_array() else { continue };
        if arr.len() < 2 {
            continue;
        }
        let lon = arr[0].as_f64().unwrap_or(0.0);
        let lat = arr[1].as_f64().unwrap_or(0.0);

        if let Some((plon, plat)) = prev {
            // Skip antimeridian wrap jumps so 2D MCTL projection stays 100% crisp without horizontal streaks
            if (lon - plon).abs() < 170.0 {
                let d = ((lon - plon).powi(2) + (lat - plat).powi(2)).sqrt();
                let steps = ((d / 2.5).ceil() as usize).clamp(1, 24);
                for s in 0..steps {
                    let t0 = s as f64 / steps as f64;
                    let t1 = (s + 1) as f64 / steps as f64;
                    let lon0 = plon + (lon - plon) * t0;
                    let lat0 = plat + (lat - plat) * t0;
                    let lon1 = plon + (lon - plon) * t1;
                    let lat1 = plat + (lat - plat) * t1;
                    let seg_len = (d / steps as f64) as f32;

                    let p0 = geodetic_to_world_vec3(lat0, lon0, alt_m);
                    let f0 = geodetic_to_flat_vec2(lat0, lon0);
                    let p1 = geodetic_to_world_vec3(lat1, lon1, alt_m);
                    let f1 = geodetic_to_flat_vec2(lat1, lon1);

                    out.push(LineVertex {
                        pos_globe: p0.to_array(),
                        pos_flat: f0.to_array(),
                        phase,
                        kind,
                        seed,
                    });
                    phase += seg_len * 0.08;
                    out.push(LineVertex {
                        pos_globe: p1.to_array(),
                        pos_flat: f1.to_array(),
                        phase,
                        kind,
                        seed,
                    });
                }
            }
        }
        prev = Some((lon, lat));
    }
}

fn build_landing_stations(bytes: &[u8]) -> Vec<LandingStation> {
    let mut stations = Vec::with_capacity(1800);

    // Major global Tier-1 Internet Exchange Points (IXPs) — highlighted brightly
    let tier1_ixps: &[(&str, f64, f64)] = &[
        ("DE-CIX Frankfurt", 50.1109, 8.6821),
        ("AMS-IX Amsterdam", 52.3676, 4.9041),
        ("LINX London", 51.5074, -0.1278),
        ("Equinix Ashburn (US-East)", 39.0438, -77.4874),
        ("Equinix Silicon Valley", 37.3382, -121.8863),
        ("NYIIX New York", 40.7128, -74.0060),
        ("NAP of the Americas Miami", 25.7617, -80.1918),
        ("IX.br São Paulo", -23.5505, -46.6333),
        ("Equinix Tokyo (JPIX)", 35.6762, 139.6503),
        ("SGIX Singapore", 1.3521, 103.8198),
        ("HKIX Hong Kong", 22.3193, 114.1694),
        ("Equinix Sydney", -33.8688, 151.2093),
        ("NAPAfrica Johannesburg", -26.2041, 28.0473),
        ("UAE-IX Dubai", 25.2048, 55.2708),
        ("DE-CIX Mumbai", 19.0760, 72.8777),
        ("France-IX Paris", 48.8566, 2.3522),
        ("KINX Seoul", 37.5665, 126.9780),
        ("SIX Seattle", 47.6062, -122.3321),
    ];
    for &(name, lat, lon) in tier1_ixps {
        stations.push(LandingStation {
            name: name.to_string(),
            lat,
            lon,
            is_ixp: true,
            pos_globe: geodetic_to_world_vec3(lat, lon, 4_400.0).to_array(),
            pos_flat: geodetic_to_flat_vec2(lat, lon).to_array(),
        });
    }

    if let Ok(root) = serde_json::from_slice::<Value>(bytes) {
        if let Some(features) = root.get("features").and_then(|v| v.as_array()) {
            for feat in features {
                let name = feat
                    .get("properties")
                    .and_then(|p| p.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Cable Landing Station")
                    .to_string();
                if let Some(coords) = feat
                    .get("geometry")
                    .and_then(|g| g.get("coordinates"))
                    .and_then(|v| v.as_array())
                {
                    if coords.len() >= 2 {
                        let lon = coords[0].as_f64().unwrap_or(0.0);
                        let lat = coords[1].as_f64().unwrap_or(0.0);
                        stations.push(LandingStation {
                            name,
                            lon,
                            lat,
                            is_ixp: false,
                            pos_globe: geodetic_to_world_vec3(lat, lon, 4_400.0).to_array(),
                            pos_flat: geodetic_to_flat_vec2(lat, lon).to_array(),
                        });
                    }
                }
            }
        }
    }
    stations
}

/// Build tactical MCTL lat/lon graticule lines (15° spacing + Equator/Prime Meridian/Tropics).
fn build_graticule() -> Vec<LineVertex> {
    let mut out = Vec::with_capacity(14_000);
    let alt = 450.0;

    // Parallels every 15 degrees
    for lat_i in (-75..=75).step_by(15) {
        let lat = lat_i as f64;
        let kind = if lat_i == 0 { 1 } else { 0 };
        for lon_i in (-180..180).step_by(3) {
            let lon0 = lon_i as f64;
            let lon1 = (lon_i + 3) as f64;
            push_seg(&mut out, lat, lon0, lat, lon1, alt, kind, 0.0, 0.0, 0.0);
        }
    }
    // Tropics & Polar Circles (subtle major lines)
    for &lat in &[23.436, -23.436, 66.564, -66.564] {
        for lon_i in (-180..180).step_by(4) {
            push_seg(&mut out, lat, lon_i as f64, lat, (lon_i + 4) as f64, alt, 0, 0.0, 0.0, 0.5);
        }
    }

    // Meridians every 15 degrees
    for lon_i in (-180..=180).step_by(15) {
        let lon = lon_i as f64;
        let kind = if lon_i == 0 || lon_i == -180 || lon_i == 180 { 1 } else { 0 };
        for lat_i in (-84..84).step_by(3) {
            let lat0 = lat_i as f64;
            let lat1 = (lat_i + 3) as f64;
            push_seg(&mut out, lat0, lon, lat1, lon, alt, kind, 0.0, 0.0, 0.0);
        }
    }
    out
}

/// Build real-world global maritime shipping corridors (AIS global shipping lane trunk routes).
fn build_shipping_lanes() -> Vec<LineVertex> {
    let mut out = Vec::with_capacity(8_000);

    // Accurate major global maritime trade corridors (lat, lon)
    let corridors: &[&[(f64, f64)]] = &[
        // 1. East Asia -> Malacca -> Indian Ocean -> Bab el-Mandeb -> Suez -> Mediterranean -> English Channel -> Rotterdam
        &[
            (31.2, 121.8), (29.5, 122.4), (24.5, 119.5), (21.5, 114.5), (14.5, 111.5),
            (6.5, 105.0), (1.25, 103.85), (3.0, 100.8), (6.0, 96.5), (5.8, 80.5),
            (11.5, 60.0), (12.6, 43.4), (20.5, 38.5), (27.8, 33.8), (30.0, 32.55),
            (31.3, 32.3), (34.5, 24.0), (36.5, 15.0), (37.5, 5.0), (36.0, -5.5),
            (37.0, -9.2), (43.5, -9.5), (49.5, -5.0), (50.8, 1.3), (52.0, 4.0), (53.9, 8.6),
        ],
        // 2. East Asia -> Busan -> Tokyo -> Trans-Pacific Northern Arc -> Los Angeles / Long Beach
        &[
            (31.2, 121.8), (34.8, 129.0), (35.0, 140.0), (40.0, 152.0), (44.0, 168.0),
            (45.5, 179.5),
        ],
        &[
            (45.5, -179.5), (44.0, -162.0), (40.0, -142.0), (36.5, -126.0), (33.7, -118.2),
        ],
        // 3. East Asia -> Trans-Pacific Southern Route -> Panama Canal
        &[
            (22.0, 114.5), (21.0, 125.0), (19.0, 145.0), (18.0, 168.0), (17.5, 179.5),
        ],
        &[
            (17.5, -179.5), (16.0, -155.0), (14.0, -128.0), (11.0, -100.0), (8.9, -79.5),
        ],
        // 4. Trans-Atlantic: English Channel / Rotterdam -> New York / Norfolk / Savannah
        &[
            (49.5, -5.0), (49.0, -15.0), (47.5, -30.0), (44.5, -48.0), (41.5, -65.0),
            (40.5, -73.8), (36.8, -75.8), (32.0, -80.5), (25.8, -80.0),
        ],
        // 5. Europe -> Panama Canal -> US West Coast
        &[
            (36.0, -5.5), (30.0, -25.0), (22.0, -50.0), (16.0, -68.0), (9.4, -79.9),
        ],
        &[
            (8.9, -79.5), (14.5, -94.0), (22.0, -110.0), (33.7, -118.2), (37.8, -122.5),
            (48.3, -124.7),
        ],
        // 6. Cape of Good Hope Route (Europe <-> West Africa <-> South Africa <-> Indian Ocean / Malacca)
        &[
            (36.0, -9.5), (25.0, -17.5), (14.5, -18.0), (4.0, -10.0), (-15.0, 5.0),
            (-34.5, 18.2), (-35.2, 20.5), (-29.8, 31.2), (-15.0, 48.0), (0.0, 75.0), (6.0, 96.5),
        ],
        // 7. Persian Gulf (Strait of Hormuz) -> Indian Ocean Trunk
        &[
            (29.0, 49.0), (26.5, 56.4), (24.5, 58.5), (18.0, 63.0), (11.5, 60.0),
        ],
        &[
            (24.5, 58.5), (19.0, 72.5), (10.0, 76.0), (5.8, 80.5),
        ],
        // 8. South America East Coast (Santos / Buenos Aires) -> Europe & North America
        &[
            (-34.8, -56.0), (-24.0, -46.2), (-8.0, -34.5), (5.0, -30.0), (20.0, -22.0), (36.0, -9.5),
        ],
        &[
            (-8.0, -34.5), (6.0, -50.0), (18.0, -65.0), (25.8, -80.0),
        ],
        // 9. Australia (Sydney / Melbourne / Perth) -> Singapore & East Asia
        &[
            (-37.9, 144.9), (-34.0, 151.3), (-20.0, 152.0), (-5.0, 138.0), (10.0, 128.0), (24.5, 119.5),
        ],
        &[
            (-32.0, 115.6), (-18.0, 110.0), (-6.0, 105.5), (1.25, 103.85),
        ],
        // 10. North Sea & Baltic Sea (links into Digitraffic live AIS!)
        &[
            (52.0, 4.0), (55.5, 6.5), (57.8, 10.6), (55.5, 12.7), (56.0, 17.5), (59.5, 21.0),
            (60.1, 24.9),
        ],
    ];

    for (idx, path) in corridors.iter().enumerate() {
        let seed = ((idx as f32 * 0.293) % 1.0).abs();
        let mut phase = 0.0f32;
        for seg in path.windows(2) {
            let (lat0, lon0) = seg[0];
            let (lat1, lon1) = seg[1];
            let d = ((lat1 - lat0).powi(2) + (lon1 - lon0).powi(2)).sqrt();
            let steps = ((d / 2.0).ceil() as usize).clamp(1, 20);
            for s in 0..steps {
                let t0 = s as f64 / steps as f64;
                let t1 = (s + 1) as f64 / steps as f64;
                let a_lat = lat0 + (lat1 - lat0) * t0;
                let a_lon = lon0 + (lon1 - lon0) * t0;
                let b_lat = lat0 + (lat1 - lat0) * t1;
                let b_lon = lon0 + (lon1 - lon0) * t1;
                let seg_advance = (d / steps as f64) as f32 * 0.25;
                push_seg(&mut out, a_lat, a_lon, b_lat, b_lon, 600.0, 4, phase, phase + seg_advance, seed);
                phase += seg_advance;
            }
        }
    }

    out
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn push_seg(
    out: &mut Vec<LineVertex>,
    lat0: f64,
    lon0: f64,
    lat1: f64,
    lon1: f64,
    alt_m: f64,
    kind: u32,
    phase0: f32,
    phase1: f32,
    seed: f32,
) {
    let p0 = geodetic_to_world_vec3(lat0, lon0, alt_m);
    let f0 = geodetic_to_flat_vec2(lat0, lon0);
    let p1 = geodetic_to_world_vec3(lat1, lon1, alt_m);
    let f1 = geodetic_to_flat_vec2(lat1, lon1);
    out.push(LineVertex {
        pos_globe: p0.to_array(),
        pos_flat: f0.to_array(),
        phase: phase0,
        kind,
        seed,
    });
    out.push(LineVertex {
        pos_globe: p1.to_array(),
        pos_flat: f1.to_array(),
        phase: phase1,
        kind,
        seed,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_enriched_cables_and_progressive_map_labels() {
        let geo = GeoDataset::build_embedded();
        assert!(geo.cables.len() > 100);
        assert!(geo.cables.iter().any(|c| c.is_capacity_known && c.capacity_tbps >= 100.0));
        assert!(geo.cables.iter().all(|c| c.capacity_tbps > 0.0 && c.capacity_norm > 0.0));
        assert!(geo.map_labels.iter().any(|l| l.tier == 0));
        assert!(geo.map_labels.iter().any(|l| l.tier == 1));
    }
}
