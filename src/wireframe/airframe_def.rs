//! Canonical metre-scale procedural airframe geometry builders (`AirframeDefinition`).
//!
//! Coordinate convention (matches `geometry.rs` and `solid_aircraft.rs`):
//! - Right-handed, real-world metres
//! - `+X` forward (nose)
//! - `+Y` up (roof / vertical tail)
//! - `+Z` starboard (right wing)
//!
//! Produces BOTH closed depth-occluding surface triangles (CCW outward winding) AND
//! crisp face-linked technical/silhouette edges for the hidden-line CAD viewport.

use std::f32::consts::{PI, TAU};

use glam::Vec3;

use super::geometry::{SurfaceMaterial, SurfaceMeshBuilder};
use super::EdgeKind;

/// One cross-section station along a superelliptic lofted fuselage (`+X` nose -> `-X` tail).
#[derive(Debug, Clone, Copy)]
pub struct FuselageStation {
    pub x: f32,
    pub y_center: f32,
    pub ry_up: f32,
    pub ry_down: f32,
    pub rz: f32,
    /// Superellipse exponent: `2.0` ellipse, `2.6` double-deck oval, `3.4` cargo box.
    pub exp_n: f32,
    /// `0.0` smooth, `0.25..0.55` stealth chine flare at mid-sides (`±Z`).
    pub chine: f32,
    /// Mark station ring as a major structural bulkhead crease.
    pub ring_edge: EdgeKind,
    /// Emit ring line at this station.
    pub draw_ring: bool,
}

impl FuselageStation {
    /// Circular/elliptic fuselage station helper.
    pub const fn round(x: f32, yc: f32, r: f32) -> Self {
        Self {
            x,
            y_center: yc,
            ry_up: r,
            ry_down: r,
            rz: r,
            exp_n: 2.0,
            chine: 0.0,
            ring_edge: EdgeKind::Detail,
            draw_ring: false,
        }
    }

    /// Elliptic station with independent vertical & lateral radii.
    pub const fn oval(x: f32, yc: f32, ry_up: f32, ry_down: f32, rz: f32, exp_n: f32) -> Self {
        Self {
            x,
            y_center: yc,
            ry_up,
            ry_down,
            rz,
            exp_n,
            chine: 0.0,
            ring_edge: EdgeKind::Detail,
            draw_ring: false,
        }
    }

    /// Stealth chined cross-section station (F-35 / F-22).
    pub const fn chined(x: f32, yc: f32, ry_up: f32, ry_down: f32, rz: f32, chine: f32) -> Self {
        Self {
            x,
            y_center: yc,
            ry_up,
            ry_down,
            rz,
            exp_n: 2.1,
            chine,
            ring_edge: EdgeKind::Detail,
            draw_ring: false,
        }
    }

    pub const fn with_ring(mut self, kind: EdgeKind) -> Self {
        self.draw_ring = true;
        self.ring_edge = kind;
        self
    }
}

/// Evaluates a single cross-section point at angle `a` (`0 = +Z starboard`, `π/2 = +Y top`).
#[inline]
pub fn eval_fuselage_point(st: FuselageStation, a: f32, z_offset: f32, radial_pad: f32) -> [f32; 3] {
    let (sa, ca) = a.sin_cos();
    let p = (2.0 / st.exp_n.max(0.8)).clamp(0.35, 2.5);
    let sy = if sa >= 0.0 { st.ry_up } else { st.ry_down };
    let y_unit = sa.abs().powf(p) * sa.signum();
    let z_unit = ca.abs().powf(p) * ca.signum();
    // Optional stealth chine flare sharpens ±Z lateral edges
    let side_weight = (1.0 - sa.abs()).clamp(0.0, 1.0).powf(2.4);
    let z_chine = 1.0 + st.chine * side_weight;
    let y_chine = 1.0 - st.chine * 0.35 * side_weight;
    let y = st.y_center + y_unit * (sy * y_chine + radial_pad);
    let z = z_offset + z_unit * (st.rz * z_chine + radial_pad);
    [st.x, y, z]
}

/// Samples interpolated fuselage cross-section parameters at longitudinal coordinate `x`.
pub fn sample_fuselage_station(stations: &[FuselageStation], x: f32) -> FuselageStation {
    if stations.is_empty() {
        return FuselageStation::round(x, 0.0, 0.5);
    }
    if x >= stations[0].x {
        return stations[0];
    }
    if x <= stations[stations.len() - 1].x {
        return stations[stations.len() - 1];
    }
    for w in stations.windows(2) {
        let a = w[0];
        let b = w[1];
        if x <= a.x && x >= b.x {
            let span = (a.x - b.x).abs().max(1e-5);
            let t = ((a.x - x) / span).clamp(0.0, 1.0);
            let lerp = |u: f32, v: f32| u + (v - u) * t;
            return FuselageStation {
                x,
                y_center: lerp(a.y_center, b.y_center),
                ry_up: lerp(a.ry_up, b.ry_up),
                ry_down: lerp(a.ry_down, b.ry_down),
                rz: lerp(a.rz, b.rz),
                exp_n: lerp(a.exp_n, b.exp_n),
                chine: lerp(a.chine, b.chine),
                ring_edge: EdgeKind::Detail,
                draw_ring: false,
            };
        }
    }
    stations[stations.len() - 1]
}

