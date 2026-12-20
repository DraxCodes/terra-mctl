//! High-detail selected-aircraft exterior meshes for photorealistic GGX PBR rendering.
//! Right-handed local metres: +X nose, +Y roof, +Z starboard.
//! Uploaded once as TriangleList, CCW outward winding, Uint16 indices (3,000–12,000 tris/airframe).
mod livery;
#[cfg(test)]
mod tests;
pub use livery::{resolve_aircraft_livery, AircraftLiveryUniforms};

use super::WireframeKind::{self, *};
use bytemuck::{Pod, Zeroable};
use glam::{vec3, DMat3, DMat4, DVec3, Vec3};
use std::{f32::consts::TAU, ops::Range, sync::OnceLock};

pub const SHADER: &str = include_str!("../renderer/shaders/aircraft_3d.wgsl");

/// Shader material-style flags packed into `Aircraft3DUniforms::projection[1]`.
pub const FLAG_CABIN_WINDOWS: u32 = 1 << 0;
pub const FLAG_DOUBLE_DECK: u32 = 1 << 1;
pub const FLAG_MILITARY_MATTE: u32 = 1 << 2;
pub const FLAG_HUMP_UPPER_DECK: u32 = 1 << 3;

#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
pub struct AircraftVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    /// Longitudinal & circumferential/chordwise coordinates for procedural panel seams,
    /// cabin window rows, fan blades, and tail livery accents.
    pub uv: [f32; 2],
    /// Baked vertex ambient occlusion in `[0.1..=1.0]` (darkened at wing roots, pylons,
    /// nacelle throats, and belly fairings).
    pub ao: f32,
    pub mat_id: u32,
    /// Zero for fixed parts, 1..=4 for independently pivoted assemblies.
    pub spin_id: u32,
}

impl AircraftVertex {
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x2,
            3 => Float32,
            4 => Uint32,
            5 => Uint32
        ],
    };
}

#[derive(Debug, Clone)]
pub struct SpinGroup {
    /// (pivot in local metres, unit direction)
    pub spin_axis: (Vec3, Vec3),
    pub spin_vert_range: Range<usize>,
    pub speed_rad_s: f32,
}

#[derive(Debug, Clone)]
pub struct AircraftViewAnchors {
    pub length_m: f32,
    pub cockpit_eye_local: Vec3,
    pub chase_offset_local: Vec3,
    /// First group is the main rotor / propeller / radar. Empty on jets.
    pub spins: Box<[SpinGroup]>,
}

/// Local metres to Y-up ECEF axes. Pass true heading (or ground track),
/// nose-up pitch, and right-wing-down bank, all in radians.
pub fn aircraft_basis(lat_deg: f64, lon_deg: f64, heading: f64, pitch: f64, bank: f64) -> DMat3 {
    let (east, north, up) = crate::geodesy::enu_basis(lat_deg, lon_deg);
    let (sh, ch) = heading.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let (sb, cb) = bank.sin_cos();
    let track = north * ch + east * sh;
    let right = east * ch - north * sh;
    let pitched_up = up * cp - track * sp;
    DMat3::from_cols(
        track * cp + up * sp,
        pitched_up * cb + right * sb,
        right * cb - pitched_up * sb,
    )
}

pub struct AircraftMesh {
    pub vertices: Box<[AircraftVertex]>,
    pub indices: Box<[u16]>,
    pub anchors: AircraftViewAnchors,
    /// Material/feature bitmask (`FLAG_CABIN_WINDOWS`, `FLAG_DOUBLE_DECK`, `FLAG_MILITARY_MATTE`, ...).
    pub style_flags: u32,
    pub span_m: f32,
}

/// Mirrors group 1 binding 0. Model columns are unit vectors and a
/// camera-relative translation in metres. Perspective cameras only.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Aircraft3DUniforms {
    pub model: [[f32; 4]; 4],
    /// `[P[3].z * WGS84_A_M, style_flags_f32, length_m, span_m]`
    pub projection: [f32; 4],
    pub livery: AircraftLiveryUniforms,
    pub pivot_cos: [[f32; 4]; 4],
    pub axis_sin: [[f32; 4]; 4],
}

impl AircraftMesh {
    /// Pass the exact normalized-world perspective matrix used to form frame.view_proj.
    pub fn uniforms(
        &self,
        body: DMat3,
        origin_world: DVec3,
        eye_world: DVec3,
        projection: DMat4,
        seconds: f64,
        livery: AircraftLiveryUniforms,
    ) -> Aircraft3DUniforms {
        use crate::geodesy::WGS84_A_M;
        let mut model = DMat4::from_mat3(body);
        model.w_axis = ((origin_world - eye_world) * WGS84_A_M).extend(1.);
        let mut u = Aircraft3DUniforms {
            model: model.as_mat4().to_cols_array_2d(),
            projection: [
                (projection.w_axis.z * WGS84_A_M) as f32,
                self.style_flags as f32,
                self.anchors.length_m,
                self.span_m,
            ],
            livery,
            ..Aircraft3DUniforms::zeroed()
        };
        for (i, g) in self.anchors.spins.iter().enumerate() {
            let (s, c) = (seconds * f64::from(g.speed_rad_s)).sin_cos();
            let (pivot, axis) = g.spin_axis;
            u.pivot_cos[i] = pivot.extend(c as f32).to_array();
            u.axis_sin[i] = axis.extend(s as f32).to_array();
        }
        u
    }
}

// Length, span (main rotor diameter on helicopters), fuselage half-width in metres.
struct Spec {
    kind: WireframeKind,
    length: f32,
    span: f32,
    radius: f32,
}

const fn spec(kind: WireframeKind, length: f32, span: f32, radius: f32) -> Spec {
    Spec {
        kind,
        length,
        span,
        radius,
    }
}

const AIRFRAMES: [Spec; 32] = [
    spec(Boeing737, 39.5, 35.8, 1.88),
    spec(AirbusA320, 37.6, 35.8, 1.98),
    spec(Boeing747, 70.7, 64.4, 3.25),
    spec(Boeing757, 47.3, 38.1, 1.88),
    spec(Boeing767, 54.9, 47.6, 2.51),
    spec(Boeing777, 73.9, 64.8, 3.10),
    spec(Boeing787, 62.8, 60.1, 2.89),
    spec(AirbusA330, 63.7, 64.0, 2.82),
    spec(AirbusA340, 75.4, 63.5, 2.82),
    spec(AirbusA350, 66.8, 64.8, 2.98),
    spec(AirbusA380, 72.7, 79.8, 3.57),
    spec(RegionalJet, 36.2, 28.7, 1.50),
    spec(RegionalJetAft, 36.2, 24.9, 1.35),
    spec(BusinessJet, 30.4, 30.4, 1.28),
    spec(TurbopropRegional, 27.2, 27.1, 1.43),
    spec(GeneralAviationProp, 8.3, 11.0, 0.56),
    spec(FighterF35, 15.7, 10.7, 1.12),
    spec(FighterF22, 18.9, 13.6, 1.36),
    spec(FighterF16, 15.0, 9.5, 0.81),
    spec(FighterF15, 19.4, 13.1, 1.28),
    spec(FighterF18, 18.3, 13.6, 1.24),
    spec(FighterTyphoon, 16.0, 11.0, 0.96),
    spec(MilitaryAwacs, 46.6, 44.4, 1.88),
    spec(MilitaryAwacsWedgetail, 33.6, 35.8, 1.88),
    spec(MilitaryBomberB2, 21.0, 52.4, 2.4),
    spec(MilitaryUavReaper, 11.0, 20.1, 0.58),
    spec(MilitaryUavGlobalHawk, 14.5, 39.9, 0.72),
    spec(MilitaryTransportC17, 53.0, 51.7, 3.43),
    spec(MilitaryTransportA400M, 45.1, 42.4, 2.82),
    spec(MilitaryTransportC130, 29.8, 40.4, 1.90),
    spec(HeliUtility, 19.8, 16.36, 1.24),
    spec(HeliChinook, 30.1, 18.3, 1.90),
];

/// One lazy immutable allocation per airframe, no locking or cloning on hits.
pub fn get_solid_aircraft(kind: WireframeKind) -> Option<&'static AircraftMesh> {
    static CACHE: [OnceLock<AircraftMesh>; AIRFRAMES.len()] =
        [const { OnceLock::new() }; AIRFRAMES.len()];
    let i = AIRFRAMES.iter().position(|s| s.kind == kind)?;
    Some(CACHE[i].get_or_init(|| build(&AIRFRAMES[i])))
}

// Keep in sync with aircraft_3d.wgsl.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Zone {
    Upper = 0,
    Belly = 1,
    Tail = 2,
    Wing = 3,
    Cowl = 4,
    Metal = 5,
    Glass = 6,
    Stripe = 7,
    Red = 8,
    Green = 9,
    Strobe = 10,
    Blade = 11,
    Exhaust = 12,
    FanFace = 13,
    Beacon = 14,
    LandingLight = 15,
    DarkTrim = 16,
}
use Zone::*;

#[cfg(test)]
const MAX_ZONE_ID: u32 = DarkTrim as u32;

/// Proximity AO joint occluder (darkens adjacent crease vertices facing into joints).
#[derive(Clone, Copy)]
struct AoJoint {
    center: Vec3,
    radius: f32,
    strength: f32,
}

#[derive(Default)]
struct Builder {
    vertices: Vec<AircraftVertex>,
    indices: Vec<u16>,
    spins: Vec<SpinGroup>,
    joints: Vec<AoJoint>,
    spin_id: u32,
}

// Fuselage / nacelle stations run nose (+X) to tail (-X): x, vertical centre, height and width radii.
type Station = (f32, f32, f32, f32);

// 16-point supercritical airfoil profile `(chord_frac, thickness_frac)` (CCW upper LE->TE, lower TE->LE).
const SUPERCRITICAL_AIRFOIL: [(f32, f32); 16] = [
    (0.00, 0.00),
    (0.03, 0.38),
    (0.10, 0.70),
    (0.22, 0.93),
    (0.38, 1.00),
    (0.56, 0.89),
    (0.75, 0.60),
    (0.91, 0.27),
    (1.00, 0.045),
    (1.00, -0.045),
    (0.90, -0.10),
    (0.72, -0.26),
    (0.50, -0.49),
    (0.28, -0.60),
    (0.11, -0.48),
    (0.03, -0.27),
];

// 12-point symmetrical airfoil profile for vertical fins, horizontal stabilizers, winglets & pylons.
const SYMMETRIC_AIRFOIL: [(f32, f32); 12] = [
    (0.00, 0.00),
    (0.05, 0.48),
    (0.18, 0.88),
    (0.36, 1.00),
    (0.62, 0.76),
    (0.86, 0.34),
    (1.00, 0.05),
    (1.00, -0.05),
    (0.86, -0.34),
    (0.62, -0.76),
    (0.36, -1.00),
    (0.18, -0.88),
];

fn is_emissive(m: Zone) -> bool {
    matches!(m, Red | Green | Strobe | Beacon | LandingLight)
}

impl Builder {
    fn add_joint(&mut self, center: Vec3, radius: f32, strength: f32) {
        self.joints.push(AoJoint {
            center,
            radius: radius.max(0.05),
            strength: strength.clamp(0.0, 0.65),
        });
    }

