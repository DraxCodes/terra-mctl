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
pub const RAILWAYS_GEOJSON: &[u8] = include_bytes!("../assets/geo/railways.geojson");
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
    /// 0 = Country, 1 = Major World Capital / Megacity, 2 = Major Regional City,
    /// 3 = Secondary Regional City, 4 = Major Ocean / Sea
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
    pub railway_vertices: Vec<LineVertex>,
    pub landing_stations: Vec<LandingStation>,
    pub cables: Vec<CableInfo>,
    pub map_labels: Vec<MapLabel>,
}

impl GeoDataset {
    pub fn build_embedded() -> Self {
        let (ocean_vertices, ocean_indices) = build_wgs84_ocean_sphere(256, 128);
        let (land_vertices, land_indices) = build_land_mesh(LAND_GEOJSON);
        let coastline_vertices = build_geojson_lines(COASTLINE_GEOJSON, 3, 4_200.0);
        let border_vertices = build_geojson_lines(BORDERS_GEOJSON, 2, 3_800.0);
        let graticule_vertices = build_graticule();
        let shipping_lane_vertices = build_shipping_lanes();
        let (cable_vertices, cables) = build_submarine_cables(CABLES_GEOJSON);
        let railway_vertices = build_geojson_lines(RAILWAYS_GEOJSON, 13, 4_050.0);
        let landing_stations = build_landing_stations(LANDING_POINTS_GEOJSON);
        let map_labels = build_map_labels();

        log::info!(
            "GeoDataset ready: ocean_tris={}, land_tris={}, coast_segs={}, border_segs={}, cable_segs={}, rail_segs={}, cables={}, stations={}, labels={}",
            ocean_indices.len() / 3,
            land_indices.len() / 3,
            coastline_vertices.len() / 2,
            border_vertices.len() / 2,
            cable_vertices.len() / 2,
            railway_vertices.len() / 2,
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
            railway_vertices,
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
        // ====================================================================
        // Tier 0: Sovereign Countries & Major Territories (~140 worldwide)
        // ====================================================================
        // North & Central America + Caribbean
        ("UNITED STATES", 39.5, -98.5, 0), ("CANADA", 58.0, -106.0, 0), ("MEXICO", 23.6, -102.5, 0),
        ("GREENLAND", 72.0, -42.0, 0), ("CUBA", 21.5, -79.5, 0), ("GUATEMALA", 15.6, -90.3, 0),
        ("HONDURAS", 14.8, -86.5, 0), ("NICARAGUA", 12.9, -85.2, 0), ("COSTA RICA", 9.9, -84.0, 0),
        ("PANAMA", 8.6, -80.1, 0), ("DOMINICAN REP.", 18.9, -70.4, 0), ("HAITI", 19.0, -72.5, 0),
        ("JAMAICA", 18.1, -77.3, 0), ("PUERTO RICO", 18.2, -66.5, 0),
        // South America
        ("BRAZIL", -11.5, -51.9, 0), ("ARGENTINA", -35.5, -64.0, 0), ("CHILE", -31.0, -71.0, 0),
        ("COLOMBIA", 4.5, -74.0, 0), ("PERU", -9.2, -75.0, 0), ("VENEZUELA", 6.5, -66.5, 0),
        ("ECUADOR", -1.5, -78.4, 0), ("BOLIVIA", -16.7, -64.7, 0), ("PARAGUAY", -23.4, -58.4, 0),
        ("URUGUAY", -32.8, -56.0, 0), ("GUYANA", 4.9, -58.9, 0), ("SURINAME", 4.0, -56.0, 0),
        // Europe (complete coverage from Iceland & Iberia to Balkans & Baltics)
        ("UNITED KINGDOM", 54.6, -2.5, 0), ("IRELAND", 53.3, -8.2, 0), ("ICELAND", 64.9, -18.8, 0),
        ("FRANCE", 46.6, 2.2, 0), ("SPAIN", 40.3, -3.7, 0), ("PORTUGAL", 39.6, -8.1, 0),
        ("BELGIUM", 50.6, 4.6, 0), ("NETHERLANDS", 52.3, 5.4, 0), ("SWITZERLAND", 46.8, 8.2, 0),
        ("GERMANY", 51.2, 10.4, 0), ("AUSTRIA", 47.6, 14.1, 0), ("ITALY", 42.6, 12.6, 0),
        ("DENMARK", 56.1, 9.5, 0), ("NORWAY", 61.5, 8.5, 0), ("SWEDEN", 62.0, 16.0, 0),
        ("FINLAND", 63.0, 26.0, 0), ("POLAND", 52.0, 19.3, 0), ("CZECHIA", 49.8, 15.5, 0),
        ("SLOVAKIA", 48.7, 19.5, 0), ("HUNGARY", 47.2, 19.4, 0), ("ROMANIA", 45.9, 25.0, 0),
        ("BULGARIA", 42.7, 25.4, 0), ("GREECE", 39.2, 22.0, 0), ("CROATIA", 45.3, 15.8, 0),
        ("SLOVENIA", 46.1, 14.8, 0), ("BOSNIA", 44.0, 17.8, 0), ("SERBIA", 44.1, 20.9, 0),
        ("ALBANIA", 41.1, 20.0, 0), ("N. MACEDONIA", 41.6, 21.7, 0), ("ESTONIA", 58.7, 25.4, 0),
        ("LATVIA", 56.9, 24.8, 0), ("LITHUANIA", 55.3, 23.9, 0), ("BELARUS", 53.7, 27.9, 0),
        ("UKRAINE", 49.0, 31.4, 0), ("MOLDOVA", 47.2, 28.5, 0), ("CYPRUS", 35.1, 33.4, 0),
        // Eurasia, Middle East & Central Asia
        ("RUSSIA", 62.0, 96.0, 0), ("TURKEY", 39.0, 35.2, 0), ("GEORGIA", 42.2, 43.5, 0),
        ("ARMENIA", 40.1, 44.9, 0), ("AZERBAIJAN", 40.3, 47.7, 0), ("KAZAKHSTAN", 48.0, 67.0, 0),
        ("UZBEKISTAN", 41.4, 64.6, 0), ("TURKMENISTAN", 39.0, 59.5, 0), ("KYRGYZSTAN", 41.4, 74.6, 0),
        ("TAJIKISTAN", 38.9, 71.2, 0), ("SYRIA", 35.0, 38.5, 0), ("IRAQ", 33.2, 43.7, 0),
        ("IRAN", 32.4, 53.7, 0), ("JORDAN", 31.2, 36.6, 0), ("ISRAEL", 31.4, 35.0, 0),
        ("LEBANON", 33.9, 35.8, 0), ("SAUDI ARABIA", 24.0, 45.0, 0), ("UAE", 24.0, 54.0, 0),
        ("OMAN", 21.5, 56.0, 0), ("YEMEN", 15.6, 48.5, 0), ("KUWAIT", 29.4, 47.5, 0),
        ("QATAR", 25.3, 51.2, 0), ("AFGHANISTAN", 33.9, 67.7, 0), ("PAKISTAN", 30.4, 69.3, 0),
        // South, East & Southeast Asia + Oceania
        ("INDIA", 21.5, 79.0, 0), ("NEPAL", 28.4, 84.1, 0), ("BANGLADESH", 23.7, 90.4, 0),
        ("SRI LANKA", 7.9, 80.7, 0), ("CHINA", 35.8, 104.2, 0), ("MONGOLIA", 46.8, 103.8, 0),
        ("MYANMAR", 21.5, 96.0, 0), ("THAILAND", 15.8, 101.0, 0), ("LAOS", 19.3, 102.6, 0),
        ("CAMBODIA", 12.6, 104.9, 0), ("VIETNAM", 15.8, 107.8, 0), ("MALAYSIA", 4.2, 102.0, 0),
        ("INDONESIA", -2.0, 117.0, 0), ("PHILIPPINES", 12.8, 122.0, 0), ("TAIWAN", 23.7, 121.0, 0),
        ("SOUTH KOREA", 36.5, 127.8, 0), ("NORTH KOREA", 40.3, 127.5, 0), ("JAPAN", 36.2, 138.2, 0),
        ("AUSTRALIA", -25.3, 134.0, 0), ("NEW ZEALAND", -41.5, 173.0, 0), ("PAPUA NEW GUINEA", -6.3, 144.0, 0),
        // Africa
        ("MOROCCO", 31.8, -7.1, 0), ("ALGERIA", 28.0, 2.6, 0), ("TUNISIA", 34.0, 9.5, 0),
        ("LIBYA", 27.0, 17.2, 0), ("EGYPT", 26.8, 30.8, 0), ("MAURITANIA", 20.3, -10.5, 0),
        ("MALI", 17.6, -4.0, 0), ("NIGER", 17.6, 8.1, 0), ("CHAD", 15.5, 18.7, 0),
        ("SUDAN", 15.5, 30.2, 0), ("SOUTH SUDAN", 7.3, 30.2, 0), ("SENEGAL", 14.5, -14.5, 0),
        ("GUINEA", 10.4, -10.8, 0), ("IVORY COAST", 7.6, -5.5, 0), ("GHANA", 7.9, -1.2, 0),
        ("NIGERIA", 9.1, 8.7, 0), ("CAMEROON", 5.7, 12.7, 0), ("ETHIOPIA", 9.1, 40.5, 0),
        ("SOMALIA", 5.2, 46.2, 0), ("KENYA", 0.2, 37.9, 0), ("UGANDA", 1.4, 32.3, 0),
        ("TANZANIA", -6.4, 34.9, 0), ("DR CONGO", -3.0, 23.0, 0), ("CONGO", -0.8, 15.4, 0),
        ("GABON", -0.8, 11.7, 0), ("ANGOLA", -11.2, 17.9, 0), ("ZAMBIA", -13.5, 27.8, 0),
        ("MOZAMBIQUE", -18.7, 35.5, 0), ("ZIMBABWE", -19.0, 29.2, 0), ("NAMIBIA", -22.6, 17.2, 0),
        ("BOTSWANA", -22.3, 24.7, 0), ("SOUTH AFRICA", -29.0, 24.5, 0), ("MADAGASCAR", -19.0, 46.8, 0),

        // ====================================================================
        // Tier 1: Global Megacities & Sovereign Capitals (< 12,500 km)
        // ====================================================================
        ("LONDON", 51.5074, -0.1278, 1), ("PARIS", 48.8566, 2.3522, 1),
        ("BERLIN", 52.5200, 13.4050, 1), ("MADRID", 40.4168, -3.7038, 1),
        ("ROME", 41.9028, 12.4964, 1), ("AMSTERDAM", 52.3676, 4.9041, 1),
        ("BRUSSELS", 50.8503, 4.3517, 1), ("VIENNA", 48.2082, 16.3738, 1),
        ("PRAGUE", 50.0755, 14.4378, 1), ("WARSAW", 52.2297, 21.0122, 1),
        ("STOCKHOLM", 59.3293, 18.0686, 1), ("OSLO", 59.9139, 10.7522, 1),
        ("COPENHAGEN", 55.6761, 12.5683, 1), ("HELSINKI", 60.1699, 24.9384, 1),
        ("DUBLIN", 53.3498, -6.2603, 1), ("LISBON", 38.7223, -9.1393, 1),
        ("ATHENS", 37.9838, 23.7275, 1), ("BUDAPEST", 47.4979, 19.0402, 1),
        ("BUCHAREST", 44.4268, 26.1025, 1), ("KYIV", 50.4501, 30.5234, 1),
        ("MOSCOW", 55.7558, 37.6173, 1), ("ISTANBUL", 41.0082, 28.9784, 1),
        ("FRANKFURT", 50.1109, 8.6821, 1), ("ZURICH", 47.3769, 8.5417, 1),
        ("NEW YORK", 40.7128, -74.0060, 1), ("WASHINGTON DC", 38.9072, -77.0369, 1),
        ("LOS ANGELES", 34.0522, -118.2437, 1), ("CHICAGO", 41.8781, -87.6298, 1),
        ("SAN FRANCISCO", 37.7749, -122.4194, 1), ("TORONTO", 43.6532, -79.3832, 1),
        ("MEXICO CITY", 19.4326, -99.1332, 1), ("SAO PAULO", -23.5505, -46.6333, 1),
        ("BUENOS AIRES", -34.6037, -58.3816, 1), ("BOGOTA", 4.7110, -74.0721, 1),
        ("LIMA", -12.0464, -77.0428, 1), ("SANTIAGO", -33.4489, -70.6693, 1),
        ("CAIRO", 30.0444, 31.2357, 1), ("DUBAI", 25.2048, 55.2708, 1),
        ("RIYADH", 24.7136, 46.6753, 1), ("TEHRAN", 35.6892, 51.3890, 1),
        ("BAGHDAD", 33.3152, 44.3661, 1), ("ANKARA", 39.9334, 32.8597, 1),
        ("MUMBAI", 19.0760, 72.8777, 1), ("NEW DELHI", 28.6139, 77.2090, 1),
        ("DHAKA", 23.8103, 90.4125, 1), ("KARACHI", 24.8607, 67.0011, 1),
        ("SINGAPORE", 1.3521, 103.8198, 1), ("BANGKOK", 13.7563, 100.5018, 1),
        ("JAKARTA", -6.2088, 106.8456, 1), ("MANILA", 14.5995, 120.9842, 1),
        ("HONG KONG", 22.3193, 114.1694, 1), ("BEIJING", 39.9042, 116.4074, 1),
        ("SHANGHAI", 31.2304, 121.4737, 1), ("TAIPEI", 25.0330, 121.5654, 1),
        ("SEOUL", 37.5665, 126.9780, 1), ("TOKYO", 35.6762, 139.6503, 1),
        ("SYDNEY", -33.8688, 151.2093, 1), ("MELBOURNE", -37.8136, 144.9631, 1),
        ("AUCKLAND", -36.8485, 174.7633, 1), ("JOHANNESBURG", -26.2041, 28.0473, 1),
        ("LAGOS", 6.5244, 3.3792, 1), ("NAIROBI", -1.2921, 36.8219, 1),
        ("KINSHASA", -4.4419, 15.2663, 1), ("ADDIS ABABA", 9.0320, 38.7469, 1),

        // ====================================================================
        // Tier 2: Major Regional Cities & Economic Hubs (< 6,200 km)
        // ====================================================================
        // Europe
        ("MANCHESTER", 53.4808, -2.2426, 2), ("EDINBURGH", 55.9533, -3.1883, 2),
        ("BIRMINGHAM", 52.4862, -1.8904, 2), ("GLASGOW", 55.8642, -4.2518, 2),
        ("BELFAST", 54.5973, -5.9301, 2), ("BARCELONA", 41.3874, 2.1686, 2),
        ("VALENCIA", 39.4699, -0.3763, 2), ("SEVILLE", 37.3891, -5.9845, 2),
        ("PORTO", 41.1579, -8.6291, 2), ("LYON", 45.7640, 4.8357, 2),
        ("MARSEILLE", 43.2965, 5.3698, 2), ("BORDEAUX", 44.8378, -0.5792, 2),
        ("TOULOUSE", 43.6047, 1.4442, 2), ("MILAN", 45.4642, 9.1900, 2),
        ("NAPLES", 40.8518, 14.2681, 2), ("VENICE", 45.4408, 12.3155, 2),
        ("MUNICH", 48.1351, 11.5820, 2), ("HAMBURG", 53.5511, 9.9937, 2),
        ("COLOGNE", 50.9375, 6.9603, 2), ("STUTTGART", 48.7758, 9.1829, 2),
        ("GENEVA", 46.2044, 6.1432, 2), ("ROTTERDAM", 51.9244, 4.4777, 2),
        ("ANTWERP", 51.2194, 4.4025, 2), ("GOTHENBURG", 57.7089, 11.9746, 2),
        ("KRAKOW", 50.0647, 19.9450, 2), ("GDANSK", 54.3520, 18.6466, 2),
        ("SOFIA", 42.6977, 23.3219, 2), ("BELGRADE", 44.7866, 20.4489, 2),
        ("ZAGREB", 45.8150, 15.9819, 2), ("BRATISLAVA", 48.1486, 17.1077, 2),
        ("LJUBLJANA", 46.0569, 14.5058, 2), ("THESSALONIKI", 40.6401, 22.9444, 2),
        ("VILNIUS", 54.6872, 25.2797, 2), ("RIGA", 56.9496, 24.1052, 2),
        ("TALLINN", 59.4370, 24.7536, 2), ("MINSK", 53.9006, 27.5590, 2),
        ("REYKJAVIK", 64.1466, -21.9426, 2), ("ST. PETERSBURG", 59.9343, 30.3351, 2),
        ("ODESA", 46.4825, 30.7233, 2), ("LVIV", 49.8397, 24.0297, 2),
        ("IZMIR", 38.4237, 27.1428, 2), ("ANTALYA", 36.8969, 30.7133, 2),
        // North & South America
        ("BOSTON", 42.3601, -71.0589, 2), ("PHILADELPHIA", 39.9526, -75.1652, 2),
        ("MIAMI", 25.7617, -80.1918, 2), ("ATLANTA", 33.7490, -84.3880, 2),
        ("DALLAS", 32.7767, -96.7970, 2), ("HOUSTON", 29.7604, -95.3698, 2),
        ("DENVER", 39.7392, -104.9903, 2), ("PHOENIX", 33.4484, -112.0740, 2),
        ("SEATTLE", 47.6062, -122.3321, 2), ("DETROIT", 42.3314, -83.0458, 2),
        ("MINNEAPOLIS", 44.9778, -93.2650, 2), ("MONTREAL", 45.5017, -73.5673, 2),
        ("VANCOUVER", 49.2827, -123.1207, 2), ("CALGARY", 51.0447, -114.0719, 2),
        ("MONTERREY", 25.6866, -100.3161, 2), ("GUADALAJARA", 20.6597, -103.3496, 2),
        ("HAVANA", 23.1136, -82.3666, 2), ("PANAMA CITY", 8.9824, -79.5199, 2),
        ("RIO DE JANEIRO", -22.9068, -43.1729, 2), ("BRASILIA", -15.7975, -47.8919, 2),
        ("MEDELLIN", 6.2442, -75.5812, 2), ("CARACAS", 10.4806, -66.9036, 2),
        ("QUITO", -0.1807, -78.4678, 2), ("MONTEVIDEO", -34.9011, -56.1645, 2),
        ("HONOLULU", 21.3069, -157.8583, 2), ("ANCHORAGE", 61.2181, -149.9003, 2),
        // Middle East, Africa, Asia & Oceania
        ("TEL AVIV", 32.0853, 34.7818, 2), ("DOHA", 25.2854, 51.5310, 2),
        ("ABU DHABI", 24.4539, 54.3773, 2), ("JEDDAH", 21.4858, 39.1925, 2),
        ("MUSCAT", 23.5880, 58.3829, 2), ("AMMAN", 31.9454, 35.9284, 2),
        ("BAKU", 40.4093, 49.8671, 2), ("TBILISI", 41.7151, 44.8271, 2),
        ("ALMATY", 43.2220, 76.8512, 2), ("TASHKENT", 41.2995, 69.2401, 2),
        ("CASABLANCA", 33.5731, -7.5898, 2), ("ALGIERS", 36.7538, 3.0588, 2),
        ("TUNIS", 36.8065, 10.1815, 2), ("CAPE TOWN", -33.9249, 18.4241, 2),
        ("ACCRA", 5.6037, -0.1870, 2), ("DAKAR", 14.7167, -17.4677, 2),
        ("DAR ES SALAAM", -6.7924, 39.2083, 2), ("LUANDA", -8.8390, 13.2894, 2),
        ("BENGALURU", 12.9716, 77.5946, 2), ("KOLKATA", 22.5726, 88.3639, 2),
        ("CHENNAI", 13.0827, 80.2707, 2), ("HYDERABAD", 17.3850, 78.4867, 2),
        ("LAHORE", 31.5204, 74.3587, 2), ("COLOMBO", 6.9271, 79.8612, 2),
        ("GUANGZHOU", 23.1291, 113.2644, 2), ("SHENZHEN", 22.5431, 114.0579, 2),
        ("CHENGDU", 30.5728, 104.0668, 2), ("CHONGQING", 29.4316, 106.9123, 2),
        ("WUHAN", 30.5928, 114.3055, 2), ("XI'AN", 34.3416, 108.9398, 2),
        ("HANGZHOU", 30.2741, 120.1551, 2), ("OSAKA", 34.6937, 135.5023, 2),
        ("SAPPORO", 43.0618, 141.3545, 2), ("FUKUOKA", 33.5902, 130.4017, 2),
        ("BUSAN", 35.1796, 129.0756, 2), ("HO CHI MINH", 10.8231, 106.6297, 2),
        ("HANOI", 21.0285, 105.8542, 2), ("KUALA LUMPUR", 3.1390, 101.6869, 2),
        ("PERTH", -31.9505, 115.8605, 2), ("BRISBANE", -27.4698, 153.0251, 2),
        ("NOVOSIBIRSK", 55.0084, 82.9357, 2), ("VLADIVOSTOK", 43.1155, 131.8855, 2),

        // ====================================================================
        // Tier 3: Secondary Regional Cities (< 3,900 km — bridges 1,150-3,900 km!)
        // ====================================================================
        // UK & Ireland
        ("LEEDS", 53.8008, -1.5491, 3), ("SHEFFIELD", 53.3811, -1.4701, 3),
        ("LIVERPOOL", 53.4084, -2.9916, 3), ("BRISTOL", 51.4545, -2.5879, 3),
        ("NEWCASTLE", 54.9783, -1.6178, 3), ("CARDIFF", 51.4816, -3.1791, 3),
        ("ABERDEEN", 57.1497, -2.0943, 3), ("PLYMOUTH", 50.3755, -4.1427, 3),
        ("CORK", 51.8985, -8.4756, 3), ("GALWAY", 53.2707, -9.0568, 3),
        // Western, Central & Southern Europe
        ("NICE", 43.7102, 7.2620, 3), ("STRASBOURG", 48.5734, 7.7521, 3),
        ("NANTES", 47.2184, -1.5536, 3), ("LILLE", 50.6292, 3.0573, 3),
        ("RENNES", 48.1173, -1.6778, 3), ("BILBAO", 43.2630, -2.9350, 3),
        ("MALAGA", 36.7213, -4.4214, 3), ("ZARAGOZA", 41.6488, -0.8891, 3),
        ("PALMA", 39.5696, 2.6502, 3), ("TURIN", 45.0703, 7.6869, 3),
        ("FLORENCE", 43.7696, 11.2558, 3), ("BOLOGNA", 44.4949, 11.3426, 3),
        ("PALERMO", 38.1157, 13.3615, 3), ("GENOA", 44.4056, 8.9463, 3),
        ("BARI", 41.1171, 16.8719, 3), ("DRESDEN", 51.0504, 13.7373, 3),
        ("LEIPZIG", 51.3397, 12.3731, 3), ("HANNOVER", 52.3759, 9.7320, 3),
        ("NUREMBERG", 49.4521, 11.0767, 3), ("BREMEN", 53.0793, 8.8017, 3),
        ("BASEL", 47.5596, 7.5886, 3), ("BERN", 46.9480, 7.4474, 3),
        ("SALZBURG", 47.8095, 13.0550, 3), ("GRAZ", 47.0707, 15.4395, 3),
        ("INNSBRUCK", 47.2692, 11.4041, 3), ("BRNO", 49.1951, 16.6068, 3),
        ("WROCLAW", 51.1079, 17.0385, 3), ("POZNAN", 52.4064, 16.9252, 3),
        ("BERGEN", 60.3913, 5.3221, 3), ("TRONDHEIM", 63.4305, 10.3951, 3),
        ("AARHUS", 56.1629, 10.2039, 3), ("MALMO", 55.6050, 13.0038, 3),
        ("TAMPERE", 61.4978, 23.7610, 3), ("SPLIT", 43.5081, 16.4402, 3),
        ("SARAJEVO", 43.8563, 18.4131, 3), ("TIRANA", 41.3275, 19.8187, 3),
        ("SKOPJE", 41.9981, 21.4254, 3), ("CLUJ-NAPOCA", 46.7712, 23.6236, 3),
        ("CHISINAU", 47.0105, 28.8638, 3), ("KHARKIV", 49.9935, 36.2304, 3),
        ("DNIPRO", 48.4647, 35.0462, 3), ("VARNA", 43.2141, 27.9147, 3),
        // North America & Rest of World
        ("AUSTIN", 30.2672, -97.7431, 3), ("SAN DIEGO", 32.7157, -117.1611, 3),
        ("PORTLAND", 45.5152, -122.6784, 3), ("LAS VEGAS", 36.1699, -115.1398, 3),
        ("SALT LAKE CITY", 40.7608, -111.8910, 3), ("CHARLOTTE", 35.2271, -80.8431, 3),
        ("ORLANDO", 28.5383, -81.3792, 3), ("NEW ORLEANS", 29.9511, -90.0715, 3),
        ("PITTSBURGH", 40.4406, -79.9959, 3), ("ST. LOUIS", 38.6270, -90.1994, 3),
        ("OTTAWA", 45.4215, -75.6972, 3), ("EDMONTON", 53.5461, -113.4938, 3),
        ("WINNIPEG", 49.8951, -97.1384, 3), ("HALIFAX", 44.6488, -63.5752, 3),
        ("QUEBEC CITY", 46.8139, -71.2080, 3), ("NAGOYA", 35.1815, 136.9066, 3),
        ("SENDAI", 38.2682, 140.8694, 3), ("ADELAIDE", -34.9285, 138.6007, 3),
        ("WELLINGTON", -41.2865, 174.7762, 3), ("CHRISTCHURCH", -43.5321, 172.6362, 3),

        // ====================================================================
        // Tier 4: Major Oceans & Seas (subtle wide-tracked maritime orientation)
        // ====================================================================
        ("NORTH ATLANTIC", 36.0, -40.0, 4), ("SOUTH ATLANTIC", -22.0, -18.0, 4),
        ("NORTH PACIFIC", 30.0, -150.0, 4), ("SOUTH PACIFIC", -24.0, -130.0, 4),
        ("INDIAN OCEAN", -18.0, 78.0, 4), ("ARCTIC OCEAN", 79.0, 0.0, 4),
        ("NORTH SEA", 56.5, 3.2, 4), ("CELTIC SEA", 50.5, -7.8, 4),
        ("BAY OF BISCAY", 45.4, -4.8, 4), ("MEDITERRANEAN SEA", 35.8, 15.5, 4),
        ("ADRIATIC SEA", 43.2, 15.4, 4), ("AEGEAN SEA", 38.6, 25.4, 4),
        ("BALTIC SEA", 57.5, 19.6, 4), ("NORWEGIAN SEA", 66.5, 3.5, 4),
        ("BLACK SEA", 43.3, 34.2, 4), ("RED SEA", 20.5, 38.5, 4),
        ("ARABIAN SEA", 15.5, 64.0, 4), ("BAY OF BENGAL", 14.0, 88.5, 4),
        ("SOUTH CHINA SEA", 13.5, 114.0, 4), ("SEA OF JAPAN", 39.5, 134.5, 4),
        ("GULF OF MEXICO", 25.0, -90.0, 4), ("CARIBBEAN SEA", 15.2, -74.5, 4),
        ("TASMAN SEA", -37.0, 160.0, 4), ("PERSIAN GULF", 26.8, 51.5, 4),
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