/// Builds a closed superelliptic lofted fuselage (`stations` ordered nose `+X` -> tail `-X`)
/// with exact outward CCW winding and face-linked silhouette/chine/bulkhead edges.
pub fn add_superelliptic_fuselage(
    b: &mut SurfaceMeshBuilder,
    stations: &[FuselageStation],
    segs: usize,
    z_offset: f32,
    mat: SurfaceMaterial,
    long_edge_kind: EdgeKind,
) {
    if stations.len() < 2 {
        return;
    }
    let segs = (segs.max(8) / 2) * 2;
    let mut rings: Vec<Vec<u32>> = Vec::with_capacity(stations.len());
    let mut collapsed: Vec<bool> = Vec::with_capacity(stations.len());

    for &st in stations {
        let max_r = st.ry_up.max(st.ry_down).max(st.rz);
        if max_r <= 0.015 {
            let apex = b.v(st.x, st.y_center, z_offset);
            rings.push(vec![apex; segs]);
            collapsed.push(true);
        } else {
            let mut ring = Vec::with_capacity(segs);
            for i in 0..segs {
                let a = (i as f32 / segs as f32) * TAU;
                let p = eval_fuselage_point(st, a, z_offset, 0.0);
                ring.push(b.v(p[0], p[1], p[2]));
            }
            rings.push(ring);
            collapsed.push(false);
        }
    }

    // Track face indices per quad band for true face-linked horizon silhouette detection
    let bands = stations.len() - 1;
    let mut faces: Vec<Vec<Option<u32>>> = Vec::with_capacity(bands);
    for s in 0..bands {
        let mut band_f = Vec::with_capacity(segs);
        for i in 0..segs {
            let j = (i + 1) % segs;
            let f = if collapsed[s] && collapsed[s + 1] {
                None
            } else if collapsed[s] {
                // Nose fan: CCW outward from +X apex
                b.tri(rings[s][i], rings[s + 1][j], rings[s + 1][i], mat)
            } else if collapsed[s + 1] {
                // Tail fan: CCW outward toward -X apex
                b.tri(rings[s][i], rings[s][j], rings[s + 1][i], mat)
            } else {
                // Outward CCW winding when stations go +X -> -X and `a` increases +Z -> +Y -> -Z -> -Y
                b.quad(rings[s][i], rings[s][j], rings[s + 1][j], rings[s + 1][i], mat)
            };
            band_f.push(f);
        }
        faces.push(band_f);
    }

    // Cap non-collapsed nose / tail ends with outward CCW normals
    if !collapsed[0] {
        let c = b.v(stations[0].x, stations[0].y_center, z_offset);
        for i in 0..segs {
            let j = (i + 1) % segs;
            let fcap = b.tri(c, rings[0][i], rings[0][j], mat);
            b.edge(rings[0][i], rings[0][j], EdgeKind::Structural, fcap, faces[0][i]);
        }
    }
    let last = stations.len() - 1;
    if !collapsed[last] {
        let c = b.v(stations[last].x, stations[last].y_center, z_offset);
        for i in 0..segs {
            let j = (i + 1) % segs;
            let fcap = b.tri(c, rings[last][j], rings[last][i], mat);
            b.edge(rings[last][i], rings[last][j], EdgeKind::Structural, faces[last - 1][i], fcap);
        }
    }

    // Longitudinal silhouette / chine / structural stringer lines with face adjacency
    let quarter = (segs / 4).max(1);
    let has_chine = stations.iter().any(|s| s.chine > 0.08);
    for s in 0..bands {
        for i in 0..segs {
            let prev = (i + segs - 1) % segs;
            let is_cardinal = i % quarter == 0;
            let is_chine_line = has_chine && (i == 0 || i == segs / 2);
            let is_diag = segs >= 16 && i % (segs / 8).max(1) == 0 && !is_cardinal;
            if is_chine_line || is_cardinal {
                let kind = if is_chine_line || i == quarter || i == 3 * quarter {
                    long_edge_kind
                } else {
                    EdgeKind::Structural
                };
                b.edge(rings[s][i], rings[s + 1][i], kind, faces[s][prev], faces[s][i]);
            } else if is_diag && s % 2 == 0 {
                // Keep subtle mid-ribs sparse so silhouettes stay razor crisp
                b.edge(rings[s][i], rings[s + 1][i], EdgeKind::Detail, faces[s][prev], faces[s][i]);
            }
        }
    }

    // Bulkhead station rings
    for (s, st) in stations.iter().enumerate() {
        if collapsed[s] || !st.draw_ring {
            continue;
        }
        for i in 0..segs {
            let j = (i + 1) % segs;
            let fa = if s < bands { faces[s][i] } else { None };
            let fb = if s > 0 { faces[s - 1][i] } else { None };
            b.edge(rings[s][i], rings[s][j], st.ring_edge, fa, fb);
        }
    }
}

/// Fits a multi-pane airliner/transport cockpit windshield directly onto the lofted fuselage surface.
#[allow(clippy::too_many_arguments)]
pub fn add_fitted_cockpit_windshield(
    b: &mut SurfaceMeshBuilder,
    stations: &[FuselageStation],
    x_front: f32,
    x_rear: f32,
    half_span_angle_deg: f32,
    panes: usize,
    mat: SurfaceMaterial,
) {
    let panes = panes.max(2);
    let st_f = sample_fuselage_station(stations, x_front);
    let st_r = sample_fuselage_station(stations, x_rear);
    let pad = (st_r.rz * 0.025).clamp(0.025, 0.09);
    let a_center = PI * 0.5; // +Y top centerline
    let half_ang = half_span_angle_deg.to_radians();

    let mut top_row = Vec::with_capacity(panes + 1);
    let mut bot_row = Vec::with_capacity(panes + 1);
    for k in 0..=panes {
        let f = k as f32 / panes as f32;
        let offset = (f - 0.5) * 2.0 * half_ang;
        let a_bot = a_center + offset;
        let a_top = a_center + offset * 0.88;
        let pf = eval_fuselage_point(st_f, a_bot, 0.0, pad);
        let pr = eval_fuselage_point(st_r, a_top, 0.0, pad);
        // Raise rear edge slightly to follow cockpit eyebrow brow line
        let pr_brow = [pr[0], pr[1] + st_r.ry_up * 0.03, pr[2]];
        let pf_sill = [pf[0], pf[1] - st_f.ry_up * 0.02, pf[2]];
        bot_row.push(b.v(pf_sill[0], pf_sill[1], pf_sill[2]));
        top_row.push(b.v(pr_brow[0], pr_brow[1], pr_brow[2]));
    }
    for k in 0..panes {
        let fq = b.quad(bot_row[k], bot_row[k + 1], top_row[k + 1], top_row[k], mat);
        b.edge(bot_row[k], bot_row[k + 1], EdgeKind::Accent, fq, None);
        b.edge(top_row[k], top_row[k + 1], EdgeKind::Accent, fq, None);
        b.edge(bot_row[k], top_row[k], EdgeKind::Accent, fq, None);
    }
    b.edge(bot_row[panes], top_row[panes], EdgeKind::Accent, None, None);
}

/// Sculpted tear-drop bubble canopy for fighters / GA aircraft.
#[allow(clippy::too_many_arguments)]
pub fn add_bubble_canopy(
    b: &mut SurfaceMeshBuilder,
    x_front: f32,
    x_peak: f32,
    x_rear: f32,
    y_base: f32,
    height: f32,
    half_width: f32,
    mat: SurfaceMaterial,
) {
    let segs = 10usize;
    let xs = [
        (x_front, y_base, 0.02, 0.02),
        (x_front * 0.6 + x_peak * 0.4, y_base + height * 0.25, height * 0.58, half_width * 0.72),
        (x_peak, y_base + height * 0.34, height * 0.66, half_width),
        (x_peak * 0.45 + x_rear * 0.55, y_base + height * 0.26, height * 0.56, half_width * 0.84),
        (x_rear, y_base + height * 0.08, 0.03, 0.03),
    ];
    let mut rings: Vec<Vec<u32>> = Vec::with_capacity(xs.len());
    for &(x, yc, ry, rz) in &xs {
        let mut ring = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let a = (i as f32 / segs as f32) * PI; // 0 (+Z starboard) -> PI (-Z port) over +Y top
            ring.push(b.v(x, yc + ry * a.sin(), rz * a.cos()));
        }
        rings.push(ring);
    }
    for s in 0..rings.len() - 1 {
        for i in 0..segs {
            let f = b.quad(rings[s][i], rings[s][i + 1], rings[s + 1][i + 1], rings[s + 1][i], mat);
            if i == segs / 2 || i == 0 || i == segs - 1 {
                b.edge(rings[s][i], rings[s + 1][i], EdgeKind::Accent, f, None);
            }
        }
    }
    // Canopy bow arch frames
    for &s in &[1usize, 2, 3] {
        for i in 0..segs {
            b.edge(rings[s][i], rings[s][i + 1], EdgeKind::Accent, None, None);
        }
    }
}