    fn vertex(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], ao: f32, m: Zone) -> u16 {
        let id = u16::try_from(self.vertices.len()).expect("AircraftVertex count exceeded u16::MAX");
        let n_unit = if n.length_squared() > 1e-10 {
            n.normalize()
        } else {
            Vec3::Y
        };
        self.vertices.push(AircraftVertex {
            pos: p.to_array(),
            normal: n_unit.to_array(),
            uv,
            ao: if is_emissive(m) {
                1.0
            } else {
                ao.clamp(0.15, 1.0)
            },
            mat_id: m as u32,
            spin_id: self.spin_id,
        });
        id
    }

    /// Push a single oriented triangle only if non-degenerate; enforces CCW alignment with vertex normals.
    fn push_tri(&mut self, a: u16, b: u16, c: u16) {
        let va = self.vertices[a as usize];
        let vb = self.vertices[b as usize];
        let vc = self.vertices[c as usize];
        let pa = Vec3::from(va.pos);
        let pb = Vec3::from(vb.pos);
        let pc = Vec3::from(vc.pos);
        let area = (pb - pa).cross(pc - pa);
        if area.length_squared() <= 1e-13 {
            return;
        }
        let nsum = Vec3::from(va.normal) + Vec3::from(vb.normal) + Vec3::from(vc.normal);
        if nsum.dot(area) >= 0.0 {
            self.indices.extend([a, b, c]);
        } else {
            self.indices.extend([a, c, b]);
        }
    }

    /// Flat polygonal face with planar UVs and outward orientation check.
    fn face_uv(&mut self, points: &[Vec3], uvs: &[[f32; 2]], outward: Vec3, ao: f32, m: Zone) {
        if points.len() < 3 {
            return;
        }
        let mut area_vec = Vec3::ZERO;
        for k in 2..points.len() {
            area_vec += (points[k - 1] - points[0]).cross(points[k] - points[0]);
        }
        if area_vec.length_squared() <= 1e-13 {
            return;
        }
        let n = area_vec.normalize();
        let reverse = n.dot(outward) < 0.0;
        let final_n = if reverse { -n } else { n };
        let first = self.vertices.len() as u16;
        for (idx, &p) in points.iter().enumerate() {
            let uv = uvs.get(idx).copied().unwrap_or([0.5, 0.5]);
            self.vertex(p, final_n, uv, ao, m);
        }
        for k in 2..points.len() as u16 {
            let end = first + k;
            if reverse {
                self.push_tri(first, end, end - 1);
            } else {
                self.push_tri(first, end - 1, end);
            }
        }
    }

    fn face(&mut self, points: &[Vec3], outward: Vec3, ao: f32, m: Zone) {
        let mut uvs = Vec::with_capacity(points.len());
        let denom = (points.len().saturating_sub(1)).max(1) as f32;
        for i in 0..points.len() {
            let a = TAU * i as f32 / denom;
            uvs.push([0.5 + 0.45 * a.cos(), 0.5 + 0.45 * a.sin()]);
        }
        self.face_uv(points, &uvs, outward, ao, m);
    }

    /// Closed extrusion between matching convex sections with per-side flat normals & AO.
    fn join<const N: usize>(&mut self, a: [Vec3; N], b: [Vec3; N], ao_a: f32, ao_b: f32, m: Zone) {
        let ca = a.iter().sum::<Vec3>() / N as f32;
        let cb = b.iter().sum::<Vec3>() / N as f32;
        self.face(&a, ca - cb, ao_a, m);
        self.face(&b, cb - ca, ao_b, m);
        let ao_mid = 0.5 * (ao_a + ao_b);
        for i in 0..N {
            let j = (i + 1) % N;
            let v0 = i as f32 / N as f32;
            let v1 = (i + 1) as f32 / N as f32;
            self.face_uv(
                &[a[i], a[j], b[j], b[i]],
                &[[0.0, v0], [0.0, v1], [1.0, v1], [1.0, v0]],
                a[i] + a[j] - 2.0 * ca,
                ao_mid,
                m,
            );
        }
    }

    fn beam(&mut self, a: Vec3, b: Vec3, r: f32, ao: f32, m: Zone) {
        let dir = (b - a).normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return;
        }
        let u = dir.any_orthonormal_vector() * r;
        let v = dir.cross(u);
        let ring = |p: Vec3| {
            [
                p + u,
                p + (u + v) * 0.7071,
                p + v,
                p + (-u + v) * 0.7071,
                p - u,
                p + (-u - v) * 0.7071,
                p - v,
                p + (u - v) * 0.7071,
            ]
        };
        self.join(ring(a), ring(b), ao, ao, m);
    }

    fn light(&mut self, p: Vec3, r: f32, m: Zone) {
        let r = r.max(0.015);
        for x in [-r, r] {
            for y in [-r, r] {
                for z in [-r, r] {
                    self.face(
                        &[p + Vec3::X * x, p + Vec3::Y * y, p + Vec3::Z * z],
                        vec3(x, y, z),
                        1.0,
                        m,
                    );
                }
            }
        }
    }

    /// High-resolution smooth elliptical skin loft with seam-free UVs (`0..=1`),
    /// smooth analytic normals, vertex AO, and clean optional front/back end caps.
    #[allow(clippy::too_many_arguments)]
    fn loft_ext(
        &mut self,
        stations: &[Station],
        z: f32,
        sides: usize,
        inward: bool,
        cap_front: bool,
        cap_back: bool,
        ao_fn: impl Fn(usize, f32, f32) -> f32,
        paint: impl Fn(usize, f32, f32) -> Zone,
    ) {
        if stations.len() < 2 || sides < 6 {
            return;
        }
        let x_front = stations[0].0;
        let x_back = stations[stations.len() - 1].0;
        let x_span = (x_front - x_back).abs().max(1e-4);

        let point = |i: usize, j: usize| -> Vec3 {
            let (x, y, h, w) = stations[i];
            let angle = TAU * (j % sides) as f32 / sides as f32;
            let (s, c) = angle.sin_cos();
            vec3(x, y + h * c, z + w * s)
        };

        let normal_at = |k: usize, j: usize| -> Vec3 {
            let (_, _, h, w) = stations[k];
            let angle = TAU * (j % sides) as f32 / sides as f32;
            let (s, c) = angle.sin_cos();
            let k_prev = k.saturating_sub(1);
            let k_next = (k + 1).min(stations.len() - 1);
            let tangent = point(k_prev, j) - point(k_next, j);
            let radial = vec3(0.0, c * w.max(1e-4), s * h.max(1e-4));
            let n = if tangent.x.abs() > 1e-5 {
                radial - Vec3::X * (radial.dot(tangent) / tangent.x)
            } else {
                radial
            };
            let n_unit = n.normalize_or_zero();
            let n_dir = if n_unit.length_squared() < 0.5 {
                vec3(0.0, c, s)
            } else {
                n_unit
            };
            if inward { -n_dir } else { n_dir }
        };

        let mut shared: std::collections::HashMap<(usize, usize, u32), u16> =
            std::collections::HashMap::with_capacity(stations.len() * (sides + 1));

        for i in 0..stations.len() - 1 {
            let u_mid = ((x_front - 0.5 * (stations[i].0 + stations[i + 1].0)) / x_span)
                .clamp(0.0, 1.0);
            for j in 0..sides {
                let v_mid = (j as f32 + 0.5) / sides as f32;
                let y_cos = (TAU * v_mid).cos();
                let m = paint(i, y_cos, u_mid);

                let corners = [(i, j), (i, j + 1), (i + 1, j + 1), (i + 1, j)];
                let ids = corners.map(|(k, t)| {
                    *shared.entry((k, t, m as u32)).or_insert_with(|| {
                        let p = point(k, t);
                        let n = normal_at(k, t);
                        let u_k = ((x_front - stations[k].0) / x_span).clamp(0.0, 1.0);
                        let v_t = t as f32 / sides as f32;
                        let yc = (TAU * v_t).cos();
                        let ao = ao_fn(k, yc, u_k);
                        self.vertex(p, n, [u_k, v_t], ao, m)
                    })
                });
                let [a, b, c, d] = ids;
                if inward {
                    self.push_tri(a, c, d);
                    self.push_tri(a, b, c);
                } else {
                    self.push_tri(a, d, c);
                    self.push_tri(a, c, b);
                }
            }
        }

        if cap_front {
            let ring: Vec<Vec3> = (0..sides).map(|j| point(0, j)).collect();
            let ao = ao_fn(0, 0.5, 0.0);
            self.face(&ring, if inward { -Vec3::X } else { Vec3::X }, ao, paint(0, 1.0, 0.0));
        }
        if cap_back {
            let last = stations.len() - 1;
            let ring: Vec<Vec3> = (0..sides).map(|j| point(last, j)).collect();
            let ao = ao_fn(last, 0.5, 1.0);
            self.face(
                &ring,
                if inward { Vec3::X } else { -Vec3::X },
                ao,
                paint(last.saturating_sub(1), 1.0, 1.0),
            );
        }
    }

    fn loft(
        &mut self,
        stations: &[Station],
        z: f32,
        sides: usize,
        paint: impl Fn(usize, f32) -> Zone,
    ) {
        self.loft_ext(
            stations,
            z,
            sides,
            false,
            true,
            true,
            |_, yc, _| 0.80 + 0.19 * (yc * 0.5 + 0.5),
            |i, yc, _| paint(i, yc),
        );
    }

    fn pod(&mut self, p: Vec3, size: Vec3, ao_scale: f32, sides: usize, m: Zone) {
        let stations = [
            (1.00, 0.14),
            (0.84, 0.56),
            (0.55, 0.89),
            (0.18, 0.99),
            (-0.18, 0.98),
            (-0.58, 0.84),
            (-0.85, 0.50),
            (-1.00, 0.13),
        ]
        .map(|(x, r)| (p.x + size.x * x, p.y, size.y * r, size.z * r));
        self.loft_ext(
            &stations,
            p.z,
            sides,
            false,
            true,
            true,
            |_, yc, _| (0.76 + 0.22 * (yc * 0.5 + 0.5)) * ao_scale,
            |_, _, _| m,
        );
    }

    /// Multi-station cambered or symmetric smooth airfoil strip (`sections`: `(le_pos, chord, half_thickness)`).
    /// Produces smooth normals around the airfoil chord, crisp trailing edges, span/chord UVs, and root-to-tip AO.
    #[allow(clippy::too_many_arguments)]
    fn foil_strip(
        &mut self,
        sections: &[(Vec3, f32, f32)],
        profile: &[(f32, f32)],
        ao_root: f32,
        ao_tip: f32,
        m: Zone,
        cap_root: bool,
        cap_tip: bool,
    ) {
        if sections.len() < 2 || profile.len() < 4 {
            return;
        }
        let n_sec = sections.len();
        let n_prof = profile.len();

        // Compute span-aligned normal at each section (pointing +Y for wings/stabs, or +Z for vertical fins)
        let mut sec_normals = Vec::with_capacity(n_sec);
        let mut span_cum = vec![0.0_f32; n_sec];
        for i in 1..n_sec {
            span_cum[i] = span_cum[i - 1] + sections[i].0.distance(sections[i - 1].0);
        }
        let total_span = span_cum[n_sec - 1].max(1e-4);

        for i in 0..n_sec {
            let prev = i.saturating_sub(1);
            let next = (i + 1).min(n_sec - 1);
            let span_dir = (sections[next].0 - sections[prev].0).normalize_or_zero();
            let mut up = Vec3::X.cross(span_dir).normalize_or_zero();
            if up.length_squared() < 0.5 {
                up = Vec3::Y;
            } else if up.y < -0.15 || (up.y.abs() <= 0.15 && up.z < 0.0) {
                up = -up;
            }
            sec_normals.push(up);
        }

        // Build ring positions for every section
        let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(n_sec);
        for (si, &(le, chord, half_t)) in sections.iter().enumerate() {
            let up = sec_normals[si];
            let ring: Vec<Vec3> = profile
                .iter()
                .map(|&(cx, cy)| le - Vec3::X * (cx * chord) + up * (cy * half_t))
                .collect();
            rings.push(ring);
        }

        // Build smooth vertex rings (emit per-section vertices so normals smoothly wrap around LE)
        let mut vert_ids: Vec<Vec<u16>> = Vec::with_capacity(n_sec);
        for si in 0..n_sec {
            let u_span = span_cum[si] / total_span;
            let ao_base = ao_root + (ao_tip - ao_root) * u_span.sqrt();
            let span_tan = if si == 0 {
                sections[1].0 - sections[0].0
            } else if si == n_sec - 1 {
                sections[n_sec - 1].0 - sections[n_sec - 2].0
            } else {
                sections[si + 1].0 - sections[si - 1].0
            };
            let mut ring_ids = Vec::with_capacity(n_prof);
            for pi in 0..n_prof {
                let p_prev = rings[si][(pi + n_prof - 1) % n_prof];
                let p_next = rings[si][(pi + 1) % n_prof];
                let chord_tan = p_next - p_prev;
                let mut n = span_tan.cross(chord_tan).normalize_or_zero();
                // Ensure outward orientation away from section centroid
                let center = sections[si].0 - Vec3::X * (sections[si].1 * 0.42);
                let out_hint = rings[si][pi] - center;
                if n.dot(out_hint) < 0.0 {
                    n = -n;
                }
                let (cx, cy) = profile[pi];
                let under_mul = if cy < 0.0 { 0.84 } else { 1.0 };
                let id = self.vertex(rings[si][pi], n, [u_span, cx], ao_base * under_mul, m);
                ring_ids.push(id);
            }
            vert_ids.push(ring_ids);
        }

        for si in 0..n_sec - 1 {
            for pi in 0..n_prof {
                let pj = (pi + 1) % n_prof;
                let a = vert_ids[si][pi];
                let b = vert_ids[si][pj];
                let c = vert_ids[si + 1][pj];
                let d = vert_ids[si + 1][pi];
                self.push_tri(a, b, c);
                self.push_tri(a, c, d);
            }
        }

        if cap_root {
            let out = (sections[0].0 - sections[1].0).normalize_or_zero();
            self.face(&rings[0], out, ao_root, m);
        }
        if cap_tip {
            let out = (sections[n_sec - 1].0 - sections[n_sec - 2].0).normalize_or_zero();
            self.face(&rings[n_sec - 1], out, ao_tip, m);
        }
    }

    /// Convenience 2-station symmetrical or cambered airfoil.
    fn foil(&mut self, a: Vec3, b: Vec3, root: f32, tip: f32, thickness: f32, m: Zone) {
        let mid_le = a.lerp(b, 0.5);
        let mid_c = 0.5 * (root + tip);
        let mid_t = thickness * (mid_c / root.max(0.01)).sqrt();
        let tip_t = thickness * (tip / root.max(0.01)).sqrt();
        let profile: &[(f32, f32)] = if m == Wing {
            &SUPERCRITICAL_AIRFOIL
        } else {
            &SYMMETRIC_AIRFOIL
        };
        let ao_root = if m == Wing { 0.62 } else { 0.68 };
        self.foil_strip(
            &[(a, root, thickness), (mid_le, mid_c, mid_t), (b, tip, tip_t)],
            profile,
            ao_root,
            0.98,
            m,
            true,
            true,
        );
    }

    /// Detailed hollow-lip annular turbofan nacelle with recessed compressor fan face,
    /// polished metallic intake lip, spinner cone, and hot titanium core exhaust nozzle + plug.
    fn turbofan(&mut self, front: Vec3, len: f32, r: f32, sides: usize) {
        self.add_joint(front - Vec3::X * (len * 0.45), r * 1.9, 0.34);

        // 1. Outer aerodynamic cowl + titanium exhaust nozzle
        let outer_stations = [
            (0.00, 0.80),
            (0.03, 0.92),
            (0.09, 0.99),
            (0.26, 1.02),
            (0.50, 0.99),
            (0.70, 0.89),
            (0.78, 0.77),
            (0.84, 0.58),
            (0.95, 0.49),
            (1.06, 0.40),
        ]
        .map(|(x, k)| (front.x - len * x, front.y, r * k, r * k));
        self.loft_ext(
            &outer_stations,
            front.z,
            sides,
            false,
            false,
            false,
            |i, yc, _| {
                let hemi = 0.76 + 0.22 * (yc * 0.5 + 0.5);
                if i <= 1 {
                    0.96
                } else if i >= 7 {
                    hemi * 0.72
                } else {
                    hemi
                }
            },
            |i, _, _| {
                if i <= 1 {
                    Metal
                } else if i >= 6 {
                    Exhaust
                } else {
                    Cowl
                }
            },
        );

        // 2. Inner hollow intake lip & recessed acoustic throat (faces inward!)
        let inner_stations = [
            (0.00, 0.80),
            (0.03, 0.73),
            (0.11, 0.71),
            (0.28, 0.69),
        ]
        .map(|(x, k)| (front.x - len * x, front.y, r * k, r * k));
        self.loft_ext(
            &inner_stations,
            front.z,
            sides,
            true,
            false,
            false,
            |i, _, _| match i {
                0 => 0.78,
                1 => 0.52,
                2 => 0.34,
                _ => 0.22,
            },
            |i, _, _| if i == 0 { Metal } else { DarkTrim },
        );

        // 3. Recessed dark compressor FanFace annulus (polar UVs for shader fan blades!)
        let fan_x = front.x - len * 0.28;
        let r_inner = r * 0.22;
        let r_outer = r * 0.69;
        let mut inner_ids = Vec::with_capacity(sides + 1);
        let mut outer_ids = Vec::with_capacity(sides + 1);
        for j in 0..=sides {
            let v = j as f32 / sides as f32;
            let (s, c) = (TAU * (j % sides) as f32 / sides as f32).sin_cos();
            let p_in = vec3(fan_x, front.y + r_inner * c, front.z + r_inner * s);
            let p_out = vec3(fan_x, front.y + r_outer * c, front.z + r_outer * s);
            inner_ids.push(self.vertex(p_in, Vec3::X, [0.25, v], 0.36, FanFace));
            outer_ids.push(self.vertex(p_out, Vec3::X, [1.00, v], 0.20, FanFace));
        }
        for j in 0..sides {
            let a = inner_ids[j];
            let b = outer_ids[j];
            let c = outer_ids[j + 1];
            let d = inner_ids[j + 1];
            self.push_tri(a, b, c);
            self.push_tri(a, c, d);
        }

        // 4. Conical metallic spinner protruding forward from fan center
        let spinner_stations = [
            (0.15, 0.03),
            (0.19, 0.11),
            (0.24, 0.18),
            (0.28, 0.22),
        ]
        .map(|(x, k)| (front.x - len * x, front.y, r * k, r * k));
        self.loft_ext(
            &spinner_stations,
            front.z,
            (sides / 2).max(10),
            false,
            true,
            false,
            |i, _, _| 0.42 + 0.14 * i as f32,
            |_, _, _| Metal,
        );

        // 5. Rear exhaust nozzle annulus + pointed hot titanium exhaust plug
        let nozzle_x = front.x - len * 1.06;
        let plug_r = r * 0.24;
        let noz_r = r * 0.40;
        let plug_sides = (sides / 2).max(10);
        let mut n_in = Vec::with_capacity(plug_sides + 1);
        let mut n_out = Vec::with_capacity(plug_sides + 1);
        for j in 0..=plug_sides {
            let v = j as f32 / plug_sides as f32;
            let (s, c) = (TAU * (j % plug_sides) as f32 / plug_sides as f32).sin_cos();
            n_in.push(self.vertex(
                vec3(nozzle_x, front.y + plug_r * c, front.z + plug_r * s),
                -Vec3::X,
                [0.2, v],
                0.22,
                DarkTrim,
            ));
            n_out.push(self.vertex(
                vec3(nozzle_x, front.y + noz_r * c, front.z + noz_r * s),
                -Vec3::X,
                [1.0, v],
                0.28,
                DarkTrim,
            ));
        }
        for j in 0..plug_sides {
            self.push_tri(n_in[j], n_out[j + 1], n_out[j]);
            self.push_tri(n_in[j], n_in[j + 1], n_out[j + 1]);
        }
        let plug_stations = [
            (1.04, 0.24),
            (1.13, 0.16),
            (1.22, 0.06),
            (1.27, 0.025),
        ]
        .map(|(x, k)| (front.x - len * x, front.y, r * k, r * k));
        self.loft_ext(
            &plug_stations,
            front.z,
            plug_sides,
            false,
            false,
            true,
            |_, _, _| 0.56,
            |_, _, _| Exhaust,
        );
    }

    /// Turboprop nacelle (closed sleek intake cowling + exhaust stack).
    fn turboprop_nacelle(&mut self, front: Vec3, len: f32, r: f32, sides: usize) {
        self.add_joint(front - Vec3::X * (len * 0.4), r * 1.8, 0.30);
        let stations = [
            (0.00, 0.52),
            (0.06, 0.84),
            (0.20, 0.98),
            (0.45, 1.00),
            (0.72, 0.86),
            (0.88, 0.58),
            (1.00, 0.28),
        ]
        .map(|(x, k)| (front.x - len * x, front.y, r * k, r * k));
        self.loft_ext(
            &stations,
            front.z,
            sides,
            false,
            true,
            true,
            |i, yc, _| (0.76 + 0.22 * (yc * 0.5 + 0.5)) * if i >= 5 { 0.78 } else { 1.0 },
            |i, _, _| {
                if i == 0 {
                    Metal
                } else if i >= 5 {
                    Exhaust
                } else {
                    Cowl
                }
            },
        );
        // Chin oil-cooler scoop
        self.pod(
            front + vec3(-len * 0.16, -r * 0.82, 0.0),
            vec3(len * 0.16, r * 0.26, r * 0.38),
            0.72,
            10,
            DarkTrim,
        );
    }

    fn spin(&mut self, pivot: Vec3, axis: Vec3, speed_rad_s: f32, draw: impl FnOnce(&mut Self)) {
        let start = self.vertices.len();
        self.spin_id = self.spins.len() as u32 + 1;
        draw(self);
        self.spin_id = 0;
        self.spins.push(SpinGroup {
            spin_axis: (pivot, axis),
            spin_vert_range: start..self.vertices.len(),
            speed_rad_s,
        });
    }

    fn rotor(&mut self, p: Vec3, axis: Vec3, r: f32, count: usize, speed: f32) {
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        // Rotor hub mast + swashplate collar (non-spinning base)
        self.beam(p - axis * r * 0.065, p + axis * r * 0.025, r * 0.055, 0.72, Metal);
        self.spin(p, axis, speed, |b| {
            // Spinning hub cap
            b.beam(p - axis * r * 0.012, p + axis * r * 0.042, r * 0.072, 0.84, Metal);
            for i in 0..count {
                let (s, c) = (TAU * i as f32 / count as f32).sin_cos();
                let d = (u * c + v * s) * r;
                let t = axis.cross(d);
                let section = |dist: f32, width: f32, twist: f32| {
                    let center = p + d * dist - t * (dist * 0.035);
                    let w = (t + axis * (r * twist)) * width;
                    let h = axis * (r * 0.0085);
                    [
                        center + w + h * 0.4,
                        center + w * 0.25 + h,
                        center - w + h * 0.2,
                        center - w - h * 0.2,
                        center + w * 0.25 - h * 0.7,
                        center + w - h * 0.4,
                    ]
                };
                // 2-segment twisted airfoil blade for smooth specularity
                b.join(
                    section(0.04, 0.036, 0.22),
                    section(0.52, 0.032, 0.14),
                    0.75,
                    0.92,
                    Blade,
                );
                b.join(
                    section(0.52, 0.032, 0.14),
                    section(1.00, 0.022, 0.08),
                    0.92,
                    0.98,
                    Blade,
                );
            }
        });
    }

    /// Proximity AO pass: darkens structural junction creases facing into nearby joints.
    fn bake_proximity_ao(&mut self) {
        if self.joints.is_empty() {
            return;
        }
        for v in &mut self.vertices {
            if v.mat_id == Red as u32
                || v.mat_id == Green as u32
                || v.mat_id == Strobe as u32
                || v.mat_id == Beacon as u32
                || v.mat_id == LandingLight as u32
            {
                v.ao = 1.0;
                continue;
            }
            let p = Vec3::from(v.pos);
            let n = Vec3::from(v.normal);
            let mut occ = 0.0_f32;
            for j in &self.joints {
                let to_joint = j.center - p;
                let dist = to_joint.length();
                if dist < j.radius && dist > 1e-4 {
                    let falloff = 1.0 - dist / j.radius;
                    let facing = (n.dot(to_joint / dist) * 0.5 + 0.5).clamp(0.15, 1.0);
                    occ = (occ + j.strength * falloff * falloff * facing).min(0.62);
                }
            }
            v.ao = (v.ao * (1.0 - occ)).clamp(0.18, 1.0);
        }
    }
}

