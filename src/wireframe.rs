//! Procedural 3D CAD Wireframe Engine & Real-World Dimensioned Model Library for TERRA-MCTL.
//! Renders crisp orthographic engineering blueprints directly via `egui::Painter` with:
//! - Silhouette emphasis, visible structural edges, and depth-faded obscured/back edges
//! - Theme-adaptive phosphor under-glow across all 6 TERRA-MCTL styles
//! - Interactive drag-to-orbit, double-click reset, [ISO]/[PLAN]/[SIDE] camera presets, and gentle 4°/s turntable
//! - Corner XYZ orientation triad and mathematically accurate physical scale bar (in meters)
//! - 28+ real-world dimensioned models (aircraft, nuclear reactors, mega power, ships, datacenters, AWOS, space)

use std::f32::consts::TAU;

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Pos2, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use glam::Vec3;

use crate::config::StyleTheme;
use crate::feeds::global_intel::{PowerPlant, PowerPlantKind};
use crate::feeds::ships::ShipCategory;
use crate::hud::HudPalette;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// Primary outer silhouette / heavy contour edge
    Silhouette,
    /// Structural frame / rib / bulkhead edge
    Structural,
    /// Secondary fine detail (windows, louvers, panels, truss bracing)
    Detail,
    /// Active / highlighted engineering cue (rotors, radar faces, solar receiver, reactor core ring)
    Accent,
}

#[derive(Debug, Clone, Copy)]
pub struct WireEdge {
    pub a: usize,
    pub b: usize,
    pub kind: EdgeKind,
    /// Optional outward surface normal used for front/back hidden-line dimming
    pub normal: Option<[f32; 3]>,
}