/// Sculpted belly wing-body fairing canoe pod centered under the fuselage.
#[allow(clippy::too_many_arguments)]
pub fn add_wing_body_fairing(
    b: &mut SurfaceMeshBuilder,
    x_front: f32,
    x_rear: f32,
    y_center: f32,
    ry_up: f32,
    ry_down: f32,
    rz: f32,
    mat: SurfaceMaterial,
) {
    let l = x_front - x_rear;
    let stations = [
        FuselageStation::oval(x_front, y_center, 0.02, 0.02, 0.02, 2.2),
        FuselageStation::oval(x_front - l * 0.14, y_center, ry_up * 0.72, ry_down * 0.85, rz * 0.82, 2.5),
        FuselageStation::oval(x_front - l * 0.34, y_center, ry_up, ry_down, rz, 2.7),
        FuselageStation::oval(x_front - l * 0.70, y_center, ry_up * 0.96, ry_down * 0.96, rz * 0.96, 2.6),
        FuselageStation::oval(x_front - l * 0.88, y_center, ry_up * 0.58, ry_down * 0.62, rz * 0.68, 2.4),
        FuselageStation::oval(x_rear, y_center, 0.02, 0.02, 0.02, 2.0),
    ];
    add_superelliptic_fuselage(b, &stations, 14, 0.0, mat, EdgeKind::Structural);
}

/// Airfoil cross-section station for wings, stabilizers, fins & winglets.
#[derive(Debug, Clone, Copy)]
pub struct AirfoilStation {
    /// Leading-edge position in metres.
    pub le: Vec3,
    /// Chord length along `-X` in metres.
    pub chord: f32,
    /// Maximum thickness as fraction of chord (e.g. `0.11` root, `0.08` tip).
    pub tc: f32,
    /// Camber ratio (e.g. `0.025` for supercritical wing, `0.0` symmetric tail).
    pub camber: f32,
    /// Spanwise up-vector (default `+Y` for wings, `+Z` for vertical fins).
    pub up_dir: Vec3,
}

impl AirfoilStation {
    pub const fn wing(x_le: f32, y_le: f32, z_le: f32, chord: f32, tc: f32, camber: f32) -> Self {
        Self {
            le: Vec3::new(x_le, y_le, z_le),
            chord,
            tc,
            camber,
            up_dir: Vec3::Y,
        }
    }

    pub const fn fin(x_le: f32, y_le: f32, z_le: f32, chord: f32, tc: f32) -> Self {
        Self {
            le: Vec3::new(x_le, y_le, z_le),
            chord,
            tc,
            camber: 0.0,
            up_dir: Vec3::Z,
        }
    }
}

/// Wingtip device variants for authentic airframe silhouettes.
#[derive(Debug, Clone, Copy)]
pub enum WingtipStyle {
    None,
    CantedWinglet { height: f32, sweep: f32, out_cant: f32 },
    Sharklet { height: f32, sweep: f32 },
    SplitScimitar { upper_h: f32, lower_h: f32, sweep: f32 },
    RakedTip { ext_span: f32, sweep: f32, tip_chord: f32, rise: f32 },
    TipRail { length: f32, radius: f32 },
}

/// Builds a closed multi-station airfoil loft (`stations` in order from root -> kink -> tip).
/// Automatically handles outward CCW winding on both starboard (`+Z`) and port (`-Z`) halves!
pub fn add_airfoil_loft(
    b: &mut SurfaceMeshBuilder,
    stations: &[AirfoilStation],
    mat: SurfaceMaterial,
    outline_kind: EdgeKind,
    rib_detail: bool,
) {
    if stations.len() < 2 {
        return;
    }
    // 10-point closed cambered airfoil loop: LE -> upper surface -> TE -> lower surface
    const PROFILE: [(f32, f32, f32); 10] = [
        // (x_frac, half_thick_norm, camber_norm)
        (0.00, 0.00, 0.00), // 0: Leading edge
        (0.08, 0.56, 0.35), // 1: Upper forward
        (0.24, 0.92, 0.78), // 2: Upper crest
        (0.52, 0.80, 1.00), // 3: Upper mid
        (0.80, 0.42, 0.62), // 4: Upper aft
        (1.00, 0.04, 0.00), // 5: Trailing edge
        (0.80, -0.32, 0.62), // 6: Lower aft
        (0.52, -0.62, 1.00), // 7: Lower mid
        (0.24, -0.72, 0.78), // 8: Lower crest
        (0.08, -0.46, 0.35), // 9: Lower forward
    ];
    let n = PROFILE.len();

    let mut rings: Vec<Vec<u32>> = Vec::with_capacity(stations.len());
    for st in stations {
        let up = st.up_dir.normalize_or_zero();
        let thick = st.chord * st.tc.max(0.02);
        let mut ring = Vec::with_capacity(n);
        for &(xf, ht, cm) in &PROFILE {
            let p = st.le - Vec3::X * (xf * st.chord) + up * (ht * thick * 0.5 + cm * st.camber * st.chord);
            ring.push(b.v(p.x, p.y, p.z));
        }
        rings.push(ring);
    }

    // Determine if span direction flips winding relative to `up_dir`
    let span_vec = stations[stations.len() - 1].le - stations[0].le;
    let first_up = stations[0].up_dir.normalize_or_zero();
    // Test chirality: if `(chord_dir × up_dir) · span_vec > 0`, reverse quad order for outward normals
    let flip = (-Vec3::X).cross(first_up).dot(span_vec) < 0.0;

    let mut band_faces: Vec<Vec<Option<u32>>> = Vec::with_capacity(stations.len() - 1);
    for s in 0..stations.len() - 1 {
        let mut bf = Vec::with_capacity(n);
        for i in 0..n {
            let j = (i + 1) % n;
            let f = if flip {
                b.quad(rings[s][i], rings[s][j], rings[s + 1][j], rings[s + 1][i], mat)
            } else {
                b.quad(rings[s][i], rings[s + 1][i], rings[s + 1][j], rings[s][j], mat)
            };
            bf.push(f);
        }
        band_faces.push(bf);
    }

    // End caps (root & tip)
    let cap_ring = |b: &mut SurfaceMeshBuilder, ring: &[u32], rev: bool| {
        let c_pos = ring
            .iter()
            .fold(Vec3::ZERO, |acc, &id| acc + Vec3::from_array(b.positions[id as usize]))
            / ring.len() as f32;
        let cid = b.v(c_pos.x, c_pos.y, c_pos.z);
        for i in 0..n {
            let j = (i + 1) % n;
            if rev {
                b.tri(cid, ring[j], ring[i], mat);
            } else {
                b.tri(cid, ring[i], ring[j], mat);
            }
        }
    };
    cap_ring(b, &rings[0], !flip);
    cap_ring(b, &rings[stations.len() - 1], flip);

    // Crisp face-linked LE (0) and TE (5) silhouette edges + subtle spar lines
    for s in 0..stations.len() - 1 {
        for &i in &[0usize, 5] {
            let prev = (i + n - 1) % n;
            b.edge(rings[s][i], rings[s + 1][i], outline_kind, band_faces[s][prev], band_faces[s][i]);
        }
        if rib_detail {
            // Forward & rear wing spar lines on upper/lower surface
            for &i in &[2usize, 4, 7] {
                let prev = (i + n - 1) % n;
                b.edge(rings[s][i], rings[s + 1][i], EdgeKind::Detail, band_faces[s][prev], band_faces[s][i]);
            }
        }
    }
    // Airfoil station outline ribs at root, kink, and tip
    for (s, ring) in rings.iter().enumerate() {
        let ek = if s + 1 == rings.len() { outline_kind } else if rib_detail { EdgeKind::Detail } else { continue };
        for i in 0..n {
            let j = (i + 1) % n;
            let fa = if s < band_faces.len() { band_faces[s][i] } else { None };
            let fb = if s > 0 { band_faces[s - 1][i] } else { None };
            b.edge(ring[i], ring[j], ek, fa, fb);
        }
    }
}