fn style_flags_for(kind: WireframeKind) -> u32 {
    match kind {
        AirbusA380 => FLAG_CABIN_WINDOWS | FLAG_DOUBLE_DECK,
        Boeing747 => FLAG_CABIN_WINDOWS | FLAG_HUMP_UPPER_DECK,
        Boeing737
        | AirbusA320
        | Boeing757
        | Boeing767
        | Boeing777
        | Boeing787
        | AirbusA330
        | AirbusA340
        | AirbusA350
        | RegionalJet
        | RegionalJetAft
        | BusinessJet
        | TurbopropRegional => FLAG_CABIN_WINDOWS,
        FighterF35
        | FighterF22
        | FighterF16
        | FighterF15
        | FighterF18
        | FighterTyphoon
        | MilitaryAwacs
        | MilitaryAwacsWedgetail
        | MilitaryBomberB2
        | MilitaryUavReaper
        | MilitaryUavGlobalHawk
        | MilitaryTransportC17
        | MilitaryTransportA400M
        | MilitaryTransportC130
        | HeliChinook => FLAG_MILITARY_MATTE,
        GeneralAviationProp | HeliUtility => 0,
        _ => 0,
    }
}

fn build(s: &Spec) -> AircraftMesh {
    let mut b = Builder::default();
    let eye = match s.kind {
        HeliUtility | HeliChinook => helicopter(&mut b, s),
        FighterF35 | FighterF22 | FighterF16 | FighterF15 | FighterF18 | FighterTyphoon => {
            fighter(&mut b, s)
        }
        MilitaryBomberB2 => flying_wing(&mut b, s),
        MilitaryUavReaper => reaper(&mut b),
        MilitaryUavGlobalHawk => global_hawk(&mut b, s),
        _ => transport(&mut b, s),
    };
    b.bake_proximity_ao();
    let distance = (s.length * 1.45).max(s.span * 1.12);
    AircraftMesh {
        vertices: b.vertices.into_boxed_slice(),
        indices: b.indices.into_boxed_slice(),
        anchors: AircraftViewAnchors {
            length_m: s.length,
            cockpit_eye_local: eye,
            chase_offset_local: vec3(-distance, 0.31 * distance, 0.),
            spins: b.spins.into_boxed_slice(),
        },
        style_flags: style_flags_for(s.kind),
        span_m: s.span,
    }
}

