//! Shared metre-scale 3D CAD geometry representation (`ModelGeometry`) carrying both
//! closed depth-occluding surface triangles (with outward CCW normals & material tags)
//! and clean technical/silhouette edges with face adjacency and provenance metadata.
//!
//! Coordinate convention: right-handed, metres, `+Y` up (architectural/site & naval),
//! `+X` forward/east, `+Z` starboard/south.
//! Feeds both the enhanced CPU hidden-line CAD viewport in `egui` and the upcoming
//! 4× MSAA GPU CAD Preview & Skinned renderer.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use glam::Vec3;

use super::{EdgeKind, WireEdge, WireframeModel};

/// Data provenance attached to every `ModelGeometry` asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelProvenance {
    /// Hand-authored blueprint faithful to published site plans / engineering drawings.
    CuratedBlueprint { reference: &'static str },
    /// Parametrically generated from structured real-world metadata (unit count, family, cooling, AIS dims).
    MetadataArchetype,
    /// Extruded from OpenStreetMap building footprints.
    OsmFootprint,
    /// Generic class-level representative model.
    Representative,
}

impl ModelProvenance {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::CuratedBlueprint { .. } => "CURATED BLUEPRINT",
            Self::MetadataArchetype => "META ARCHETYPE",
            Self::OsmFootprint => "OSM FOOTPRINT",
            Self::Representative => "TYPE REP",
        }
    }

    pub fn reference_note(self) -> &'static str {
        match self {
            Self::CuratedBlueprint { reference } => reference,
            Self::MetadataArchetype => "Structured metadata parametric generator",
            Self::OsmFootprint => "OpenStreetMap building footprint extrusion",
            Self::Representative => "Representative class template",
        }
    }
}

/// Physical material classification for surface triangles (used by GPU Skinned mode & CPU shaded CAD).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SurfaceMaterial {
    Concrete = 0,
    Steel = 1,
    WhiteDome = 2,
    Glazing = 3,
    SolarArray = 4,
    WaterChannel = 5,
    HullDark = 6,
    HullAccent = 7,
    Copper = 8,
    Composite = 9,
}

impl SurfaceMaterial {
    pub fn id(self) -> u8 {
        self as u8
    }

    /// Representative linear-ish sRGB base tint `[r, g, b, a]` for CAD skinned/shaded rendering.
    pub fn base_rgba(self) -> [u8; 4] {
        match self {
            Self::Concrete => [146, 152, 158, 255],
            Self::Steel => [102, 118, 134, 255],
            Self::WhiteDome => [228, 232, 236, 255],
            Self::Glazing => [76, 138, 178, 225],
            Self::SolarArray => [36, 74, 132, 255],
            Self::WaterChannel => [34, 108, 146, 230],
            Self::HullDark => [58, 68, 78, 255],
            Self::HullAccent => [186, 74, 58, 255],
            Self::Copper => [186, 126, 76, 255],
            Self::Composite => [198, 204, 208, 255],
        }
    }
}

/// Technical line edge with optional adjacent triangle indices for exact silhouette detection.
#[derive(Debug, Clone, Copy)]
pub struct TechnicalEdge {
    pub a: u32,
    pub b: u32,
    pub face_a: Option<u32>,
    pub face_b: Option<u32>,
    pub kind: EdgeKind,
}

/// Unified metre-scale surface + technical-edge asset.
#[derive(Debug, Clone)]
pub struct ModelGeometry {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tri_materials: Vec<SurfaceMaterial>,
    pub edges: Vec<TechnicalEdge>,
    pub provenance: ModelProvenance,
    /// Characteristic physical span/length in metres for scale bars & HUD readouts.
    pub scale_meters: f32,
    pub designation: String,
    pub subtitle: String,
    /// Optional animated spin sub-assembly (vertices `spin_vert_start..positions.len()`).
    pub spin_axis: Option<(Vec3, Vec3)>,
    pub spin_vert_start: usize,
    pub spin_speed_rad: f32,
}

impl ModelGeometry {
    /// Returns `(center, half_extents)` in metres.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for p in &self.positions {
            for k in 0..3 {
                mn[k] = mn[k].min(p[k]);
                mx[k] = mx[k].max(p[k]);
            }
        }
        if !mn[0].is_finite() {
            return ([0.0; 3], [0.5; 3]);
        }
        (
            [
                (mn[0] + mx[0]) * 0.5,
                (mn[1] + mx[1]) * 0.5,
                (mn[2] + mx[2]) * 0.5,
            ],
            [
                ((mx[0] - mn[0]) * 0.5).max(0.05),
                ((mx[1] - mn[1]) * 0.5).max(0.05),
                ((mx[2] - mn[2]) * 0.5).max(0.05),
            ],
        )
    }

    /// Recomputes outward unit triangle normals from `positions` and `triangles`.
    pub fn recompute_normals(&mut self) {
        self.normals.clear();
        self.normals.reserve(self.triangles.len());
        for &[ia, ib, ic] in &self.triangles {
            let a = Vec3::from_array(self.positions[ia as usize]);
            let b = Vec3::from_array(self.positions[ib as usize]);
            let c = Vec3::from_array(self.positions[ic as usize]);
            let n = (b - a).cross(c - a).normalize_or_zero();
            self.normals.push(n.to_array());
        }
    }

    /// Anisotropically scales positions (e.g., to match live AIS ship length/beam) and updates normals.
    pub fn scale_axes(&mut self, sx: f32, sy: f32, sz: f32) {
        for p in &mut self.positions {
            p[0] *= sx;
            p[1] *= sy;
            p[2] *= sz;
        }
        if let Some((pivot, axis)) = self.spin_axis {
            self.spin_axis = Some((
                Vec3::new(pivot.x * sx, pivot.y * sy, pivot.z * sz),
                axis,
            ));
        }
        self.recompute_normals();
    }

    /// Converts this metre-scale `ModelGeometry` into a normalized `WireframeModel` while retaining
    /// an `Arc` handle to the full surface geometry and provenance metadata.
    pub fn to_wireframe_model(self: Arc<Self>, dimensioned: bool) -> WireframeModel {
        let (bc, bh) = self.bounds();
        let max_dim = (bh[0] * 2.0).max(bh[1] * 2.0).max(bh[2] * 2.0).max(1e-3);
        let inv = 1.0 / max_dim;

        let verts: Vec<[f32; 3]> = self
            .positions
            .iter()
            .map(|p| [(p[0] - bc[0]) * inv, (p[1] - bc[1]) * inv, (p[2] - bc[2]) * inv])
            .collect();

        let edges: Vec<WireEdge> = self
            .edges
            .iter()
            .map(|e| {
                let normal = match (e.face_a, e.face_b) {
                    (Some(fa), Some(fb)) => {
                        let na = self.normals.get(fa as usize).copied().unwrap_or([0.0, 1.0, 0.0]);
                        let nb = self.normals.get(fb as usize).copied().unwrap_or([0.0, 1.0, 0.0]);
                        let avg = (Vec3::from_array(na) + Vec3::from_array(nb)).normalize_or_zero();
                        if avg.length_squared() > 0.01 {
                            Some(avg.to_array())
                        } else {
                            None
                        }
                    }
                    (Some(fa), None) | (None, Some(fa)) => self.normals.get(fa as usize).copied(),
                    (None, None) => None,
                };
                WireEdge {
                    a: e.a as usize,
                    b: e.b as usize,
                    kind: e.kind,
                    normal,
                }
            })
            .collect();

        let spin_axis = self.spin_axis.map(|(pivot, axis)| {
            (
                Vec3::new((pivot.x - bc[0]) * inv, (pivot.y - bc[1]) * inv, (pivot.z - bc[2]) * inv),
                axis,
            )
        });

        let bounds_half = [bh[0] * inv, bh[1] * inv, bh[2] * inv];
        let char_scale = if self.scale_meters > 0.5 {
            self.scale_meters
        } else {
            max_dim
        };

        WireframeModel {
            designation: self.designation.clone(),
            subtitle: self.subtitle.clone(),
            dimensioned,
            scale_meters: char_scale,
            verts,
            edges,
            bounds_center: [0.0, 0.0, 0.0],
            bounds_half,
            spin_axis,
            spin_vert_start: self.spin_vert_start,
            spin_speed_rad: self.spin_speed_rad,
            provenance_label: self.provenance.short_label(),
            surface_geo: Some(self),
        }
    }
}

