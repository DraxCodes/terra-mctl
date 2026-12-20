//! Selected-aircraft exterior meshes. Right-handed local metres: +X nose,
//! +Y roof, +Z starboard. Upload once as TriangleList, CCW, Uint16 indices.
//! Geometry is representative of the first airframe in each classifier family.
mod livery;
#[cfg(test)]
mod tests;
pub use livery::{resolve_aircraft_livery, AircraftLiveryUniforms};

use super::WireframeKind::{self, *};
use bytemuck::{Pod, Zeroable};
use glam::{vec3, DMat3, DMat4, DVec3, Vec3};
use std::{f32::consts::TAU, ops::Range, sync::OnceLock};

pub const SHADER: &str = include_str!("../renderer/shaders/aircraft_3d.wgsl");

#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
pub struct AircraftVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub mat_id: u32,
    /// Zero for fixed parts, 1..=4 for independently pivoted assemblies.
    pub spin_id: u32,
}

impl AircraftVertex {
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Uint32, 3 => Uint32],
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
}

/// Mirrors group 1 binding 0. Model columns are unit vectors and a
/// camera-relative translation in metres. Perspective cameras only.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Aircraft3DUniforms {
    pub model: [[f32; 4]; 4],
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
            projection: [(projection.w_axis.z * WGS84_A_M) as f32, 0., 0., 0.],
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

// The dimensions are independent of the wireframe viewer's normalization.
// Length, span (main rotor diameter on helicopters), fuselage half-width in m.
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
#[derive(Clone, Copy)]
#[repr(u32)]
enum Zone {
    Upper,
    Belly,
    Tail,
    Wing,
    Cowl,
    Metal,
    Glass,
    Stripe,
    Red,
    Green,
    Strobe,
    Blade,
}
use Zone::*;

#[derive(Default)]
struct Builder {
    vertices: Vec<AircraftVertex>,
    indices: Vec<u16>,
    spins: Vec<SpinGroup>,
    spin_id: u32,
}

// Fuselage stations run nose to tail: x, vertical centre, height and width radii.
type Station = (f32, f32, f32, f32);

impl Builder {
    fn vertex(&mut self, p: Vec3, n: Vec3, m: Zone) -> u16 {
        let id = u16::try_from(self.vertices.len()).unwrap();
        self.vertices.push(AircraftVertex {
            pos: p.to_array(),
            normal: n.to_array(),
            mat_id: m as u32,
            spin_id: self.spin_id,
        });
        id
    }

    fn face(&mut self, points: &[Vec3], outward: Vec3, m: Zone) {
        let n = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize();
        let reverse = n.dot(outward) < 0.;
        let first = self.vertices.len() as u16;
        for &p in points {
            self.vertex(p, if reverse { -n } else { n }, m);
        }
        for k in 2..points.len() as u16 {
            let end = first + k;
            self.indices.extend(if reverse {
                [first, end, end - 1]
            } else {
                [first, end - 1, end]
            });
        }
    }

    /// Closed extrusion between matching convex sections. Cross-section edges
    /// get distinct normals for crisp leading edges and hard metal facets.
    fn join<const N: usize>(&mut self, a: [Vec3; N], b: [Vec3; N], m: Zone) {
        let ca = a.iter().sum::<Vec3>() / N as f32;
        let cb = b.iter().sum::<Vec3>() / N as f32;
        self.face(&a, ca - cb, m);
        self.face(&b, cb - ca, m);
        for i in 0..N {
            let j = (i + 1) % N;
            self.face(&[a[i], a[j], b[j], b[i]], a[i] + a[j] - 2. * ca, m);
        }
    }

    fn beam(&mut self, a: Vec3, b: Vec3, r: f32, m: Zone) {
        let dir = (b - a).normalize();
        let u = dir.any_orthonormal_vector() * r;
        let v = dir.cross(u);
        let ring = |p: Vec3| [p + u + v, p - u + v, p - u - v, p + u - v];
        self.join(ring(a), ring(b), m);
    }