fn skin(height: f32) -> Zone {
    if height < -0.26 {
        Belly
    } else if height < -0.04 {
        Stripe
    } else {
        Upper
    }
}

fn transport(b: &mut Builder, s: &Spec) -> Vec3 {
    let (k, l, r, half) = (s.kind, s.length, s.radius, s.span * 0.5);
    let cargo = matches!(
        k,
        MilitaryTransportC17 | MilitaryTransportA400M | MilitaryTransportC130
    );
    let ga = k == GeneralAviationProp;
    let turboprop = matches!(
        k,
        MilitaryTransportA400M | MilitaryTransportC130 | TurbopropRegional
    );
    let high = cargo || ga || turboprop;
    let t_tail = matches!(
        k,
        RegionalJetAft
            | BusinessJet
            | TurbopropRegional
            | MilitaryTransportC17
            | MilitaryTransportA400M
    );
    let aft_mounted = matches!(k, RegionalJetAft | BusinessJet);
    let jumbo = k == Boeing747;
    let a380 = k == AirbusA380;
    let nose = if ga { 0.465 * l } else { 0.5 * l };
    let h = r * match k {
        AirbusA380 => 1.24,
        GeneralAviationProp => 1.28,
        _ => 1.03,
    };
    let wx = if ga {
        0.24 * l
    } else {
        nose - r * if matches!(k, Boeing737 | Boeing757 | Boeing787) {
            1.28
        } else {
            1.08
        }
    };
    let roof = if jumbo { 0.62 * h } else { 0.0 };
    let ramp = if cargo { 0.72 * h } else { 0.36 * h };

    // 22-station smooth lofted fuselage with true radome curvature, recessed cockpit brow,
    // 747 upper deck / A380 tall double-deck profile, and tapered APU tailcone.
    let stations: Vec<Station> = if jumbo {
        vec![
            (nose, -0.22 * h, 0.05 * h, 0.05 * r),
            (nose - 0.16 * r, -0.20 * h, 0.22 * h, 0.24 * r),
            (nose - 0.44 * r, -0.17 * h, 0.44 * h, 0.48 * r),
            (nose - 0.80 * r, -0.12 * h, 0.64 * h, 0.69 * r),
            (wx + 0.14 * r, 0.08 * h, 0.78 * h, 0.82 * r),
            (wx - 0.18 * r, 0.24 * h, 0.92 * h, 0.91 * r), // 747 upper-deck windshield!
            (wx - 0.68 * r, 0.42 * h, 1.18 * h, 0.97 * r),
            (wx - 1.30 * r, 0.48 * h, 1.31 * h, 0.99 * r),
            (0.24 * l, 0.46 * h, 1.32 * h, r),
            (0.16 * l, 0.42 * h, 1.30 * h, r),
            (0.11 * l, 0.28 * h, 1.18 * h, r), // smooth dorsal hump taper
            (0.06 * l, 0.10 * h, 1.05 * h, r),
            (0.00 * l, 0.00, h, r),
            (-0.10 * l, 0.00, h, r),
            (-0.22 * l, 0.00, h, r),
            (-0.29 * l, 0.14 * ramp, 0.89 * h, 0.92 * r),
            (-0.35 * l, 0.42 * ramp, 0.72 * h, 0.76 * r),
            (-0.40 * l, 0.68 * ramp, 0.52 * h, 0.55 * r),
            (-0.45 * l, 0.88 * ramp, 0.30 * h, 0.33 * r),
            (-0.485 * l, 0.98 * ramp, 0.14 * h, 0.15 * r),
            (-0.50 * l, ramp, 0.06 * h, 0.06 * r),
        ]
    } else if a380 {
        vec![
            (nose, -0.18 * h, 0.06 * h, 0.06 * r),
            (nose - 0.18 * r, -0.16 * h, 0.26 * h, 0.28 * r),
            (nose - 0.48 * r, -0.12 * h, 0.50 * h, 0.54 * r),
            (nose - 0.82 * r, -0.06 * h, 0.72 * h, 0.74 * r),
            (wx, 0.02 * h, 0.86 * h, 0.85 * r), // A380 low-mounted wide cockpit
            (wx - 0.45 * r, 0.06 * h, 0.96 * h, 0.95 * r),
            (wx - 1.05 * r, 0.05 * h, 1.00 * h, 0.99 * r),
            (0.24 * l, 0.02 * h, 1.01 * h, r),
            (0.12 * l, 0.0, h, r),
            (0.00 * l, 0.0, h, r),
            (-0.12 * l, 0.0, h, r),
            (-0.24 * l, 0.0, h, r),
            (-0.31 * l, 0.16 * ramp, 0.88 * h, 0.90 * r),
            (-0.37 * l, 0.44 * ramp, 0.70 * h, 0.72 * r),
            (-0.42 * l, 0.72 * ramp, 0.48 * h, 0.50 * r),
            (-0.465 * l, 0.92 * ramp, 0.26 * h, 0.27 * r),
            (-0.50 * l, ramp, 0.07 * h, 0.07 * r),
        ]
    } else {
        vec![
            (nose, -0.20 * h, 0.05 * h, 0.05 * r),
            (nose * 0.88 + wx * 0.12, -0.18 * h, 0.22 * h, 0.26 * r),
            (nose * 0.68 + wx * 0.32, -0.14 * h, 0.43 * h, 0.50 * r),
            (nose * 0.38 + wx * 0.62, -0.08 * h, 0.60 * h, 0.68 * r),
            (wx + 0.08 * r, -0.01 * h, 0.73 * h, 0.80 * r),
            (wx - 0.22 * r, 0.02 * h, 0.86 * h, 0.90 * r),
            (wx - 0.66 * r, 0.02 * h, 0.96 * h, 0.97 * r),
            (wx - 1.15 * r, 0.0, h, r),
            (0.18 * l, 0.0, h, r),
            (0.08 * l, 0.0, h, r),
            (-0.02 * l, 0.0, h, r),
            (-0.12 * l, 0.0, h, r),
            (-0.23 * l, 0.0, h, r),
            (-0.30 * l, 0.16 * ramp, 0.87 * h, 0.90 * r),
            (-0.36 * l, 0.46 * ramp, 0.68 * h, 0.72 * r),
            (-0.41 * l, 0.72 * ramp, 0.47 * h, 0.51 * r),
            (-0.455 * l, 0.90 * ramp, 0.26 * h, 0.29 * r),
            (-0.485 * l, 0.98 * ramp, 0.13 * h, 0.14 * r),
            (-0.50 * l, ramp, 0.055 * h, 0.06 * r),
        ]
    };

    let glass_station = if jumbo { 5 } else { 4 };
    let fus_sides = if ga { 28 } else { 32 };
    b.loft_ext(
        &stations,
        0.0,
        fus_sides,
        false,
        true,
        false,
        |i, yc, _| {
            let hemi = 0.78 + 0.21 * (yc * 0.5 + 0.5);
            if i == glass_station && yc > 0.12 {
                0.84
            } else {
                hemi
            }
        },
        |i, yc, _| {
            if i == glass_station && yc > 0.14 && yc < 0.78 {
                Glass
            } else if i == stations.len() - 2 {
                Exhaust
            } else {
                skin(yc)
            }
        },
    );
    // Crisp APU tailcone exhaust ring
    let tail_pt = stations[stations.len() - 1];
    b.pod(
        vec3(tail_pt.0 + 0.005 * l, tail_pt.1, 0.0),
        vec3(0.012 * l, tail_pt.2 * 0.92, tail_pt.3 * 0.92),
        0.60,
        12,
        Exhaust,
    );

    let eye = vec3(wx - 0.18 * r, 0.55 * h + roof * 0.78, 0.0);

    // Wing & engine geometry parameters
    let (sweep, root, tip, rise, winglet, engine) = match k {
        Boeing737 => (0.213, 0.195, 0.052, 1.85, 2.25, 1.12),
        AirbusA320 => (0.22, 0.20, 0.054, 1.75, 2.4, 1.21),
        Boeing747 => (0.34, 0.28, 0.062, 3.2, 2.0, 1.50),
        Boeing757 => (0.21, 0.18, 0.052, 1.9, 2.45, 1.19),
        Boeing767 => (0.26, 0.21, 0.052, 2.4, 2.95, 1.46),
        Boeing777 => (0.29, 0.23, 0.050, 3.65, 0.0, 1.95),
        Boeing787 => (0.29, 0.226, 0.044, 4.55, 0.0, 1.78),
        AirbusA330 => (0.28, 0.225, 0.055, 3.05, 2.7, 1.62),
        AirbusA340 => (0.28, 0.22, 0.052, 3.05, 2.75, 1.35),
        AirbusA350 => (0.28, 0.221, 0.052, 3.65, 3.45, 1.81),
        AirbusA380 => (0.32, 0.29, 0.078, 3.6, 2.45, 1.76),
        RegionalJet => (0.19, 0.17, 0.050, 1.42, 1.65, 0.91),
        RegionalJetAft => (0.20, 0.16, 0.048, 1.28, 1.45, 0.76),
        BusinessJet => (0.27, 0.205, 0.062, 1.21, 1.65, 0.77),
        TurbopropRegional => (0.04, 0.13, 0.063, 0.10, 0.0, 0.55),
        GeneralAviationProp => (0.02, 0.195, 0.13, 0.18, 0.0, 0.0),
        MilitaryAwacs => (0.30, 0.22, 0.070, 2.1, 0.0, 1.01),
        MilitaryAwacsWedgetail => (0.213, 0.195, 0.052, 1.85, 2.35, 1.06),
        MilitaryTransportC17 => (0.24, 0.23, 0.078, -1.0, 2.8, 1.37),
        MilitaryTransportA400M => (0.18, 0.19, 0.065, -0.7, 0.0, 0.88),
        MilitaryTransportC130 => (0.026, 0.165, 0.090, 0.25, 0.0, 0.76),
        _ => unreachable!(),
    };

    let wing = vec3(
        l * (root * 0.65),
        if high { h * 0.87 } else { -h * 0.52 },
        0.0,
    );

    // Blended wing-body belly Karman fairing on low-wing jets
    if !high {
        b.pod(
            vec3(wing.x - root * l * 0.48, -h * 0.62, 0.0),
            vec3(root * l * 0.82, h * 0.56, r * 1.12),
            0.76,
            20,
            Belly,
        );
        b.add_joint(vec3(wing.x - root * l * 0.45, -h * 0.55, 0.0), r * 1.75, 0.36);
    } else if !ga {
        // High-wing dorsal wing-box fairing
        b.pod(
            vec3(wing.x - root * l * 0.42, h * 0.90, 0.0),
            vec3(root * l * 0.85, h * 0.34, r * 1.06),
            0.80,
            18,
            Upper,
        );
        b.add_joint(vec3(wing.x - root * l * 0.40, h * 0.86, 0.0), r * 1.65, 0.32);
    }

    // Vertical tail fin + dorsal strake fillet + tail strobe
    let fin_h = l * match k {
        GeneralAviationProp => 0.19,
        MilitaryTransportC130 => 0.31,
        AirbusA380 => 0.255,
        _ => 0.22,
    };
    let fin = vec3(-0.275 * l, ramp, 0.0);
    let crown = vec3(-0.406 * l, ramp + fin_h, 0.0);
    b.add_joint(fin - Vec3::X * (0.07 * l), r * 1.4, 0.32);
    // Dorsal leading-edge fin fillet
    b.foil_strip(
        &[
            (fin + vec3(0.065 * l, -0.015 * l, 0.0), 0.14 * l, 0.014 * l),
            (fin + vec3(0.010 * l, 0.032 * l, 0.0), 0.16 * l, 0.012 * l),
        ],
        &SYMMETRIC_AIRFOIL,
        0.60,
        0.84,
        Tail,
        true,
        false,
    );
    b.foil_strip(
        &[
            (fin, 0.195 * l, 0.012 * l),
            (fin.lerp(crown, 0.45), 0.145 * l, 0.010 * l),
            (crown, 0.092 * l, 0.0065 * l),
        ],
        &SYMMETRIC_AIRFOIL,
        0.64,
        0.98,
        Tail,
        true,
        true,
    );
    b.light(crown, 0.0032 * l, Strobe);

    // Dorsal & ventral anti-collision red beacons + VHF/SATCOM antennas on airliners
    b.light(vec3(0.04 * l, h + roof + 0.004 * l, 0.0), 0.0036 * l, Beacon);
    b.light(vec3(-0.04 * l, -h - 0.005 * l, 0.0), 0.0036 * l, Beacon);
    if !ga && !matches!(k, MilitaryAwacs | MilitaryAwacsWedgetail) {
        // SATCOM broadband radome fairing on upper crown
        b.pod(
            vec3(-0.12 * l, h * 0.99, 0.0),
            vec3(0.045 * l, 0.012 * l, 0.018 * l),
            0.84,
            12,
            Upper,
        );
        // VHF comms blade antennas
        b.foil(
            vec3(0.12 * l, h * 0.96, 0.0),
            vec3(0.10 * l, h * 0.96 + 0.022 * l, 0.0),
            0.018 * l,
            0.008 * l,
            0.002 * l,
            Upper,
        );
    }

    let raked_tip = matches!(k, Boeing777 | Boeing787);
    let curved_flex = matches!(k, Boeing787 | AirbusA350);

    for side in [-1.0_f32, 1.0] {
        let z = Vec3::Z * side;
        let tip_span = half - winglet * 0.21;
        let end = wing + vec3(-sweep * l, rise, side * tip_span);

        // Multi-station Yehudi-kinked supercritical wing!
        let yehudi_f = if ga || turboprop { 0.35 } else { 0.30 };
        let mid_f = 0.66;
        let flex_mid = if curved_flex { -0.18 * rise } else { 0.0 };
        let p_yeh = wing.lerp(end, yehudi_f) + vec3(0.0, flex_mid * 0.5, 0.0);
        let p_mid = wing.lerp(end, mid_f) + vec3(0.0, flex_mid, 0.0);
        // Yehudi trailing-edge kink gives wider inboard chord on airliners!
        let c_root = root * l * if !ga && !turboprop { 1.12 } else { 1.0 };
        let c_yeh = (root * (1.0 - yehudi_f * 0.58) + tip * yehudi_f * 0.58) * l;
        let c_mid = (root * (1.0 - mid_f) + tip * mid_f) * l;
        let c_tip = tip * l;
        let t_root = 0.072 * root * l;

        if raked_tip {
            // Swept raked wingtip on 777/787 (spanwise outer taper to full span)
            let p_rake_start = wing.lerp(end, 0.87) + vec3(0.0, -0.08 * rise, 0.0);
            let c_rake = c_tip * 1.45;
            b.foil_strip(
                &[
                    (wing, c_root, t_root),
                    (p_yeh, c_yeh, t_root * 0.74),
                    (p_mid, c_mid, t_root * 0.54),
                    (p_rake_start, c_rake, t_root * 0.36),
                    (end, c_tip * 0.62, t_root * 0.22),
                ],
                &SUPERCRITICAL_AIRFOIL,
                0.56,
                0.98,
                Wing,
                true,
                true,
            );
        } else {
            b.foil_strip(
                &[
                    (wing, c_root, t_root),
                    (p_yeh, c_yeh, t_root * 0.74),
                    (p_mid, c_mid, t_root * 0.54),
                    (end, c_tip, t_root * 0.32),
                ],
                &SUPERCRITICAL_AIRFOIL,
                0.56,
                0.98,
                Wing,
                true,
                true,
            );
        }

        // Wing-root warm HDR landing light
        b.light(
            wing + vec3(-0.04 * root * l, -0.02 * root * l, side * (r * 1.08)),
            0.0038 * l,
            LandingLight,
        );

        // Flap-track canoe fairings underneath commercial / transport wings!
        if !ga {
            let canoe_stations: &[f32] = if s.span > 55.0 {
                &[0.24, 0.44, 0.62, 0.78]
            } else if s.span > 32.0 {
                &[0.28, 0.50, 0.72]
            } else {
                &[0.32, 0.60]
            };
            for &cf in canoe_stations {
                let le_c = wing.lerp(end, cf);
                let chord_c = c_root * (1.0 - cf) + c_tip * cf;
                let canoe_p = le_c + vec3(-chord_c * 0.82, -t_root * 0.38 * (1.0 - cf * 0.4), 0.0);
                b.pod(
                    canoe_p,
                    vec3(chord_c * 0.34, t_root * 0.24, t_root * 0.16),
                    0.64,
                    10,
                    Belly,
                );
            }
        }

        // Blended / Sharklet / Split-Scimitar winglets
        if winglet > 0.0 {
            let w_bend = end + vec3(-winglet * 0.12, winglet * 0.24, side * winglet * 0.11);
            let w_top = end + vec3(-winglet * 0.46, winglet, side * winglet * 0.21);
            b.foil_strip(
                &[
                    (end, c_tip, 0.024 * c_tip),
                    (w_bend, 0.72 * c_tip, 0.018 * c_tip),
                    (w_top, 0.38 * c_tip, 0.012 * c_tip),
                ],
                &SYMMETRIC_AIRFOIL,
                0.80,
                0.98,
                Tail,
                false,
                true,
            );
            if k == Boeing737 {
                // Split-scimitar lower ventral strake
                b.foil_strip(
                    &[
                        (end, 0.78 * c_tip, 0.020 * c_tip),
                        (end + vec3(-0.82, -1.05, 0.0), 0.44, 0.018),
                    ],
                    &SYMMETRIC_AIRFOIL,
                    0.74,
                    0.96,
                    Tail,
                    false,
                    true,
                );
            }
        }

        // Wingtip navigation light (Red port / Green starboard) + wingtip strobe
        b.light(
            end - Vec3::X * 0.12 * c_tip,
            0.0036 * l,
            if side < 0.0 { Red } else { Green },
        );
        b.light(end - Vec3::X * 0.72 * c_tip, 0.0026 * l, Strobe);

        // Horizontal stabilizer
        let tail = if t_tail {
            crown + vec3(0.035 * l, -0.02 * l, 0.0)
        } else {
            fin - Vec3::X * 0.036 * l
        };
        let tail_tip = tail + vec3(-0.08 * l, 0.014 * l, side * 0.176 * s.span);
        b.foil_strip(
            &[
                (tail, 0.137 * l, 0.009 * l),
                (tail.lerp(tail_tip, 0.5), 0.092 * l, 0.007 * l),
                (tail_tip, 0.048 * l, 0.004 * l),
            ],
            &SYMMETRIC_AIRFOIL,
            0.66,
            0.98,
            Wing,
            true,
            true,
        );

        // Cargo/turboprop main landing-gear sponsons
        if cargo || turboprop {
            b.pod(
                vec3(0.0, -h * 0.65, side * r * 0.87),
                vec3(l * 0.16, r * 0.35, r * 0.35),
                0.68,
                16,
                Belly,
            );
        }

        // Propulsion & undercarriage
        if ga {
            // High-wing strut + fixed tricycle gear with streamlined wheel pants
            b.beam(
                z * r - Vec3::Y * 0.37,
                wing.lerp(end, 0.56) - Vec3::X * 0.6,
                0.038,
                0.76,
                Wing,
            );
            let wheel = vec3(-0.24, -1.36, side * 1.15);
            b.beam(-Vec3::Y * 0.52, wheel, 0.048, 0.72, Metal);
            b.pod(wheel, vec3(0.32, 0.18, 0.10), 0.74, 14, Upper);
            b.pod(wheel - Vec3::Y * 0.08, vec3(0.18, 0.14, 0.07), 0.62, 12, DarkTrim);
        } else if aft_mounted {
            let p = vec3(-0.18 * l, 0.48 * r, side * (r + engine * 1.18));
            // Contoured airfoil engine pylon
            b.foil_strip(
                &[
                    (vec3(-0.20 * l, 0.42 * r, side * r * 0.78), engine * 3.1, engine * 0.18),
                    (p - Vec3::X * (engine * 0.6), engine * 2.8, engine * 0.16),
                ],
                &SYMMETRIC_AIRFOIL,
                0.46,
                0.72,
                Wing,
                true,
                true,
            );
            b.turbofan(p, engine * 5.2, engine, 24);
        } else {
            let eng_stations: &[f32] = match k {
                Boeing747 | AirbusA340 | AirbusA380 | MilitaryAwacs | MilitaryTransportC17 => {
                    &[0.34, 0.64]
                }
                MilitaryTransportA400M | MilitaryTransportC130 => &[0.305, 0.59],
                _ => &[0.337],
            };
            let nac_sides = if eng_stations.len() == 2 { 20 } else { 24 };
            for &f in eng_stations {
                let mount = wing.lerp(end, f);
                let front = mount
                    + vec3(
                        engine * 1.85,
                        if turboprop { -engine } else { -1.58 * engine },
                        0.0,
                    );
                // Sculpted airfoil pylon connecting nacelle smoothly into wing underside
                let pylon_top = mount + vec3(-engine * 0.25, -t_root * 0.18, 0.0);
                let pylon_bot = front + vec3(-engine * 1.25, engine * 0.58, 0.0);
                b.foil_strip(
                    &[
                        (pylon_bot, engine * 3.1, engine * 0.18),
                        (pylon_top, engine * 3.6, engine * 0.20),
                    ],
                    &SYMMETRIC_AIRFOIL,
                    0.46,
                    0.66,
                    Wing,
                    true,
                    true,
                );
                if turboprop {
                    b.turboprop_nacelle(front, engine * 6.4, engine, nac_sides);
                    b.rotor(
                        front + Vec3::X * 0.075,
                        Vec3::X,
                        if cargo { 2.06 } else { 1.96 },
                        6,
                        112.0,
                    );
                } else {
                    b.turbofan(front, engine * 4.0, engine, nac_sides);
                }
            }
        }
    }

    if ga {
        // Nose gear + wheel pant + cowling nose + 2-blade propeller
        b.beam(vec3(2.7, -0.4, 0.0), vec3(2.7, -1.36, 0.0), 0.042, 0.72, Metal);
        b.pod(vec3(2.7, -1.36, 0.0), vec3(0.28, 0.17, 0.095), 0.74, 14, Upper);
        b.pod(vec3(2.7, -1.43, 0.0), vec3(0.15, 0.12, 0.065), 0.62, 12, DarkTrim);
        b.pod(vec3(3.88, -0.12, 0.0), vec3(0.30, 0.18, 0.18), 0.85, 16, Cowl);
        b.rotor(vec3(3.98, -0.12, 0.0), Vec3::X, 0.965, 2, 195.0);
        // Side cabin windows strip on GA fuselage
        for side in [-1.0_f32, 1.0] {
            b.pod(
                vec3(0.95, 0.22, side * (r * 0.88)),
                vec3(1.15, 0.24, 0.10),
                0.86,
                12,
                Glass,
            );
        }
    }

    if k == MilitaryAwacsWedgetail {
        // Fixed dorsal MESA phased-array radar plank + aerodynamic pylons
        b.pod(vec3(-2.6, 4.15, 0.0), vec3(5.4, 0.82, 0.54), 0.82, 18, Upper);
        b.pod(vec3(-2.6, 4.92, 0.0), vec3(4.6, 0.24, 1.24), 0.86, 16, Metal);
        for sx in [-4.5_f32, -0.8] {
            b.foil_strip(
                &[
                    (vec3(sx + 0.7, 1.5, 0.0), 1.4, 0.22),
                    (vec3(sx + 0.5, 4.0, 0.0), 1.2, 0.18),
                ],
                &SYMMETRIC_AIRFOIL,
                0.62,
                0.82,
                Wing,
                true,
                true,
            );
        }
    }

    if k == MilitaryAwacs {
        let center = vec3(-6.5, 6.1, 0.0);
        for side in [-1.0_f32, 1.0] {
            b.foil_strip(
                &[
                    (vec3(-4.2, 1.0, side * 1.1), 1.6, 0.24),
                    (center + vec3(0.6, -0.1, side * 1.72), 1.4, 0.20),
                ],
                &SYMMETRIC_AIRFOIL,
                0.60,
                0.82,
                Wing,
                true,
                true,
            );
        }
        b.spin(center, Vec3::Y, TAU / 10.0, |b| {
            let stations = [
                1.48_f32, 1.32, 1.12, 0.86, 0.52, 0.12, -0.12, -0.52, -0.86, -1.12, -1.32, -1.48,
            ]
            .map(|angle| {
                let (s, c) = angle.sin_cos();
                (center.x + 4.55 * s, center.y, 0.90 * c, 4.55 * c)
            });
            b.loft(&stations, 0.0, 24, |i, _| if i == 5 { Upper } else { Metal });
        });
    }

    eye
}