#[derive(Debug, Clone)]
pub struct WireframeModel {
    pub designation: String,
    pub subtitle: String,
    pub dimensioned: bool,
    /// Real-world characteristic span/length corresponding to normalized model span (meters)
    pub scale_meters: f32,
    pub verts: Vec<[f32; 3]>,
    pub edges: Vec<WireEdge>,
    /// Optional animated spin group indices (e.g. helicopter rotors, wind turbine blades, anemometer cups)
    pub spin_axis: Option<(Vec3, Vec3)>, // (pivot, axis)
    pub spin_vert_start: usize,
    pub spin_speed_rad: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireframeKind {
    // Aircraft (15 real-world models)
    Boeing737,
    AirbusA320,
    Boeing747,
    Boeing777,
    Boeing787,
    AirbusA350,
    AirbusA380,
    TurbopropRegional,
    FighterF35,
    FighterF16,
    FighterTyphoon,
    MilitaryTransportC17,
    MilitaryTransportC130,
    HeliUtility,
    HeliChinook,
    // Nuclear Reactors (5 distinct architectures)
    NuclearPwr,
    NuclearBwr,
    NuclearCandu,
    NuclearVver,
    NuclearFloatingBarge,
    // Mega Power (4)
    HydroDam,
    OffshoreWindTurbine,
    SolarPowerTower,
    LngTerminal,
    // Ships (5)
    ShipContainer,
    ShipOilTanker,
    ShipLngMoss,
    ShipNavalFrigate,
    ShipFishingTrawler,
    // Infrastructure, Weather, Finance & Space (6)
    DatacenterCampus,
    WeatherStationAwos,
    SpaceIss,
    SpaceSatellite,
    AsteroidNeo(u8),
    RadiationSensor,
    FinancialHub,
}

/// Interactive per-viewport orbit state persisted in egui temporary memory.
#[derive(Debug, Clone, Copy)]
pub struct WireframeViewState {
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    pub auto_spin: bool,
}

impl Default for WireframeViewState {
    fn default() -> Self {
        Self {
            azimuth_deg: 32.0,
            elevation_deg: 18.0,
            auto_spin: true,
        }
    }
}

/// Matches an ICAO aircraft type code + role/military flag to the most accurate real-world wireframe.
pub fn classify_aircraft_wireframe(
    aircraft_type: &str,
    emitter_category: &str,
    is_military: bool,
) -> WireframeKind {
    let t = aircraft_type.trim().to_ascii_uppercase();
    if t.starts_with("B73") || t == "B38M" || t == "B39M" || t == "B37M" || t == "P8" {
        return WireframeKind::Boeing737;
    }
    if t.starts_with("A31") || t.starts_with("A32") || t.starts_with("A20N") || t.starts_with("A21N") || t.starts_with("A19N") {
        return WireframeKind::AirbusA320;
    }
    if t.starts_with("B74") {
        return WireframeKind::Boeing747;
    }
    if t.starts_with("B77") {
        return WireframeKind::Boeing777;
    }
    if t.starts_with("B78") {
        return WireframeKind::Boeing787;
    }
    if t.starts_with("A35") {
        return WireframeKind::AirbusA350;
    }
    if t.starts_with("A38") {
        return WireframeKind::AirbusA380;
    }
    if t.starts_with("AT7") || t.starts_with("AT4") || t.starts_with("DH8") || t.starts_with("DHC") || t.starts_with("SF34") || t.starts_with("BE20") {
        return WireframeKind::TurbopropRegional;
    }
    if t.starts_with("H47") || t.starts_with("CH47") {
        return WireframeKind::HeliChinook;
    }
    if t.starts_with("H60") || t.starts_with("S70") || t.starts_with("EC35") || t.starts_with("EC45") || t.starts_with("H145") || t.starts_with("A139") || t.starts_with("AS32") || t.starts_with("NH90") || t.starts_with("R44") || t.starts_with("B06") || emitter_category.eq_ignore_ascii_case("A7") {
        return WireframeKind::HeliUtility;
    }
    if t.starts_with("F35") || t.starts_with("F22") {
        return WireframeKind::FighterF35;
    }
    if t.starts_with("EUFI") || t.starts_with("RFAL") || t.starts_with("SB39") || t.starts_with("GRIP") {
        return WireframeKind::FighterTyphoon;
    }
    if t.starts_with("F16") || t.starts_with("F15") || t.starts_with("F18") || t.starts_with("FA18") || t.starts_with("HAWK") || t.starts_with("T38") {
        return WireframeKind::FighterF16;
    }
    if t.starts_with("C17") || t.starts_with("A400") || t.starts_with("K35") || t.starts_with("KC") || t.starts_with("A330") || t.starts_with("IL76") {
        return WireframeKind::MilitaryTransportC17;
    }
    if t.starts_with("C130") || t.starts_with("C30J") || t.starts_with("P3") || t.starts_with("CN35") {
        return WireframeKind::MilitaryTransportC130;
    }
    if is_military {
        if emitter_category.eq_ignore_ascii_case("A5") || emitter_category.eq_ignore_ascii_case("A4") {
            WireframeKind::MilitaryTransportC17
        } else {
            WireframeKind::FighterF35
        }
    } else if emitter_category.eq_ignore_ascii_case("A5") {
        WireframeKind::Boeing777
    } else if emitter_category.eq_ignore_ascii_case("A1") {
        WireframeKind::TurbopropRegional
    } else {
        WireframeKind::Boeing737
    }
}

/// Matches a nuclear reactor or mega power station to its real-world architectural wireframe!
pub fn classify_power_plant_wireframe(plant: &PowerPlant) -> WireframeKind {
    match plant.kind {
        PowerPlantKind::Nuclear => {
            let n = plant.name.to_ascii_lowercase();
            let c = plant.country.to_ascii_lowercase();
            if n.contains("lomonosov") || n.contains("floating") {
                WireframeKind::NuclearFloatingBarge
            } else if n.contains("bruce") || n.contains("darlington") || n.contains("pickering") || n.contains("cernavoda") || n.contains("point lepreau") || c == "canada" {
                WireframeKind::NuclearCandu
            } else if n.contains("kashiwazaki") || n.contains("fukushima") || n.contains("hamaoka") || n.contains("forsmark") || n.contains("oskarshamn") || n.contains("leibstadt") || n.contains("peach bottom") || n.contains("browms") || n.contains("browns ferry") || n.contains("laguna verde") || n.contains("cofrentes") {
                WireframeKind::NuclearBwr
            } else if n.contains("zaporizhzhia") || n.contains("novovoronezh") || n.contains("leningrad") || n.contains("kursk") || n.contains("kalinin") || n.contains("balakovo") || n.contains("rostov") || n.contains("kola") || n.contains("akkuyu") || n.contains("el dabaa") || n.contains("paks") || n.contains("temelin") || n.contains("dukovany") || n.contains("mochovce") || n.contains("kozloduy") || n.contains("rivne") || n.contains("kudankulam") || n.contains("tianwan") || n.contains("bushehr") || n.contains("rooppur") {
                WireframeKind::NuclearVver
            } else {
                WireframeKind::NuclearPwr
            }
        }
        PowerPlantKind::Hydro => WireframeKind::HydroDam,
        PowerPlantKind::Wind => WireframeKind::OffshoreWindTurbine,
        PowerPlantKind::Solar => WireframeKind::SolarPowerTower,
        PowerPlantKind::LngOilGas => WireframeKind::LngTerminal,
    }
}

pub fn classify_ship_wireframe(category: ShipCategory, ship_type_name: &str, name: &str) -> WireframeKind {
    let s = format!("{} {}", ship_type_name, name).to_ascii_lowercase();
    if category == ShipCategory::Military || s.contains("navy") || s.contains("warship") || s.contains("frigate") || s.contains("destroyer") || s.contains("patrol") {
        WireframeKind::ShipNavalFrigate
    } else if category == ShipCategory::Fishing || s.contains("trawl") || s.contains("fish") {
        WireframeKind::ShipFishingTrawler
    } else if s.contains("lng") || s.contains("gas") || s.contains("methane") {
        WireframeKind::ShipLngMoss
    } else if s.contains("tanker") || s.contains("oil") || s.contains("chemical") {
        WireframeKind::ShipOilTanker
    } else {
        WireframeKind::ShipContainer
    }
}

// ============================================================================
// GEOMETRY PRIMITIVE BUILDER
// ============================================================================

struct MeshBuilder {
    verts: Vec<[f32; 3]>,
    edges: Vec<WireEdge>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            verts: Vec::with_capacity(256),
            edges: Vec::with_capacity(384),
        }
    }

    fn v(&mut self, x: f32, y: f32, z: f32) -> usize {
        let idx = self.verts.len();
        self.verts.push([x, y, z]);
        idx
    }

    fn edge(&mut self, a: usize, b: usize, kind: EdgeKind, normal: Option<[f32; 3]>) {
        if a != b {
            self.edges.push(WireEdge { a, b, kind, normal });
        }
    }

    fn seg(&mut self, p0: [f32; 3], p1: [f32; 3], kind: EdgeKind) {
        let a = self.v(p0[0], p0[1], p0[2]);
        let b = self.v(p1[0], p1[1], p1[2]);
        self.edge(a, b, kind, None);
    }

    /// Adds a closed polyline loop and optional shared outward normal.
    fn loop_pts(&mut self, pts: &[[f32; 3]], kind: EdgeKind, normal: Option<[f32; 3]>) -> Vec<usize> {
        let ids: Vec<usize> = pts.iter().map(|p| self.v(p[0], p[1], p[2])).collect();
        let n = ids.len();
        for i in 0..n {
            self.edge(ids[i], ids[(i + 1) % n], kind, normal);
        }
        ids
    }

    /// Adds an axis-aligned box centered at `(cx, cy, cz)` with dimensions `(lx, ly, lz)`.
    fn add_box(&mut self, cx: f32, cy: f32, cz: f32, lx: f32, ly: f32, lz: f32, kind: EdgeKind) {
        let hx = lx * 0.5;
        let hy = ly * 0.5;
        let hz = lz * 0.5;
        let bot = [
            self.v(cx - hx, cy - hy, cz - hz),
            self.v(cx + hx, cy - hy, cz - hz),
            self.v(cx + hx, cy - hy, cz + hz),
            self.v(cx - hx, cy - hy, cz + hz),
        ];
        let top = [
            self.v(cx - hx, cy + hy, cz - hz),
            self.v(cx + hx, cy + hy, cz - hz),
            self.v(cx + hx, cy + hy, cz + hz),
            self.v(cx - hx, cy + hy, cz + hz),
        ];
        let norms = [[0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]];
        for i in 0..4 {
            let j = (i + 1) % 4;
            self.edge(bot[i], bot[j], kind, Some([norms[i][0], -0.4, norms[i][2]]));
            self.edge(top[i], top[j], kind, Some([norms[i][0], 0.4, norms[i][2]]));
            self.edge(bot[i], top[i], kind, Some(norms[i]));
        }
    }

    /// Adds a vertical cylinder / tapered frustum along +Y from `y0` to `y1`.
    fn add_vertical_frustum(
        &mut self,
        cx: f32,
        cz: f32,
        y0: f32,
        y1: f32,
        r0: f32,
        r1: f32,
        segs: usize,
        kind: EdgeKind,
        rib_step: usize,
    ) {
        let mut b = Vec::with_capacity(segs);
        let mut t = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = (i as f32 / segs as f32) * TAU;
            let (ca, sa) = (a.cos(), a.sin());
            b.push(self.v(cx + r0 * ca, y0, cz + r0 * sa));
            t.push(self.v(cx + r1 * ca, y1, cz + r1 * sa));
        }
        for i in 0..segs {
            let j = (i + 1) % segs;
            let a = ((i as f32 + 0.5) / segs as f32) * TAU;
            let n = [a.cos(), 0.0, a.sin()];
            self.edge(b[i], b[j], kind, Some([n[0], -0.3, n[2]]));
            self.edge(t[i], t[j], kind, Some([n[0], 0.3, n[2]]));
            if i % rib_step.max(1) == 0 {
                let a0 = (i as f32 / segs as f32) * TAU;
                self.edge(b[i], t[i], EdgeKind::Structural, Some([a0.cos(), 0.0, a0.sin()]));
            }
        }
    }

    /// Adds a hemispherical/ellipsoidal dome atop `(cx, y_base, cz)` with radius `r` and height `h`.
    fn add_dome(&mut self, cx: f32, y_base: f32, cz: f32, r: f32, h: f32, segs: usize, rings: usize) {
        let mut prev_ring: Vec<usize> = (0..segs)
            .map(|i| {
                let a = (i as f32 / segs as f32) * TAU;
                self.v(cx + r * a.cos(), y_base, cz + r * a.sin())
            })
            .collect();
        for ring in 1..rings {
            let phi = (ring as f32 / rings as f32) * (TAU * 0.25);
            let rr = r * phi.cos();
            let yy = y_base + h * phi.sin();
            let cur_ring: Vec<usize> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    self.v(cx + rr * a.cos(), yy, cz + rr * a.sin())
                })
                .collect();
            for i in 0..segs {
                let j = (i + 1) % segs;
                let a = (i as f32 / segs as f32) * TAU;
                let n = [a.cos() * phi.cos(), phi.sin(), a.sin() * phi.cos()];
                self.edge(cur_ring[i], cur_ring[j], EdgeKind::Structural, Some(n));
                if i % 2 == 0 {
                    self.edge(prev_ring[i], cur_ring[i], EdgeKind::Silhouette, Some(n));
                }
            }
            prev_ring = cur_ring;
        }
        let apex = self.v(cx, y_base + h, cz);
        for (i, &vi) in prev_ring.iter().enumerate() {
            if i % 2 == 0 {
                let a = (i as f32 / segs as f32) * TAU;
                self.edge(vi, apex, EdgeKind::Silhouette, Some([a.cos() * 0.3, 0.95, a.sin() * 0.3]));
            }
        }
    }

    /// Exact hyperboloid natural-draft nuclear cooling tower: `r(y) = a * sqrt(1 + ((y - y_throat)/b)^2)`.
    fn add_hyperboloid_tower(
        &mut self,
        cx: f32,
        cz: f32,
        y0: f32,
        height: f32,
        r_base: f32,
        segs: usize,
    ) {
        let throat_y = y0 + height * 0.74;
        let r_throat = r_base * 0.64;
        let b = (height * 0.74) / ((r_base / r_throat).powi(2) - 1.0).sqrt().max(0.2);
        let levels = 6usize;
        let skirt_y = y0 + height * 0.09;

        let mut rings: Vec<Vec<usize>> = Vec::with_capacity(levels + 1);
        for lv in 0..=levels {
            let t = lv as f32 / levels as f32;
            let y = skirt_y + t * (height - height * 0.09);
            let dy = (y - throat_y) / b;
            let r = r_throat * (1.0 + dy * dy).sqrt();
            let ring: Vec<usize> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    self.v(cx + r * a.cos(), y, cz + r * a.sin())
                })
                .collect();
            let ek = if lv == 0 || lv == levels {
                EdgeKind::Silhouette
            } else if lv == 4 {
                EdgeKind::Accent // subtle throat ring
            } else {
                EdgeKind::Detail
            };
            for i in 0..segs {
                let j = (i + 1) % segs;
                let a = ((i as f32 + 0.5) / segs as f32) * TAU;
                self.edge(ring[i], ring[j], ek, Some([a.cos(), 0.0, a.sin()]));
            }
            rings.push(ring);
        }

        // Meridional ribs along the hyperboloid shell
        for lv in 0..levels {
            for i in (0..segs).step_by(2) {
                let a = (i as f32 / segs as f32) * TAU;
                self.edge(
                    rings[lv][i],
                    rings[lv + 1][i],
                    EdgeKind::Silhouette,
                    Some([a.cos(), 0.0, a.sin()]),
                );
            }
        }

        // Iconic open air-intake diagonal V-columns around base skirt
        let base_ring: Vec<usize> = (0..segs)
            .map(|i| {
                let a = (i as f32 / segs as f32) * TAU;
                self.v(cx + r_base * 1.03 * a.cos(), y0, cz + r_base * 1.03 * a.sin())
            })
            .collect();
        for i in 0..segs {
            let j = (i + 1) % segs;
            let a = (i as f32 / segs as f32) * TAU;
            self.edge(base_ring[i], rings[0][i], EdgeKind::Detail, Some([a.cos(), 0.0, a.sin()]));
            self.edge(base_ring[i], rings[0][j], EdgeKind::Detail, Some([a.cos(), 0.0, a.sin()]));
        }
    }

    /// Horizontal revolved fuselage/nacelle along X from slices `(x, y_center, ry, rz)`.
    fn add_x_tube(
        &mut self,
        stations: &[(f32, f32, f32, f32)],
        z_offset: f32,
        segs: usize,
        kind: EdgeKind,
    ) {
        let mut rings: Vec<Vec<usize>> = Vec::with_capacity(stations.len());
        for &(x, yc, ry, rz) in stations {
            if ry <= 0.001 && rz <= 0.001 {
                let pt = self.v(x, yc, z_offset);
                rings.push(vec![pt; segs]);
            } else {
                let ring: Vec<usize> = (0..segs)
                    .map(|i| {
                        let a = (i as f32 / segs as f32) * TAU;
                        self.v(x, yc + ry * a.sin(), z_offset + rz * a.cos())
                    })
                    .collect();
                for i in 0..segs {
                    let j = (i + 1) % segs;
                    let a = ((i as f32 + 0.5) / segs as f32) * TAU;
                    self.edge(ring[i], ring[j], EdgeKind::Detail, Some([0.0, a.sin(), a.cos()]));
                }
                rings.push(ring);
            }
        }
        for s in 0..rings.len().saturating_sub(1) {
            for i in 0..segs {
                let a = (i as f32 / segs as f32) * TAU;
                let ek = if i == 0 || i == segs / 2 || i == segs / 4 || i == (3 * segs) / 4 {
                    kind
                } else {
                    EdgeKind::Detail
                };
                self.edge(rings[s][i], rings[s + 1][i], ek, Some([0.0, a.sin(), a.cos()]));
            }
        }
    }

    /// Symmetrical swept wing pair (port & starboard) + optional winglet/fence/raked tip.
    fn add_swept_wings(
        &mut self,
        x_root_le: f32,
        x_root_te: f32,
        y_root: f32,
        half_span: f32,
        x_tip_le: f32,
        x_tip_te: f32,
        y_tip: f32,
        winglet_h: f32,
    ) {
        for side in [-1.0_f32, 1.0_f32] {
            let z0 = side * 0.05;
            let zt = side * half_span;
            let r_le = self.v(x_root_le, y_root, z0);
            let r_te = self.v(x_root_te, y_root, z0);
            let t_le = self.v(x_tip_le, y_tip, zt);
            let t_te = self.v(x_tip_te, y_tip, zt);
            self.edge(r_le, t_le, EdgeKind::Silhouette, Some([0.0, 1.0, 0.0]));
            self.edge(r_te, t_te, EdgeKind::Silhouette, Some([0.0, 1.0, 0.0]));
            self.edge(t_le, t_te, EdgeKind::Silhouette, Some([0.0, 0.4, side]));
            // Mid-span structural spar & flap hinge line
            let m_le = self.v((x_root_le + x_tip_le) * 0.5, (y_root + y_tip) * 0.5, (z0 + zt) * 0.5);
            let m_te = self.v((x_root_te + x_tip_te) * 0.5, (y_root + y_tip) * 0.5, (z0 + zt) * 0.5);
            self.edge(m_le, m_te, EdgeKind::Detail, Some([0.0, 1.0, 0.0]));

            if winglet_h > 0.005 {
                let wl_le = self.v(x_tip_le - winglet_h * 0.35, y_tip + winglet_h, zt * 1.02);
                let wl_te = self.v(x_tip_te - winglet_h * 0.15, y_tip + winglet_h * 0.92, zt * 1.02);
                self.edge(t_le, wl_le, EdgeKind::Silhouette, Some([0.0, 0.3, side]));
                self.edge(t_te, wl_te, EdgeKind::Silhouette, Some([0.0, 0.3, side]));
                self.edge(wl_le, wl_te, EdgeKind::Silhouette, Some([0.0, 0.8, side]));
            }
        }
    }

    /// Standard vertical fin + horizontal tailplane (supports T-tail or low tail + optional 737 dorsal fillet).
    fn add_tail(
        &mut self,
        x_fin_le: f32,
        x_fin_te: f32,
        y_base: f32,
        fin_h: f32,
        fin_tip_sweep: f32,
        tail_half_span: f32,
        t_tail: bool,
        dorsal_fillet: bool,
    ) {
        let b_le = self.v(x_fin_le, y_base, 0.0);
        let b_te = self.v(x_fin_te, y_base, 0.0);
        let t_le = self.v(x_fin_le - fin_tip_sweep, y_base + fin_h, 0.0);
        let t_te = self.v(x_fin_te - fin_tip_sweep * 0.35, y_base + fin_h, 0.0);
        if dorsal_fillet {
            let df = self.v(x_fin_le + 0.08, y_base, 0.0);
            let kink = self.v(x_fin_le - fin_tip_sweep * 0.22, y_base + fin_h * 0.25, 0.0);
            self.edge(df, kink, EdgeKind::Silhouette, None);
            self.edge(kink, t_le, EdgeKind::Silhouette, None);
        } else {
            self.edge(b_le, t_le, EdgeKind::Silhouette, None);
        }
        self.edge(b_te, t_te, EdgeKind::Silhouette, None);
        self.edge(t_le, t_te, EdgeKind::Silhouette, None);
        // Rudder hinge line
        let r_b = self.v(x_fin_te + (x_fin_le - x_fin_te) * 0.28, y_base, 0.0);
        let r_t = self.v(x_fin_te - fin_tip_sweep * 0.35 + ((x_fin_le - fin_tip_sweep) - (x_fin_te - fin_tip_sweep * 0.35)) * 0.28, y_base + fin_h, 0.0);
        self.edge(r_b, r_t, EdgeKind::Detail, None);

        let y_hs = if t_tail { y_base + fin_h * 0.96 } else { y_base + 0.01 };
        let x_hs_le = if t_tail { x_fin_le - fin_tip_sweep * 0.9 } else { x_fin_le - 0.02 };
        let x_hs_te = if t_tail { x_fin_te - fin_tip_sweep * 0.32 } else { x_fin_te };
        for side in [-1.0_f32, 1.0_f32] {
            let h0 = self.v(x_hs_le, y_hs, 0.0);
            let h1 = self.v(x_hs_te, y_hs, 0.0);
            let h2 = self.v(x_hs_le - tail_half_span * 0.42, y_hs + 0.015, side * tail_half_span);
            let h3 = self.v(x_hs_te - tail_half_span * 0.12, y_hs + 0.015, side * tail_half_span);
            self.edge(h0, h2, EdgeKind::Silhouette, Some([0.0, 1.0, 0.0]));
            self.edge(h1, h3, EdgeKind::Silhouette, Some([0.0, 1.0, 0.0]));
            self.edge(h2, h3, EdgeKind::Silhouette, Some([0.0, 0.5, side]));
        }
    }

    fn add_nacelle(&mut self, x_front: f32, x_back: f32, yc: f32, zc: f32, r: f32) {
        self.add_x_tube(
            &[
                (x_front, yc, r * 0.92, r * 0.92),
                ((x_front + x_back) * 0.5, yc, r, r),
                (x_back, yc, r * 0.72, r * 0.72),
            ],
            zc,
            6,
            EdgeKind::Structural,
        );
    }

    fn add_sphere(&mut self, cx: f32, cy: f32, cz: f32, r: f32, segs: usize, kind: EdgeKind) {
        for ring_i in [-0.55_f32, 0.0, 0.55] {
            let y = cy + r * ring_i;
            let rr = r * (1.0 - ring_i * ring_i).sqrt();
            let pts: Vec<[f32; 3]> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    [cx + rr * a.cos(), y, cz + rr * a.sin()]
                })
                .collect();
            self.loop_pts(&pts, if ring_i == 0.0 { kind } else { EdgeKind::Detail }, None);
        }
        // Two orthogonal meridian circles
        for m in 0..2 {
            let pts: Vec<[f32; 3]> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    if m == 0 {
                        [cx + r * a.cos(), cy + r * a.sin(), cz]
                    } else {
                        [cx, cy + r * a.sin(), cz + r * a.cos()]
                    }
                })
                .collect();
            self.loop_pts(&pts, kind, None);
        }
    }

    fn add_prop_disc(&mut self, x: f32, yc: f32, zc: f32, r: f32) {
        let pts: Vec<[f32; 3]> = (0..8)
            .map(|i| {
                let a = (i as f32 / 8.0) * TAU;
                [x, yc + r * a.sin(), zc + r * a.cos()]
            })
            .collect();
        self.loop_pts(&pts, EdgeKind::Accent, None);
        self.seg([x, yc - r, zc], [x, yc + r, zc], EdgeKind::Accent);
        self.seg([x, yc, zc - r], [x, yc, zc + r], EdgeKind::Accent);
    }
}