    fn light(&mut self, p: Vec3, r: f32, m: Zone) {
        for x in [-r, r] {
            for y in [-r, r] {
                for z in [-r, r] {
                    self.face(
                        &[p + Vec3::X * x, p + Vec3::Y * y, p + Vec3::Z * z],
                        vec3(x, y, z),
                        m,
                    );
                }
            }
        }
    }

    // Smooth elliptical skin. Reuse ring vertices across adjacent faces
    // unless a paint boundary requires a different material ID.
    fn loft(
        &mut self,
        stations: &[Station],
        z: f32,
        sides: usize,
        paint: impl Fn(usize, f32) -> Zone,
    ) {
        let mut shared = std::collections::HashMap::new();
        let point = |i: usize, j: usize| {
            let (x, y, h, w) = stations[i];
            let (s, c) = (TAU * j as f32 / sides as f32).sin_cos();
            vec3(x, y + h * c, z + w * s)
        };
        for i in 0..stations.len() - 1 {
            for j in 0..sides {
                let m = paint(i, (TAU * (j as f32 + 0.5) / sides as f32).cos());
                let next = (j + 1) % sides;
                let ids = [(i, j), (i, next), (i + 1, next), (i + 1, j)].map(|(k, t)| {
                    *shared.entry((k, t, m as u32)).or_insert_with(|| {
                        let (_, _, h, w) = stations[k];
                        let (s, c) = (TAU * t as f32 / sides as f32).sin_cos();
                        let tangent = point(k.saturating_sub(1), t)
                            - point((k + 1).min(stations.len() - 1), t);
                        let radial = vec3(0., c * w, s * h);
                        let n = radial - Vec3::X * (radial.dot(tangent) / tangent.x);
                        self.vertex(point(k, t), n.normalize(), m)
                    })
                });
                let [a, b, c, d] = ids;
                self.indices.extend([a, d, c, a, c, b]);
            }
        }
        for (i, out) in [(0, Vec3::X), (stations.len() - 1, -Vec3::X)] {
            let ring: Vec<_> = (0..sides).map(|j| point(i, j)).collect();
            self.face(&ring, out, paint(i, 1.));
        }
    }

    fn pod(&mut self, p: Vec3, size: Vec3, m: Zone) {
        let stations = [
            (1., 0.16),
            (0.58, 0.88),
            (0., 1.),
            (-0.65, 0.8),
            (-1., 0.13),
        ]
        .map(|(x, r)| (p.x + size.x * x, p.y, size.y * r, size.z * r));
        self.loft(&stations, p.z, 10, |_, _| m);
    }