fn fighter(b: &mut Builder, s: &Spec) -> Vec3 {
    let (k, l, r) = (s.kind, s.length, s.radius);
    let twin = matches!(k, FighterF22 | FighterF15 | FighterF18 | FighterTyphoon);
    let side_intake = matches!(k, FighterF22 | FighterF15 | FighterF18 | FighterF35);

    // 20-station sculpted supersonic/stealth chined fuselage (32 sides)
    let stations = [
        (0.50, -0.12, 0.035, 0.038),
        (0.47, -0.10, 0.14, 0.15),
        (0.44, -0.07, 0.26, 0.27),
        (0.40, -0.04, 0.39, 0.38),
        (0.35, -0.01, 0.51, 0.48),
        (0.30, 0.02, 0.60, 0.56),
        (0.24, 0.05, 0.68, 0.68),
        (0.18, 0.06, 0.74, 0.82),
        (0.11, 0.03, 0.80, 1.04),
        (0.04, 0.00, 0.82, 1.16),
        (-0.04, 0.00, 0.80, 1.15),
        (-0.12, 0.00, 0.76, 1.13),
        (-0.20, 0.00, 0.72, 1.08),
        (-0.27, 0.00, 0.66, 1.02),
        (-0.33, 0.00, 0.60, 0.96),
        (-0.38, 0.00, 0.54, 0.86),
        (-0.415, 0.00, 0.48, 0.74),
        (-0.445, 0.00, 0.44, 0.62),
    ]
    .map(|(x, y, h, w)| (x * l, y * r, h * r, w * r));
    b.loft(&stations, 0.0, 32, |_, y| skin(y));

    // Teardrop bubble canopy + structural canopy sill + dorsal avionics spine + nose pitot/radome band
    b.pod(
        vec3(0.215 * l, 0.64 * r, 0.0),
        vec3(0.126 * l, 0.56 * r, 0.50 * r),
        0.92,
        28,
        Glass,
    );
    b.pod(
        vec3(0.205 * l, 0.36 * r, 0.0),
        vec3(0.145 * l, 0.24 * r, 0.56 * r),
        0.74,
        20,
        DarkTrim,
    );
    b.pod(
        vec3(0.01 * l, 0.52 * r, 0.0),
        vec3(0.23 * l, 0.35 * r, 0.43 * r),
        0.84,
        22,
        Upper,
    );
    // Ventral fuselage keel fairing & arrestor hook housing
    b.pod(
        vec3(-0.08 * l, -0.58 * r, 0.0),
        vec3(0.24 * l, 0.22 * r, 0.44 * r),
        0.68,
        16,
        Belly,
    );
    b.light(vec3(-0.05 * l, 0.88 * r, 0.0), 0.004 * l, Beacon);
    b.light(vec3(0.30 * l, -0.64 * r, 0.0), 0.004 * l, LandingLight);

    for side in [-1.0_f32, 1.0] {
        let z = Vec3::Z * side;

        // Detailed supersonic intake nacelles with lofted aerodynamic fairing & recessed dark throat
        if side_intake || side > 0.0 {
            let p = if side_intake {
                vec3(0.195 * l, 0.0, side * r * 0.90)
            } else {
                vec3(0.215 * l, -0.68 * r, 0.0)
            };
            let w = if side_intake { r * 0.38 } else { r * 0.66 };
            let duct_stations = [
                (p.x, p.y, 0.36 * r, w),
                (p.x - 0.06 * l, p.y, 0.39 * r, w * 1.04),
                (p.x - 0.16 * l, p.y, 0.40 * r, w * 1.02),
                (p.x - 0.28 * l, p.y, 0.38 * r, w * 0.94),
                (p.x - 0.40 * l, p.y, 0.33 * r, w * 0.80),
                (p.x - 0.48 * l, p.y, 0.24 * r, w * 0.56),
            ];
            b.add_joint(p, r * 1.15, 0.32);
            b.loft_ext(
                &duct_stations,
                p.z,
                16,
                false,
                false,
                true,
                |i, _, _| if i == 0 { 0.86 } else { 0.78 },
                |i, _, _| if i == 0 { Metal } else { Cowl },
            );
            // Hollow intake throat cavity
            let throat = [
                (p.x, p.y, 0.31 * r, w * 0.84),
                (p.x - 0.09 * l, p.y, 0.26 * r, w * 0.72),
            ];
            b.loft_ext(&throat, p.z, 16, true, false, true, |_, _, _| 0.24, |_, _, _| DarkTrim);
        }

        // Detailed titanium afterburner nozzles (outer feathered shroud + hot recessed exhaust cavity)
        if twin || side > 0.0 {
            let rad = if twin { r * 0.415 } else { r * 0.59 };
            let nz = if twin { side * rad * 1.06 } else { 0.0 };
            let noz_stations = [
                (-0.34 * l, 0.0, rad * 1.18, rad * 1.18),
                (-0.38 * l, 0.0, rad * 1.12, rad * 1.12),
                (-0.42 * l, 0.0, rad * 1.05, rad * 1.05),
                (-0.455 * l, 0.0, rad * 0.98, rad * 0.98),
                (-0.48 * l, 0.0, rad * 0.91, rad * 0.91),
                (-0.50 * l, 0.0, rad * 0.84, rad * 0.84),
            ];
            b.loft_ext(
                &noz_stations,
                nz,
                28,
                false,
                false,
                false,
                |i, _, _| 0.74 - 0.05 * i as f32,
                |i, _, _| if i == 0 { Metal } else { Exhaust },
            );
            let inner_noz = [
                (-0.50 * l, 0.0, rad * 0.82, rad * 0.82),
                (-0.46 * l, 0.0, rad * 0.72, rad * 0.72),
                (-0.42 * l, 0.0, rad * 0.62, rad * 0.62),
            ];
            b.loft_ext(
                &inner_noz,
                nz,
                28,
                true,
                false,
                true,
                |_, _, _| 0.24,
                |_, _, _| DarkTrim,
            );
        }

        // Multi-station fighter main wing (16-pt supercritical airfoil)
        let (tip_x, root_c, tip_c) = match k {
            FighterTyphoon => (-0.337, 0.47, 0.056),
            FighterF16 => (-0.17, 0.32, 0.07),
            FighterF18 => (-0.14, 0.28, 0.085),
            FighterF15 => (-0.15, 0.33, 0.10),
            FighterF22 => (-0.20, 0.35, 0.08),
            _ => (-0.14, 0.32, 0.11),
        };
        let wing_root = Vec3::X * 0.08 * l;
        let end = vec3(tip_x * l, 0.0, side * s.span * 0.5);
        b.add_joint(wing_root + z * (r * 0.95), r * 1.3, 0.32);
        b.foil_strip(
            &[
                (wing_root, root_c * l, 0.20),
                (wing_root.lerp(end, 0.25), (root_c * 0.78 + tip_c * 0.22) * l, 0.17),
                (wing_root.lerp(end, 0.55), (root_c * 0.46 + tip_c * 0.54) * l, 0.13),
                (wing_root.lerp(end, 0.82), (root_c * 0.18 + tip_c * 0.82) * l, 0.10),
                (end, tip_c * l, 0.075),
            ],
            &SUPERCRITICAL_AIRFOIL,
            0.58,
            0.98,
            Wing,
            true,
            true,
        );
        b.light(end, l * 0.0045, if side < 0.0 { Red } else { Green });

        // Underwing stores pylons & drop tanks / conformal weapons pods (4th-gen) or actuator fairings (5th-gen)
        if matches!(k, FighterF15 | FighterF16 | FighterF18 | FighterTyphoon) {
            for &pf in &[0.38_f32, 0.62] {
                let pylon_p = wing_root.lerp(end, pf) - Vec3::X * (0.11 * l);
                b.foil(
                    pylon_p,
                    pylon_p - Vec3::Y * (0.34 * r),
                    0.11 * l,
                    0.08 * l,
                    0.04,
                    Belly,
                );
                b.pod(
                    pylon_p + vec3(-0.04 * l, -0.44 * r, 0.0),
                    vec3(0.14 * l, 0.14 * r, 0.14 * r),
                    0.76,
                    16,
                    Belly,
                );
            }
        } else {
            // Subtle stealth underwing flaperon actuator canoes + internal bay chine fairings
            for &pf in &[0.32_f32, 0.56, 0.78] {
                let act_p = wing_root.lerp(end, pf) - Vec3::X * (0.18 * l) - Vec3::Y * 0.09;
                b.pod(act_p, vec3(0.055 * l, 0.055 * r, 0.045 * r), 0.70, 12, Belly);
            }
            // Twin subtle ventral tail-boom stability strakes
            b.pod(
                vec3(-0.24 * l, -0.34 * r, side * r * 0.68),
                vec3(0.16 * l, 0.18 * r, 0.22 * r),
                0.72,
                14,
                Belly,
            );
        }

        // Canards (Typhoon) or all-moving horizontal stabilators
        if k == FighterTyphoon {
            b.foil_strip(
                &[
                    (vec3(0.28 * l, 0.16, side * 0.38), 1.4, 0.07),
                    (vec3(0.23 * l, 0.16, side * 1.40), 0.84, 0.055),
                    (vec3(0.18 * l, 0.16, side * 2.42), 0.28, 0.035),
                ],
                &SYMMETRIC_AIRFOIL,
                0.68,
                0.98,
                Wing,
                true,
                true,
            );
        } else {
            b.foil_strip(
                &[
                    (vec3(-0.30 * l, 0.0, 0.0), 0.17 * l, 0.105),
                    (vec3(-0.35 * l, 0.01, side * 0.11 * l), 0.125 * l, 0.082),
                    (vec3(-0.40 * l, 0.02, side * 0.214 * l), 0.082 * l, 0.055),
                ],
                &SYMMETRIC_AIRFOIL,
                0.62,
                0.98,
                Wing,
                true,
                true,
            );
        }

        // LERX strakes + wingtip missile launch rails on F-16 / F/A-18
        if matches!(k, FighterF16 | FighterF18) {
            b.foil(
                vec3(0.25 * l, 0.0, side * 0.43),
                vec3(-0.07 * l, 0.0, side * if k == FighterF18 { 2.3 } else { 2.06 }),
                0.32 * l,
                0.20,
                0.069,
                Wing,
            );
            b.beam(end + Vec3::X * 0.43, end - Vec3::X * 1.3, 0.055, 0.82, Metal);
        }

        // Vertical tail(s) + tail-root dorsal strake
        if side_intake || side > 0.0 {
            let base = vec3(-0.232 * l, 0.0, 0.0) + z * if side_intake { r * 0.79 } else { 0.0 };
            let cant = match k {
                FighterF35 => 1.38,
                FighterF22 => 1.56,
                FighterF18 => 1.42,
                FighterF15 => 0.18,
                _ => 0.0,
            };
            let top = vec3(
                -0.36 * l,
                if side_intake { 0.216 * l } else { 0.264 * l },
                base.z + side * cant,
            );
            b.add_joint(base, r * 0.95, 0.32);
            b.foil_strip(
                &[
                    (base, l * 0.21, 0.12),
                    (base.lerp(top, 0.35), l * 0.175, 0.10),
                    (base.lerp(top, 0.70), l * 0.138, 0.08),
                    (top, l * 0.105, 0.06),
                ],
                &SYMMETRIC_AIRFOIL,
                0.62,
                0.98,
                Tail,
                true,
                true,
            );
            b.light(top, 0.048, Strobe);
        }
    }

    vec3(l * 0.266, r * 0.96, 0.0)
}