// ============================================================================
// REAL-WORLD DIMENSIONED MODEL GENERATORS
// ============================================================================

pub fn build_wireframe(kind: WireframeKind) -> WireframeModel {
    let mut b = MeshBuilder::new();
    let mut spin_axis: Option<(Vec3, Vec3)> = None;
    let mut spin_vert_start = usize::MAX;
    let mut spin_speed_rad = 0.0_f32;

    let (designation, subtitle, dimensioned, scale_meters) = match kind {
        // ---- 1. AIRCRAFT ----
        WireframeKind::Boeing737 => {
            // 39.5m L x 35.8m Span x 12.5m H (normalized half-length = 0.50 -> 1.00 = 39.5m)
            b.add_x_tube(
                &[
                    (0.50, -0.01, 0.0, 0.0),
                    (0.41, 0.00, 0.042, 0.042),
                    (0.32, 0.00, 0.048, 0.048),
                    (-0.24, 0.00, 0.048, 0.048),
                    (-0.46, 0.02, 0.014, 0.014),
                    (-0.50, 0.025, 0.0, 0.0),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            b.add_swept_wings(0.11, -0.07, -0.025, 0.455, -0.10, -0.18, 0.022, 0.055);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.13, 0.01, -0.048, s * 0.145, 0.024);
            }
            b.add_tail(-0.27, -0.46, 0.032, 0.22, 0.13, 0.16, false, true);
            ("B737-800", "NARROWBODY TWINJET · 39.5×35.8m", true, 39.5)
        }
        WireframeKind::AirbusA320 => {
            b.add_x_tube(
                &[
                    (0.50, -0.005, 0.0, 0.0),
                    (0.43, 0.00, 0.048, 0.048),
                    (0.35, 0.00, 0.053, 0.053),
                    (-0.26, 0.00, 0.053, 0.053),
                    (-0.47, 0.02, 0.015, 0.015),
                    (-0.50, 0.025, 0.0, 0.0),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            b.add_swept_wings(0.12, -0.06, -0.026, 0.475, -0.10, -0.17, 0.020, 0.062);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.14, 0.01, -0.055, s * 0.16, 0.030);
            }
            b.add_tail(-0.28, -0.47, 0.035, 0.21, 0.12, 0.165, false, false);
            ("A320neo", "NARROWBODY TWINJET · 37.6×35.8m", true, 37.6)
        }
        WireframeKind::Boeing747 => {
            // Iconic upper-deck hump from x=0.44 down to x=0.04 + 4 engines + 37.5° sweep!
            b.add_x_tube(
                &[
                    (0.50, -0.01, 0.0, 0.0),
                    (0.43, 0.025, 0.062, 0.046),
                    (0.28, 0.032, 0.072, 0.048),
                    (0.14, 0.030, 0.070, 0.048),
                    (0.03, 0.005, 0.050, 0.047),
                    (-0.28, 0.005, 0.048, 0.046),
                    (-0.50, 0.025, 0.0, 0.0),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            b.add_swept_wings(0.18, -0.08, -0.022, 0.455, -0.16, -0.24, 0.024, 0.045);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.13, 0.03, -0.044, s * 0.155, 0.020);
                b.add_nacelle(0.00, -0.09, -0.032, s * 0.285, 0.020);
            }
            b.add_tail(-0.29, -0.48, 0.03, 0.215, 0.14, 0.165, false, false);
            ("B747-400", "QUAD-ENGINE JUMBO · 70.7×64.4m", true, 70.7)
        }
        WireframeKind::Boeing777 => {
            b.add_x_tube(
                &[
                    (0.50, -0.008, 0.0, 0.0),
                    (0.42, 0.00, 0.042, 0.042),
                    (-0.30, 0.00, 0.042, 0.042),
                    (-0.46, 0.018, 0.018, 0.008), // flat blade tailcone!
                    (-0.50, 0.022, 0.006, 0.0),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            b.add_swept_wings(0.14, -0.07, -0.020, 0.440, -0.15, -0.21, 0.026, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.15, 0.03, -0.046, s * 0.148, 0.026);
            }
            b.add_tail(-0.31, -0.47, 0.026, 0.195, 0.125, 0.155, false, false);
            ("B777-300ER", "LONG-RANGE WIDEBODY · 73.9×64.8m", true, 73.9)
        }
        WireframeKind::Boeing787 => {
            b.add_x_tube(
                &[
                    (0.50, -0.012, 0.0, 0.0),
                    (0.40, 0.00, 0.044, 0.044),
                    (-0.28, 0.00, 0.046, 0.046),
                    (-0.50, 0.022, 0.0, 0.0),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            b.add_swept_wings(0.14, -0.06, -0.020, 0.480, -0.15, -0.21, 0.042, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.14, 0.02, -0.044, s * 0.155, 0.025);
            }
            b.add_tail(-0.30, -0.48, 0.028, 0.20, 0.13, 0.16, false, false);
            ("B787-9", "DREAMLINER WIDEBODY · 62.8×60.1m", true, 62.8)
        }
        WireframeKind::AirbusA350 => {
            b.add_x_tube(
                &[
                    (0.50, -0.01, 0.0, 0.0),
                    (0.41, 0.00, 0.044, 0.044),
                    (-0.28, 0.00, 0.045, 0.045),
                    (-0.50, 0.022, 0.0, 0.0),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            b.add_swept_wings(0.14, -0.06, -0.020, 0.485, -0.14, -0.20, 0.030, 0.055);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.14, 0.02, -0.044, s * 0.158, 0.026);
            }
            b.add_tail(-0.30, -0.48, 0.028, 0.195, 0.125, 0.16, false, false);
            ("A350-900", "XWB WIDEBODY TWIN · 66.8×64.8m", true, 66.8)
        }
        WireframeKind::AirbusA380 => {
            // Full-length double-deck oval fuselage (span 79.8m > length 72.7m!)
            b.add_x_tube(
                &[
                    (0.455, -0.005, 0.0, 0.0),
                    (0.39, 0.015, 0.058, 0.048),
                    (0.28, 0.020, 0.066, 0.052),
                    (-0.28, 0.020, 0.064, 0.052),
                    (-0.455, 0.028, 0.0, 0.0),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            b.add_swept_wings(0.16, -0.10, -0.022, 0.500, -0.15, -0.24, 0.026, 0.032);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.12, 0.02, -0.044, s * 0.16, 0.022);
                b.add_nacelle(-0.01, -0.10, -0.030, s * 0.29, 0.022);
            }
            b.add_tail(-0.26, -0.44, 0.045, 0.245, 0.135, 0.185, false, false);
            ("A380-800", "DOUBLE-DECK SUPERJUMBO · 72.7×79.8m", true, 79.8)
        }
        WireframeKind::TurbopropRegional => {
            b.add_x_tube(
                &[
                    (0.50, -0.015, 0.0, 0.0),
                    (0.40, 0.00, 0.045, 0.042),
                    (-0.26, 0.00, 0.045, 0.042),
                    (-0.50, 0.02, 0.0, 0.0),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            // High straight wing + T-tail + twin turboprops
            b.add_swept_wings(0.08, -0.04, 0.042, 0.495, 0.04, -0.03, 0.042, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.14, -0.03, 0.025, s * 0.155, 0.018);
                b.add_prop_disc(0.155, 0.025, s * 0.155, 0.068);
            }
            b.add_tail(-0.32, -0.47, 0.028, 0.20, 0.10, 0.15, true, false);
            ("ATR 72 / Q400", "HIGH-WING TURBOPROP · 27.2×27.1m", true, 27.2)
        }
        WireframeKind::FighterF35 => {
            // Faceted chined stealth nose + bubble canopy + DSI intakes + trapezoidal diamond wing + twin canted tails
            b.add_x_tube(
                &[
                    (0.50, 0.00, 0.0, 0.0),
                    (0.32, 0.01, 0.035, 0.055),
                    (0.14, 0.025, 0.052, 0.095),
                    (-0.22, 0.015, 0.048, 0.105),
                    (-0.46, 0.005, 0.036, 0.042),
                ],
                0.0,
                6,
                EdgeKind::Silhouette,
            );
            // Bubble canopy spine
            b.seg([0.30, 0.04, 0.0], [0.16, 0.095, 0.0], EdgeKind::Accent);
            b.seg([0.16, 0.095, 0.0], [0.02, 0.058, 0.0], EdgeKind::Accent);
            // Wide trapezoidal stealth wing
            b.add_swept_wings(0.08, -0.24, 0.005, 0.34, -0.14, -0.25, 0.005, 0.0);
            // Swept stabilators & twin outward-canted vertical tails!
            for s in [-1.0_f32, 1.0] {
                let b0 = b.v(-0.26, 0.035, s * 0.065);
                let b1 = b.v(-0.44, 0.030, s * 0.065);
                let t0 = b.v(-0.36, 0.21, s * 0.145);
                let t1 = b.v(-0.48, 0.20, s * 0.145);
                b.edge(b0, t0, EdgeKind::Silhouette, None);
                b.edge(b1, t1, EdgeKind::Silhouette, None);
                b.edge(t0, t1, EdgeKind::Silhouette, None);
                // Stabilator
                let s0 = b.v(-0.30, 0.005, s * 0.07);
                let s1 = b.v(-0.46, 0.005, s * 0.06);
                let s2 = b.v(-0.40, 0.005, s * 0.23);
                let s3 = b.v(-0.49, 0.005, s * 0.22);
                b.edge(s0, s2, EdgeKind::Silhouette, None);
                b.edge(s1, s3, EdgeKind::Silhouette, None);
                b.edge(s2, s3, EdgeKind::Silhouette, None);
            }
            ("F-35A LIGHTNING II", "5TH-GEN STEALTH FIGHTER · 15.7×10.7m", true, 15.7)
        }
        WireframeKind::FighterF16 => {
            b.add_x_tube(
                &[
                    (0.50, 0.00, 0.0, 0.0),
                    (0.30, 0.00, 0.032, 0.042),
                    (0.10, 0.00, 0.045, 0.062),
                    (-0.32, 0.00, 0.042, 0.055),
                    (-0.48, 0.00, 0.028, 0.028),
                ],
                0.0,
                6,
                EdgeKind::Silhouette,
            );
            // Iconic ventral chin intake scoop + high bubble canopy
            b.add_box(0.16, -0.045, 0.0, 0.16, 0.035, 0.055, EdgeKind::Structural);
            b.seg([0.28, 0.035, 0.0], [0.15, 0.095, 0.0], EdgeKind::Accent);
            b.seg([0.15, 0.095, 0.0], [-0.02, 0.052, 0.0], EdgeKind::Accent);
            b.add_swept_wings(0.08, -0.24, 0.0, 0.315, -0.17, -0.24, 0.0, 0.0);
            // Wingtip missile rails
            for s in [-1.0_f32, 1.0] {
                b.seg([-0.10, 0.0, s * 0.32], [-0.28, 0.0, s * 0.32], EdgeKind::Accent);
            }
            b.add_tail(-0.24, -0.46, 0.032, 0.24, 0.14, 0.18, false, false);
            ("F-16C VIPER", "MULTIROLE FIGHTER · 15.0×9.5m", true, 15.0)
        }
        WireframeKind::FighterTyphoon => {
            b.add_x_tube(
                &[
                    (0.50, 0.00, 0.0, 0.0),
                    (0.30, 0.00, 0.034, 0.045),
                    (0.05, 0.00, 0.048, 0.075),
                    (-0.44, 0.00, 0.044, 0.068),
                ],
                0.0,
                6,
                EdgeKind::Silhouette,
            );
            // Close-coupled forward canards + boxy chin intake + full cranked delta wing (no horizontal tail!)
            b.add_box(0.14, -0.046, 0.0, 0.15, 0.036, 0.075, EdgeKind::Structural);
            for s in [-1.0_f32, 1.0] {
                let c0 = b.v(0.28, 0.015, s * 0.038);
                let c1 = b.v(0.20, 0.015, s * 0.038);
                let c2 = b.v(0.18, 0.015, s * 0.145);
                b.edge(c0, c2, EdgeKind::Accent, None);
                b.edge(c1, c2, EdgeKind::Accent, None);
            }
            b.add_swept_wings(0.06, -0.39, -0.01, 0.345, -0.34, -0.40, -0.01, 0.0);
            b.add_tail(-0.22, -0.45, 0.036, 0.23, 0.15, 0.0, false, false);
            ("TYPHOON / DELTA", "CANARD-DELTA FIGHTER · 16.0×11.0m", true, 16.0)
        }
        WireframeKind::MilitaryTransportC17 => {
            b.add_x_tube(
                &[
                    (0.50, -0.01, 0.0, 0.0),
                    (0.41, 0.00, 0.062, 0.062),
                    (-0.22, 0.00, 0.065, 0.065),
                    (-0.46, 0.055, 0.030, 0.032), // upswept beaver-tail cargo ramp!
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            // Side main-gear sponsons
            for s in [-1.0_f32, 1.0] {
                b.add_box(0.02, -0.042, s * 0.072, 0.22, 0.042, 0.034, EdgeKind::Structural);
            }
            b.add_swept_wings(0.14, -0.06, 0.056, 0.490, -0.10, -0.18, 0.038, 0.052);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.12, 0.02, 0.022, s * 0.17, 0.023);
                b.add_nacelle(0.02, -0.07, 0.018, s * 0.31, 0.023);
            }
            b.add_tail(-0.26, -0.46, 0.058, 0.23, 0.14, 0.19, true, false);
            ("C-17 GLOBEMASTER III", "STRATEGIC AIRLIFTER · 53.0×51.7m", true, 53.0)
        }
        WireframeKind::MilitaryTransportC130 => {
            b.add_x_tube(
                &[
                    (0.37, -0.01, 0.0, 0.0),
                    (0.28, 0.00, 0.055, 0.052),
                    (-0.16, 0.00, 0.055, 0.052),
                    (-0.37, 0.045, 0.022, 0.022),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            // High dead-straight wing (span 40.4m > length 29.8m!) + 4 turboprops
            b.add_swept_wings(0.07, -0.05, 0.050, 0.500, 0.05, -0.03, 0.050, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.12, -0.03, 0.036, s * 0.15, 0.018);
                b.add_prop_disc(0.135, 0.036, s * 0.15, 0.056);
                b.add_nacelle(0.11, -0.03, 0.036, s * 0.29, 0.018);
                b.add_prop_disc(0.125, 0.036, s * 0.29, 0.056);
            }
            b.add_tail(-0.22, -0.37, 0.048, 0.21, 0.07, 0.17, false, false);
            ("C-130J HERCULES", "TACTICAL TURBOPROP · 29.8×40.4m", true, 40.4)
        }
        WireframeKind::HeliUtility => {
            // UH-60 / H145 cabin + twin roof nacelles + tail boom + skids + rotating 4-blade main rotor!
            b.add_x_tube(
                &[
                    (0.36, -0.02, 0.0, 0.0),
                    (0.24, 0.00, 0.058, 0.068),
                    (-0.04, 0.00, 0.062, 0.068),
                    (-0.14, 0.015, 0.035, 0.032),
                    (-0.46, 0.040, 0.014, 0.014),
                ],
                0.0,
                6,
                EdgeKind::Silhouette,
            );
            // Landing skids
            for s in [-1.0_f32, 1.0] {
                b.seg([0.28, -0.10, s * 0.075], [-0.08, -0.10, s * 0.075], EdgeKind::Structural);
                b.seg([0.20, -0.055, s * 0.055], [0.20, -0.10, s * 0.075], EdgeKind::Detail);
                b.seg([-0.02, -0.055, s * 0.055], [-0.02, -0.10, s * 0.075], EdgeKind::Detail);
            }
            // Swept tail fin + tail rotor disc
            b.seg([-0.42, 0.04, 0.0], [-0.48, 0.17, 0.0], EdgeKind::Silhouette);
            b.seg([-0.48, 0.17, 0.0], [-0.51, 0.16, 0.0], EdgeKind::Silhouette);
            b.seg([-0.51, 0.16, 0.0], [-0.46, 0.03, 0.0], EdgeKind::Silhouette);
            b.add_prop_disc(-0.48, 0.15, 0.025, 0.065);
            // Mast
            b.seg([0.10, 0.06, 0.0], [0.10, 0.145, 0.0], EdgeKind::Silhouette);
            // Animated 4-blade main rotor!
            spin_vert_start = b.verts.len();
            spin_axis = Some((Vec3::new(0.10, 0.145, 0.0), Vec3::Y));
            spin_speed_rad = 2.6;
            for i in 0..4 {
                let a = (i as f32 / 4.0) * TAU;
                b.seg(
                    [0.10, 0.145, 0.0],
                    [0.10 + 0.41 * a.cos(), 0.145, 0.41 * a.sin()],
                    EdgeKind::Accent,
                );
            }
            let rpts: Vec<[f32; 3]> = (0..16)
                .map(|i| {
                    let a = (i as f32 / 16.0) * TAU;
                    [0.10 + 0.41 * a.cos(), 0.145, 0.41 * a.sin()]
                })
                .collect();
            b.loop_pts(&rpts, EdgeKind::Detail, None);
            ("UH-60 / H145", "UTILITY ROTORCRAFT · 19.8m ROTOR", true, 19.8)
        }
        WireframeKind::HeliChinook => {
            b.add_box(0.0, 0.0, 0.0, 0.56, 0.11, 0.11, EdgeKind::Silhouette);
            for s in [-1.0_f32, 1.0] {
                b.add_box(0.0, -0.035, s * 0.075, 0.44, 0.048, 0.038, EdgeKind::Structural);
            }
            // Forward & taller swept rear rotor pylons
            b.add_box(0.22, 0.095, 0.0, 0.08, 0.09, 0.06, EdgeKind::Silhouette);
            b.add_box(-0.24, 0.125, 0.0, 0.10, 0.15, 0.07, EdgeKind::Silhouette);
            // Twin tandem rotor discs
            for &(rx, ry) in &[(0.22_f32, 0.15_f32), (-0.24_f32, 0.21_f32)] {
                let rpts: Vec<[f32; 3]> = (0..14)
                    .map(|i| {
                        let a = (i as f32 / 14.0) * TAU;
                        [rx + 0.30 * a.cos(), ry, 0.30 * a.sin()]
                    })
                    .collect();
                b.loop_pts(&rpts, EdgeKind::Accent, None);
                for k in 0..3 {
                    let a = (k as f32 / 3.0) * TAU + rx;
                    b.seg([rx, ry, 0.0], [rx + 0.30 * a.cos(), ry, 0.30 * a.sin()], EdgeKind::Accent);
                }
            }
            ("CH-47 CHINOOK", "TANDEM HEAVY-LIFT · 30.1m OVERALL", true, 30.1)
        }

        // ---- 2. NUCLEAR REACTORS ----
        WireframeKind::NuclearPwr => {
            // Ground base slab
            b.add_box(0.0, -0.22, 0.0, 0.96, 0.02, 0.72, EdgeKind::Detail);
            // Containment cylinder (Ø45m x 65m H) + hemispherical dome
            b.add_vertical_frustum(-0.22, 0.06, -0.21, 0.03, 0.125, 0.125, 12, EdgeKind::Silhouette, 2);
            b.add_dome(-0.22, 0.03, 0.06, 0.125, 0.115, 12, 4);
            // Auxiliary reactor building + long turbine hall
            b.add_box(0.05, -0.11, 0.08, 0.30, 0.20, 0.18, EdgeKind::Structural);
            b.add_box(-0.22, -0.14, -0.14, 0.24, 0.14, 0.16, EdgeKind::Detail);
            // Iconic natural-draft hyperboloid cooling tower (140m H)
            b.add_hyperboloid_tower(0.24, -0.12, -0.21, 0.48, 0.175, 12);
            ("PWR NUCLEAR PLANT", "CONTAINMENT DOME + COOLING TOWER", true, 220.0)
        }
        WireframeKind::NuclearBwr => {
            b.add_box(0.0, -0.22, 0.0, 0.94, 0.02, 0.68, EdgeKind::Detail);
            // Tall boxy concrete BWR reactor monolith + recessed upper refueling hall
            b.add_box(-0.18, -0.05, 0.0, 0.24, 0.32, 0.24, EdgeKind::Silhouette);
            b.add_box(-0.18, 0.14, 0.0, 0.20, 0.08, 0.20, EdgeKind::Accent);
            // Adjacent wide turbine hall
            b.add_box(0.14, -0.11, 0.04, 0.36, 0.20, 0.22, EdgeKind::Structural);
            // Ultra-slender 120m exhaust stack right beside reactor block!
            b.add_vertical_frustum(-0.02, -0.20, -0.21, 0.38, 0.022, 0.014, 6, EdgeKind::Silhouette, 2);
            // Braced lattice collar around lower stack
            b.add_box(-0.02, -0.02, -0.20, 0.065, 0.34, 0.065, EdgeKind::Detail);
            ("BWR NUCLEAR PLANT", "BOX MONOLITH + 120m EXHAUST STACK", true, 180.0)
        }
        WireframeKind::NuclearCandu => {
            b.add_box(0.0, -0.22, 0.0, 0.98, 0.02, 0.72, EdgeKind::Detail);
            // 4 contiguous rectangular reactor vaults + long turbine hall
            for i in 0..4 {
                let x = -0.34 + i as f32 * 0.16;
                b.add_box(x, -0.08, 0.10, 0.15, 0.26, 0.18, EdgeKind::Silhouette);
            }
            b.add_box(-0.10, -0.12, -0.12, 0.64, 0.18, 0.18, EdgeKind::Structural);
            // Iconic freestanding squat cylindrical Vacuum Building (Ø51m x 49m H)
            b.add_vertical_frustum(0.34, 0.08, -0.21, 0.06, 0.135, 0.135, 12, EdgeKind::Accent, 2);
            b.add_dome(0.34, 0.06, 0.08, 0.135, 0.04, 12, 2);
            // Elevated concrete pressure-relief duct bridge linking reactor bays to Vacuum Building
            b.add_box(0.20, 0.01, 0.09, 0.14, 0.055, 0.065, EdgeKind::Accent);
            ("CANDU MULTI-UNIT", "4× VAULTS + VACUUM BUILDING", true, 260.0)
        }
        WireframeKind::NuclearVver => {
            b.add_box(0.0, -0.22, 0.0, 0.98, 0.02, 0.74, EdgeKind::Detail);
            // Double-wall cylindrical VVER-1200 containment + flatter elliptical dome + stepped annex collar
            b.add_vertical_frustum(-0.26, 0.08, -0.21, 0.02, 0.12, 0.12, 12, EdgeKind::Silhouette, 2);
            b.add_dome(-0.26, 0.02, 0.08, 0.12, 0.075, 12, 3);
            b.add_box(-0.26, -0.15, 0.08, 0.30, 0.11, 0.28, EdgeKind::Detail);
            // Turbine hall
            b.add_box(-0.02, -0.12, 0.14, 0.26, 0.17, 0.16, EdgeKind::Structural);
            // Twin massive 170m hyperboloid cooling towers dwarfing containment by ~2.5x!
            b.add_hyperboloid_tower(0.22, -0.14, -0.21, 0.50, 0.155, 10);
            b.add_hyperboloid_tower(-0.08, -0.18, -0.21, 0.48, 0.145, 10);
            ("VVER-1000 / 1200", "DOUBLE CONTAINMENT + TWIN TOWERS", true, 250.0)
        }
        WireframeKind::NuclearFloatingBarge => {
            // Akademik Lomonosov (144m x 30m flat barge hull + twin reactor superstructure + gantry crane)
            b.add_box(0.0, -0.06, 0.0, 0.96, 0.09, 0.22, EdgeKind::Silhouette);
            b.add_box(-0.08, 0.06, 0.0, 0.44, 0.15, 0.18, EdgeKind::Silhouette);
            // Forward tiered accommodation & bridge block
            b.add_box(0.30, 0.07, 0.0, 0.20, 0.18, 0.19, EdgeKind::Structural);
            b.add_box(0.32, 0.18, 0.0, 0.08, 0.05, 0.23, EdgeKind::Accent);
            // Twin reactor vents + overhead deck gantry crane
            b.add_vertical_frustum(-0.04, -0.04, 0.135, 0.22, 0.018, 0.016, 6, EdgeKind::Accent, 2);
            b.add_vertical_frustum(-0.04, 0.04, 0.135, 0.22, 0.018, 0.016, 6, EdgeKind::Accent, 2);
            b.add_box(-0.18, 0.17, 0.0, 0.06, 0.08, 0.20, EdgeKind::Detail);
            ("FLOATING NPP BARGE", "KLT-40S TWIN REACTOR · 144×30m", true, 144.0)
        }

        // ---- 3. MEGA POWER & UTILITIES ----
        WireframeKind::HydroDam => {
            // Arch-gravity concrete dam curving across canyon + stepped spillway bays + powerhouse hall
            let segs = 10usize;
            let mut crest_f = Vec::new();
            let mut crest_b = Vec::new();
            let mut toe_f = Vec::new();
            let mut toe_b = Vec::new();
            for i in 0..=segs {
                let t = (i as f32 / segs as f32) * 2.0 - 1.0; // -1..+1 along Z
                let z = t * 0.48;
                let arc_x = 0.12 * (1.0 - t * t); // convex upstream arc
                crest_f.push(b.v(arc_x + 0.03, 0.24, z));
                crest_b.push(b.v(arc_x - 0.03, 0.24, z));
                toe_f.push(b.v(arc_x + 0.14, -0.22, z));
                toe_b.push(b.v(arc_x - 0.18, -0.22, z));
            }
            for i in 0..segs {
                b.edge(crest_f[i], crest_f[i + 1], EdgeKind::Silhouette, None);
                b.edge(crest_b[i], crest_b[i + 1], EdgeKind::Silhouette, None);
                b.edge(toe_f[i], toe_f[i + 1], EdgeKind::Structural, None);
                b.edge(toe_b[i], toe_b[i + 1], EdgeKind::Silhouette, None);
                b.edge(crest_f[i], toe_f[i], EdgeKind::Detail, None);
                b.edge(crest_b[i], toe_b[i], EdgeKind::Structural, None);
                b.edge(crest_f[i], crest_b[i], EdgeKind::Detail, None);
            }
            // Spillway chutes + downstream powerhouse hall + 4 intake towers
            b.add_box(-0.24, -0.15, 0.0, 0.14, 0.14, 0.46, EdgeKind::Accent);
            for &z in &[-0.24_f32, -0.08, 0.08, 0.24] {
                b.add_vertical_frustum(0.16, z, -0.10, 0.28, 0.022, 0.018, 6, EdgeKind::Structural, 2);
            }
            ("MEGA HYDRO DAM", "ARCH-GRAVITY + POWERHOUSE", true, 400.0)
        }
        WireframeKind::OffshoreWindTurbine => {
            // Monopile + waterline collar + 150m tapered tower + nacelle + rotating 3-blade 236m rotor!
            b.add_vertical_frustum(0.0, 0.0, -0.44, -0.34, 0.030, 0.028, 8, EdgeKind::Accent, 2);
            b.add_vertical_frustum(0.0, 0.0, -0.34, 0.10, 0.026, 0.015, 8, EdgeKind::Silhouette, 2);
            b.add_box(-0.02, 0.12, 0.0, 0.10, 0.042, 0.042, EdgeKind::Silhouette);
            // Waterline reference ring
            let wl: Vec<[f32; 3]> = (0..12)
                .map(|i| {
                    let a = (i as f32 / 12.0) * TAU;
                    [0.18 * a.cos(), -0.38, 0.18 * a.sin()]
                })
                .collect();
            b.loop_pts(&wl, EdgeKind::Detail, None);
            // Slowly rotating 3-blade rotor around +X axis!
            spin_vert_start = b.verts.len();
            spin_axis = Some((Vec3::new(0.045, 0.12, 0.0), Vec3::X));
            spin_speed_rad = 0.9;
            for k in 0..3 {
                let a = (k as f32 / 3.0) * TAU + 0.4;
                let tip_y = 0.12 + 0.38 * a.cos();
                let tip_z = 0.38 * a.sin();
                let mid_y = 0.12 + 0.16 * a.cos() - 0.016 * a.sin();
                let mid_z = 0.16 * a.sin() + 0.016 * a.cos();
                let h = b.v(0.045, 0.12, 0.0);
                let m = b.v(0.052, mid_y, mid_z);
                let t = b.v(0.058, tip_y, tip_z);
                b.edge(h, m, EdgeKind::Accent, None);
                b.edge(m, t, EdgeKind::Accent, None);
                b.edge(h, t, EdgeKind::Silhouette, None);
            }
            ("OFFSHORE WIND 15MW", "V236 CLASS · 260m TIP HEIGHT", true, 260.0)
        }
        WireframeKind::SolarPowerTower => {
            // Tapered central spire + glowing cylindrical solar receiver drum + concentric heliostat field
            b.add_vertical_frustum(0.0, 0.0, -0.26, 0.28, 0.042, 0.026, 8, EdgeKind::Silhouette, 2);
            b.add_vertical_frustum(0.0, 0.0, 0.28, 0.38, 0.036, 0.036, 8, EdgeKind::Accent, 1);
            for &rad in &[0.22_f32, 0.34, 0.46] {
                let ring: Vec<[f32; 3]> = (0..18)
                    .map(|i| {
                        let a = (i as f32 / 18.0) * TAU;
                        [rad * a.cos(), -0.26, rad * a.sin()]
                    })
                    .collect();
                b.loop_pts(&ring, EdgeKind::Detail, None);
            }
            ("CONCENTRATED SOLAR", "RECEIVER SPIRE + HELIOSTAT FIELD", true, 300.0)
        }
        WireframeKind::LngTerminal => {
            b.add_box(0.0, -0.20, 0.0, 0.96, 0.02, 0.68, EdgeKind::Detail);
            // Twin full-containment domed cylindrical LNG tanks
            for &z in &[-0.14_f32, 0.14] {
                b.add_vertical_frustum(-0.22, z, -0.19, 0.04, 0.125, 0.125, 10, EdgeKind::Silhouette, 2);
                b.add_dome(-0.22, 0.04, z, 0.125, 0.045, 10, 2);
            }
            // Liquefaction distillation columns + pipe rack + angled flare boom
            for i in 0..3 {
                let x = 0.08 + i as f32 * 0.09;
                b.add_vertical_frustum(x, -0.06, -0.19, 0.14 + i as f32 * 0.03, 0.020, 0.018, 6, EdgeKind::Structural, 2);
            }
            b.add_box(0.18, -0.10, 0.14, 0.34, 0.14, 0.14, EdgeKind::Detail);
            b.seg([0.36, -0.19, -0.16], [0.46, 0.28, -0.22], EdgeKind::Accent);
            ("LNG LIQUEFACTION HUB", "CRYO TANKS + PROCESS TRAIN", true, 240.0)
        }

        // ---- 4. SHIPS & VESSELS ----
        WireframeKind::ShipContainer => {
            // ULCV 400m x 61m: flared bow + 5 stepped TEU container stacks + tall wide-wing bridge + funnel
            let hull_top = [
                [0.50, 0.02, 0.0],
                [0.36, 0.00, 0.082],
                [-0.44, 0.00, 0.082],
                [-0.49, 0.00, 0.055],
                [-0.49, 0.00, -0.055],
                [-0.44, 0.00, -0.082],
                [0.36, 0.00, -0.082],
            ];
            let hull_bot = [
                [0.44, -0.06, 0.0],
                [0.34, -0.06, 0.068],
                [-0.44, -0.06, 0.068],
                [-0.47, -0.06, 0.040],
                [-0.47, -0.06, -0.040],
                [-0.44, -0.06, -0.068],
                [0.34, -0.06, -0.068],
            ];
            let top_ids = b.loop_pts(&hull_top, EdgeKind::Silhouette, None);
            let bot_ids = b.loop_pts(&hull_bot, EdgeKind::Structural, None);
            for i in 0..top_ids.len() {
                b.edge(top_ids[i], bot_ids[i], EdgeKind::Structural, None);
            }
            // Stacked TEU container bays
            for &(bx, bh) in &[(0.24_f32, 0.075_f32), (0.09, 0.092), (-0.06, 0.095), (-0.28, 0.085), (-0.40, 0.072)] {
                b.add_box(bx, bh * 0.5, 0.0, 0.115, bh, 0.145, EdgeKind::Structural);
            }
            // Tall bridge island + overhanging bridge wings
            b.add_box(-0.18, 0.09, 0.0, 0.055, 0.18, 0.13, EdgeKind::Silhouette);
            b.add_box(-0.18, 0.17, 0.0, 0.032, 0.025, 0.195, EdgeKind::Accent);
            ("ULCV CONTAINER", "24,000 TEU CLASS · 400×61m", true, 400.0)
        }
        WireframeKind::ShipOilTanker => {
            let hull_top = [
                [0.50, 0.015, 0.0],
                [0.36, 0.00, 0.095],
                [-0.44, 0.00, 0.095],
                [-0.49, 0.00, 0.062],
                [-0.49, 0.00, -0.062],
                [-0.44, 0.00, -0.095],
                [0.36, 0.00, -0.095],
            ];
            let hull_bot = [
                [0.45, -0.06, 0.0],
                [0.34, -0.06, 0.084],
                [-0.44, -0.06, 0.084],
                [-0.47, -0.06, 0.048],
                [-0.47, -0.06, -0.048],
                [-0.44, -0.06, -0.084],
                [0.34, -0.06, -0.084],
            ];
            let t = b.loop_pts(&hull_top, EdgeKind::Silhouette, None);
            let bo = b.loop_pts(&hull_bot, EdgeKind::Structural, None);
            for i in 0..t.len() {
                b.edge(t[i], bo[i], EdgeKind::Structural, None);
            }
            // Centerline deck catwalk + midships pipe manifold gantry
            b.seg([0.34, 0.015, 0.0], [-0.34, 0.015, 0.0], EdgeKind::Accent);
            b.add_box(0.02, 0.025, 0.0, 0.08, 0.045, 0.16, EdgeKind::Accent);
            // Aft tiered white accommodation block + funnel
            b.add_box(-0.39, 0.075, 0.0, 0.11, 0.15, 0.14, EdgeKind::Silhouette);
            b.add_box(-0.37, 0.14, 0.0, 0.04, 0.025, 0.195, EdgeKind::Accent);
            b.add_box(-0.44, 0.13, 0.0, 0.04, 0.09, 0.04, EdgeKind::Structural);
            ("VLCC OIL TANKER", "300K DWT CRUDE · 335×60m", true, 335.0)
        }
        WireframeKind::ShipLngMoss => {
            b.add_box(0.0, -0.025, 0.0, 0.90, 0.065, 0.17, EdgeKind::Silhouette);
            // 4 iconic spherical Moss aluminum LNG tanks + top catwalk pipe bridge
            for &x in &[0.27_f32, 0.10, -0.07, -0.24] {
                b.add_sphere(x, 0.038, 0.0, 0.068, 8, EdgeKind::Accent);
            }
            b.seg([0.32, 0.112, 0.0], [-0.28, 0.112, 0.0], EdgeKind::Silhouette);
            b.add_box(-0.39, 0.075, 0.0, 0.11, 0.15, 0.15, EdgeKind::Silhouette);
            ("MOSS LNG CARRIER", "4× SPHERICAL CRYO TANKS · 290m", true, 290.0)
        }
        WireframeKind::ShipNavalFrigate => {
            // Raked stealth tumblehome hull + gun + VLS deck + pyramidal SPY radar mast + twin funnels + helideck
            let hull_top = [
                [0.50, 0.025, 0.0],
                [0.24, 0.010, 0.068],
                [-0.48, 0.005, 0.062],
                [-0.48, 0.005, -0.062],
                [0.24, 0.010, -0.068],
            ];
            let hull_bot = [
                [0.42, -0.045, 0.0],
                [0.22, -0.045, 0.075],
                [-0.46, -0.045, 0.068],
                [-0.46, -0.045, -0.068],
                [0.22, -0.045, -0.075],
            ];
            let t = b.loop_pts(&hull_top, EdgeKind::Silhouette, None);
            let bo = b.loop_pts(&hull_bot, EdgeKind::Structural, None);
            for i in 0..t.len() {
                b.edge(t[i], bo[i], EdgeKind::Structural, None);
            }
            // Foredeck 127mm gun turret + barrel
            b.add_box(0.32, 0.032, 0.0, 0.045, 0.03, 0.032, EdgeKind::Accent);
            b.seg([0.34, 0.038, 0.0], [0.40, 0.052, 0.0], EdgeKind::Accent);
            // VLS cell hatch + sloped pyramidal SPY phased-array bridge + main radar mast
            b.add_box(0.22, 0.018, 0.0, 0.075, 0.012, 0.055, EdgeKind::Detail);
            b.add_box(0.08, 0.068, 0.0, 0.14, 0.11, 0.095, EdgeKind::Silhouette);
            b.seg([0.09, 0.123, 0.0], [0.06, 0.25, 0.0], EdgeKind::Accent);
            b.seg([0.06, 0.21, -0.055], [0.06, 0.21, 0.055], EdgeKind::Accent);
            // Twin low-RCS funnels + aft helicopter hangar + helideck circle
            b.add_box(-0.08, 0.06, 0.0, 0.08, 0.09, 0.065, EdgeKind::Structural);
            b.add_box(-0.24, 0.045, 0.0, 0.14, 0.075, 0.085, EdgeKind::Silhouette);
            let hc: Vec<[f32; 3]> = (0..10)
                .map(|i| {
                    let a = (i as f32 / 10.0) * TAU;
                    [-0.40 + 0.045 * a.cos(), 0.008, 0.045 * a.sin()]
                })
                .collect();
            b.loop_pts(&hc, EdgeKind::Accent, None);
            ("NAVAL DESTROYER", "AEGIS / FREMM CLASS · 155×20m", true, 155.0)
        }
        WireframeKind::ShipFishingTrawler => {
            b.add_box(0.0, -0.03, 0.0, 0.86, 0.09, 0.22, EdgeKind::Silhouette);
            // Whaleback raised bow + chunky forward wheelhouse + radar tripod
            b.add_box(0.32, 0.045, 0.0, 0.22, 0.07, 0.20, EdgeKind::Silhouette);
            b.add_box(0.14, 0.085, 0.0, 0.18, 0.14, 0.16, EdgeKind::Silhouette);
            b.seg([0.14, 0.155, 0.0], [0.12, 0.27, 0.0], EdgeKind::Accent);
            // Iconic aft A-frame stern trawl gantry!
            for s in [-1.0_f32, 1.0] {
                b.seg([-0.36, 0.015, s * 0.095], [-0.41, 0.20, s * 0.085], EdgeKind::Accent);
                b.seg([-0.44, 0.015, s * 0.095], [-0.41, 0.20, s * 0.085], EdgeKind::Accent);
            }
            b.seg([-0.41, 0.20, -0.085], [-0.41, 0.20, 0.085], EdgeKind::Accent);
            ("STERN TRAWLER", "COMMERCIAL FISHING · 60×13m", true, 60.0)
        }

        // ---- 5. DATACENTERS, WEATHER STATIONS, FINANCE & SPACE ----
        WireframeKind::DatacenterCampus => {
            // Multi-bay windowless precast concrete colocation hall (160m x 88m x 16m)
            b.add_box(-0.04, -0.04, 0.02, 0.78, 0.18, 0.44, EdgeKind::Silhouette);
            // Vertical precast architectural bay pilasters along long walls
            for i in 0..7 {
                let x = -0.36 + i as f32 * 0.105;
                b.seg([x, -0.13, 0.24], [x, 0.05, 0.24], EdgeKind::Detail);
                b.seg([x, -0.13, -0.20], [x, 0.05, -0.20], EdgeKind::Detail);
            }
            // Front glass reception vestibule
            b.add_box(0.38, -0.07, 0.06, 0.08, 0.12, 0.16, EdgeKind::Accent);
            // Rooftop chiller / CRAC mechanical rows inside low parapet
            for row in 0..2 {
                let z = -0.08 + row as f32 * 0.20;
                for c in 0..4 {
                    let x = -0.28 + c as f32 * 0.16;
                    b.add_box(x, 0.075, z, 0.11, 0.045, 0.085, EdgeKind::Structural);
                }
            }
            // Adjacent diesel backup generator yard (5 gensets + exhaust stacks)
            for i in 0..5 {
                let x = -0.32 + i as f32 * 0.14;
                b.add_box(x, -0.095, -0.32, 0.09, 0.065, 0.055, EdgeKind::Structural);
                b.seg([x, -0.06, -0.32], [x, 0.04, -0.32], EdgeKind::Accent);
            }
            // Corner telecom / fiber microwave lattice mast
            b.add_vertical_frustum(0.36, -0.28, -0.13, 0.28, 0.028, 0.010, 4, EdgeKind::Accent, 1);
            ("TIER-1 DATACENTER", "COLOCATION HALL + CHILLERS + GENSET", true, 160.0)
        }
        WireframeKind::WeatherStationAwos => {
            // Concrete instrument pad
            b.add_box(0.0, -0.34, 0.0, 0.78, 0.02, 0.78, EdgeKind::Detail);
            // 10m tapered 3-leg lattice anemometer mast
            b.add_vertical_frustum(0.0, 0.0, -0.33, 0.36, 0.055, 0.018, 3, EdgeKind::Silhouette, 1);
            // Top horizontal crossarm boom + wind vane arrow
            b.seg([-0.14, 0.34, 0.0], [0.14, 0.34, 0.0], EdgeKind::Silhouette);
            b.seg([-0.14, 0.34, 0.0], [-0.14, 0.39, 0.0], EdgeKind::Structural);
            b.seg([-0.20, 0.39, 0.0], [-0.08, 0.39, 0.0], EdgeKind::Accent);
            // Telemetry NEMA cabinet + tilted solar panel mid-mast
            b.add_box(0.04, -0.06, 0.0, 0.07, 0.09, 0.07, EdgeKind::Structural);
            let sp = [
                [-0.02, 0.08, -0.06],
                [-0.12, 0.01, -0.06],
                [-0.12, 0.01, 0.06],
                [-0.02, 0.08, 0.06],
            ];
            b.loop_pts(&sp, EdgeKind::Accent, None);
            // Stevenson louvered temperature radiation shield on 4 legs
            b.add_box(0.24, -0.17, 0.18, 0.12, 0.11, 0.12, EdgeKind::Silhouette);
            for s in [-0.05_f32, 0.05] {
                for t in [-0.05_f32, 0.05] {
                    b.seg([0.24 + s, -0.33, 0.18 + t], [0.24 + s, -0.225, 0.18 + t], EdgeKind::Detail);
                }
            }
            // Tipping-bucket rain gauge with flared Alter wind shield
            b.add_vertical_frustum(-0.24, 0.18, -0.33, -0.19, 0.035, 0.035, 8, EdgeKind::Structural, 2);
            b.add_vertical_frustum(-0.24, 0.18, -0.23, -0.16, 0.055, 0.078, 8, EdgeKind::Detail, 1);
            // Laser ceilometer cabinet + upward optical beam cue
            b.add_box(-0.22, -0.25, -0.22, 0.12, 0.16, 0.10, EdgeKind::Structural);
            b.seg([-0.22, -0.17, -0.22], [-0.22, 0.24, -0.22], EdgeKind::Accent);
            // Spinning 3-cup anemometer at top-right of crossarm!
            spin_vert_start = b.verts.len();
            spin_axis = Some((Vec3::new(0.14, 0.39, 0.0), Vec3::Y));
            spin_speed_rad = 3.4;
            for k in 0..3 {
                let a = (k as f32 / 3.0) * TAU;
                b.seg(
                    [0.14, 0.39, 0.0],
                    [0.14 + 0.075 * a.cos(), 0.39, 0.075 * a.sin()],
                    EdgeKind::Accent,
                );
            }
            ("AWOS / ASOS METAR", "10m MAST + STEVENSON + CEILOMETER", true, 10.0)
        }
        WireframeKind::SpaceIss => {
            // 109m Integrated Truss along Z (-0.50..+0.50)
            b.add_box(0.0, 0.0, 0.0, 0.042, 0.042, 0.96, EdgeKind::Silhouette);
            // 4 pairs of giant solar wings (8 wings total) at z = ±0.34 & ±0.44
            for &z in &[-0.44_f32, -0.34, 0.34, 0.44] {
                for &side in &[-1.0_f32, 1.0] {
                    let y0 = side * 0.04;
                    let y1 = side * 0.34;
                    let wing = [
                        [-0.036, y0, z - 0.032],
                        [0.036, y0, z - 0.032],
                        [0.036, y1, z - 0.032],
                        [-0.036, y1, z - 0.032],
                    ];
                    b.loop_pts(&wing, EdgeKind::Accent, None);
                    // Center spar
                    b.seg([0.0, y0, z - 0.032], [0.0, y1, z - 0.032], EdgeKind::Detail);
                }
            }
            // Pressurized central module spine along X + Columbus (+Z) & Kibo (-Z) labs
            b.add_x_tube(
                &[
                    (0.28, 0.0, 0.026, 0.026),
                    (0.0, 0.0, 0.032, 0.032),
                    (-0.28, 0.0, 0.028, 0.028),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            b.add_box(0.08, 0.0, 0.10, 0.048, 0.048, 0.12, EdgeKind::Structural);
            b.add_box(0.08, 0.0, -0.12, 0.048, 0.048, 0.16, EdgeKind::Structural);
            ("ISS (ZARYA)", "ORBITAL STATION · 109×73m TRUSS", true, 109.0)
        }
        WireframeKind::SpaceSatellite => {
            // 3-axis spacecraft bus + twin articulated multi-panel solar wings + parabolic nadir dish
            b.add_box(0.0, 0.0, 0.0, 0.18, 0.22, 0.18, EdgeKind::Silhouette);
            for s in [-1.0_f32, 1.0] {
                b.seg([0.0, 0.0, s * 0.09], [0.0, 0.0, s * 0.16], EdgeKind::Silhouette);
                let wing = [
                    [-0.08, 0.0, s * 0.16],
                    [0.08, 0.0, s * 0.16],
                    [0.08, 0.0, s * 0.50],
                    [-0.08, 0.0, s * 0.50],
                ];
                b.loop_pts(&wing, EdgeKind::Accent, None);
                for k in 1..4 {
                    let zk = s * (0.16 + k as f32 * 0.085);
                    b.seg([-0.08, 0.0, zk], [0.08, 0.0, zk], EdgeKind::Detail);
                }
            }
            // Parabolic nadir dish + focal tripod feed horn
            let dish: Vec<[f32; 3]> = (0..10)
                .map(|i| {
                    let a = (i as f32 / 10.0) * TAU;
                    [0.11 * a.cos(), -0.16, 0.11 * a.sin()]
                })
                .collect();
            b.loop_pts(&dish, EdgeKind::Silhouette, None);
            let feed = b.v(0.0, -0.24, 0.0);
            for i in (0..10).step_by(3) {
                let a = (i as f32 / 10.0) * TAU;
                let rim = b.v(0.11 * a.cos(), -0.16, 0.11 * a.sin());
                b.edge(rim, feed, EdgeKind::Accent, None);
            }
            ("ORBITAL SPACECRAFT", "3-AXIS BUS + TWIN SOLAR ARRAYS", false, 16.0)
        }
        WireframeKind::AsteroidNeo(archetype) => {
            // Deterministic faceted Bennu (0), Itokawa peanut (1), or Eros potato (2)
            let rings = 6usize;
            let segs = 10usize;
            let mut prev: Vec<usize> = Vec::new();
            for r in 0..=rings {
                let phi = ((r as f32 / rings as f32) - 0.5) * std::f32::consts::PI;
                let mut cur = Vec::with_capacity(segs);
                for s in 0..segs {
                    let th = (s as f32 / segs as f32) * TAU;
                    let (mut sx, mut sy, mut sz) = match archetype % 3 {
                        0 => (0.34, 0.30, 0.32), // Bennu top-shaped
                        1 => (0.46, 0.22, 0.24), // Itokawa contact-binary
                        _ => (0.48, 0.19, 0.20), // Eros elongated rod
                    };
                    let u = phi.cos() * th.cos();
                    let v = phi.sin();
                    let w = phi.cos() * th.sin();
                    // Contact binary waist pinch for Itokawa
                    if archetype % 3 == 1 {
                        let pinch = 1.0 - 0.34 * (-((u - 0.18) * 4.2).powi(2)).exp();
                        sy *= pinch;
                        sz *= pinch;
                    }
                    // Equatorial diamond ridge for Bennu
                    if archetype % 3 == 0 {
                        let bulge = 1.0 + 0.14 * (1.0 - v.abs()).powi(2);
                        sx *= bulge;
                        sz *= bulge;
                    }
                    let jitter = 1.0 + 0.09 * ((s as f32 * 2.7 + r as f32 * 1.9 + archetype as f32).sin());
                    cur.push(b.v(u * sx * jitter, v * sy * jitter, w * sz * jitter));
                }
                for s in 0..segs {
                    let sn = (s + 1) % segs;
                    b.edge(cur[s], cur[sn], if r == rings / 2 { EdgeKind::Accent } else { EdgeKind::Structural }, None);
                    if !prev.is_empty() {
                        b.edge(prev[s], cur[s], EdgeKind::Silhouette, None);
                    }
                }
                prev = cur;
            }
            ("NEAR-EARTH ASTEROID", "FACETED RADAR SHAPE MODEL", false, 350.0)
        }
        WireframeKind::RadiationSensor => {
            // Safecast bGeigie / radiation monitoring pylon on tripod + solar cap
            b.add_vertical_frustum(0.0, 0.0, -0.34, 0.12, 0.18, 0.025, 3, EdgeKind::Structural, 1);
            b.add_box(0.0, 0.18, 0.0, 0.16, 0.18, 0.12, EdgeKind::Silhouette);
            // Pancake Geiger-Mueller tube aperture ring
            let gm: Vec<[f32; 3]> = (0..10)
                .map(|i| {
                    let a = (i as f32 / 10.0) * TAU;
                    [0.082, 0.18 + 0.055 * a.sin(), 0.055 * a.cos()]
                })
                .collect();
            b.loop_pts(&gm, EdgeKind::Accent, None);
            b.add_box(0.0, 0.32, 0.0, 0.22, 0.02, 0.18, EdgeKind::Accent);
            ("SAFECAST GM MONITOR", "PANCAKE GEIGER-MUELLER SENSOR", true, 2.0)
        }
        WireframeKind::FinancialHub => {
            // Neoclassical Exchange / Central Bank temple: stepped plinth + colonnade + pediment + dome
            b.add_box(0.0, -0.22, 0.0, 0.84, 0.06, 0.62, EdgeKind::Structural);
            b.add_box(-0.04, -0.02, 0.0, 0.68, 0.34, 0.48, EdgeKind::Silhouette);
            // Front fluted colonnade
            for i in 0..6 {
                let z = -0.22 + i as f32 * 0.088;
                b.add_vertical_frustum(0.36, z, -0.19, 0.14, 0.016, 0.015, 6, EdgeKind::Accent, 2);
            }
            // Triangular pediment over portico
            let p0 = b.v(0.37, 0.15, -0.26);
            let p1 = b.v(0.37, 0.15, 0.26);
            let p2 = b.v(0.37, 0.26, 0.0);
            b.edge(p0, p1, EdgeKind::Silhouette, None);
            b.edge(p1, p2, EdgeKind::Silhouette, None);
            b.edge(p2, p0, EdgeKind::Silhouette, None);
            // Central vault dome
            b.add_dome(-0.04, 0.15, 0.0, 0.18, 0.16, 10, 3);
            ("FINANCIAL EXCHANGE", "CENTRAL BANK / TRADING FLOOR", false, 80.0)
        }
    };

    WireframeModel {
        designation: designation.to_string(),
        subtitle: subtitle.to_string(),
        dimensioned,
        scale_meters,
        verts: b.verts,
        edges: b.edges,
        spin_axis,
        spin_vert_start,
        spin_speed_rad,
    }
}

// ============================================================================
// ORTHOGRAPHIC 3D CAD WIREFRAME VIEWPORT RENDERER (EGUI::PAINTER)
// ============================================================================

/// Renders an interactive, theme-harmonized 3D orthographic CAD wireframe viewport directly into `egui`.
/// Supports drag-to-orbit, double-click reset, gentle 4°/s auto-spin, and optional `[ISO] [PLAN] [SIDE]` buttons.
#[allow(clippy::too_many_arguments)]
pub fn draw_wireframe_viewport(
    ui: &mut Ui,
    id_salt: &str,
    model: &WireframeModel,
    pal: &HudPalette,
    theme: StyleTheme,
    elapsed_sec: f32,
    size: Vec2,
    show_view_buttons: bool,
) -> Response {
    let state_id = Id::new("terra_wf_state").with(id_salt);
    let mut view = ui
        .ctx()
        .data_mut(|d| d.get_temp::<WireframeViewState>(state_id).unwrap_or_default());

    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if response.dragged() {
        let delta = response.drag_delta();
        view.azimuth_deg = (view.azimuth_deg + delta.x * 0.65).rem_euclid(360.0);
        view.elevation_deg = (view.elevation_deg + delta.y * 0.55).clamp(-82.0, 82.0);
        view.auto_spin = false;
    }
    if response.double_clicked() {
        view = WireframeViewState::default();
    }

    let az_deg = if view.auto_spin {
        (view.azimuth_deg + elapsed_sec * 4.0).rem_euclid(360.0)
    } else {
        view.azimuth_deg
    };
    let el_deg = view.elevation_deg;

    let painter = ui.painter_at(rect);

    // 1. Recessed engineering drafting background + 20pt subtle blueprint grid
    painter.rect_filled(rect, CornerRadius::same(2), pal.bg_deep);
    let grid_alpha = match theme {
        StyleTheme::CrispModern => 26u8,
        StyleTheme::MctlAmber => 22u8,
        StyleTheme::Matrix => 20u8,
        _ => 28u8,
    };
    let grid_col = Color32::from_rgba_unmultiplied(
        pal.border_dim.r(),
        pal.border_dim.g(),
        pal.border_dim.b(),
        grid_alpha,
    );
    let step = 20.0_f32;
    let mut gx = rect.left() + step;
    while gx < rect.right() {
        painter.line_segment(
            [Pos2::new(gx, rect.top()), Pos2::new(gx, rect.bottom())],
            Stroke::new(0.6_f32, grid_col),
        );
        gx += step;
    }
    let mut gy = rect.top() + step;
    while gy < rect.bottom() {
        painter.line_segment(
            [Pos2::new(rect.left(), gy), Pos2::new(rect.right(), gy)],
            Stroke::new(0.6_f32, grid_col),
        );
        gy += step;
    }

    // 2. Orthographic 3D projection with 12% bounding-sphere padding
    let az = az_deg.to_radians();
    let el = el_deg.to_radians();
    let (sa, ca) = az.sin_cos();
    let (se, ce) = el.sin_cos();

    let rot = |p: Vec3| -> Vec3 {
        // Yaw around Y, then pitch around X
        let x1 = p.x * ca - p.z * sa;
        let z1 = p.x * sa + p.z * ca;
        let y2 = p.y * ce - z1 * se;
        let z2 = p.y * se + z1 * ce;
        Vec3::new(x1, y2, z2)
    };

    // Transform vertices (including optional live rotor/blade spin group!)
    let mut rotated: Vec<Vec3> = Vec::with_capacity(model.verts.len());
    let mut max_r = 0.25_f32;
    let spin_angle = elapsed_sec * model.spin_speed_rad;
    for (idx, v) in model.verts.iter().enumerate() {
        let mut p = Vec3::from_array(*v);
        if idx >= model.spin_vert_start {
            if let Some((pivot, axis)) = model.spin_axis {
                let rel = p - pivot;
                let q = glam::Quat::from_axis_angle(axis.normalize_or_zero(), spin_angle);
                p = pivot + q * rel;
            }
        }
        let rp = rot(p);
        max_r = max_r.max(rp.length());
        rotated.push(rp);
    }

    let inner_rect = rect.shrink2(Vec2::new(10.0, 22.0));
    let fit_radius = (inner_rect.width().min(inner_rect.height()) * 0.5) * 0.90;
    let scale = fit_radius / max_r.max(0.1);
    let center = inner_rect.center();

    // Theme-adaptive phosphor bloom & stroke weights (per Astra 6.3 spec)
    let (glow_alpha, stroke_mul) = match theme {
        StyleTheme::CrispModern => (0u8, 1.0_f32),
        StyleTheme::NostromoBlueprint => (12u8, 1.12_f32),
        StyleTheme::Matrix => (46u8, 1.05_f32),
        StyleTheme::UltraOrbital => (34u8, 1.0_f32),
        StyleTheme::MctlGreen | StyleTheme::MctlAmber => (30u8, 1.0_f32),
    };

    // Sort edges back-to-front so foreground silhouette strokes always draw crisply over hidden edges
    let mut edge_order: Vec<(f32, usize)> = model
        .edges
        .iter()
        .enumerate()
        .map(|(i, e)| ((rotated[e.a].z + rotated[e.b].z) * 0.5, i))
        .collect();
    edge_order.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    for (z_mid, ei) in edge_order {
        let e = &model.edges[ei];
        let pa = rotated[e.a];
        let pb = rotated[e.b];
        let sa_pt = Pos2::new(center.x + pa.x * scale, center.y - pa.y * scale);
        let sb_pt = Pos2::new(center.x + pb.x * scale, center.y - pb.y * scale);

        // Classify front vs obscured/back-facing edge using optional normal + depth
        let z_norm = ((z_mid / max_r) * 0.5 + 0.5).clamp(0.0, 1.0); // 0=far back, 1=front
        let back_facing = e
            .normal
            .is_some_and(|n| rot(Vec3::from_array(n)).z < -0.18);
        let is_obscured = back_facing || (e.kind == EdgeKind::Detail && z_norm < 0.36);

        let (base_col, width) = if is_obscured {
            (
                Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 52),
                0.62_f32 * stroke_mul,
            )
        } else {
            match e.kind {
                EdgeKind::Silhouette => {
                    let a = (195.0 + 60.0 * z_norm).clamp(0.0, 255.0) as u8;
                    (
                        Color32::from_rgba_unmultiplied(
                            pal.accent_bright.r(),
                            pal.accent_bright.g(),
                            pal.accent_bright.b(),
                            a,
                        ),
                        1.30_f32 * stroke_mul,
                    )
                }
                EdgeKind::Structural => {
                    let a = (150.0 + 85.0 * z_norm).clamp(0.0, 255.0) as u8;
                    (
                        Color32::from_rgba_unmultiplied(
                            pal.accent.r(),
                            pal.accent.g(),
                            pal.accent.b(),
                            a,
                        ),
                        0.90_f32 * stroke_mul,
                    )
                }
                EdgeKind::Detail => {
                    let a = (95.0 + 70.0 * z_norm).clamp(0.0, 255.0) as u8;
                    (
                        Color32::from_rgba_unmultiplied(
                            pal.text_dim.r(),
                            pal.text_dim.g(),
                            pal.text_dim.b(),
                            a,
                        ),
                        0.72_f32 * stroke_mul,
                    )
                }
                EdgeKind::Accent => (
                    Color32::from_rgba_unmultiplied(pal.info.r(), pal.info.g(), pal.info.b(), 235),
                    1.15_f32 * stroke_mul,
                ),
            }
        };

        // Optional phosphor under-stroke glow for silhouette & accent lines
        if glow_alpha > 0 && !is_obscured && matches!(e.kind, EdgeKind::Silhouette | EdgeKind::Accent) {
            let gcol = Color32::from_rgba_unmultiplied(
                base_col.r(),
                base_col.g(),
                base_col.b(),
                glow_alpha,
            );
            painter.line_segment([sa_pt, sb_pt], Stroke::new(2.7_f32, gcol));
        }
        painter.line_segment([sa_pt, sb_pt], Stroke::new(width, base_col));
    }

    // 3. Top header chrome: designation + model fidelity tag
    painter.text(
        Pos2::new(rect.left() + 6.0, rect.top() + 5.0),
        Align2::LEFT_TOP,
        format!("3D CAD // {}", model.designation),
        FontId::monospace(8.5_f32),
        pal.accent_bright,
    );
    let fidelity = if model.dimensioned {
        "DIMENSIONED"
    } else {
        "TYPE REP"
    };
    painter.text(
        Pos2::new(rect.right() - 6.0, rect.top() + 5.0),
        Align2::RIGHT_TOP,
        fidelity,
        FontId::monospace(7.5_f32),
        pal.text_dim,
    );

    // 4. Bottom-left live XYZ orientation triad + AZ/EL readout
    let triad_c = Pos2::new(rect.left() + 18.0, rect.bottom() - 24.0);
    let triad_len = 11.0_f32;
    for (axis, lbl, col) in [
        (Vec3::X, "X", pal.err),
        (Vec3::Y, "Y", pal.ok),
        (Vec3::Z, "Z", pal.info),
    ] {
        let r = rot(axis);
        let tip = Pos2::new(triad_c.x + r.x * triad_len, triad_c.y - r.y * triad_len);
        painter.line_segment([triad_c, tip], Stroke::new(1.0_f32, col));
        painter.text(
            Pos2::new(tip.x + r.x * 4.5, tip.y - r.y * 4.5),
            Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(6.8_f32),
            col,
        );
    }
    painter.text(
        Pos2::new(rect.left() + 6.0, rect.bottom() - 5.0),
        Align2::LEFT_BOTTOM,
        format!(
            "AZ {:03.0}°  EL {:+03.0}°  {}",
            az_deg,
            el_deg,
            if view.auto_spin { "AUTO" } else { "ORBIT" }
        ),
        FontId::monospace(7.8_f32),
        pal.text_dim,
    );

    // 5. Bottom-right mathematically accurate physical scale bar (when dimensioned)
    if model.dimensioned && model.scale_meters > 0.5 {
        let px_per_meter = scale / model.scale_meters;
        let nice_meters = [2.0_f32, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0]
            .into_iter()
            .find(|&m| m * px_per_meter >= 26.0 && m * px_per_meter <= 68.0)
            .unwrap_or((42.0 / px_per_meter.max(0.01)).round().max(1.0));
        let bar_px = (nice_meters * px_per_meter).clamp(22.0, 72.0);
        let bx1 = rect.right() - 8.0;
        let bx0 = bx1 - bar_px;
        let by = rect.bottom() - 16.0;
        painter.line_segment([Pos2::new(bx0, by), Pos2::new(bx1, by)], Stroke::new(1.1_f32, pal.accent));
        painter.line_segment([Pos2::new(bx0, by - 3.0), Pos2::new(bx0, by + 3.0)], Stroke::new(1.1_f32, pal.accent));
        painter.line_segment([Pos2::new(bx1, by - 3.0), Pos2::new(bx1, by + 3.0)], Stroke::new(1.1_f32, pal.accent));
        painter.text(
            Pos2::new(bx1, rect.bottom() - 5.0),
            Align2::RIGHT_BOTTOM,
            format!("{:.0} m", nice_meters),
            FontId::monospace(7.8_f32),
            pal.text,
        );
    }

    // Crisp outer frame border
    painter.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, pal.border_dim),
        StrokeKind::Inside,
    );

    // Optional camera preset buttons underneath (used in full Engineering Dossier modal!)
    if show_view_buttons {
        ui.add_space(4.0_f32);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0_f32;
            for (lbl, target_az, target_el, auto) in [
                ("ISO", 32.0_f32, 18.0_f32, true),
                ("PLAN", 0.0_f32, 82.0_f32, false),
                ("SIDE", 0.0_f32, 4.0_f32, false),
                ("FRONT", 90.0_f32, 8.0_f32, false),
                ("RESET", 32.0_f32, 18.0_f32, true),
            ] {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(lbl)
                                .font(FontId::monospace(8.5_f32))
                                .color(pal.text),
                        )
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim))
                        .corner_radius(CornerRadius::same(1)),
                    )
                    .clicked()
                {
                    view.azimuth_deg = target_az;
                    view.elevation_deg = target_el;
                    view.auto_spin = auto;
                }
            }
        });
    }

    ui.ctx().data_mut(|d| d.insert_temp(state_id, view));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_real_world_wireframe_models_generate_valid_geometry() {
        let all_kinds = [
            WireframeKind::Boeing737,
            WireframeKind::AirbusA320,
            WireframeKind::Boeing747,
            WireframeKind::Boeing777,
            WireframeKind::Boeing787,
            WireframeKind::AirbusA350,
            WireframeKind::AirbusA380,
            WireframeKind::TurbopropRegional,
            WireframeKind::FighterF35,
            WireframeKind::FighterF16,
            WireframeKind::FighterTyphoon,
            WireframeKind::MilitaryTransportC17,
            WireframeKind::MilitaryTransportC130,
            WireframeKind::HeliUtility,
            WireframeKind::HeliChinook,
            WireframeKind::NuclearPwr,
            WireframeKind::NuclearBwr,
            WireframeKind::NuclearCandu,
            WireframeKind::NuclearVver,
            WireframeKind::NuclearFloatingBarge,
            WireframeKind::HydroDam,
            WireframeKind::OffshoreWindTurbine,
            WireframeKind::SolarPowerTower,
            WireframeKind::LngTerminal,
            WireframeKind::ShipContainer,
            WireframeKind::ShipOilTanker,
            WireframeKind::ShipLngMoss,
            WireframeKind::ShipNavalFrigate,
            WireframeKind::ShipFishingTrawler,
            WireframeKind::DatacenterCampus,
            WireframeKind::WeatherStationAwos,
            WireframeKind::SpaceIss,
            WireframeKind::SpaceSatellite,
            WireframeKind::AsteroidNeo(0),
            WireframeKind::AsteroidNeo(1),
            WireframeKind::AsteroidNeo(2),
            WireframeKind::RadiationSensor,
            WireframeKind::FinancialHub,
        ];
        for kind in all_kinds {
            let m = build_wireframe(kind);
            assert!(!m.verts.is_empty(), "{kind:?} has no vertices");
            assert!(!m.edges.is_empty(), "{kind:?} has no edges");
            for v in &m.verts {
                assert!(v[0].is_finite() && v[1].is_finite() && v[2].is_finite());
            }
            for e in &m.edges {
                assert!(e.a < m.verts.len() && e.b < m.verts.len());
            }
        }
    }

    #[test]
    fn aircraft_type_classifier_matches_key_airframes() {
        assert_eq!(classify_aircraft_wireframe("B738", "A3", false), WireframeKind::Boeing737);
        assert_eq!(classify_aircraft_wireframe("A20N", "A3", false), WireframeKind::AirbusA320);
        assert_eq!(classify_aircraft_wireframe("B744", "A5", false), WireframeKind::Boeing747);
        assert_eq!(classify_aircraft_wireframe("F35", "A2", true), WireframeKind::FighterF35);
        assert_eq!(classify_aircraft_wireframe("C17", "A5", true), WireframeKind::MilitaryTransportC17);
        assert_eq!(classify_aircraft_wireframe("CH47", "A7", true), WireframeKind::HeliChinook);
    }
}