/// Complete symmetric wing pair specification with Yehudi kink, flap-track canoes, and wingtips.
#[derive(Debug, Clone, Copy)]
pub struct WingSpec {
    pub x_root_le: f32,
    pub y_root: f32,
    pub z_root: f32,
    pub root_chord: f32,
    pub z_kink: f32,
    pub kink_sweep: f32,
    pub kink_chord: f32,
    pub z_tip: f32,
    pub tip_sweep: f32,
    pub tip_chord: f32,
    pub dihedral_rise: f32,
    pub root_tc: f32,
    pub tip_tc: f32,
    pub camber: f32,
    pub flap_fairings: usize,
    pub wingtip: WingtipStyle,
}

/// Builds symmetric port & starboard supercritical wings, flap-track fairings, and tip devices.
pub fn add_supercritical_wings(
    b: &mut SurfaceMeshBuilder,
    spec: WingSpec,
    wing_mat: SurfaceMaterial,
    accent_mat: SurfaceMaterial,
) {
    for side in [-1.0_f32, 1.0_f32] {
        let kink_frac = ((spec.z_kink - spec.z_root) / (spec.z_tip - spec.z_root).max(0.1)).clamp(0.0, 1.0);
        let y_kink = spec.y_root + spec.dihedral_rise * kink_frac;
        let y_tip = spec.y_root + spec.dihedral_rise;
        let x_kink = spec.x_root_le - spec.kink_sweep;
        let x_tip = spec.x_root_le - spec.tip_sweep;
        let kink_tc = spec.root_tc + (spec.tip_tc - spec.root_tc) * kink_frac;

        let stations = [
            AirfoilStation::wing(spec.x_root_le, spec.y_root, side * spec.z_root, spec.root_chord, spec.root_tc, spec.camber),
            AirfoilStation::wing(x_kink, y_kink, side * spec.z_kink, spec.kink_chord, kink_tc, spec.camber),
            AirfoilStation::wing(x_tip, y_tip, side * spec.z_tip, spec.tip_chord, spec.tip_tc, spec.camber * 0.7),
        ];
        add_airfoil_loft(b, &stations, wing_mat, EdgeKind::Silhouette, true);

        // Flap-track canoe fairings under trailing edge (iconic airliner cue!)
        for f_idx in 0..spec.flap_fairings {
            let f = 0.24 + (f_idx as f32 / spec.flap_fairings.max(1) as f32) * 0.56;
            let z = spec.z_root + (spec.z_tip - spec.z_root) * f;
            let (x_le, y_le, chord) = if z <= spec.z_kink {
                let u = ((z - spec.z_root) / (spec.z_kink - spec.z_root).max(0.1)).clamp(0.0, 1.0);
                (
                    spec.x_root_le - spec.kink_sweep * u,
                    spec.y_root + spec.dihedral_rise * kink_frac * u,
                    spec.root_chord + (spec.kink_chord - spec.root_chord) * u,
                )
            } else {
                let u = ((z - spec.z_kink) / (spec.z_tip - spec.z_kink).max(0.1)).clamp(0.0, 1.0);
                (
                    x_kink - (spec.tip_sweep - spec.kink_sweep) * u,
                    y_kink + (y_tip - y_kink) * u,
                    spec.kink_chord + (spec.tip_chord - spec.kink_chord) * u,
                )
            };
            let x_te = x_le - chord;
            let pod_len = (chord * 0.42).clamp(1.1, 3.6);
            let pod_r = (pod_len * 0.085).clamp(0.11, 0.28);
            let yp = y_le - pod_r * 1.15;
            let cst = [
                FuselageStation::round(x_te + pod_len * 0.62, yp, 0.02),
                FuselageStation::round(x_te + pod_len * 0.25, yp, pod_r),
                FuselageStation::round(x_te - pod_len * 0.15, yp, pod_r * 0.85),
                FuselageStation::round(x_te - pod_len * 0.38, yp, 0.02),
            ];
            add_superelliptic_fuselage(b, &cst, 8, side * z, wing_mat, EdgeKind::Detail);
        }

        // Variant-specific wingtip devices
        match spec.wingtip {
            WingtipStyle::None => {}
            WingtipStyle::CantedWinglet { height, sweep, out_cant } => {
                let up_dir = Vec3::new(0.0, out_cant, -side).normalize_or_zero();
                let wl = [
                    AirfoilStation {
                        le: Vec3::new(x_tip, y_tip, side * spec.z_tip),
                        chord: spec.tip_chord,
                        tc: 0.065,
                        camber: 0.0,
                        up_dir,
                    },
                    AirfoilStation {
                        le: Vec3::new(x_tip - sweep, y_tip + height, side * (spec.z_tip + out_cant)),
                        chord: spec.tip_chord * 0.38,
                        tc: 0.055,
                        camber: 0.0,
                        up_dir,
                    },
                ];
                add_airfoil_loft(b, &wl, accent_mat, EdgeKind::Accent, false);
            }
            WingtipStyle::Sharklet { height, sweep } => {
                let up1 = Vec3::new(0.0, 0.55, -side * 0.84).normalize_or_zero();
                let up2 = Vec3::new(0.0, 0.18, -side * 0.98).normalize_or_zero();
                let wl = [
                    AirfoilStation {
                        le: Vec3::new(x_tip, y_tip, side * spec.z_tip),
                        chord: spec.tip_chord,
                        tc: 0.065,
                        camber: 0.0,
                        up_dir: up1,
                    },
                    AirfoilStation {
                        le: Vec3::new(x_tip - sweep * 0.38, y_tip + height * 0.34, side * (spec.z_tip + height * 0.18)),
                        chord: spec.tip_chord * 0.72,
                        tc: 0.06,
                        camber: 0.0,
                        up_dir: up2,
                    },
                    AirfoilStation {
                        le: Vec3::new(x_tip - sweep, y_tip + height, side * (spec.z_tip + height * 0.24)),
                        chord: spec.tip_chord * 0.36,
                        tc: 0.055,
                        camber: 0.0,
                        up_dir: up2,
                    },
                ];
                add_airfoil_loft(b, &wl, accent_mat, EdgeKind::Accent, false);
            }
            WingtipStyle::SplitScimitar { upper_h, lower_h, sweep } => {
                let up_u = Vec3::new(0.0, 0.22, -side * 0.97).normalize_or_zero();
                let up_v = Vec3::new(0.0, -0.35, -side * 0.93).normalize_or_zero();
                let u_wl = [
                    AirfoilStation {
                        le: Vec3::new(x_tip, y_tip, side * spec.z_tip),
                        chord: spec.tip_chord,
                        tc: 0.065,
                        camber: 0.0,
                        up_dir: up_u,
                    },
                    AirfoilStation {
                        le: Vec3::new(x_tip - sweep, y_tip + upper_h, side * (spec.z_tip + upper_h * 0.22)),
                        chord: spec.tip_chord * 0.36,
                        tc: 0.055,
                        camber: 0.0,
                        up_dir: up_u,
                    },
                ];
                add_airfoil_loft(b, &u_wl, accent_mat, EdgeKind::Accent, false);
                let l_wl = [
                    AirfoilStation {
                        le: Vec3::new(x_tip - spec.tip_chord * 0.15, y_tip, side * spec.z_tip),
                        chord: spec.tip_chord * 0.72,
                        tc: 0.06,
                        camber: 0.0,
                        up_dir: up_v,
                    },
                    AirfoilStation {
                        le: Vec3::new(x_tip - sweep * 0.95, y_tip - lower_h, side * (spec.z_tip + lower_h * 0.32)),
                        chord: spec.tip_chord * 0.28,
                        tc: 0.05,
                        camber: 0.0,
                        up_dir: up_v,
                    },
                ];
                add_airfoil_loft(b, &l_wl, accent_mat, EdgeKind::Accent, false);
            }
            WingtipStyle::RakedTip { ext_span, sweep, tip_chord, rise } => {
                let rk = [
                    AirfoilStation::wing(x_tip, y_tip, side * spec.z_tip, spec.tip_chord, spec.tip_tc, 0.015),
                    AirfoilStation::wing(x_tip - sweep, y_tip + rise, side * (spec.z_tip + ext_span), tip_chord, 0.05, 0.01),
                ];
                add_airfoil_loft(b, &rk, wing_mat, EdgeKind::Silhouette, false);
            }
            WingtipStyle::TipRail { length, radius } => {
                let rail = [
                    FuselageStation::round(x_tip + length * 0.32, y_tip, 0.01),
                    FuselageStation::round(x_tip + length * 0.18, y_tip, radius),
                    FuselageStation::round(x_tip - length * 0.68, y_tip, radius),
                ];
                add_superelliptic_fuselage(b, &rail, 8, side * spec.z_tip, SurfaceMaterial::Steel, EdgeKind::Accent);
            }
        }
    }
}