fn flying_wing(b: &mut Builder, s: &Spec) -> Vec3 {
    // High-resolution sculpted stealth blended center body + multi-pane faceted cockpit
    let center_stations = [
        (10.50, -0.04, 0.08, 0.18),
        (9.80, 0.12, 0.48, 0.82),
        (8.80, 0.32, 0.92, 1.48),
        (7.40, 0.46, 1.24, 1.98),
        (5.50, 0.52, 1.38, 2.30),
        (3.20, 0.48, 1.36, s.radius),
        (0.50, 0.42, 1.26, s.radius * 0.98),
        (-2.50, 0.32, 1.06, s.radius * 0.90),
        (-5.50, 0.20, 0.78, s.radius * 0.74),
        (-8.20, 0.08, 0.44, s.radius * 0.48),
        (-10.45, 0.00, 0.12, 0.18),
    ];
    b.loft(&center_stations, 0.0, 32, |_, y| skin(y));
    b.pod(vec3(6.42, 1.46, 0.0), vec3(2.22, 0.64, 1.51), 0.92, 28, Glass);
    b.light(vec3(0.8, 1.82, 0.0), 0.08, Beacon);
    b.light(vec3(7.6, -0.42, 0.0), 0.075, LandingLight);

    for side in [-1.0_f32, 1.0] {
        let mut sections = vec![(Vec3::X * 10.5, 21.0, 1.18)];
        for (z, te) in [
            (2.4, -8.5),
            (4.7, -6.7),
            (7.1, -8.6),
            (9.4, -10.5),
            (11.8, -8.6),
            (14.2, -6.7),
            (16.5, -8.6),
            (18.8, -10.5),
            (22.4, -10.49),
            (s.span * 0.5, -10.48),
        ] {
            let end = vec3(10.5 - z * 0.782, 0.0, side * z);
            let chord = (end.x - te).max(0.4);
            sections.push((end, chord, 0.056 * chord));
        }
        b.foil_strip(&sections, &SUPERCRITICAL_AIRFOIL, 0.68, 0.98, Wing, true, true);

        // Twin recessed S-duct stealth engine nacelles + over-wing titanium exhaust troughs
        for z in [3.2_f32, 5.05] {
            let p = vec3(3.7, 0.93, side * z);
            b.add_joint(p - Vec3::X * 2.5, 1.8, 0.34);
            b.pod(p - Vec3::X * 3.8, vec3(4.8, 0.62, 1.02), 0.80, 24, Upper);
            b.pod(p + Vec3::Y * 0.26, vec3(0.68, 0.23, 0.80), 0.32, 18, DarkTrim);
            b.pod(vec3(-5.21, 0.45, z * side), vec3(1.28, 0.24, 0.84), 0.62, 20, Exhaust);
        }
        let tip = sections.last().unwrap().0;
        b.light(tip, 0.11, if side < 0.0 { Red } else { Green });
    }
    b.light(vec3(-10.45, 0.0, 0.0), 0.075, Strobe);
    vec3(7.52, 1.87, 0.0)
}