/// Builder generating closed, depth-occluding surface meshes AND crisp technical/silhouette edges
/// simultaneously in real-world metres (`+Y` up, right-handed, CCW outward triangle winding).
pub struct SurfaceMeshBuilder {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tri_materials: Vec<SurfaceMaterial>,
    pub edges: Vec<TechnicalEdge>,
}

impl Default for SurfaceMeshBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl SurfaceMeshBuilder {
    pub fn new() -> Self {
        Self {
            positions: Vec::with_capacity(512),
            triangles: Vec::with_capacity(768),
            normals: Vec::with_capacity(768),
            tri_materials: Vec::with_capacity(768),
            edges: Vec::with_capacity(1024),
        }
    }

    pub fn vert_count(&self) -> usize {
        self.positions.len()
    }

    pub fn v(&mut self, x: f32, y: f32, z: f32) -> u32 {
        let idx = self.positions.len() as u32;
        self.positions.push([x, y, z]);
        idx
    }

    pub fn tri(&mut self, a: u32, b: u32, c: u32, mat: SurfaceMaterial) -> Option<u32> {
        if a == b || b == c || c == a {
            return None;
        }
        let pa = Vec3::from_array(self.positions[a as usize]);
        let pb = Vec3::from_array(self.positions[b as usize]);
        let pc = Vec3::from_array(self.positions[c as usize]);
        let cross = (pb - pa).cross(pc - pa);
        let len = cross.length();
        if len < 1e-6 {
            return None;
        }
        let idx = self.triangles.len() as u32;
        self.triangles.push([a, b, c]);
        self.normals.push((cross / len).to_array());
        self.tri_materials.push(mat);
        Some(idx)
    }

    /// Emits a quad `(a, b, c, d)` with CCW outward winding (returns primary face index).
    pub fn quad(&mut self, a: u32, b: u32, c: u32, d: u32, mat: SurfaceMaterial) -> Option<u32> {
        let f1 = self.tri(a, b, c, mat);
        let f2 = self.tri(a, c, d, mat);
        f1.or(f2)
    }

    pub fn edge(&mut self, a: u32, b: u32, kind: EdgeKind, face_a: Option<u32>, face_b: Option<u32>) {
        if a != b {
            self.edges.push(TechnicalEdge { a, b, face_a, face_b, kind });
        }
    }

    pub fn seg(&mut self, p0: [f32; 3], p1: [f32; 3], kind: EdgeKind) {
        let a = self.v(p0[0], p0[1], p0[2]);
        let b = self.v(p1[0], p1[1], p1[2]);
        self.edge(a, b, kind, None, None);
    }

    pub fn loop_pts(&mut self, pts: &[[f32; 3]], kind: EdgeKind) -> Vec<u32> {
        let ids: Vec<u32> = pts.iter().map(|p| self.v(p[0], p[1], p[2])).collect();
        let n = ids.len();
        for i in 0..n {
            self.edge(ids[i], ids[(i + 1) % n], kind, None, None);
        }
        ids
    }