/// Builds a conventional or T-tail single vertical stabilizer with optional dorsal fillet & horizontal tailplane.
#[allow(clippy::too_many_arguments)]
pub fn add_single_empennage(
    b: &mut SurfaceMeshBuilder,
    x_fin_le: f32,
    y_fin_base: f32,
    fin_root_chord: f32,
    fin_tip_chord: f32,
    fin_height: f32,
    fin_sweep: f32,
    x_hstab_le: f32,
    y_hstab: f32,
    hstab_half_span: f32,
    hstab_root_chord: f32,
    hstab_tip_chord: f32,
    hstab_sweep: f32,
    hstab_dihedral: f32,
    with_dorsal_fillet: bool,
    fin_mat: SurfaceMaterial,
    hstab_mat: SurfaceMaterial,
) {
    // Optional curved dorsal fin strake (classic B737 / B757 / C-130 silhouette!)
    if with_dorsal_fillet {
        let f_len = fin_root_chord * 0.65;
        let fillet = [
            AirfoilStation::fin(x_fin_le + f_len, y_fin_base, 0.0, fin_root_chord * 0.72, 0.05),
            AirfoilStation::fin(x_fin_le, y_fin_base + fin_height * 0.16, 0.0, fin_root_chord * 0.92, 0.075),
        ];
        add_airfoil_loft(b, &fillet, fin_mat, EdgeKind::Silhouette, false);
    }

    let fin = [
        AirfoilStation::fin(x_fin_le, y_fin_base, 0.0, fin_root_chord, 0.095),
        AirfoilStation::fin(x_fin_le - fin_sweep, y_fin_base + fin_height, 0.0, fin_tip_chord, 0.075),
    ];
    add_airfoil_loft(b, &fin, fin_mat, EdgeKind::Silhouette, true);

    if hstab_half_span > 0.2 {
        for side in [-1.0_f32, 1.0_f32] {
            let hs = [
                AirfoilStation::wing(x_hstab_le, y_hstab, 0.0, hstab_root_chord, 0.09, 0.0),
                AirfoilStation::wing(
                    x_hstab_le - hstab_sweep,
                    y_hstab + hstab_dihedral,
                    side * hstab_half_span,
                    hstab_tip_chord,
                    0.07,
                    0.0,
                ),
            ];
            add_airfoil_loft(b, &hs, hstab_mat, EdgeKind::Silhouette, false);
        }
    }
}

/// Builds twin vertical stabilizers (upright for F-15, canted outward for F-35/F-22/F/A-18/V-tail UAV).
#[allow(clippy::too_many_arguments)]
pub fn add_twin_fins(
    b: &mut SurfaceMeshBuilder,
    x_root_le: f32,
    y_root: f32,
    z_root: f32,
    root_chord: f32,
    tip_chord: f32,
    height: f32,
    sweep: f32,
    out_cant_m: f32,
    mat: SurfaceMaterial,
) {
    for side in [-1.0_f32, 1.0_f32] {
        let up_dir = Vec3::new(0.0, -out_cant_m, side * height).normalize_or_zero();
        let fin = [
            AirfoilStation {
                le: Vec3::new(x_root_le, y_root, side * z_root),
                chord: root_chord,
                tc: 0.075,
                camber: 0.0,
                up_dir,
            },
            AirfoilStation {
                le: Vec3::new(x_root_le - sweep, y_root + height, side * (z_root + out_cant_m)),
                chord: tip_chord,
                tc: 0.055,
                camber: 0.0,
                up_dir,
            },
        ];
        add_airfoil_loft(b, &fin, mat, EdgeKind::Silhouette, false);
    }
}