fn reaper(b: &mut Builder) -> Vec3 {
    // High-res sculpted bulbous SATCOM nose & slender fuselage (32 sides)
    let stations = [
        (5.50, 0.04, 0.05, 0.05),
        (5.42, 0.08, 0.20, 0.19),
        (5.30, 0.11, 0.36, 0.33),
        (5.12, 0.14, 0.51, 0.45),
        (4.84, 0.16, 0.63, 0.53),
        (4.45, 0.17, 0.69, 0.58),
        (3.95, 0.15, 0.67, 0.58),
        (3.44, 0.12, 0.62, 0.57),
        (2.60, 0.04, 0.54, 0.56),
        (1.60, 0.00, 0.49, 0.53),
        (0.40, 0.00, 0.48, 0.50),
        (-0.80, 0.01, 0.46, 0.47),
        (-2.00, 0.04, 0.43, 0.43),
        (-3.20, 0.08, 0.37, 0.37),
        (-4.20, 0.10, 0.32, 0.32),
        (-4.90, 0.11, 0.22, 0.22),
        (-5.40, 0.11, 0.11, 0.11),
    ];
    b.loft(&stations, 0.0, 32, |_, y| skin(y));

    // EO/IR MTS-B chin sensor gimbal turret + optical aperture + antenna pod
    b.beam(vec3(4.21, -0.25, 0.0), vec3(4.21, -0.52, 0.0), 0.14, 0.62, Metal);
    b.pod(vec3(4.21, -0.55, 0.0), Vec3::splat(0.32), 0.84, 24, DarkTrim);
    b.pod(vec3(4.45, -0.55, 0.0), vec3(0.12, 0.18, 0.18), 0.94, 18, Glass);
    b.pod(vec3(2.40, -0.48, 0.0), vec3(0.75, 0.16, 0.22), 0.72, 16, Belly);
    // Dorsal turbine intake scoop & side exhausts
    b.pod(vec3(-2.6, 0.48, 0.0), vec3(0.82, 0.20, 0.26), 0.68, 18, Cowl);
    b.pod(vec3(-4.1, 0.28, 0.0), vec3(0.45, 0.14, 0.22), 0.64, 16, Exhaust);

    for side in [-1.0_f32, 1.0] {
        let root = vec3(0.65, 0.24, 0.0);
        let tip = vec3(-0.2, 0.51, side * 10.05);
        b.add_joint(root + Vec3::Z * (side * 0.5), 0.85, 0.30);
        b.foil_strip(
            &[
                (root, 1.29, 0.095),
                (root.lerp(tip, 0.20), 1.15, 0.086),
                (root.lerp(tip, 0.45), 0.96, 0.073),
                (root.lerp(tip, 0.72), 0.76, 0.058),
                (tip, 0.58, 0.044),
            ],
            &SUPERCRITICAL_AIRFOIL,
            0.62,
            0.98,
            Wing,
            true,
            true,
        );
        // Underwing hardpoint pylons & sensor/store pods
        for &pf in &[0.16_f32, 0.28, 0.40] {
            let hp = root.lerp(tip, pf) - Vec3::X * 0.35;
            b.foil(hp, hp - Vec3::Y * 0.28, 0.55, 0.42, 0.03, Belly);
            b.pod(hp - Vec3::Y * 0.36, vec3(0.78, 0.095, 0.095), 0.74, 14, DarkTrim);
        }
        b.light(tip, 0.048, if side < 0.0 { Red } else { Green });
        // Upward V-tail
        b.foil_strip(
            &[
                (vec3(-3.15, 0.10, 0.0), 1.37, 0.08),
                (vec3(-3.55, 0.78, side * 0.80), 1.18, 0.070),
                (vec3(-3.95, 1.48, side * 1.60), 0.98, 0.058),
                (vec3(-4.36, 2.17, side * 2.39), 0.79, 0.048),
            ],
            &SYMMETRIC_AIRFOIL,
            0.64,
            0.98,
            Tail,
            true,
            true,
        );
    }
    b.foil(
        vec3(-3.7, 0.0, 0.0),
        vec3(-4.37, -1.21, 0.0),
        1.0,
        0.44,
        0.05,
        Tail,
    );
    b.light(vec3(-3.6, 0.43, 0.0), 0.045, Strobe);
    b.light(vec3(0.2, 0.52, 0.0), 0.045, Beacon);
    b.rotor(vec3(-5.43, 0.11, 0.0), Vec3::X, 1.35, 3, 150.0);
    vec3(4.49, -0.55, 0.0)
}