    /// Tapered, cambered airfoil between two leading edges.
    fn foil(&mut self, a: Vec3, b: Vec3, root: f32, tip: f32, thickness: f32, m: Zone) {
        let normal = Vec3::X.cross(b - a).normalize();
        let normal = if normal.y < 0. { -normal } else { normal };
        let rib = |p: Vec3, c: f32, h: f32| {
            [
                (0., 0.),
                (0.13, 0.74),
                (0.36, 1.),
                (1., 0.),
                (0.36, -0.55),
                (0.13, -0.48),
            ]
            .map(|(x, y)| p - Vec3::X * (x * c) + normal * (y * h))
        };
        self.join(
            rib(a, root, thickness),
            rib(b, tip, thickness * (tip / root).sqrt()),
            m,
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
        self.beam(p - axis * r * 0.055, p + axis * r * 0.03, r * 0.05, Metal);
        self.spin(p, axis, speed, |b| {
            for i in 0..count {
                let (s, c) = (TAU * i as f32 / count as f32).sin_cos();
                let d = (u * c + v * s) * r;
                let t = axis.cross(d);
                let section = |dist: f32, width: f32| {
                    let center = p + d * dist - t * (dist * 0.04);
                    let w = (t + axis * r * 0.16) * width;
                    let h = axis * r * 0.006;
                    [
                        center + w + h,
                        center - w + h,
                        center - w - h,
                        center + w - h,
                    ]
                };
                b.join(section(0.03, 0.036), section(1., 0.023), Blade);
            }
        });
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
    }
}

fn skin(height: f32) -> Zone {
    if height < -0.26 {
        Belly
    } else if height < 0.0 {
        Stripe
    } else {
        Upper
    }
}

fn nacelle(b: &mut Builder, front: Vec3, len: f32, r: f32) {
    let stations = [
        (0., 0.78),
        (0.05, 0.96),
        (0.32, 1.),
        (0.78, 0.82),
        (0.83, 0.54),
        (1., 0.42),
    ]
    .map(|(x, k)| (front.x - len * x, front.y, r * k, r * k));
    let sides = if r < 0.8 { 10 } else { 12 };
    b.loft(&stations, front.z, sides, |i, _| {
        if i == 0 || i >= 3 {
            Metal
        } else {
            Cowl
        }
    });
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
    let nose = if ga { 0.465 * l } else { 0.5 * l };
    let h = r * match k {
        AirbusA380 => 1.22,
        GeneralAviationProp => 1.28,
        _ => 1.02,
    };
    let wx = if ga {
        0.24 * l
    } else {
        nose - r * if matches!(k, Boeing737 | Boeing757) {
            1.24
        } else {
            1.05
        }
    };
    let roof = if jumbo { 0.62 * h } else { 0. };
    let ramp = if cargo { 0.72 * h } else { 0.36 * h };
    let stations = [
        (nose, -0.19 * h, 0.09 * h, 0.10 * r),
        (nose * 0.62 + wx * 0.38, -0.13 * h, 0.39 * h, 0.49 * r),
        (wx, roof * 0.64, 0.68 * h + roof * 0.32, 0.78 * r),
        (wx - r * 0.72, roof * 0.5, 0.95 * h + roof * 0.5, 0.96 * r),
        (0.16 * l, roof * 0.5, h + roof * 0.5, r),
        (0.02 * l, 0., h, r),
        (-0.23 * l, 0., h, r),
        (-0.37 * l, ramp * 0.58, 0.63 * h, 0.68 * r),
        (-0.46 * l, ramp, 0.24 * h, 0.28 * r),
        (-0.50 * l, ramp, 0.055 * h, 0.06 * r),
    ];
    let fus_sides = if k == MilitaryTransportA400M { 16 } else { 20 };
    b.loft(&stations, 0., fus_sides, |i, y| {
        if i == 2 && y > 0.18 {
            Glass
        } else {
            skin(y)
        }
    });
    let eye = vec3(wx - 0.18 * r, 0.55 * h + roof * 0.78, 0.);

    // Leading-edge sweep as a fraction of length, root chord, tip chord,
    // tip rise, winglet height and engine radius in metres.
    let (sweep, root, tip, rise, winglet, engine) = match k {
        Boeing737 => (0.213, 0.195, 0.052, 1.85, 2.25, 1.12),
        AirbusA320 => (0.22, 0.20, 0.054, 1.75, 2.4, 1.21),
        Boeing747 => (0.34, 0.28, 0.062, 3.2, 2.0, 1.50),
        Boeing757 => (0.21, 0.18, 0.052, 1.9, 2.45, 1.19),
        Boeing767 => (0.26, 0.21, 0.052, 2.4, 2.95, 1.46),
        Boeing777 => (0.29, 0.23, 0.05, 3.65, 0., 1.95),
        Boeing787 => (0.29, 0.226, 0.044, 4.55, 0., 1.78),
        AirbusA330 => (0.28, 0.225, 0.055, 3.05, 2.7, 1.62),
        AirbusA340 => (0.28, 0.22, 0.052, 3.05, 2.75, 1.35),
        AirbusA350 => (0.28, 0.221, 0.052, 3.65, 3.45, 1.81),
        AirbusA380 => (0.32, 0.29, 0.078, 3.6, 2.45, 1.76),
        RegionalJet => (0.19, 0.17, 0.05, 1.42, 1.65, 0.91),
        RegionalJetAft => (0.20, 0.16, 0.048, 1.28, 1.45, 0.76),
        BusinessJet => (0.27, 0.205, 0.062, 1.21, 1.65, 0.77),
        TurbopropRegional => (0.04, 0.13, 0.063, 0.1, 0., 0.55),
        GeneralAviationProp => (0.02, 0.195, 0.13, 0.18, 0., 0.),
        MilitaryAwacs => (0.30, 0.22, 0.07, 2.1, 0., 1.01),
        MilitaryAwacsWedgetail => (0.213, 0.195, 0.052, 1.85, 2.35, 1.06),
        MilitaryTransportC17 => (0.24, 0.23, 0.078, -1., 2.8, 1.37),
        MilitaryTransportA400M => (0.18, 0.19, 0.065, -0.7, 0., 0.88),
        MilitaryTransportC130 => (0.026, 0.165, 0.09, 0.25, 0., 0.76),
        _ => unreachable!(),
    };
    let wing = vec3(
        l * (root * 0.65),
        if high { h * 0.87 } else { -h * 0.52 },
        0.,
    );
    let fin_h = l * match k {
        GeneralAviationProp => 0.19,
        MilitaryTransportC130 => 0.31,
        AirbusA380 => 0.255,
        _ => 0.22,
    };
    let fin = vec3(-0.275 * l, ramp, 0.);
    let crown = vec3(-0.406 * l, ramp + fin_h, 0.);
    b.foil(fin, crown, 0.19 * l, 0.092 * l, 0.011 * l, Tail);
    b.light(crown, 0.0028 * l, Strobe);
    for side in [-1., 1.] {
        let z = Vec3::Z * side;
        let end = wing + vec3(-sweep * l, rise, side * (half - winglet * 0.21));
        b.foil(wing, end, root * l, tip * l, 0.072 * root * l, Wing);
        if winglet > 0. {
            b.foil(
                end,
                end + vec3(-winglet * 0.46, winglet, side * winglet * 0.21),
                tip * l,
                0.4 * tip * l,
                0.013 * tip * l,
                Tail,
            );
            if k == Boeing737 {
                b.foil(end, end + vec3(-0.82, -1.05, 0.), tip * l, 0.46, 0.03, Tail);
            }
        }
        b.light(
            end - Vec3::X * 0.12 * tip * l,
            0.003 * l,
            if side < 0. { Red } else { Green },
        );
        let tail = if t_tail {
            crown + vec3(0.035 * l, -0.02 * l, 0.)
        } else {
            fin - Vec3::X * 0.036 * l
        };
        b.foil(
            tail,
            tail + vec3(-0.08 * l, 0.014 * l, side * 0.176 * s.span),
            0.137 * l,
            0.048 * l,
            0.008 * l,
            Wing,
        );
        if cargo || turboprop {
            b.pod(
                vec3(0., -h * 0.65, side * r * 0.87),
                vec3(l * 0.15, r * 0.34, r * 0.34),
                Belly,
            );
        }
        if ga {
            b.beam(
                z * r - Vec3::Y * 0.37,
                wing.lerp(end, 0.56) - Vec3::X * 0.6,
                0.035,
                Wing,
            );
            let wheel = vec3(-0.24, -1.36, side * 1.15);
            b.beam(-Vec3::Y * 0.52, wheel, 0.048, Wing);
            b.pod(wheel, vec3(0.26, 0.17, 0.09), Metal);
        } else if aft_mounted {
            let p = vec3(-0.18 * l, 0.48 * r, side * (r + engine * 1.15));
            b.beam(
                p - Vec3::X * (engine * 1.8),
                vec3(-0.22 * l, 0.42 * r, side * r * 0.8),
                engine * 0.28,
                Wing,
            );
            nacelle(b, p, engine * 5.4, engine);
        } else {
            let stations: &[f32] = match k {
                Boeing747 | AirbusA340 | AirbusA380 | MilitaryAwacs | MilitaryTransportC17 => {
                    &[0.34, 0.64]
                }
                MilitaryTransportA400M | MilitaryTransportC130 => &[0.305, 0.59],
                _ => &[0.337],
            };
            for &f in stations {
                let mount = wing.lerp(end, f);
                let front = mount
                    + vec3(
                        engine * 1.85,
                        if turboprop { -engine } else { -1.58 * engine },
                        0.,
                    );
                b.beam(
                    mount - Vec3::X * engine,
                    front - Vec3::X * 1.75 * engine,
                    engine * 0.23,
                    Wing,
                );
                nacelle(
                    b,
                    front,
                    if turboprop { engine * 6.4 } else { engine * 4. },
                    engine,
                );
                if turboprop {
                    b.rotor(
                        front + Vec3::X * 0.075,
                        Vec3::X,
                        if cargo { 2.06 } else { 1.96 },
                        6,
                        112.,
                    );
                }
            }
        }
    }
    if ga {
        b.beam(vec3(2.7, -0.4, 0.), vec3(2.7, -1.36, 0.), 0.04, Wing);
        b.pod(vec3(2.7, -1.36, 0.), vec3(0.21, 0.17, 0.09), Metal);
        b.pod(vec3(3.88, -0.12, 0.), vec3(0.27, 0.17, 0.17), Cowl);
        b.rotor(vec3(3.98, -0.12, 0.), Vec3::X, 0.965, 2, 195.);
    }
    if k == MilitaryAwacsWedgetail {
        // Fixed dorsal MESA phased-array radar plank
        b.pod(vec3(-2.6, 4.15, 0.), vec3(5.2, 0.82, 0.52), Upper);
        b.pod(vec3(-2.6, 4.92, 0.), vec3(4.5, 0.22, 1.22), Metal);
        for sx in [-4.5_f32, -0.8] {
            b.beam(vec3(sx, 1.6, 0.), vec3(sx, 4.0, 0.), 0.34, Wing);
        }
    }
    if k == MilitaryAwacs {
        let center = vec3(-6.5, 6.1, 0.);
        for side in [-1., 1.] {
            b.beam(
                vec3(-5., 1., side * 1.1),
                center + Vec3::Z * side * 1.72,
                0.32,
                Wing,
            );
        }
        b.spin(center, Vec3::Y, TAU / 10., |b| {
            // A painted transverse stripe makes the rotating disk legible.
            let stations = [1.48_f32, 1.15, 0.78, 0.10, -0.10, -0.78, -1.15, -1.48].map(|angle| {
                let (s, c) = angle.sin_cos();
                (center.x + 4.55 * s, center.y, 0.90 * c, 4.55 * c)
            });
            b.loft(&stations, 0., 16, |i, _| if i == 3 { Upper } else { Metal });
        });
    }
    eye
}

fn fighter(b: &mut Builder, s: &Spec) -> Vec3 {
    let (k, l, r) = (s.kind, s.length, s.radius);
    let twin = matches!(k, FighterF22 | FighterF15 | FighterF18 | FighterTyphoon);
    let side_intake = matches!(k, FighterF22 | FighterF15 | FighterF18 | FighterF35);
    let stations = [
        (0.5, -0.11, 0.045, 0.05),
        (0.43, -0.04, 0.34, 0.33),
        (0.33, 0., 0.55, 0.5),
        (0.19, 0.06, 0.72, 0.76),
        (0.06, 0., 0.82, 1.16),
        (-0.19, 0., 0.73, 1.11),
        (-0.36, 0., 0.58, 0.94),
        (-0.445, 0., 0.44, 0.62),
    ]
    .map(|(x, y, h, w)| (x * l, y * r, h * r, w * r));
    b.loft(&stations, 0., 14, |_, y| skin(y));
    b.pod(
        vec3(0.215 * l, 0.64 * r, 0.),
        vec3(0.124 * l, 0.56 * r, 0.51 * r),
        Glass,
    );
    for side in [-1., 1.] {
        let z = Vec3::Z * side;
        if side_intake || side > 0. {
            let p = if side_intake {
                vec3(0.195 * l, 0., side * r * 0.90)
            } else {
                vec3(0.215 * l, -0.68 * r, 0.)
            };
            let w = if side_intake { r * 0.35 } else { r * 0.66 };
            let duct = |p: Vec3| {
                [
                    p + vec3(0., 0.35 * r, w),
                    p + vec3(0., 0.35 * r, -w),
                    p + vec3(-0.22 * r, -0.35 * r, -w),
                    p + vec3(-0.22 * r, -0.35 * r, w),
                ]
            };
            b.join(duct(p), duct(p * 0.47 - Vec3::X * l * 0.27), Cowl);
            b.face(&duct(p + Vec3::X * 0.005), Vec3::X, Metal);
        }
        if twin || side > 0. {
            let rad = if twin { r * 0.415 } else { r * 0.59 };
            b.loft(
                &[
                    (-0.34 * l, 0., rad * 1.18, rad * 1.18),
                    (-0.445 * l, 0., rad, rad),
                    (-0.5 * l, 0., rad * 0.85, rad * 0.85),
                ],
                if twin { side * rad * 1.06 } else { 0. },
                12,
                |_, _| Metal,
            );
        }
        let (tip_x, root, tip) = match k {
            FighterTyphoon => (-0.337, 0.47, 0.056),
            FighterF16 => (-0.17, 0.32, 0.07),
            FighterF18 => (-0.14, 0.28, 0.085),
            FighterF15 => (-0.15, 0.33, 0.10),
            FighterF22 => (-0.20, 0.35, 0.08),
            _ => (-0.14, 0.32, 0.11),
        };
        let end = vec3(tip_x * l, 0., side * s.span * 0.5);
        b.foil(Vec3::X * 0.08 * l, end, root * l, tip * l, 0.19, Wing);
        b.light(end, l * 0.004, if side < 0. { Red } else { Green });
        if k == FighterTyphoon {
            b.foil(
                vec3(0.28 * l, 0.16, side * 0.38),
                vec3(0.18 * l, 0.16, side * 2.42),
                1.4,
                0.28,
                0.07,
                Wing,
            );
        } else {
            b.foil(
                vec3(-0.3 * l, 0., 0.),
                vec3(-0.4 * l, 0.02, side * 0.214 * l),
                0.17 * l,
                0.082 * l,
                0.105,
                Wing,
            );
        }
        if matches!(k, FighterF16 | FighterF18) {
            b.foil(
                vec3(0.25 * l, 0., side * 0.43),
                vec3(-0.07 * l, 0., side * if k == FighterF18 { 2.3 } else { 2.06 }),
                0.32 * l,
                0.2,
                0.069,
                Wing,
            );
            b.beam(end + Vec3::X * 0.43, end - Vec3::X * 1.3, 0.055, Metal);
        }
        if side_intake || side > 0. {
            let base = vec3(-0.232 * l, 0., 0.) + z * if side_intake { r * 0.79 } else { 0. };
            let cant = match k {
                FighterF35 => 1.38,
                FighterF22 => 1.56,
                FighterF18 => 1.42,
                FighterF15 => 0.18,
                _ => 0.,
            };
            let top = vec3(
                -0.36 * l,
                if side_intake { 0.216 * l } else { 0.264 * l },
                base.z + side * cant,
            );
            b.foil(base, top, l * 0.207, l * 0.105, 0.12, Tail);
            b.light(top, 0.047, Strobe);
        }
    }
    vec3(l * 0.266, r * 0.96, 0.)
}

fn flying_wing(b: &mut Builder, s: &Spec) -> Vec3 {
    // Alternating trailing-edge notches, with a deep centre section.
    b.pod(vec3(1.2, 0.44, 0.), vec3(9.3, 1.34, s.radius), Upper);
    b.pod(vec3(6.42, 1.46, 0.), vec3(2.22, 0.64, 1.51), Glass);
    for side in [-1., 1.] {
        let mut prev = Vec3::X * 10.5;
        let mut chord = 21.;
        for (z, te) in [
            (4.7, -6.7),
            (9.4, -10.5),
            (14.2, -6.7),
            (18.8, -10.5),
            (s.span * 0.5, -10.48),
        ] {
            let end = vec3(10.5 - z * 0.782, 0., side * z);
            b.foil(prev, end, chord, end.x - te, 0.057 * chord, Wing);
            prev = end;
            chord = end.x - te;
        }
        for z in [3.2, 5.05] {
            let p = vec3(3.7, 0.93, side * z);
            b.pod(p - Vec3::X * 3.8, vec3(4.75, 0.61, 1.0), Upper);
            b.pod(p + Vec3::Y * 0.26, vec3(0.6, 0.21, 0.78), Metal);
            b.pod(vec3(-5.21, 0.45, z * side), vec3(1.14, 0.21, 0.8), Metal);
        }
        b.light(prev, 0.1, if side < 0. { Red } else { Green });
    }
    b.light(vec3(-10.45, 0., 0.), 0.07, Strobe);
    vec3(7.52, 1.87, 0.)
}

fn reaper(b: &mut Builder) -> Vec3 {
    b.loft(
        &[
            (5.5, 0.04, 0.08, 0.08),
            (5.22, 0.12, 0.46, 0.41),
            (4.45, 0.16, 0.69, 0.58),
            (3.44, 0.12, 0.62, 0.57),
            (2., 0., 0.5, 0.55),
            (-1., 0., 0.46, 0.46),
            (-4.36, 0.11, 0.32, 0.32),
            (-5.40, 0.11, 0.12, 0.12),
        ],
        0.,
        14,
        |_, y| skin(y),
    );
    b.pod(vec3(4.21, -0.55, 0.), Vec3::splat(0.32), Glass);
    for side in [-1., 1.] {
        let tip = vec3(-0.2, 0.51, side * 10.05);
        b.foil(vec3(0.65, 0.24, 0.), tip, 1.29, 0.58, 0.095, Wing);
        b.light(tip, 0.045, if side < 0. { Red } else { Green });
        b.foil(
            vec3(-3.15, 0.1, 0.),
            vec3(-4.36, 2.17, side * 2.39),
            1.37,
            0.79,
            0.08,
            Tail,
        );
    }
    b.foil(
        vec3(-3.7, 0., 0.),
        vec3(-4.37, -1.21, 0.),
        1.,
        0.44,
        0.05,
        Tail,
    );
    b.light(vec3(-3.6, 0.43, 0.), 0.04, Strobe);
    b.rotor(vec3(-5.43, 0.11, 0.), Vec3::X, 1.35, 3, 150.);
    // Remote pilot: virtual forward view through the chin sensor.
    vec3(4.49, -0.55, 0.)
}

fn global_hawk(b: &mut Builder, s: &Spec) -> Vec3 {
    let hl = s.length * 0.5;
    b.loft(
        &[
            (hl, 0.08, 0.08, 0.08),
            (hl * 0.85, 0.28, 0.92, 0.76),
            (hl * 0.62, 0.34, 1.04, 0.86),
            (hl * 0.32, 0.12, 0.76, 0.74),
            (-hl * 0.25, 0.0, 0.66, 0.68),
            (-hl * 0.76, 0.12, 0.46, 0.44),
            (-hl, 0.18, 0.15, 0.15),
        ],
        0.,
        14,
        |_, y| skin(y),
    );
    b.pod(vec3(hl * 0.62, -0.62, 0.), vec3(0.95, 0.32, 0.34), Glass);
    // Dorsal jet engine pod (no propeller!)
    nacelle(b, vec3(-1.4, 1.08, 0.), 4.2, 0.56);
    b.beam(vec3(-3.2, 0.35, 0.), vec3(-3.2, 0.95, 0.), 0.25, Wing);
    for side in [-1., 1.] {
        let tip = vec3(-1.1, 1.35, side * s.span * 0.5);
        b.foil(vec3(1.0, -0.15, 0.), tip, 2.25, 0.72, 0.14, Wing);
        b.light(tip, 0.055, if side < 0. { Red } else { Green });
        b.foil(
            vec3(-4.6, 0.32, side * 0.30),
            vec3(-6.45, 3.1, side * 3.35),
            2.15,
            0.95,
            0.09,
            Tail,
        );
    }
    b.light(vec3(-5.1, 0.62, 0.), 0.05, Strobe);
    vec3(hl * 0.66, -0.58, 0.)
}

fn helicopter(b: &mut Builder, s: &Spec) -> Vec3 {
    let tandem = s.kind == HeliChinook;
    let r = s.radius;
    let stations = if tandem {
        [
            (7.8, -0.38, 0.25, 0.45),
            (7.51, -0.25, 0.84, 1.1),
            (6.56, 0., 1.56, 1.73),
            (5.38, 0., 1.69, r),
            (-4.4, 0., 1.69, r),
            (-6., 0.26, 1.41, 1.56),
            (-7.8, 0.81, 0.8, 1.14),
        ]
    } else {
        [
            (6.23, -0.32, 0.18, 0.28),
            (5.84, -0.24, 0.73, 0.88),
            (4.69, 0., 1.19, 1.19),
            (3.72, 0., 1.25, r),
            (0., 0., 1.23, r),
            (-2., 0.21, 0.71, 0.74),
            (-9.21, 0.98, 0.19, 0.22),
        ]
    };
    b.loft(&stations, 0., 18, |i, y| {
        if (i == 1 || i == 2) && y > 0.0 {
            Glass
        } else {
            skin(y)
        }
    });
    for side in [-1., 1.] {
        let z = side * r;
        if tandem {
            b.pod(vec3(0., -0.86, z), vec3(6.84, 0.61, 0.53), Belly);
            nacelle(b, vec3(-4.35, 1.51, z), 3.14, 0.55);
            for x in [4.32, -5.05] {
                b.beam(vec3(x, -1., z), vec3(x, -2.19, z), 0.11, Metal);
                b.pod(vec3(x, -2.19, z), vec3(0.38, 0.38, 0.21), Metal);
            }
        } else {
            nacelle(b, vec3(3.08, 1.21, z * 0.48), 3.2, 0.46);
            for x in [0., 3.94] {
                b.beam(vec3(x, -0.79, z * 0.55), vec3(x, -1.84, z), 0.068, Metal);
            }
            b.beam(vec3(-1., -1.84, z), vec3(4.8, -1.84, z), 0.081, Metal);
            b.beam(vec3(4.8, -1.84, z), vec3(5.32, -1.42, z), 0.081, Metal);
            b.foil(
                vec3(-7.36, 0.82, 0.),
                vec3(-7.71, 0.86, side * 2.14),
                1.36,
                0.86,
                0.075,
                Wing,
            );
        }
        b.light(vec3(3., 0., z), 0.071, if side < 0. { Red } else { Green });
    }
    if tandem {
        for (x, y, rate) in [(5.9, 2.81, 23.6), (-5.9, 3.34, -23.6)] {
            let p = vec3(x, y, 0.);
            b.pod(vec3(x, 1.45, 0.), vec3(1.21, y - 1.73, 0.89), Upper);
            b.beam(vec3(x, 1., 0.), p, 0.16, Metal);
            b.rotor(p, Vec3::Y, s.span * 0.5, 3, rate);
        }
        b.light(vec3(-7.83, 1., 0.), 0.098, Strobe);
        vec3(6.92, 0.64, 0.)
    } else {
        let mast = vec3(1.65, 2.49, 0.);
        b.beam(Vec3::X * 1.65, mast, 0.16, Metal);
        b.rotor(mast, Vec3::Y, s.span * 0.5, 4, 27.);
        b.foil(
            vec3(-7.94, 0.89, 0.),
            vec3(-8.88, 3.21, 0.),
            1.31,
            0.81,
            0.14,
            Tail,
        );
        b.light(vec3(-9.42, 3.21, 0.), 0.069, Strobe);
        let tail = vec3(-9.12, 2.86, 0.45);
        b.beam(vec3(tail.x, tail.y, 0.), tail, 0.093, Metal);
        b.rotor(tail, Vec3::Z, 1.61, 4, 110.);
        vec3(5.31, 0.49, 0.)
    }
}