/// High-bypass annular turbofan nacelle with rounded intake lip, recessed dark fan duct,
/// spinner cone, bypass/core exhaust, optional B787/MAX chevrons, and airfoil pylon!
#[allow(clippy::too_many_arguments)]
pub fn add_turbofan_nacelle(
    b: &mut SurfaceMeshBuilder,
    x_inlet: f32,
    y_center: f32,
    z_center: f32,
    length: f32,
    radius: f32,
    pylon_attach: Option<(f32, f32, f32)>,
    with_chevrons: bool,
    cowl_mat: SurfaceMaterial,
) {
    let segs = if radius >= 1.2 { 16 } else { 12 };
    // Outer cowling barrel
    let outer = [
        FuselageStation::round(x_inlet, y_center, radius * 0.80).with_ring(EdgeKind::Accent),
        FuselageStation::round(x_inlet - length * 0.08, y_center, radius * 0.96),
        FuselageStation::round(x_inlet - length * 0.28, y_center, radius),
        FuselageStation::round(x_inlet - length * 0.62, y_center, radius * 0.95),
        FuselageStation::round(x_inlet - length * 0.78, y_center, radius * 0.78).with_ring(EdgeKind::Structural),
    ];
    add_superelliptic_fuselage(b, &outer, segs, z_center, cowl_mat, EdgeKind::Silhouette);

    // Metallic rounded intake lip accent band
    let lip = [
        FuselageStation::round(x_inlet + length * 0.025, y_center, radius * 0.76),
        FuselageStation::round(x_inlet - length * 0.03, y_center, radius * 0.89),
    ];
    add_superelliptic_fuselage(b, &lip, segs, z_center, SurfaceMaterial::Steel, EdgeKind::Accent);

    // Recessed dark fan face & metallic central spinner cone
    let spinner = [
        FuselageStation::round(x_inlet - length * 0.02, y_center, 0.02),
        FuselageStation::round(x_inlet - length * 0.16, y_center, radius * 0.24),
    ];
    add_superelliptic_fuselage(b, &spinner, 10, z_center, SurfaceMaterial::Steel, EdgeKind::Accent);
    // Fan blade spokes inside intake face
    let xf = x_inlet - length * 0.12;
    for k in 0..8 {
        let a = (k as f32 / 8.0) * TAU;
        b.seg(
            [xf, y_center + radius * 0.22 * a.sin(), z_center + radius * 0.22 * a.cos()],
            [xf, y_center + radius * 0.74 * a.sin(), z_center + radius * 0.74 * a.cos()],
            EdgeKind::Detail,
        );
    }

    // Core hot exhaust nozzle & tailcone plug
    let core = [
        FuselageStation::round(x_inlet - length * 0.74, y_center, radius * 0.56),
        FuselageStation::round(x_inlet - length * 0.94, y_center, radius * 0.36).with_ring(EdgeKind::Detail),
        FuselageStation::round(x_inlet - length * 1.12, y_center, radius * 0.08),
    ];
    add_superelliptic_fuselage(b, &core, 12, z_center, SurfaceMaterial::HullDark, EdgeKind::Structural);

    // Optional sawtooth acoustic exhaust chevrons (Boeing 787 / 737 MAX / 747-8)
    if with_chevrons {
        let x_c0 = x_inlet - length * 0.77;
        let x_c1 = x_inlet - length * 0.86;
        let teeth = 10usize;
        for t in 0..teeth {
            let a0 = (t as f32 / teeth as f32) * TAU;
            let am = ((t as f32 + 0.5) / teeth as f32) * TAU;
            let a1 = ((t + 1) as f32 / teeth as f32) * TAU;
            let r0 = radius * 0.79;
            let r1 = radius * 0.73;
            b.seg(
                [x_c0, y_center + r0 * a0.sin(), z_center + r0 * a0.cos()],
                [x_c1, y_center + r1 * am.sin(), z_center + r1 * am.cos()],
                EdgeKind::Accent,
            );
            b.seg(
                [x_c1, y_center + r1 * am.sin(), z_center + r1 * am.cos()],
                [x_c0, y_center + r0 * a1.sin(), z_center + r0 * a1.cos()],
                EdgeKind::Accent,
            );
        }
    }

    // Airfoil pylon connecting nacelle cleanly to wing underside or aft fuselage
    if let Some((px, py, pz)) = pylon_attach {
        let is_lateral = (pz - z_center).abs() > (py - y_center).abs() * 1.1;
        let up_dir = if is_lateral { Vec3::Y } else { Vec3::Z };
        let p_st = [
            AirfoilStation {
                le: Vec3::new(x_inlet - length * 0.14, y_center + if is_lateral { 0.0 } else { radius * 0.72 }, z_center),
                chord: length * 0.74,
                tc: 0.16,
                camber: 0.0,
                up_dir,
            },
            AirfoilStation {
                le: Vec3::new(px, py, pz),
                chord: length * 0.78,
                tc: 0.18,
                camber: 0.0,
                up_dir,
            },
        ];
        add_airfoil_loft(b, &p_st, cowl_mat, EdgeKind::Structural, false);
    }
}

/// Turboprop engine nacelle with gearbox nose, spinner, and sculpted multi-blade scimitar propeller.
#[allow(clippy::too_many_arguments)]
pub fn add_turboprop_assembly(
    b: &mut SurfaceMeshBuilder,
    x_front: f32,
    y_center: f32,
    z_center: f32,
    nacelle_len: f32,
    radius: f32,
    prop_radius: f32,
    blade_count: usize,
    scimitar: bool,
    mat: SurfaceMaterial,
) {
    let nac = [
        FuselageStation::oval(x_front, y_center, radius * 0.48, radius * 0.56, radius * 0.48, 2.2),
        FuselageStation::oval(x_front - nacelle_len * 0.22, y_center, radius * 0.78, radius * 1.05, radius * 0.78, 2.4),
        FuselageStation::oval(x_front - nacelle_len * 0.65, y_center, radius * 0.85, radius * 0.92, radius * 0.85, 2.3),
        FuselageStation::oval(x_front - nacelle_len, y_center, radius * 0.40, radius * 0.40, radius * 0.36, 2.0),
    ];
    add_superelliptic_fuselage(b, &nac, 12, z_center, mat, EdgeKind::Structural);
    add_propeller_disc(b, x_front + radius * 0.25, y_center, z_center, prop_radius, blade_count, scimitar);
}