fn global_hawk(b: &mut Builder, s: &Spec) -> Vec3 {
    let hl = s.length * 0.5;
    let stations = [
        (hl, 0.08, 0.05, 0.05),
        (hl * 0.96, 0.15, 0.40, 0.34),
        (hl * 0.91, 0.22, 0.72, 0.60),
        (hl * 0.85, 0.28, 0.92, 0.76),
        (hl * 0.74, 0.34, 1.03, 0.85),
        (hl * 0.62, 0.34, 1.04, 0.86),
        (hl * 0.48, 0.24, 0.92, 0.81),
        (hl * 0.32, 0.12, 0.76, 0.74),
        (hl * 0.12, 0.04, 0.70, 0.71),
        (-hl * 0.08, 0.00, 0.67, 0.69),
        (-hl * 0.28, 0.01, 0.64, 0.65),
        (-hl * 0.48, 0.05, 0.58, 0.57),
        (-hl * 0.66, 0.10, 0.50, 0.48),
        (-hl * 0.82, 0.14, 0.40, 0.38),
        (-hl * 0.93, 0.17, 0.26, 0.24),
        (-hl, 0.18, 0.12, 0.12),
    ];
    b.loft(&stations, 0.0, 32, |_, y| skin(y));
    b.pod(vec3(hl * 0.62, -0.62, 0.0), vec3(0.95, 0.32, 0.34), 0.84, 22, Glass);
    // Ventral radar fairing canoe
    b.pod(vec3(hl * 0.18, -0.64, 0.0), vec3(1.85, 0.26, 0.48), 0.72, 20, Belly);
    // Dorsal hollow-lip turbofan jet engine nacelle
    b.turbofan(vec3(-1.4, 1.12, 0.0), 4.2, 0.58, 28);
    b.foil_strip(
        &[
            (vec3(-2.6, 0.32, 0.0), 2.3, 0.20),
            (vec3(-2.6, 0.68, 0.0), 2.1, 0.19),
            (vec3(-2.6, 1.04, 0.0), 1.8, 0.18),
        ],
        &SYMMETRIC_AIRFOIL,
        0.58,
        0.84,
        Wing,
        true,
        true,
    );
    b.light(vec3(0.5, 0.76, 0.0), 0.055, Beacon);

    for side in [-1.0_f32, 1.0] {
        let root = vec3(1.0, -0.15, 0.0);
        let tip = vec3(-1.1, 1.35, side * s.span * 0.5);
        b.add_joint(root + Vec3::Z * (side * 0.7), 1.1, 0.30);
        b.foil_strip(
            &[
                (root, 2.25, 0.15),
                (root.lerp(tip, 0.22), 1.92, 0.13),
                (root.lerp(tip, 0.48), 1.52, 0.105),
                (root.lerp(tip, 0.74), 1.12, 0.08),
                (tip, 0.72, 0.055),
            ],
            &SUPERCRITICAL_AIRFOIL,
            0.60,
            0.98,
            Wing,
            true,
            true,
        );
        b.light(tip, 0.06, if side < 0.0 { Red } else { Green });
        b.foil_strip(
            &[
                (vec3(-4.6, 0.32, side * 0.30), 2.15, 0.095),
                (vec3(-5.2, 1.25, side * 1.32), 1.75, 0.082),
                (vec3(-5.8, 2.18, side * 2.34), 1.35, 0.068),
                (vec3(-6.45, 3.10, side * 3.35), 0.95, 0.055),
            ],
            &SYMMETRIC_AIRFOIL,
            0.64,
            0.98,
            Tail,
            true,
            true,
        );
    }
    b.light(vec3(-5.1, 0.62, 0.0), 0.055, Strobe);
    vec3(hl * 0.66, -0.58, 0.0)
}

fn helicopter(b: &mut Builder, s: &Spec) -> Vec3 {
    let tandem = s.kind == HeliChinook;
    let r = s.radius;
    let stations: Vec<Station> = if tandem {
        vec![
            (7.80, -0.38, 0.22, 0.42),
            (7.68, -0.32, 0.58, 0.80),
            (7.45, -0.22, 0.92, 1.18),
            (6.98, -0.08, 1.32, 1.52),
            (6.48, 0.00, 1.58, 1.75),
            (5.60, 0.00, 1.69, r),
            (3.60, 0.00, 1.70, r),
            (1.60, 0.00, 1.70, r),
            (-0.40, 0.00, 1.70, r),
            (-2.40, 0.00, 1.69, r),
            (-4.20, 0.02, 1.66, r * 0.98),
            (-5.40, 0.18, 1.48, 1.64),
            (-6.50, 0.44, 1.20, 1.40),
            (-7.30, 0.66, 0.98, 1.25),
            (-7.80, 0.81, 0.80, 1.14),
        ]
    } else {
        vec![
            (6.23, -0.32, 0.16, 0.26),
            (6.05, -0.28, 0.48, 0.60),
            (5.76, -0.22, 0.80, 0.94),
            (5.24, -0.10, 1.05, 1.12),
            (4.65, 0.00, 1.20, 1.20),
            (3.72, 0.00, 1.25, r),
            (2.20, 0.00, 1.25, r),
            (0.80, 0.00, 1.24, r),
            (-0.40, 0.03, 1.14, r * 0.94),
            (-1.40, 0.12, 0.92, 0.92),
            (-2.50, 0.27, 0.62, 0.65),
            (-4.20, 0.48, 0.45, 0.47),
            (-6.00, 0.68, 0.34, 0.36),
            (-7.60, 0.84, 0.26, 0.28),
            (-9.21, 0.98, 0.19, 0.22),
        ]
    };
    b.loft_ext(
        &stations,
        0.0,
        32,
        false,
        true,
        true,
        |i, yc, _| {
            let hemi = 0.78 + 0.21 * (yc * 0.5 + 0.5);
            if (2..=4).contains(&i) && yc > -0.05 {
                0.86
            } else {
                hemi
            }
        },
        |i, yc, _| {
            if (2..=3).contains(&i) && yc > 0.04 {
                Glass
            } else {
                skin(yc)
            }
        },
    );

    b.light(vec3(0.2, if tandem { -1.72 } else { -1.26 }, 0.0), 0.07, Beacon);
    b.light(vec3(if tandem { 7.55 } else { 5.95 }, -0.58, 0.0), 0.065, LandingLight);

    for side in [-1.0_f32, 1.0] {
        let z = side * r;
        if tandem {
            // Side fuel sponsons
            b.pod(vec3(0.0, -0.86, z), vec3(6.9, 0.62, 0.54), 0.72, 22, Belly);
            b.turbofan(vec3(-4.35, 1.51, z), 3.14, 0.55, 22);
            for x in [4.32_f32, -5.05] {
                b.beam(vec3(x, -1.0, z), vec3(x, -2.19, z), 0.11, 0.70, Metal);
                b.pod(vec3(x, -2.19, z), vec3(0.40, 0.40, 0.22), 0.66, 16, DarkTrim);
            }
        } else {
            // Twin turboshaft engine doghouse nacelles + titanium exhaust ducts
            b.turbofan(vec3(3.08, 1.24, z * 0.48), 3.2, 0.46, 22);
            for x in [0.0_f32, 3.94] {
                b.beam(vec3(x, -0.79, z * 0.55), vec3(x, -1.84, z), 0.07, 0.70, Metal);
            }
            b.beam(vec3(-1.0, -1.84, z), vec3(4.8, -1.84, z), 0.085, 0.76, Metal);
            b.beam(vec3(4.8, -1.84, z), vec3(5.32, -1.42, z), 0.085, 0.78, Metal);
            // Side cabin observation windows
            b.pod(vec3(2.2, 0.26, z * 0.94), vec3(1.35, 0.36, 0.14), 0.88, 14, Glass);
            b.foil(
                vec3(-7.36, 0.82, 0.0),
                vec3(-7.71, 0.86, side * 2.14),
                1.36,
                0.86,
                0.075,
                Wing,
            );
        }
        b.light(vec3(3.0, 0.0, z), 0.072, if side < 0.0 { Red } else { Green });
    }

    if tandem {
        for (x, y, rate) in [(5.9_f32, 2.81_f32, 23.6_f32), (-5.9, 3.34, -23.6)] {
            let p = vec3(x, y, 0.0);
            b.pod(vec3(x, 1.45, 0.0), vec3(1.24, y - 1.72, 0.90), 0.78, 22, Upper);
            b.beam(vec3(x, 1.0, 0.0), p, 0.16, 0.72, Metal);
            b.rotor(p, Vec3::Y, s.span * 0.5, 3, rate);
        }
        b.light(vec3(-7.83, 1.0, 0.0), 0.098, Strobe);
        vec3(6.92, 0.64, 0.0)
    } else {
        // Transmission cowling + main rotor mast
        b.pod(vec3(1.65, 1.38, 0.0), vec3(1.85, 0.54, 0.84), 0.80, 22, Upper);
        let mast = vec3(1.65, 2.49, 0.0);
        b.beam(Vec3::X * 1.65 + Vec3::Y * 1.2, mast, 0.16, 0.72, Metal);
        b.rotor(mast, Vec3::Y, s.span * 0.5, 4, 27.0);
        b.foil_strip(
            &[
                (vec3(-7.94, 0.89, 0.0), 1.31, 0.14),
                (vec3(-8.40, 2.05, 0.0), 1.06, 0.11),
                (vec3(-8.88, 3.21, 0.0), 0.81, 0.08),
            ],
            &SYMMETRIC_AIRFOIL,
            0.66,
            0.98,
            Tail,
            true,
            true,
        );
        b.light(vec3(-9.42, 3.21, 0.0), 0.072, Strobe);
        let tail = vec3(-9.12, 2.86, 0.45);
        b.beam(vec3(tail.x, tail.y, 0.0), tail, 0.095, 0.74, Metal);
        b.rotor(tail, Vec3::Z, 1.61, 4, 110.0);
        vec3(5.31, 0.49, 0.0)
    }
}