    /// Closed axis-aligned box centered at `(cx, cy, cz)` with dimensions `(lx, ly, lz)`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_box(
        &mut self,
        cx: f32,
        cy: f32,
        cz: f32,
        lx: f32,
        ly: f32,
        lz: f32,
        mat: SurfaceMaterial,
        kind: EdgeKind,
    ) {
        let hx = lx * 0.5;
        let hy = ly * 0.5;
        let hz = lz * 0.5;
        let b0 = self.v(cx - hx, cy - hy, cz - hz);
        let b1 = self.v(cx + hx, cy - hy, cz - hz);
        let b2 = self.v(cx + hx, cy - hy, cz + hz);
        let b3 = self.v(cx - hx, cy - hy, cz + hz);
        let t0 = self.v(cx - hx, cy + hy, cz - hz);
        let t1 = self.v(cx + hx, cy + hy, cz - hz);
        let t2 = self.v(cx + hx, cy + hy, cz + hz);
        let t3 = self.v(cx - hx, cy + hy, cz + hz);

        // Outward CCW faces
        let f_back = self.quad(b1, b0, t0, t1, mat);  // -Z
        let f_right = self.quad(b2, b1, t1, t2, mat); // +X
        let f_front = self.quad(b3, b2, t2, t3, mat); // +Z
        let f_left = self.quad(b0, b3, t3, t0, mat);  // -X
        let f_top = self.quad(t3, t2, t1, t0, mat);   // +Y
        let f_bot = self.quad(b0, b1, b2, b3, mat);   // -Y

        // 12 crisp face-linked silhouette/crease edges
        self.edge(b0, b1, kind, f_back, f_bot);
        self.edge(b1, b2, kind, f_right, f_bot);
        self.edge(b2, b3, kind, f_front, f_bot);
        self.edge(b3, b0, kind, f_left, f_bot);

        self.edge(t0, t1, kind, f_back, f_top);
        self.edge(t1, t2, kind, f_right, f_top);
        self.edge(t2, t3, kind, f_front, f_top);
        self.edge(t3, t0, kind, f_left, f_top);

        self.edge(b0, t0, kind, f_back, f_left);
        self.edge(b1, t1, kind, f_right, f_back);
        self.edge(b2, t2, kind, f_front, f_right);
        self.edge(b3, t3, kind, f_left, f_front);
    }

    /// Site foundation pad / seawall apron whose top sits at `y_top`.
    pub fn add_ground_slab(
        &mut self,
        cx: f32,
        y_top: f32,
        cz: f32,
        lx: f32,
        thickness: f32,
        lz: f32,
        mat: SurfaceMaterial,
        kind: EdgeKind,
    ) {
        self.add_box(cx, y_top - thickness * 0.5, cz, lx, thickness, lz, mat, kind);
    }

    /// Closed curtain-wall architectural mass with floor spandrels & vertical mullions.
    #[allow(clippy::too_many_arguments)]
    pub fn add_curtain_wall_box(
        &mut self,
        cx: f32,
        cy: f32,
        cz: f32,
        lx: f32,
        ly: f32,
        lz: f32,
        floors: usize,
        mullions_x: usize,
        mullions_z: usize,
        mat: SurfaceMaterial,
        kind: EdgeKind,
    ) {
        self.add_box(cx, cy, cz, lx, ly, lz, mat, kind);
        let hx = lx * 0.5;
        let hy = ly * 0.5;
        let hz = lz * 0.5;
        let eps = (lx.min(lz) * 0.004).max(0.05);
        for f in 1..floors {
            let y = cy - hy + ly * (f as f32 / floors as f32);
            self.seg([cx - hx, y, cz + hz + eps], [cx + hx, y, cz + hz + eps], EdgeKind::Detail);
            self.seg([cx - hx, y, cz - hz - eps], [cx + hx, y, cz - hz - eps], EdgeKind::Detail);
            self.seg([cx + hx + eps, y, cz - hz], [cx + hx + eps, y, cz + hz], EdgeKind::Detail);
            self.seg([cx - hx - eps, y, cz - hz], [cx - hx - eps, y, cz + hz], EdgeKind::Detail);
        }
        for m in 1..mullions_x {
            let x = cx - hx + lx * (m as f32 / mullions_x as f32);
            self.seg([x, cy - hy, cz + hz + eps], [x, cy + hy, cz + hz + eps], EdgeKind::Detail);
            self.seg([x, cy - hy, cz - hz - eps], [x, cy + hy, cz - hz - eps], EdgeKind::Detail);
        }
        for m in 1..mullions_z {
            let z = cz - hz + lz * (m as f32 / mullions_z as f32);
            self.seg([cx + hx + eps, cy - hy, z], [cx + hx + eps, cy + hy, z], EdgeKind::Detail);
            self.seg([cx - hx - eps, cy - hy, z], [cx - hx - eps, cy + hy, z], EdgeKind::Detail);
        }
    }

    /// Closed gabled/bayed industrial turbine hall with pitched roof ridge, structural roof bays & optional gantry crane ridge.
    #[allow(clippy::too_many_arguments)]
    pub fn add_gabled_hall(
        &mut self,
        cx: f32,
        y0: f32,
        cz: f32,
        lx: f32,
        wall_h: f32,
        ridge_h: f32,
        lz: f32,
        bays: usize,
        wall_mat: SurfaceMaterial,
        roof_mat: SurfaceMaterial,
        kind: EdgeKind,
    ) {
        let hx = lx * 0.5;
        let hz = lz * 0.5;
        let yw = y0 + wall_h;
        let yr = yw + ridge_h;

        let b0 = self.v(cx - hx, y0, cz - hz);
        let b1 = self.v(cx + hx, y0, cz - hz);
        let b2 = self.v(cx + hx, y0, cz + hz);
        let b3 = self.v(cx - hx, y0, cz + hz);
        let e0 = self.v(cx - hx, yw, cz - hz);
        let e1 = self.v(cx + hx, yw, cz - hz);
        let e2 = self.v(cx + hx, yw, cz + hz);
        let e3 = self.v(cx - hx, yw, cz + hz);
        let r0 = self.v(cx - hx, yr, cz);
        let r1 = self.v(cx + hx, yr, cz);

        let f_back = self.quad(b1, b0, e0, e1, wall_mat);
        let f_front = self.quad(b3, b2, e2, e3, wall_mat);
        let f_left = self.quad(b0, b3, e3, e0, wall_mat);
        let f_right = self.quad(b2, b1, e1, e2, wall_mat);
        let f_gl = self.tri(e0, e3, r0, wall_mat);
        let f_gr = self.tri(e2, e1, r1, wall_mat);
        let f_rb = self.quad(e1, e0, r0, r1, roof_mat);
        let f_rf = self.quad(e3, e2, r1, r0, roof_mat);
        let f_bot = self.quad(b0, b1, b2, b3, wall_mat);

        self.edge(b0, b1, kind, f_back, f_bot);
        self.edge(b1, b2, kind, f_right, f_bot);
        self.edge(b2, b3, kind, f_front, f_bot);
        self.edge(b3, b0, kind, f_left, f_bot);
        self.edge(b0, e0, kind, f_back, f_left);
        self.edge(b1, e1, kind, f_right, f_back);
        self.edge(b2, e2, kind, f_front, f_right);
        self.edge(b3, e3, kind, f_left, f_front);
        self.edge(e0, e1, kind, f_back, f_rb);
        self.edge(e2, e3, kind, f_front, f_rf);
        self.edge(e0, r0, kind, f_gl, f_rb);
        self.edge(e3, r0, kind, f_gl, f_rf);
        self.edge(e1, r1, kind, f_gr, f_rb);
        self.edge(e2, r1, kind, f_gr, f_rf);
        self.edge(r0, r1, EdgeKind::Silhouette, f_rb, f_rf);

        let eps = 0.12;
        for i in 1..bays {
            let x = cx - hx + lx * (i as f32 / bays as f32);
            self.seg([x, y0, cz + hz + eps], [x, yw, cz + hz + eps], EdgeKind::Detail);
            self.seg([x, y0, cz - hz - eps], [x, yw, cz - hz - eps], EdgeKind::Detail);
            self.seg([x, yw + eps, cz + hz], [x, yr + eps, cz], EdgeKind::Structural);
            self.seg([x, yw + eps, cz - hz], [x, yr + eps, cz], EdgeKind::Structural);
        }
    }

    /// Extruded horizontal polygon prism from `(x, z)` footprint vertices between `y0` and `y1`.
    pub fn add_polygon_prism(
        &mut self,
        pts_xz: &[[f32; 2]],
        y0: f32,
        y1: f32,
        mat: SurfaceMaterial,
        kind: EdgeKind,
    ) {
        let n = pts_xz.len();
        if n < 3 {
            return;
        }
        // Compute signed area in XZ so outward normals are consistent
        let mut area2 = 0.0_f32;
        for i in 0..n {
            let p = pts_xz[i];
            let q = pts_xz[(i + 1) % n];
            area2 += p[0] * q[1] - q[0] * p[1];
        }
        let ordered: Vec<[f32; 2]> = if area2 < 0.0 {
            pts_xz.iter().copied().collect()
        } else {
            pts_xz.iter().rev().copied().collect()
        };

        let bot: Vec<u32> = ordered.iter().map(|p| self.v(p[0], y0, p[1])).collect();
        let top: Vec<u32> = ordered.iter().map(|p| self.v(p[0], y1, p[1])).collect();
        let cx = ordered.iter().map(|p| p[0]).sum::<f32>() / n as f32;
        let cz = ordered.iter().map(|p| p[1]).sum::<f32>() / n as f32;
        let ct = self.v(cx, y1, cz);
        let cb = self.v(cx, y0, cz);

        let mut side_faces = Vec::with_capacity(n);
        let mut top_faces = Vec::with_capacity(n);
        let mut bot_faces = Vec::with_capacity(n);
        for i in 0..n {
            let j = (i + 1) % n;
            side_faces.push(self.quad(bot[i], bot[j], top[j], top[i], mat));
            top_faces.push(self.tri(top[i], top[j], ct, mat));
            bot_faces.push(self.tri(bot[j], bot[i], cb, mat));
        }
        for i in 0..n {
            let j = (i + 1) % n;
            let prev = (i + n - 1) % n;
            self.edge(top[i], top[j], kind, side_faces[i], top_faces[i]);
            self.edge(bot[i], bot[j], kind, side_faces[i], bot_faces[i]);
            self.edge(bot[i], top[i], EdgeKind::Structural, side_faces[prev], side_faces[i]);
        }
    }

    /// Closed vertical cylinder / tapered frustum along `+Y` from `y0` to `y1`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_cylinder_frustum(
        &mut self,
        cx: f32,
        cz: f32,
        y0: f32,
        y1: f32,
        r0: f32,
        r1: f32,
        segs: usize,
        mat: SurfaceMaterial,
        kind: EdgeKind,
        rib_step: usize,
        cap_bottom: bool,
        cap_top: bool,
    ) {
        let segs = segs.max(3);
        let mut b = Vec::with_capacity(segs);
        let mut t = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = (i as f32 / segs as f32) * TAU;
            let (ca, sa) = (a.cos(), a.sin());
            b.push(self.v(cx + r0 * ca, y0, cz + r0 * sa));
            t.push(self.v(cx + r1 * ca, y1, cz + r1 * sa));
        }
        let mut side_faces = Vec::with_capacity(segs);
        for i in 0..segs {
            let j = (i + 1) % segs;
            // Winding so outward normal points radially outward (+cos, 0, +sin)
            side_faces.push(self.quad(b[j], b[i], t[i], t[j], mat));
        }
        let top_c = if cap_top { Some(self.v(cx, y1, cz)) } else { None };
        let bot_c = if cap_bottom { Some(self.v(cx, y0, cz)) } else { None };
        for i in 0..segs {
            let j = (i + 1) % segs;
            let prev = (i + segs - 1) % segs;
            let ft = top_c.and_then(|c| self.tri(t[j], t[i], c, mat));
            let fb = bot_c.and_then(|c| self.tri(b[i], b[j], c, mat));
            self.edge(b[i], b[j], kind, side_faces[i], fb);
            self.edge(t[i], t[j], kind, side_faces[i], ft);
            if i % rib_step.max(1) == 0 {
                self.edge(b[i], t[i], EdgeKind::Structural, side_faces[prev], side_faces[i]);
            }
        }
    }

    /// Smooth closed hemispherical or ellipsoidal dome atop `(cx, y_base, cz)`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_dome(
        &mut self,
        cx: f32,
        y_base: f32,
        cz: f32,
        r: f32,
        h: f32,
        segs: usize,
        rings: usize,
        mat: SurfaceMaterial,
        kind: EdgeKind,
    ) {
        let segs = segs.max(6);
        let rings = rings.max(2);
        let mut ring_verts: Vec<Vec<u32>> = Vec::with_capacity(rings);
        for ring in 0..rings {
            let phi = (ring as f32 / rings as f32) * (PI * 0.5);
            let rr = r * phi.cos();
            let yy = y_base + h * phi.sin();
            let cur: Vec<u32> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    self.v(cx + rr * a.cos(), yy, cz + rr * a.sin())
                })
                .collect();
            ring_verts.push(cur);
        }
        let apex = self.v(cx, y_base + h, cz);

        let mut band_faces: Vec<Vec<Option<u32>>> = Vec::with_capacity(rings);
        for ring in 0..rings - 1 {
            let mut bf = Vec::with_capacity(segs);
            for i in 0..segs {
                let j = (i + 1) % segs;
                bf.push(self.quad(
                    ring_verts[ring][j],
                    ring_verts[ring][i],
                    ring_verts[ring + 1][i],
                    ring_verts[ring + 1][j],
                    mat,
                ));
            }
            band_faces.push(bf);
        }
        let mut cap_faces = Vec::with_capacity(segs);
        let top_ring = &ring_verts[rings - 1];
        for i in 0..segs {
            let j = (i + 1) % segs;
            cap_faces.push(self.tri(top_ring[j], top_ring[i], apex, mat));
        }

        // Latitude rings + subtle meridian ribs
        for ring in 0..rings {
            let ek = if ring == 0 {
                kind
            } else if ring == 1 {
                EdgeKind::Structural
            } else {
                EdgeKind::Detail
            };
            for i in 0..segs {
                let j = (i + 1) % segs;
                let fa = if ring < rings - 1 { band_faces[ring][i] } else { cap_faces[i] };
                let fb = if ring > 0 { band_faces[ring - 1][i] } else { None };
                self.edge(ring_verts[ring][i], ring_verts[ring][j], ek, fa, fb);
                if i % 3 == 0 {
                    let prev = (i + segs - 1) % segs;
                    if ring < rings - 1 {
                        self.edge(
                            ring_verts[ring][i],
                            ring_verts[ring + 1][i],
                            if ring == 0 { EdgeKind::Structural } else { EdgeKind::Detail },
                            band_faces[ring][prev],
                            band_faces[ring][i],
                        );
                    } else {
                        self.edge(top_ring[i], apex, EdgeKind::Detail, cap_faces[prev], cap_faces[i]);
                    }
                }
            }
        }
    }

    /// Closed exact hyperboloid natural-draft cooling tower shell with base air-intake V-columns.
    #[allow(clippy::too_many_arguments)]
    pub fn add_hyperboloid_tower(
        &mut self,
        cx: f32,
        cz: f32,
        y0: f32,
        height: f32,
        r_base: f32,
        segs: usize,
        mat: SurfaceMaterial,
    ) {
        let segs = segs.max(12);
        let throat_y = y0 + height * 0.74;
        let r_throat = r_base * 0.64;
        let b = (height * 0.74) / ((r_base / r_throat).powi(2) - 1.0).sqrt().max(0.2);
        let levels = 9usize;
        let skirt_y = y0 + height * 0.09;

        let mut rings: Vec<Vec<u32>> = Vec::with_capacity(levels + 1);
        for lv in 0..=levels {
            let t = lv as f32 / levels as f32;
            let y = skirt_y + t * (height - height * 0.09);
            let dy = (y - throat_y) / b;
            let r = r_throat * (1.0 + dy * dy).sqrt();
            let ring: Vec<u32> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    self.v(cx + r * a.cos(), y, cz + r * a.sin())
                })
                .collect();
            rings.push(ring);
        }

        let mut band_faces: Vec<Vec<Option<u32>>> = Vec::with_capacity(levels);
        for lv in 0..levels {
            let mut bf = Vec::with_capacity(segs);
            for i in 0..segs {
                let j = (i + 1) % segs;
                bf.push(self.quad(rings[lv][j], rings[lv][i], rings[lv + 1][i], rings[lv + 1][j], mat));
            }
            band_faces.push(bf);
        }
        // Subtle dark interior cap at throat so top reads as a hollow chimney rather than see-through
        let inner_c = self.v(cx, y0 + height * 0.88, cz);
        let mut inner_faces = Vec::with_capacity(segs);
        for i in 0..segs {
            let j = (i + 1) % segs;
            inner_faces.push(self.tri(rings[levels][j], rings[levels][i], inner_c, SurfaceMaterial::HullDark));
        }

        for lv in 0..=levels {
            let ek = if lv == 0 || lv == levels {
                EdgeKind::Silhouette
            } else if lv == 6 {
                EdgeKind::Accent
            } else {
                EdgeKind::Detail
            };
            for i in 0..segs {
                let j = (i + 1) % segs;
                let fa = if lv < levels { band_faces[lv][i] } else { inner_faces[i] };
                let fb = if lv > 0 { band_faces[lv - 1][i] } else { None };
                self.edge(rings[lv][i], rings[lv][j], ek, fa, fb);
            }
        }
        for lv in 0..levels {
            for i in (0..segs).step_by(3) {
                let prev = (i + segs - 1) % segs;
                self.edge(
                    rings[lv][i],
                    rings[lv + 1][i],
                    EdgeKind::Structural,
                    band_faces[lv][prev],
                    band_faces[lv][i],
                );
            }
        }

        // Base basin wall & air-intake V-columns
        self.add_cylinder_frustum(cx, cz, y0, y0 + height * 0.03, r_base * 1.04, r_base * 1.04, segs, SurfaceMaterial::WaterChannel, EdgeKind::Detail, segs, false, true);
        let base_ring: Vec<u32> = (0..segs)
            .map(|i| {
                let a = (i as f32 / segs as f32) * TAU;
                self.v(cx + r_base * 1.03 * a.cos(), y0 + height * 0.02, cz + r_base * 1.03 * a.sin())
            })
            .collect();
        for i in 0..segs {
            let j = (i + 1) % segs;
            self.edge(base_ring[i], rings[0][i], EdgeKind::Detail, None, None);
            self.edge(base_ring[i], rings[0][j], EdgeKind::Detail, None, None);
        }
    }

    /// 3D 4-longeron Warren lattice truss along Z.
    #[allow(clippy::too_many_arguments)]
    pub fn add_truss_beam_z(
        &mut self,
        cx: f32,
        cy: f32,
        z0: f32,
        z1: f32,
        wx: f32,
        wy: f32,
        bays: usize,
        longeron_kind: EdgeKind,
        brace_kind: EdgeKind,
    ) {
        let hx = wx * 0.5;
        let hy = wy * 0.5;
        let bays = bays.max(1);
        let mut frames: Vec<[u32; 4]> = Vec::with_capacity(bays + 1);
        for i in 0..=bays {
            let z = z0 + (z1 - z0) * (i as f32 / bays as f32);
            let f = [
                self.v(cx - hx, cy - hy, z),
                self.v(cx + hx, cy - hy, z),
                self.v(cx + hx, cy + hy, z),
                self.v(cx - hx, cy + hy, z),
            ];
            for k in 0..4 {
                self.edge(f[k], f[(k + 1) % 4], EdgeKind::Structural, None, None);
            }
            frames.push(f);
        }
        for i in 0..bays {
            let a = frames[i];
            let c = frames[i + 1];
            for k in 0..4 {
                self.edge(a[k], c[k], longeron_kind, None, None);
                let kn = (k + 1) % 4;
                if (i + k) % 2 == 0 {
                    self.edge(a[k], c[kn], brace_kind, None, None);
                } else {
                    self.edge(a[kn], c[k], brace_kind, None, None);
                }
            }
        }
    }

    /// Vertical 4-leg tapered lattice tower along `+Y`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_lattice_tower_y(
        &mut self,
        cx: f32,
        cz: f32,
        y0: f32,
        y1: f32,
        w0: f32,
        w1: f32,
        bays: usize,
        kind: EdgeKind,
    ) {
        let bays = bays.max(1);
        let mut frames: Vec<[u32; 4]> = Vec::with_capacity(bays + 1);
        for i in 0..=bays {
            let t = i as f32 / bays as f32;
            let y = y0 + (y1 - y0) * t;
            let h = (w0 + (w1 - w0) * t) * 0.5;
            let f = [
                self.v(cx - h, y, cz - h),
                self.v(cx + h, y, cz - h),
                self.v(cx + h, y, cz + h),
                self.v(cx - h, y, cz + h),
            ];
            for k in 0..4 {
                self.edge(f[k], f[(k + 1) % 4], EdgeKind::Detail, None, None);
            }
            frames.push(f);
        }
        for i in 0..bays {
            let a = frames[i];
            let c = frames[i + 1];
            for k in 0..4 {
                self.edge(a[k], c[k], kind, None, None);
                let kn = (k + 1) % 4;
                if i % 2 == 0 {
                    self.edge(a[k], c[kn], EdgeKind::Detail, None, None);
                } else {
                    self.edge(a[kn], c[k], EdgeKind::Detail, None, None);
                }
            }
        }
    }

    /// Tilted closed PV solar tracker table with torque tube, support piles & cell dividers.
    #[allow(clippy::too_many_arguments)]
    pub fn add_solar_panel_array(
        &mut self,
        cx: f32,
        y0: f32,
        cz: f32,
        lx: f32,
        lz: f32,
        tilt_rad: f32,
        cells_x: usize,
        mat: SurfaceMaterial,
    ) {
        let hx = lx * 0.5;
        let hz = lz * 0.5;
        let (st, ct) = tilt_rad.sin_cos();
        let hub_y = y0 + hz.abs() * st.abs() + 2.0;
        let thick = (lx.min(lz) * 0.03).clamp(0.12, 0.5);

        let pt = |u: f32, v: f32, w: f32| -> [f32; 3] {
            [cx + u, hub_y + v * st + w * ct, cz + v * ct - w * st]
        };

        let t0 = self.v(pt(-hx, -hz, thick)[0], pt(-hx, -hz, thick)[1], pt(-hx, -hz, thick)[2]);
        let t1 = self.v(pt(hx, -hz, thick)[0], pt(hx, -hz, thick)[1], pt(hx, -hz, thick)[2]);
        let t2 = self.v(pt(hx, hz, thick)[0], pt(hx, hz, thick)[1], pt(hx, hz, thick)[2]);
        let t3 = self.v(pt(-hx, hz, thick)[0], pt(-hx, hz, thick)[1], pt(-hx, hz, thick)[2]);
        let b0 = self.v(pt(-hx, -hz, 0.0)[0], pt(-hx, -hz, 0.0)[1], pt(-hx, -hz, 0.0)[2]);
        let b1 = self.v(pt(hx, -hz, 0.0)[0], pt(hx, -hz, 0.0)[1], pt(hx, -hz, 0.0)[2]);
        let b2 = self.v(pt(hx, hz, 0.0)[0], pt(hx, hz, 0.0)[1], pt(hx, hz, 0.0)[2]);
        let b3 = self.v(pt(-hx, hz, 0.0)[0], pt(-hx, hz, 0.0)[1], pt(-hx, hz, 0.0)[2]);

        let f_top = self.quad(t3, t2, t1, t0, mat);
        let f_bot = self.quad(b0, b1, b2, b3, SurfaceMaterial::Steel);
        self.edge(t0, t1, EdgeKind::Accent, f_top, None);
        self.edge(t1, t2, EdgeKind::Accent, f_top, None);
        self.edge(t2, t3, EdgeKind::Accent, f_top, None);
        self.edge(t3, t0, EdgeKind::Accent, f_top, None);
        self.edge(b0, b1, EdgeKind::Detail, f_bot, None);
        self.edge(b2, b3, EdgeKind::Detail, f_bot, None);

        for c in 1..cells_x {
            let u = -hx + lx * (c as f32 / cells_x as f32);
            self.seg(pt(u, -hz, thick + 0.05), pt(u, hz, thick + 0.05), EdgeKind::Detail);
        }
        // Two steel mounting piles
        for sx in [-hx * 0.6, hx * 0.6] {
            self.seg([cx + sx, y0, cz], [cx + sx, hub_y, cz], EdgeKind::Structural);
        }
    }

    /// Parabolic radio/radar/DSN dish tilted around Z by `tilt_rad` with closed reflector facets, ribs & quadripod feed.
    #[allow(clippy::too_many_arguments)]
    pub fn add_parabolic_dish(
        &mut self,
        cx: f32,
        cy: f32,
        cz: f32,
        radius: f32,
        depth: f32,
        tilt_rad: f32,
        segs: usize,
        mat: SurfaceMaterial,
    ) {
        let (st, ct) = tilt_rad.sin_cos();
        let xf = |lx: f32, ly: f32, lz: f32| -> [f32; 3] {
            let rx = lx * ct + ly * st;
            let ry = -lx * st + ly * ct;
            [cx + rx, cy + ry, cz + lz]
        };

        let center = self.v(cx, cy, cz);
        let back_offset = -depth * 0.14;
        let back_c = {
            let bp = xf(0.0, back_offset, 0.0);
            self.v(bp[0], bp[1], bp[2])
        };

        let mut rings: Vec<Vec<u32>> = Vec::with_capacity(3);
        let mut back_outer: Vec<u32> = Vec::with_capacity(segs);
        for ring in 1..=3usize {
            let f = ring as f32 / 3.0;
            let rr = radius * f;
            let yy = depth * f * f;
            let cur: Vec<u32> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    let p = xf(rr * a.cos(), yy, rr * a.sin());
                    self.v(p[0], p[1], p[2])
                })
                .collect();
            if ring == 3 {
                for i in 0..segs {
                    let a = (i as f32 / segs as f32) * TAU;
                    let p = xf(rr * a.cos(), yy + back_offset, rr * a.sin());
                    back_outer.push(self.v(p[0], p[1], p[2]));
                }
            }
            rings.push(cur);
        }

        for ring in 0..3usize {
            let ek = if ring == 2 { EdgeKind::Silhouette } else { EdgeKind::Detail };
            for i in 0..segs {
                let j = (i + 1) % segs;
                let fa = if ring == 0 {
                    self.tri(center, rings[0][j], rings[0][i], mat)
                } else {
                    self.quad(rings[ring - 1][j], rings[ring - 1][i], rings[ring][i], rings[ring][j], mat)
                };
                self.edge(rings[ring][i], rings[ring][j], ek, fa, None);
                if i % 2 == 0 {
                    let prev = if ring == 0 { center } else { rings[ring - 1][i] };
                    self.edge(prev, rings[ring][i], EdgeKind::Structural, fa, None);
                }
            }
        }
        // Closed rear backing shell
        for i in 0..segs {
            let j = (i + 1) % segs;
            self.tri(back_c, back_outer[i], back_outer[j], SurfaceMaterial::Steel);
            self.quad(back_outer[j], back_outer[i], rings[2][i], rings[2][j], SurfaceMaterial::Steel);
        }

        let feed_p = xf(0.0, depth + radius * 0.48, 0.0);
        let feed = self.v(feed_p[0], feed_p[1], feed_p[2]);
        for q in 0..4 {
            let a = (q as f32 / 4.0) * TAU + 0.35;
            let bp = xf(radius * 0.68 * a.cos(), depth * 0.46, radius * 0.68 * a.sin());
            let bi = self.v(bp[0], bp[1], bp[2]);
            self.edge(bi, feed, EdgeKind::Accent, None, None);
        }
        let sub_pts: Vec<[f32; 3]> = (0..8)
            .map(|i| {
                let a = (i as f32 / 8.0) * TAU;
                xf(radius * 0.14 * a.cos(), depth + radius * 0.48, radius * 0.14 * a.sin())
            })
            .collect();
        self.loop_pts(&sub_pts, EdgeKind::Accent);
    }

    /// Closed sphere centered at `(cx, cy, cz)`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_sphere(
        &mut self,
        cx: f32,
        cy: f32,
        cz: f32,
        r: f32,
        segs: usize,
        rings: usize,
        mat: SurfaceMaterial,
        kind: EdgeKind,
    ) {
        let segs = segs.max(8);
        let rings = rings.max(4);
        let mut rv: Vec<Vec<u32>> = Vec::with_capacity(rings - 1);
        for k in 1..rings {
            let phi = -PI * 0.5 + PI * (k as f32 / rings as f32);
            let rr = r * phi.cos();
            let y = cy + r * phi.sin();
            let row: Vec<u32> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    self.v(cx + rr * a.cos(), y, cz + rr * a.sin())
                })
                .collect();
            rv.push(row);
        }
        let bot = self.v(cx, cy - r, cz);
        let top = self.v(cx, cy + r, cz);
        for i in 0..segs {
            let j = (i + 1) % segs;
            self.tri(bot, rv[0][i], rv[0][j], mat);
            self.tri(top, rv[rv.len() - 1][j], rv[rv.len() - 1][i], mat);
        }
        for k in 0..rv.len() - 1 {
            for i in 0..segs {
                let j = (i + 1) % segs;
                let f = self.quad(rv[k][j], rv[k][i], rv[k + 1][i], rv[k + 1][j], mat);
                if k == rv.len() / 2 {
                    self.edge(rv[k][i], rv[k][j], kind, f, None);
                } else if k % 2 == 0 {
                    self.edge(rv[k][i], rv[k][j], EdgeKind::Detail, f, None);
                }
                if i % 3 == 0 {
                    self.edge(rv[k][i], rv[k + 1][i], EdgeKind::Detail, f, None);
                }
            }
        }
    }

    /// Closed horizontal revolved tube along `X` from slices `(x, y_center, ry, rz)`.
    pub fn add_x_tube(
        &mut self,
        stations: &[(f32, f32, f32, f32)],
        z_offset: f32,
        segs: usize,
        mat: SurfaceMaterial,
        kind: EdgeKind,
    ) {
        if stations.len() < 2 {
            return;
        }
        let segs = segs.max(6);
        let mut rings: Vec<Vec<u32>> = Vec::with_capacity(stations.len());
        for &(x, yc, ry, rz) in stations {
            if ry <= 0.0005 && rz <= 0.0005 {
                let pt = self.v(x, yc, z_offset);
                rings.push(vec![pt; segs]);
            } else {
                let ring: Vec<u32> = (0..segs)
                    .map(|i| {
                        let a = (i as f32 / segs as f32) * TAU;
                        self.v(x, yc + ry * a.sin(), z_offset + rz * a.cos())
                    })
                    .collect();
                rings.push(ring);
            }
        }
        for s in 0..rings.len() - 1 {
            for i in 0..segs {
                let j = (i + 1) % segs;
                let f = self.quad(rings[s][i], rings[s + 1][i], rings[s + 1][j], rings[s][j], mat);
                if i % (segs / 4).max(1) == 0 {
                    self.edge(rings[s][i], rings[s + 1][i], kind, f, None);
                }
            }
        }
        for (si, r) in rings.iter().enumerate() {
            if r[0] == r[1] {
                continue;
            }
            let ek = if si == 0 || si + 1 == rings.len() {
                EdgeKind::Structural
            } else {
                EdgeKind::Detail
            };
            for i in 0..segs {
                let j = (i + 1) % segs;
                self.edge(r[i], r[j], ek, None, None);
            }
            if si == 0 {
                let c = self.v(stations[si].0, stations[si].1, z_offset);
                for i in 0..segs {
                    let j = (i + 1) % segs;
                    self.tri(c, r[j], r[i], mat);
                }
            } else if si + 1 == rings.len() {
                let c = self.v(stations[si].0, stations[si].1, z_offset);
                for i in 0..segs {
                    let j = (i + 1) % segs;
                    self.tri(c, r[i], r[j], mat);
                }
            }
        }
    }

    /// Closed horizontal revolved tube along `Z` from slices `(z, y_center, rx, ry)`.
    pub fn add_z_tube(
        &mut self,
        stations: &[(f32, f32, f32, f32)],
        x_offset: f32,
        segs: usize,
        mat: SurfaceMaterial,
        kind: EdgeKind,
    ) {
        if stations.len() < 2 {
            return;
        }
        let segs = segs.max(6);
        let mut rings: Vec<Vec<u32>> = Vec::with_capacity(stations.len());
        for &(z, yc, rx, ry) in stations {
            if rx <= 0.0005 && ry <= 0.0005 {
                let pt = self.v(x_offset, yc, z);
                rings.push(vec![pt; segs]);
            } else {
                let ring: Vec<u32> = (0..segs)
                    .map(|i| {
                        let a = (i as f32 / segs as f32) * TAU;
                        self.v(x_offset + rx * a.cos(), yc + ry * a.sin(), z)
                    })
                    .collect();
                rings.push(ring);
            }
        }
        for s in 0..rings.len() - 1 {
            for i in 0..segs {
                let j = (i + 1) % segs;
                let f = self.quad(rings[s][j], rings[s + 1][j], rings[s + 1][i], rings[s][i], mat);
                if i % (segs / 4).max(1) == 0 {
                    self.edge(rings[s][i], rings[s + 1][i], kind, f, None);
                }
            }
        }
        for (si, r) in rings.iter().enumerate() {
            if r[0] == r[1] {
                continue;
            }
            let ek = if si == 0 || si + 1 == rings.len() {
                EdgeKind::Structural
            } else {
                EdgeKind::Detail
            };
            for i in 0..segs {
                let j = (i + 1) % segs;
                self.edge(r[i], r[j], ek, None, None);
            }
            if si == 0 {
                let c = self.v(x_offset, stations[si].1, stations[si].0);
                for i in 0..segs {
                    let j = (i + 1) % segs;
                    self.tri(c, r[i], r[j], mat);
                }
            } else if si + 1 == rings.len() {
                let c = self.v(x_offset, stations[si].1, stations[si].0);
                for i in 0..segs {
                    let j = (i + 1) % segs;
                    self.tri(c, r[j], r[i], mat);
                }
            }
        }
    }

    /// Closed watertight multi-station lofted ship hull with deck closure, transom & optional bulbous bow.
    /// `stations`: `(x, y_deck, y_keel, half_beam_deck, half_beam_bilge)` ordered bow (`+X`) to stern (`-X`).
    pub fn add_ship_hull_loft(
        &mut self,
        stations: &[(f32, f32, f32, f32, f32)],
        hull_mat: SurfaceMaterial,
        deck_mat: SurfaceMaterial,
        with_bulbous_bow: bool,
    ) {
        if stations.len() < 2 {
            return;
        }
        let mut deck_p = Vec::with_capacity(stations.len());
        let mut deck_s = Vec::with_capacity(stations.len());
        let mut bilge_p = Vec::with_capacity(stations.len());
        let mut bilge_s = Vec::with_capacity(stations.len());
        let mut keel = Vec::with_capacity(stations.len());

        for &(x, yd, yk, bd, bb) in stations {
            let yb = yk + (yd - yk) * 0.28;
            keel.push(self.v(x, yk, 0.0));
            deck_p.push(self.v(x, yd, bd));
            deck_s.push(self.v(x, yd, -bd));
            bilge_p.push(self.v(x, yb, bb));
            bilge_s.push(self.v(x, yb, -bb));
        }

        for i in 0..stations.len() - 1 {
            // Port side (+Z)
            let fp_up = self.quad(deck_p[i], bilge_p[i], bilge_p[i + 1], deck_p[i + 1], hull_mat);
            let fp_lo = self.quad(bilge_p[i], keel[i], keel[i + 1], bilge_p[i + 1], SurfaceMaterial::HullAccent);
            // Starboard side (-Z)
            let fs_up = self.quad(bilge_s[i], deck_s[i], deck_s[i + 1], bilge_s[i + 1], hull_mat);
            let fs_lo = self.quad(keel[i], bilge_s[i], bilge_s[i + 1], keel[i + 1], SurfaceMaterial::HullAccent);
            // Main weather deck (+Y)
            let fd = self.quad(deck_s[i], deck_p[i], deck_p[i + 1], deck_s[i + 1], deck_mat);

            self.edge(deck_p[i], deck_p[i + 1], EdgeKind::Silhouette, fp_up, fd);
            self.edge(deck_s[i], deck_s[i + 1], EdgeKind::Silhouette, fs_up, fd);
            self.edge(bilge_p[i], bilge_p[i + 1], EdgeKind::Structural, fp_up, fp_lo);
            self.edge(bilge_s[i], bilge_s[i + 1], EdgeKind::Structural, fs_up, fs_lo);
            self.edge(keel[i], keel[i + 1], EdgeKind::Structural, fp_lo, fs_lo);
            if i == 0 || i + 2 == stations.len() || i % 2 == 1 {
                self.edge(deck_p[i], bilge_p[i], EdgeKind::Detail, fp_up, None);
                self.edge(deck_s[i], bilge_s[i], EdgeKind::Detail, fs_up, None);
            }
        }
        // Transom stern closure
        let last = stations.len() - 1;
        let f_tr1 = self.quad(deck_p[last], bilge_p[last], bilge_s[last], deck_s[last], hull_mat);
        let f_tr2 = self.tri(bilge_p[last], keel[last], bilge_s[last], SurfaceMaterial::HullAccent);
        self.edge(deck_p[last], deck_s[last], EdgeKind::Silhouette, f_tr1, None);
        self.edge(bilge_p[last], bilge_s[last], EdgeKind::Structural, f_tr1, f_tr2);

        if with_bulbous_bow {
            if let Some(&(x0, _, yk0, bd0, _)) = stations.first() {
                let r = (bd0 * 3.5).max(0.018).min(0.028);
                self.add_x_tube(
                    &[
                        (x0 + 0.032, yk0 + r * 0.9, 0.0, 0.0),
                        (x0 + 0.015, yk0 + r * 0.9, r * 0.95, r * 0.85),
                        (x0 - 0.025, yk0 + r * 0.9, r * 0.85, r * 0.75),
                    ],
                    0.0,
                    8,
                    SurfaceMaterial::HullAccent,
                    EdgeKind::Structural,
                );
            }
        }
    }

    /// Dual-blanket spacecraft solar wing mounted along `±dir` at SARJ pitch & beta tilt (closed double-face panel!).
    #[allow(clippy::too_many_arguments)]
    pub fn add_solar_wing_sarj(
        &mut self,
        cx: f32,
        cy: f32,
        cz: f32,
        r0: f32,
        r1: f32,
        blanket_w: f32,
        gap_w: f32,
        bays: usize,
        sarj_pitch_rad: f32,
        beta_tilt_rad: f32,
        with_irosa: bool,
    ) {
        let (sp, cp) = sarj_pitch_rad.sin_cos();
        let (sb, cb) = beta_tilt_rad.sin_cos();
        let pt = |u: f32, v: f32, w: f32| -> [f32; 3] {
            let nx = -sp;
            let ny = cp;
            let zv = v * cb - w * sb;
            let nw = v * sb + w * cb;
            [cx + u * cp + nw * nx, cy + u * sp + nw * ny, cz + zv]
        };
        let half_tot = gap_w * 0.5 + blanket_w;
        self.seg(pt(r0, 0.0, 0.0), pt(r1, 0.0, 0.0), EdgeKind::Silhouette);
        self.seg(pt(r0, -half_tot, 0.0), pt(r0, half_tot, 0.0), EdgeKind::Structural);
        self.seg(pt(r1, -half_tot, 0.0), pt(r1, half_tot, 0.0), EdgeKind::Structural);

        for side in [-1.0_f32, 1.0_f32] {
            let v_in = side * (gap_w * 0.5);
            let v_out = side * half_tot;
            let p0 = pt(r0, v_in, 0.002);
            let p1 = pt(r0, v_out, 0.002);
            let p2 = pt(r1, v_out, 0.002);
            let p3 = pt(r1, v_in, 0.002);
            let i0 = self.v(p0[0], p0[1], p0[2]);
            let i1 = self.v(p1[0], p1[1], p1[2]);
            let i2 = self.v(p2[0], p2[1], p2[2]);
            let i3 = self.v(p3[0], p3[1], p3[2]);
            let f = self.quad(i0, i1, i2, i3, SurfaceMaterial::SolarArray);
            self.edge(i0, i1, EdgeKind::Accent, f, None);
            self.edge(i1, i2, EdgeKind::Accent, f, None);
            self.edge(i2, i3, EdgeKind::Accent, f, None);
            self.edge(i3, i0, EdgeKind::Accent, f, None);
            for k in 1..bays {
                let uk = r0 + (r1 - r0) * (k as f32 / bays as f32);
                self.seg(pt(uk, v_in, 0.003), pt(uk, v_out, 0.003), EdgeKind::Detail);
            }
            let v_mid = (v_in + v_out) * 0.5;
            self.seg(pt(r0, v_mid, 0.003), pt(r1, v_mid, 0.003), EdgeKind::Detail);
        }

        if with_irosa {
            let iu0 = r0 + (r1 - r0) * 0.06;
            let iu1 = r0 + (r1 - r0) * 0.58;
            let iw = half_tot * 0.78;
            let q0 = pt(iu0, -iw, 0.011);
            let q1 = pt(iu0, iw, 0.011);
            let q2 = pt(iu1, iw, 0.011);
            let q3 = pt(iu1, -iw, 0.011);
            let a = self.v(q0[0], q0[1], q0[2]);
            let b = self.v(q1[0], q1[1], q1[2]);
            let c = self.v(q2[0], q2[1], q2[2]);
            let d = self.v(q3[0], q3[1], q3[2]);
            let f = self.quad(a, b, c, d, SurfaceMaterial::Glazing);
            self.edge(a, b, EdgeKind::Silhouette, f, None);
            self.edge(b, c, EdgeKind::Silhouette, f, None);
            self.edge(c, d, EdgeKind::Silhouette, f, None);
            self.edge(d, a, EdgeKind::Silhouette, f, None);
        }
    }

    pub fn build(
        self,
        designation: impl Into<String>,
        subtitle: impl Into<String>,
        scale_meters: f32,
        provenance: ModelProvenance,
    ) -> ModelGeometry {
        self.build_with_spin(
            designation,
            subtitle,
            scale_meters,
            provenance,
            None,
            usize::MAX,
            0.0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_with_spin(
        self,
        designation: impl Into<String>,
        subtitle: impl Into<String>,
        scale_meters: f32,
        provenance: ModelProvenance,
        spin_axis: Option<(Vec3, Vec3)>,
        spin_vert_start: usize,
        spin_speed_rad: f32,
    ) -> ModelGeometry {
        ModelGeometry {
            positions: self.positions,
            triangles: self.triangles,
            normals: self.normals,
            tri_materials: self.tri_materials,
            edges: self.edges,
            provenance,
            scale_meters,
            designation: designation.into(),
            subtitle: subtitle.into(),
            spin_axis,
            spin_vert_start,
            spin_speed_rad,
        }
    }
}