/// Multi-blade propeller spinner, swept blades, and subtle tip-path ring oriented perpendicular to `X`.
pub fn add_propeller_disc(
    b: &mut SurfaceMeshBuilder,
    x: f32,
    y: f32,
    z: f32,
    radius: f32,
    blade_count: usize,
    scimitar: bool,
) {
    let sp_len = (radius * 0.28).clamp(0.18, 0.78);
    let spinner = [
        FuselageStation::round(x + sp_len, y, 0.02),
        FuselageStation::round(x + sp_len * 0.15, y, radius * 0.13),
        FuselageStation::round(x - sp_len * 0.15, y, radius * 0.12),
    ];
    add_superelliptic_fuselage(b, &spinner, 10, z, SurfaceMaterial::Steel, EdgeKind::Accent);

    let bc = blade_count.max(2);
    for k in 0..bc {
        let a = (k as f32 / bc as f32) * TAU + 0.18;
        let dir = Vec3::new(0.0, a.sin(), a.cos());
        let tan = Vec3::new(0.0, a.cos(), -a.sin());
        let chord = radius * if bc >= 6 { 0.11 } else { 0.09 };
        let sweep = if scimitar { radius * 0.14 } else { 0.0 };
        let p_root = Vec3::new(x, y, z) + dir * (radius * 0.12);
        let p_mid = Vec3::new(x - sweep * 0.25, y, z) + dir * (radius * 0.60) + tan * sweep;
        let p_tip = Vec3::new(x - sweep * 0.55, y, z) + dir * radius + tan * (sweep * 0.45);
        let b0 = b.v(p_root.x, p_root.y - tan.y * chord * 0.4, p_root.z - tan.z * chord * 0.4);
        let b1 = b.v(p_root.x, p_root.y + tan.y * chord * 0.4, p_root.z + tan.z * chord * 0.4);
        let m0 = b.v(p_mid.x, p_mid.y - tan.y * chord * 0.6, p_mid.z - tan.z * chord * 0.6);
        let m1 = b.v(p_mid.x, p_mid.y + tan.y * chord * 0.6, p_mid.z + tan.z * chord * 0.6);
        let t0 = b.v(p_tip.x, p_tip.y - tan.y * chord * 0.25, p_tip.z - tan.z * chord * 0.25);
        let t1 = b.v(p_tip.x, p_tip.y + tan.y * chord * 0.25, p_tip.z + tan.z * chord * 0.25);
        let f1 = b.quad(b0, b1, m1, m0, SurfaceMaterial::HullDark);
        let f2 = b.quad(m0, m1, t1, t0, SurfaceMaterial::HullDark);
        b.edge(b0, m0, EdgeKind::Accent, f1, None);
        b.edge(m0, t0, EdgeKind::Accent, f2, None);
        b.edge(b1, m1, EdgeKind::Accent, f1, None);
        b.edge(m1, t1, EdgeKind::Accent, f2, None);
        b.edge(t0, t1, EdgeKind::Accent, f2, None);
    }

    let ring_pts: Vec<[f32; 3]> = (0..20)
        .map(|i| {
            let a = (i as f32 / 20.0) * TAU;
            [x, y + radius * a.sin(), z + radius * a.cos()]
        })
        .collect();
    b.loop_pts(&ring_pts, EdgeKind::Detail);
}

/// Helicopter rotor head, blades & tip-path circle in the horizontal XZ plane (returns start vertex index if animatable).
pub fn add_horizontal_rotor(
    b: &mut SurfaceMeshBuilder,
    cx: f32,
    cy: f32,
    cz: f32,
    radius: f32,
    blade_count: usize,
    phase_rad: f32,
) -> usize {
    let vert_start = b.vert_count();
    b.add_cylinder_frustum(cx, cz, cy - radius * 0.025, cy + radius * 0.025, radius * 0.04, radius * 0.032, 8, SurfaceMaterial::Steel, EdgeKind::Accent, 2, true, true);
    let chord = (radius * 0.055).clamp(0.18, 0.56);
    for k in 0..blade_count.max(2) {
        let a = (k as f32 / blade_count.max(2) as f32) * TAU + phase_rad;
        let (sa, ca) = a.sin_cos();
        let dx = ca;
        let dz = sa;
        let tx = -sa;
        let tz = ca;
        let r0 = radius * 0.08;
        let p00 = b.v(cx + dx * r0 - tx * chord * 0.5, cy + 0.02, cz + dz * r0 - tz * chord * 0.5);
        let p01 = b.v(cx + dx * r0 + tx * chord * 0.5, cy + 0.02, cz + dz * r0 + tz * chord * 0.5);
        let p11 = b.v(cx + dx * radius + tx * chord * 0.42, cy - 0.03, cz + dz * radius + tz * chord * 0.42);
        let p10 = b.v(cx + dx * radius - tx * chord * 0.42, cy - 0.03, cz + dz * radius - tz * chord * 0.42);
        let f = b.quad(p00, p01, p11, p10, SurfaceMaterial::HullDark);
        b.edge(p00, p10, EdgeKind::Accent, f, None);
        b.edge(p01, p11, EdgeKind::Accent, f, None);
        b.edge(p10, p11, EdgeKind::Accent, f, None);
    }
    let ring: Vec<[f32; 3]> = (0..24)
        .map(|i| {
            let a = (i as f32 / 24.0) * TAU;
            [cx + radius * a.cos(), cy, cz + radius * a.sin()]
        })
        .collect();
    b.loop_pts(&ring, EdgeKind::Detail);
    vert_start
}

/// Military fuselage side/chin air-intake duct box with recessed dark compressor face.
#[allow(clippy::too_many_arguments)]
pub fn add_intake_duct(
    b: &mut SurfaceMeshBuilder,
    x_front: f32,
    x_rear: f32,
    y_center: f32,
    z_center: f32,
    height: f32,
    width: f32,
    mat: SurfaceMaterial,
) {
    let lx = x_front - x_rear;
    b.add_box(x_rear + lx * 0.5, y_center, z_center, lx, height, width, mat, EdgeKind::Silhouette);
    // Recessed dark inlet lip marker
    let eps = 0.04;
    let hw = width * 0.42;
    let hh = height * 0.40;
    let i0 = b.v(x_front + eps, y_center - hh, z_center - hw);
    let i1 = b.v(x_front + eps, y_center + hh, z_center - hw);
    let i2 = b.v(x_front + eps, y_center + hh, z_center + hw);
    let i3 = b.v(x_front + eps, y_center - hh, z_center + hw);
    let f = b.quad(i0, i1, i2, i3, SurfaceMaterial::HullDark);
    b.edge(i0, i1, EdgeKind::Accent, f, None);
    b.edge(i1, i2, EdgeKind::Accent, f, None);
    b.edge(i2, i3, EdgeKind::Accent, f, None);
    b.edge(i3, i0, EdgeKind::Accent, f, None);
}

/// Rectangular 2D thrust-vectoring exhaust nozzle (F-22 Raptor).
pub fn add_2d_vectoring_nozzle(
    b: &mut SurfaceMeshBuilder,
    x_start: f32,
    length: f32,
    y_center: f32,
    z_center: f32,
    height: f32,
    width: f32,
) {
    b.add_box(x_start - length * 0.5, y_center, z_center, length, height, width, SurfaceMaterial::HullDark, EdgeKind::Accent);
    b.add_box(x_start - length * 0.85, y_center, z_center, length * 0.35, height * 0.65, width * 0.92, SurfaceMaterial::Steel, EdgeKind::Structural);
}

/// Circular petalled afterburner nozzle for jet fighters.
pub fn add_afterburner_nozzle(
    b: &mut SurfaceMeshBuilder,
    x_start: f32,
    length: f32,
    y_center: f32,
    z_center: f32,
    r0: f32,
    r1: f32,
) {
    let st = [
        FuselageStation::round(x_start, y_center, r0).with_ring(EdgeKind::Structural),
        FuselageStation::round(x_start - length * 0.6, y_center, (r0 + r1) * 0.5),
        FuselageStation::round(x_start - length, y_center, r1).with_ring(EdgeKind::Accent),
    ];
    add_superelliptic_fuselage(b, &st, 12, z_center, SurfaceMaterial::HullDark, EdgeKind::Accent);
}

/// Fuselage-side landing-gear sponson fairing pod (C-17, C-130, A400M, ATR-72).
#[allow(clippy::too_many_arguments)]
pub fn add_gear_sponson(
    b: &mut SurfaceMeshBuilder,
    x_center: f32,
    y_center: f32,
    z_offset: f32,
    length: f32,
    ry: f32,
    rz: f32,
    mat: SurfaceMaterial,
) {
    let hl = length * 0.5;
    let st = [
        FuselageStation::oval(x_center + hl, y_center, 0.02, 0.02, 0.02, 2.5),
        FuselageStation::oval(x_center + hl * 0.62, y_center, ry, ry, rz, 2.9),
        FuselageStation::oval(x_center - hl * 0.62, y_center, ry, ry, rz, 2.9),
        FuselageStation::oval(x_center - hl, y_center, 0.02, 0.02, 0.02, 2.5),
    ];
    add_superelliptic_fuselage(b, &st, 10, z_offset, mat, EdgeKind::Structural);
}

/// Fixed dorsal MESA phased-array radar plank (E-7 Wedgetail / E-737).
pub fn add_dorsal_mesa_array(
    b: &mut SurfaceMeshBuilder,
    x_center: f32,
    y_fuselage_top: f32,
    length: f32,
    plank_h: f32,
    plank_w: f32,
    hat_w: f32,
) {
    let support_y = y_fuselage_top + plank_h * 0.55;
    // Twin vertical streamlined support pylons
    for sx in [-length * 0.24, length * 0.22] {
        b.add_box(x_center + sx, y_fuselage_top + plank_h * 0.12, 0.0, length * 0.12, plank_h * 0.72, plank_w * 0.55, SurfaceMaterial::Composite, EdgeKind::Structural);
    }
    // Main fixed fore-aft MESA radar plank ("top-hat" array)
    b.add_box(x_center, support_y + plank_h * 0.42, 0.0, length, plank_h * 0.68, plank_w, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
    // Lateral overhanging "top-hat" fairing cap
    b.add_box(x_center - length * 0.02, support_y + plank_h * 0.84, 0.0, length * 0.86, plank_h * 0.24, hat_w, SurfaceMaterial::Steel, EdgeKind::Accent);
    // Side radar panel divider lines
    for s in [-1.0_f32, 1.0] {
        b.seg(
            [x_center - length * 0.44, support_y + plank_h * 0.42, s * (plank_w * 0.52)],
            [x_center + length * 0.44, support_y + plank_h * 0.42, s * (plank_w * 0.52)],
            EdgeKind::Accent,
        );
    }
}

/// Animated rotating dorsal AWACS rotodome radome & twin swept support struts (E-3 Sentry).
pub fn add_dorsal_rotodome(
    b: &mut SurfaceMeshBuilder,
    x_center: f32,
    y_fuselage_top: f32,
    dome_y: f32,
    radius: f32,
    thickness: f32,
) -> usize {
    // Fixed twin swept support struts from aft fuselage up to dome bearing
    for s in [-1.0_f32, 1.0] {
        let z0 = s * (radius * 0.26);
        let z1 = s * (radius * 0.34);
        b.seg([x_center + radius * 0.32, y_fuselage_top, z0], [x_center, dome_y - thickness * 0.5, z1], EdgeKind::Silhouette);
        b.seg([x_center - radius * 0.38, y_fuselage_top, z0], [x_center, dome_y - thickness * 0.5, z1], EdgeKind::Structural);
    }
    let vert_start = b.vert_count();
    // Rotating elliptical saucer radome
    b.add_cylinder_frustum(
        x_center,
        0.0,
        dome_y - thickness * 0.5,
        dome_y + thickness * 0.5,
        radius,
        radius * 0.98,
        20,
        SurfaceMaterial::WhiteDome,
        EdgeKind::Accent,
        5,
        true,
        true,
    );
    b.add_dome(x_center, dome_y + thickness * 0.5, 0.0, radius * 0.98, thickness * 0.42, 20, 2, SurfaceMaterial::WhiteDome, EdgeKind::Detail);
    // Bold transverse radar antenna stripe makes rotation unmistakable!
    b.add_box(x_center, dome_y + thickness * 0.62, 0.0, radius * 1.92, thickness * 0.14, radius * 0.14, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
    vert_start
}

/// Stealth flying-wing loft builder with W-sawtooth trailing edge (B-2 Spirit / B-21 Raider).
pub fn add_stealth_flying_wing(
    b: &mut SurfaceMeshBuilder,
    span_m: f32,
    nose_x: f32,
    beaver_x: f32,
    center_height: f32,
) {
    let half = span_m * 0.5;
    // (z_frac, x_le, x_te, thickness)
    let stations_right: [(f32, f32, f32, f32); 6] = [
        (0.00, nose_x, beaver_x, center_height),
        (0.18, nose_x - half * 0.18 * 0.78, beaver_x + 3.8, center_height * 0.76),
        (0.36, nose_x - half * 0.36 * 0.78, beaver_x, center_height * 0.52),
        (0.55, nose_x - half * 0.55 * 0.78, beaver_x + 3.8, center_height * 0.36),
        (0.75, nose_x - half * 0.75 * 0.78, beaver_x, center_height * 0.24),
        (1.00, nose_x - half * 0.78, beaver_x + 0.1, 0.34),
    ];
    for side in [-1.0_f32, 1.0_f32] {
        let mut st = Vec::with_capacity(stations_right.len());
        for &(zf, x_le, x_te, th) in &stations_right {
            let chord = (x_le - x_te).max(1.8);
            st.push(AirfoilStation::wing(x_le, 0.0, side * zf * half, chord, th / chord, 0.01));
        }
        add_airfoil_loft(b, &st, SurfaceMaterial::HullDark, EdgeKind::Silhouette, true);

        // Twin dorsal S-duct sawtooth engine intakes & buried stealth exhaust troughs
        let intake_z = side * 3.8;
        b.add_box(2.2, center_height * 0.32, intake_z, 8.6, 1.05, 3.3, SurfaceMaterial::HullDark, EdgeKind::Structural);
        b.add_box(5.9, center_height * 0.36, intake_z, 1.1, 0.72, 2.7, SurfaceMaterial::Steel, EdgeKind::Accent);
        b.add_box(-4.8, center_height * 0.26, intake_z, 2.4, 0.45, 2.8, SurfaceMaterial::HullDark, EdgeKind::Accent);
    }
    // Faceted 4-pane stealth cockpit canopy integrated onto upper center hump
    let cp_st = [
        FuselageStation::chined(nose_x - 1.8, center_height * 0.32, 0.85, 0.35, 1.5, 0.28),
        FuselageStation::chined(nose_x - 4.4, center_height * 0.46, 1.02, 0.35, 2.1, 0.25),
        FuselageStation::chined(nose_x - 7.8, center_height * 0.44, 0.82, 0.35, 2.2, 0.2),
    ];
    add_superelliptic_fuselage(b, &cp_st, 12, 0.0, SurfaceMaterial::HullDark, EdgeKind::Structural);
    add_fitted_cockpit_windshield(b, &cp_st, nose_x - 2.3, nose_x - 4.2, 52.0, 4, SurfaceMaterial::Glazing);
}
