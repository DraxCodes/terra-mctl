//! High-Fidelity 3D Dimensioned Aircraft CAD Wireframe Library (24 Real-World Airframes).
//! Features 12-segment sculpted fuselages, 3D cambered airfoil wings, faceted cockpit glazing,
//! 10-segment turbofan nacelles with intake fan rings & pylons, and animated rotors/rotodomes.

use std::f32::consts::TAU;

use glam::Vec3;

use super::mesh::MeshBuilder;
use super::{EdgeKind, WireframeKind};

pub(crate) struct SpinSpec {
    pub axis: (Vec3, Vec3),
    pub vert_start: usize,
    pub speed_rad: f32,
}

pub(crate) fn build_aircraft_model(
    kind: WireframeKind,
    b: &mut MeshBuilder,
) -> Option<(&'static str, &'static str, bool, f32, Option<SpinSpec>)> {
    let mut spin: Option<SpinSpec> = None;

    let meta = match kind {
        // ====================================================================
        // COMMERCIAL AIRLINERS (10)
        // ====================================================================
        WireframeKind::Boeing737 => {
            // 39.5m L × 35.8m Span: pointed nose, 737 dorsal fin fillet, split-scimitar winglets
            b.add_x_tube(
                &[
                    (0.50, -0.012, 0.0, 0.0),
                    (0.45, -0.004, 0.028, 0.028),
                    (0.39, 0.00, 0.046, 0.045),
                    (0.30, 0.00, 0.050, 0.049),
                    (0.00, 0.00, 0.050, 0.049),
                    (-0.24, 0.00, 0.050, 0.049),
                    (-0.40, 0.014, 0.028, 0.024),
                    (-0.48, 0.022, 0.011, 0.010),
                    (-0.50, 0.024, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.445, 0.385, 0.010, 0.036, 0.036);
            b.add_swept_wings(0.11, -0.075, -0.025, 0.455, -0.10, -0.18, 0.022, 0.058);
            // Ventral split-scimitar strakes
            for s in [-1.0_f32, 1.0] {
                b.seg([-0.10, 0.022, s * 0.455], [-0.15, -0.010, s * 0.468], EdgeKind::Accent);
                b.add_nacelle(0.135, 0.005, -0.050, s * 0.148, 0.025);
            }
            b.add_tail(-0.27, -0.46, 0.032, 0.225, 0.13, 0.165, false, true);
            ("B737-800 / MAX", "NARROWBODY TWINJET · 39.5×35.8m", true, 39.5)
        }

        WireframeKind::AirbusA320 => {
            // 37.6m L × 35.8m Span: rounded nose, sharklets, high-bypass LEAP/PW1100G nacelles
            b.add_x_tube(
                &[
                    (0.50, -0.006, 0.0, 0.0),
                    (0.46, -0.002, 0.034, 0.034),
                    (0.40, 0.00, 0.052, 0.050),
                    (0.31, 0.00, 0.055, 0.053),
                    (0.00, 0.00, 0.055, 0.053),
                    (-0.26, 0.00, 0.055, 0.053),
                    (-0.42, 0.016, 0.028, 0.024),
                    (-0.48, 0.024, 0.011, 0.010),
                    (-0.50, 0.026, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.455, 0.395, 0.012, 0.040, 0.040);
            b.add_swept_wings(0.12, -0.065, -0.026, 0.475, -0.10, -0.17, 0.022, 0.066);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.145, 0.005, -0.056, s * 0.162, 0.031);
            }
            b.add_tail(-0.28, -0.47, 0.035, 0.215, 0.12, 0.17, false, false);
            ("A320neo", "NARROWBODY TWINJET · 37.6×35.8m", true, 37.6)
        }

        WireframeKind::Boeing747 => {
            // 70.7m L × 64.4m Span: unmistakable upper-deck hump + 4 engines + 37.5° sweep
            b.add_x_tube(
                &[
                    (0.50, -0.010, 0.0, 0.0),
                    (0.46, 0.002, 0.038, 0.034),
                    (0.41, 0.026, 0.064, 0.047),
                    (0.28, 0.034, 0.075, 0.049),
                    (0.14, 0.032, 0.072, 0.049),
                    (0.02, 0.006, 0.052, 0.048),
                    (-0.28, 0.006, 0.050, 0.047),
                    (-0.43, 0.018, 0.026, 0.022),
                    (-0.50, 0.026, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.43, 0.365, 0.068, 0.095, 0.032);
            b.add_swept_wings(0.18, -0.085, -0.022, 0.460, -0.16, -0.24, 0.024, 0.048);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.135, 0.025, -0.044, s * 0.158, 0.022);
                b.add_nacelle(0.00, -0.095, -0.032, s * 0.288, 0.021);
            }
            b.add_tail(-0.29, -0.48, 0.032, 0.22, 0.14, 0.17, false, false);
            ("B747-400 / -8", "QUAD-ENGINE JUMBO · 70.7×64.4m", true, 70.7)
        }

        WireframeKind::Boeing757 => {
            // 47.3m L × 38.1m Span: iconic slender "flying pencil" nose + long fuselage + tall gear stance
            b.add_x_tube(
                &[
                    (0.50, -0.012, 0.0, 0.0),
                    (0.45, -0.003, 0.026, 0.025),
                    (0.38, 0.00, 0.040, 0.038),
                    (0.00, 0.00, 0.040, 0.038),
                    (-0.30, 0.00, 0.040, 0.038),
                    (-0.44, 0.016, 0.020, 0.018),
                    (-0.50, 0.022, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.445, 0.39, 0.008, 0.030, 0.030);
            b.add_swept_wings(0.12, -0.055, -0.020, 0.405, -0.09, -0.15, 0.020, 0.052);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.13, 0.015, -0.046, s * 0.145, 0.024);
            }
            b.add_tail(-0.31, -0.48, 0.026, 0.20, 0.12, 0.155, false, false);
            ("B757 / B767", "SLENDER LONG-RANGE TWIN · 47.3m", true, 47.3)
        }

        WireframeKind::Boeing777 => {
            // 73.9m L × 64.8m Span: massive GE90 nacelles, raked wingtips, blade-shaped tailcone
            b.add_x_tube(
                &[
                    (0.50, -0.008, 0.0, 0.0),
                    (0.45, -0.002, 0.030, 0.030),
                    (0.39, 0.00, 0.044, 0.044),
                    (0.00, 0.00, 0.044, 0.044),
                    (-0.30, 0.00, 0.044, 0.044),
                    (-0.44, 0.016, 0.022, 0.012),
                    (-0.50, 0.022, 0.006, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.445, 0.39, 0.010, 0.033, 0.033);
            b.add_swept_wings(0.14, -0.075, -0.020, 0.445, -0.15, -0.21, 0.028, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.155, 0.025, -0.048, s * 0.150, 0.028);
            }
            b.add_tail(-0.31, -0.47, 0.026, 0.20, 0.125, 0.16, false, false);
            ("B777-300ER / 9X", "LONG-RANGE WIDEBODY · 73.9×64.8m", true, 73.9)
        }

        WireframeKind::Boeing787 => {
            // 62.8m L × 60.1m Span: sleek continuous nose, high-flex raked wings, chevron nacelles
            b.add_x_tube(
                &[
                    (0.50, -0.012, 0.0, 0.0),
                    (0.43, -0.003, 0.032, 0.032),
                    (0.36, 0.00, 0.046, 0.046),
                    (0.00, 0.00, 0.047, 0.047),
                    (-0.28, 0.00, 0.047, 0.047),
                    (-0.43, 0.016, 0.024, 0.020),
                    (-0.50, 0.024, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.445, 0.385, 0.008, 0.034, 0.034);
            b.add_swept_wings(0.14, -0.065, -0.020, 0.482, -0.15, -0.21, 0.050, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.145, 0.018, -0.046, s * 0.156, 0.027);
            }
            b.add_tail(-0.30, -0.48, 0.028, 0.205, 0.13, 0.165, false, false);
            ("B787-9 DREAMLINER", "COMPOSITE WIDEBODY · 62.8×60.1m", true, 62.8)
        }

        WireframeKind::AirbusA330 => {
            // 63.7m L × 64.0m Span: Airbus nose, tall angled canted winglets, widebody twin
            b.add_x_tube(
                &[
                    (0.49, -0.006, 0.0, 0.0),
                    (0.44, -0.002, 0.034, 0.033),
                    (0.37, 0.00, 0.047, 0.046),
                    (0.00, 0.00, 0.047, 0.046),
                    (-0.28, 0.00, 0.047, 0.046),
                    (-0.43, 0.016, 0.024, 0.021),
                    (-0.49, 0.024, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.445, 0.39, 0.010, 0.035, 0.035);
            b.add_swept_wings(0.14, -0.070, -0.020, 0.495, -0.14, -0.20, 0.028, 0.056);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.14, 0.018, -0.046, s * 0.160, 0.026);
            }
            b.add_tail(-0.29, -0.47, 0.028, 0.21, 0.13, 0.165, false, false);
            ("A330-300 / neo", "WIDEBODY TWINJET · 63.7×64.0m", true, 64.0)
        }

        WireframeKind::AirbusA350 => {
            // 66.8m L × 64.8m Span: raccoon-mask cockpit, curved scimitar winglets, XWB fuselage
            b.add_x_tube(
                &[
                    (0.50, -0.010, 0.0, 0.0),
                    (0.44, -0.002, 0.033, 0.033),
                    (0.37, 0.00, 0.046, 0.046),
                    (0.00, 0.00, 0.047, 0.047),
                    (-0.28, 0.00, 0.047, 0.047),
                    (-0.43, 0.016, 0.024, 0.020),
                    (-0.50, 0.024, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.45, 0.388, 0.009, 0.035, 0.036);
            b.add_swept_wings(0.14, -0.065, -0.020, 0.488, -0.14, -0.20, 0.032, 0.062);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.145, 0.018, -0.046, s * 0.158, 0.027);
            }
            b.add_tail(-0.30, -0.48, 0.028, 0.20, 0.125, 0.165, false, false);
            ("A350-900 XWB", "CARBON WIDEBODY TWIN · 66.8×64.8m", true, 66.8)
        }

        WireframeKind::AirbusA380 => {
            // 72.7m L × 79.8m Span: full-length double-deck oval fuselage + colossal wing + 4 engines
            b.add_x_tube(
                &[
                    (0.455, -0.005, 0.0, 0.0),
                    (0.41, 0.010, 0.048, 0.042),
                    (0.32, 0.020, 0.068, 0.053),
                    (0.00, 0.020, 0.068, 0.053),
                    (-0.28, 0.020, 0.066, 0.052),
                    (-0.40, 0.024, 0.032, 0.026),
                    (-0.455, 0.028, 0.0, 0.0),
                ],
                0.0,
                14,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.415, 0.36, 0.018, 0.042, 0.038);
            b.add_swept_wings(0.16, -0.105, -0.022, 0.500, -0.15, -0.24, 0.026, 0.036);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.125, 0.015, -0.044, s * 0.162, 0.023);
                b.add_nacelle(-0.01, -0.105, -0.030, s * 0.292, 0.022);
            }
            b.add_tail(-0.26, -0.44, 0.045, 0.248, 0.135, 0.19, false, false);
            ("A380-800", "DOUBLE-DECK SUPERJUMBO · 72.7×79.8m", true, 79.8)
        }

        WireframeKind::RegionalJet => {
            // Embraer E190 / A220 / CRJ class (36.2m L × 28.7m Span): crisp regional twinjet
            b.add_x_tube(
                &[
                    (0.50, -0.010, 0.0, 0.0),
                    (0.43, -0.002, 0.032, 0.030),
                    (0.35, 0.00, 0.044, 0.042),
                    (-0.26, 0.00, 0.044, 0.042),
                    (-0.44, 0.016, 0.020, 0.018),
                    (-0.50, 0.022, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.445, 0.39, 0.010, 0.034, 0.032);
            b.add_swept_wings(0.10, -0.06, -0.022, 0.415, -0.09, -0.15, 0.018, 0.048);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.12, 0.005, -0.045, s * 0.145, 0.023);
            }
            b.add_tail(-0.28, -0.47, 0.028, 0.20, 0.115, 0.155, false, false);
            ("E190 / A220", "REGIONAL TWINJET · 36.2×28.7m", true, 36.2)
        }

        // ====================================================================
        // BUSINESS JETS, TURBOPROPS & GENERAL AVIATION (3)
        // ====================================================================
        WireframeKind::BusinessJet => {
            // Gulfstream G650 / Bombardier Global 7500 (30.4m L × 30.4m Span): rear-mounted twin engines + T-tail!
            b.add_x_tube(
                &[
                    (0.50, -0.010, 0.0, 0.0),
                    (0.42, -0.002, 0.032, 0.032),
                    (0.32, 0.00, 0.042, 0.042),
                    (-0.24, 0.00, 0.042, 0.042),
                    (-0.42, 0.015, 0.020, 0.018),
                    (-0.50, 0.022, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.44, 0.37, 0.012, 0.036, 0.032);
            b.add_swept_wings(0.11, -0.08, -0.022, 0.495, -0.14, -0.21, 0.020, 0.056);
            // Twin aft fuselage-mounted turbofan nacelles!
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(-0.14, -0.32, 0.020, s * 0.072, 0.024);
            }
            b.add_tail(-0.28, -0.47, 0.030, 0.22, 0.13, 0.165, true, false);
            ("G650 / GLOBAL 7500", "ULTRA-LONG BUSINESS JET · 30.4m", true, 30.4)
        }

        WireframeKind::TurbopropRegional => {
            // ATR 72 / Dash 8 Q400 (27.2m L × 27.1m Span): high straight wing + T-tail + twin 6-blade turboprops
            b.add_x_tube(
                &[
                    (0.50, -0.014, 0.0, 0.0),
                    (0.42, -0.003, 0.034, 0.032),
                    (0.34, 0.00, 0.046, 0.043),
                    (-0.26, 0.00, 0.046, 0.043),
                    (-0.43, 0.015, 0.020, 0.018),
                    (-0.50, 0.022, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.44, 0.38, 0.010, 0.036, 0.033);
            // Main-gear fairing sponsons under fuselage
            for s in [-1.0_f32, 1.0] {
                b.add_box(-0.02, -0.034, s * 0.046, 0.16, 0.032, 0.024, EdgeKind::Detail);
            }
            b.add_swept_wings(0.08, -0.045, 0.042, 0.495, 0.04, -0.03, 0.042, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.145, -0.04, 0.026, s * 0.158, 0.020);
                b.add_prop_disc(0.162, 0.026, s * 0.158, 0.072);
            }
            b.add_tail(-0.32, -0.47, 0.028, 0.21, 0.10, 0.16, true, false);
            ("ATR 72 / Q400", "HIGH-WING TURBOPROP · 27.2×27.1m", true, 27.2)
        }

        WireframeKind::GeneralAviationProp => {
            // Cessna 172 Skyhawk / Cirrus SR22 (8.3m L × 11.0m Span): high strut-braced wing, nose prop, fixed tricycle gear!
            b.add_x_tube(
                &[
                    (0.36, 0.00, 0.026, 0.028), // Engine cowling front
                    (0.22, 0.01, 0.056, 0.048), // Firewall
                    (0.14, 0.03, 0.072, 0.052), // Cabin roof
                    (-0.06, 0.025, 0.064, 0.048),
                    (-0.34, 0.015, 0.022, 0.018),
                    (-0.40, 0.018, 0.0, 0.0),
                ],
                0.0,
                10,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.24, 0.11, 0.025, 0.078, 0.046);
            b.add_prop_disc(0.38, 0.00, 0.0, 0.105);
            // High straight braced wing + wing struts + fixed tricycle gear
            b.add_swept_wings(0.14, -0.02, 0.088, 0.500, 0.12, -0.01, 0.095, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.seg([0.04, -0.032, s * 0.046], [0.07, 0.090, s * 0.26], EdgeKind::Structural);
                // Main gear strut + wheel fairing
                b.seg([0.00, -0.036, s * 0.04], [-0.02, -0.115, s * 0.115], EdgeKind::Structural);
                b.add_box(-0.02, -0.12, s * 0.115, 0.065, 0.032, 0.022, EdgeKind::Accent);
            }
            // Nose wheel
            b.seg([0.26, -0.035, 0.0], [0.27, -0.115, 0.0], EdgeKind::Structural);
            b.add_box(0.27, -0.12, 0.0, 0.055, 0.028, 0.020, EdgeKind::Accent);
            b.add_tail(-0.24, -0.39, 0.024, 0.175, 0.075, 0.165, false, true);
            ("CESSNA 172 / GA", "SINGLE-ENGINE PROP · 8.3×11.0m", true, 11.0)
        }

        // ====================================================================
        // MILITARY FIGHTERS, BOMBERS, AWACS, UAV, AIRLIFTERS & ROTORCRAFT (11)
        // ====================================================================
        WireframeKind::FighterF35 => {
            // 15.7m L × 10.7m Span: faceted chined stealth nose, DSI intakes, bubble canopy, trapezoidal wing, canted twin tails
            b.add_x_tube(
                &[
                    (0.50, 0.00, 0.0, 0.0),
                    (0.36, 0.006, 0.034, 0.052),
                    (0.20, 0.020, 0.050, 0.092),
                    (0.00, 0.022, 0.054, 0.106),
                    (-0.24, 0.015, 0.048, 0.104),
                    (-0.46, 0.005, 0.038, 0.044),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            // Faceted DSI side intake ducts
            for s in [-1.0_f32, 1.0] {
                b.add_box(0.14, 0.005, s * 0.088, 0.16, 0.044, 0.038, EdgeKind::Structural);
            }
            // Bubble canopy arch + frame
            b.seg([0.33, 0.035, 0.0], [0.21, 0.098, 0.0], EdgeKind::Accent);
            b.seg([0.21, 0.098, 0.0], [0.04, 0.062, 0.0], EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                b.seg([0.33, 0.035, 0.0], [0.19, 0.068, s * 0.038], EdgeKind::Accent);
                b.seg([0.19, 0.068, s * 0.038], [0.04, 0.062, 0.0], EdgeKind::Accent);
            }
            b.add_swept_wings(0.08, -0.24, 0.005, 0.35, -0.14, -0.25, 0.005, 0.0);
            for s in [-1.0_f32, 1.0] {
                let b0 = b.v(-0.25, 0.035, s * 0.065);
                let b1 = b.v(-0.44, 0.030, s * 0.065);
                let t0 = b.v(-0.36, 0.215, s * 0.150);
                let t1 = b.v(-0.48, 0.205, s * 0.150);
                b.edge(b0, t0, EdgeKind::Silhouette, None);
                b.edge(b1, t1, EdgeKind::Silhouette, None);
                b.edge(t0, t1, EdgeKind::Silhouette, None);
                b.edge(b0, b1, EdgeKind::Structural, None);
                let s0 = b.v(-0.30, 0.005, s * 0.07);
                let s1 = b.v(-0.46, 0.005, s * 0.06);
                let s2 = b.v(-0.40, 0.005, s * 0.235);
                let s3 = b.v(-0.49, 0.005, s * 0.225);
                b.edge(s0, s2, EdgeKind::Silhouette, None);
                b.edge(s1, s3, EdgeKind::Silhouette, None);
                b.edge(s2, s3, EdgeKind::Silhouette, None);
            }
            ("F-35A / F-22", "5TH-GEN STEALTH FIGHTER · 15.7×10.7m", true, 15.7)
        }

        WireframeKind::FighterF16 => {
            // 15.0m L × 9.5m Span: blended LEX strakes, chin intake, bubble canopy, wingtip missile rails
            b.add_x_tube(
                &[
                    (0.50, 0.00, 0.0, 0.0),
                    (0.32, 0.00, 0.032, 0.044),
                    (0.10, 0.00, 0.046, 0.068),
                    (-0.32, 0.00, 0.044, 0.058),
                    (-0.48, 0.00, 0.030, 0.030),
                ],
                0.0,
                10,
                EdgeKind::Silhouette,
            );
            b.add_box(0.16, -0.046, 0.0, 0.18, 0.038, 0.058, EdgeKind::Structural);
            b.seg([0.29, 0.035, 0.0], [0.16, 0.100, 0.0], EdgeKind::Accent);
            b.seg([0.16, 0.100, 0.0], [-0.02, 0.054, 0.0], EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                // Forward LEX strake blending wing into fuselage
                b.seg([0.26, 0.00, s * 0.038], [0.08, 0.00, s * 0.095], EdgeKind::Silhouette);
                b.seg([-0.10, 0.0, s * 0.325], [-0.29, 0.0, s * 0.325], EdgeKind::Accent);
            }
            b.add_swept_wings(0.08, -0.24, 0.0, 0.32, -0.17, -0.24, 0.0, 0.0);
            b.add_tail(-0.24, -0.46, 0.034, 0.245, 0.14, 0.185, false, false);
            ("F-16C VIPER", "MULTIROLE FIGHTER · 15.0×9.5m", true, 15.0)
        }

        WireframeKind::FighterF15 => {
            // F-15E Strike Eagle / F/A-18 Super Hornet (19.4m L × 13.1m Span): wide boxy twin-intake fuselage + twin vertical tails!
            b.add_x_tube(
                &[
                    (0.50, 0.00, 0.0, 0.0),
                    (0.32, 0.005, 0.034, 0.044),
                    (0.14, 0.010, 0.046, 0.068),
                    (-0.44, 0.005, 0.044, 0.088),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            // Iconic boxy side intakes + twin exhaust nozzles + twin upright vertical tails
            for s in [-1.0_f32, 1.0] {
                b.add_box(0.04, 0.002, s * 0.096, 0.32, 0.062, 0.052, EdgeKind::Silhouette);
                b.add_x_tube(
                    &[(-0.42, 0.0, 0.030, 0.030), (-0.49, 0.0, 0.024, 0.024)],
                    s * 0.046,
                    8,
                    EdgeKind::Accent,
                );
                // Twin vertical fins
                let f0 = b.v(-0.22, 0.036, s * 0.085);
                let f1 = b.v(-0.42, 0.034, s * 0.085);
                let f2 = b.v(-0.34, 0.23, s * 0.095);
                let f3 = b.v(-0.45, 0.225, s * 0.095);
                b.edge(f0, f2, EdgeKind::Silhouette, None);
                b.edge(f1, f3, EdgeKind::Silhouette, None);
                b.edge(f2, f3, EdgeKind::Silhouette, None);
                // Horizontal stabilators
                let h0 = b.v(-0.30, 0.0, s * 0.085);
                let h1 = b.v(-0.46, 0.0, s * 0.085);
                let h2 = b.v(-0.40, 0.0, s * 0.23);
                let h3 = b.v(-0.49, 0.0, s * 0.22);
                b.edge(h0, h2, EdgeKind::Silhouette, None);
                b.edge(h1, h3, EdgeKind::Silhouette, None);
                b.edge(h2, h3, EdgeKind::Silhouette, None);
            }
            b.seg([0.32, 0.036, 0.0], [0.18, 0.102, 0.0], EdgeKind::Accent);
            b.seg([0.18, 0.102, 0.0], [0.00, 0.056, 0.0], EdgeKind::Accent);
            b.add_swept_wings(0.08, -0.24, 0.012, 0.345, -0.15, -0.25, 0.012, 0.0);
            ("F-15E / F/A-18", "HEAVY TWIN-TAIL FIGHTER · 19.4×13.1m", true, 19.4)
        }

        WireframeKind::FighterTyphoon => {
            // Eurofighter Typhoon / Rafale / Gripen (16.0m × 11.0m): close-coupled canards + full cranked delta wing
            b.add_x_tube(
                &[
                    (0.50, 0.00, 0.0, 0.0),
                    (0.30, 0.00, 0.034, 0.046),
                    (0.05, 0.00, 0.048, 0.078),
                    (-0.44, 0.00, 0.044, 0.070),
                ],
                0.0,
                10,
                EdgeKind::Silhouette,
            );
            b.add_box(0.14, -0.048, 0.0, 0.16, 0.038, 0.078, EdgeKind::Structural);
            b.seg([0.30, 0.035, 0.0], [0.16, 0.095, 0.0], EdgeKind::Accent);
            b.seg([0.16, 0.095, 0.0], [0.00, 0.052, 0.0], EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                let c0 = b.v(0.28, 0.015, s * 0.038);
                let c1 = b.v(0.20, 0.015, s * 0.038);
                let c2 = b.v(0.18, 0.015, s * 0.152);
                b.edge(c0, c2, EdgeKind::Accent, None);
                b.edge(c1, c2, EdgeKind::Accent, None);
                b.edge(c0, c1, EdgeKind::Detail, None);
                // Twin side-by-side nozzles
                b.add_x_tube(
                    &[(-0.42, 0.0, 0.025, 0.025), (-0.49, 0.0, 0.020, 0.020)],
                    s * 0.034,
                    8,
                    EdgeKind::Accent,
                );
            }
            b.add_swept_wings(0.06, -0.39, -0.01, 0.35, -0.34, -0.40, -0.01, 0.0);
            b.add_tail(-0.22, -0.45, 0.038, 0.235, 0.15, 0.0, false, false);
            ("TYPHOON / RAFALE", "CANARD-DELTA FIGHTER · 16.0×11.0m", true, 16.0)
        }

        WireframeKind::MilitaryAwacs => {
            // E-3 Sentry / E-7 Wedgetail AWACS (46.6m L × 44.4m Span): 4-engine jet + iconic rotating dorsal radar rotodome!
            b.add_x_tube(
                &[
                    (0.50, -0.01, 0.0, 0.0),
                    (0.42, 0.00, 0.044, 0.044),
                    (-0.26, 0.00, 0.044, 0.044),
                    (-0.46, 0.02, 0.014, 0.014),
                    (-0.50, 0.024, 0.0, 0.0),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.445, 0.39, 0.009, 0.033, 0.033);
            b.add_swept_wings(0.14, -0.06, -0.020, 0.475, -0.14, -0.21, 0.024, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.12, 0.02, -0.044, s * 0.155, 0.020);
                b.add_nacelle(0.00, -0.09, -0.032, s * 0.295, 0.019);
                // Twin tilted rotodome support pylons rising from aft fuselage
                b.seg([-0.10, 0.036, s * 0.028], [-0.14, 0.155, s * 0.048], EdgeKind::Silhouette);
                b.seg([-0.18, 0.036, s * 0.028], [-0.14, 0.155, s * 0.048], EdgeKind::Structural);
            }
            b.add_tail(-0.29, -0.47, 0.028, 0.21, 0.12, 0.165, false, false);
            // Animated spinning 9.1m dorsal AWACS rotodome radome!
            let v_start = b.verts.len();
            b.add_vertical_frustum(-0.14, 0.0, 0.148, 0.178, 0.125, 0.125, 16, EdgeKind::Accent, 2);
            b.add_dome(-0.14, 0.178, 0.0, 0.125, 0.025, 16, 2);
            // Internal phased-array radar bar stripe across rotodome
            b.seg([-0.26, 0.185, 0.0], [-0.02, 0.185, 0.0], EdgeKind::Silhouette);
            spin = Some(SpinSpec {
                axis: (Vec3::new(-0.14, 0.165, 0.0), Vec3::Y),
                vert_start: v_start,
                speed_rad: 1.0,
            });
            ("E-3 SENTRY AWACS", "AIRBORNE RADAR · 46.6×44.4m", true, 46.6)
        }

        WireframeKind::MilitaryBomberB2 => {
            // B-2 Spirit / B-21 Raider (21.0m L × 52.4m Span): unmistakable stealth flying wing with W-sawtooth trailing edge!
            let pts_right = [
                [0.24, 0.015, 0.0],     // Nose apex
                [-0.14, 0.005, 0.50],   // Wingtip LE
                [-0.22, 0.005, 0.46],   // Wingtip TE
                [-0.12, 0.005, 0.34],   // Sawtooth 1 in
                [-0.20, 0.005, 0.23],   // Sawtooth 1 out
                [-0.10, 0.005, 0.12],   // Sawtooth 2 in
                [-0.19, 0.012, 0.0],    // Beaver tail center
            ];
            for side in [-1.0_f32, 1.0_f32] {
                let mut edge_ids = Vec::with_capacity(pts_right.len());
                for p in &pts_right {
                    edge_ids.push(b.v(p[0], p[1], side * p[2]));
                }
                for i in 0..edge_ids.len() - 1 {
                    b.edge(edge_ids[i], edge_ids[i + 1], EdgeKind::Silhouette, Some([0.0, 1.0, 0.0]));
                }
                // Upper blended centerbody spine + dorsal S-duct intakes + stealth exhaust troughs
                let ridge0 = b.v(0.24, 0.015, 0.0);
                let ridge1 = b.v(0.10, 0.062, side * 0.045);
                let ridge2 = b.v(-0.08, 0.048, side * 0.065);
                let ridge3 = b.v(-0.19, 0.012, 0.0);
                b.edge(ridge0, ridge1, EdgeKind::Structural, Some([0.0, 1.0, 0.0]));
                b.edge(ridge1, ridge2, EdgeKind::Structural, Some([0.0, 1.0, 0.0]));
                b.edge(ridge2, ridge3, EdgeKind::Structural, Some([0.0, 1.0, 0.0]));
                // Sawtooth dorsal engine intakes
                b.add_box(0.02, 0.044, side * 0.095, 0.11, 0.026, 0.055, EdgeKind::Accent);
                // Spanwise structural ribs
                b.seg([0.04, 0.036, side * 0.14], [-0.12, 0.005, side * 0.34], EdgeKind::Detail);
                b.seg([-0.04, 0.022, side * 0.26], [-0.20, 0.005, side * 0.23], EdgeKind::Detail);
            }
            b.add_cockpit_windows(0.18, 0.10, 0.040, 0.062, 0.042);
            ("B-2 SPIRIT / B-21", "STEALTH FLYING WING · 52.4m SPAN", true, 52.4)
        }

        WireframeKind::MilitaryUavReaper => {
            // MQ-9 Reaper / RQ-4 Global Hawk (11.0m L × 20.1m Span): ultra-high-aspect wings, bulbous SATCOM nose, V-tail, pusher prop!
            b.add_x_tube(
                &[
                    (0.32, 0.01, 0.0, 0.0),
                    (0.24, 0.028, 0.036, 0.030), // Bulbous SATCOM radome nose!
                    (0.12, 0.015, 0.032, 0.026),
                    (-0.26, 0.010, 0.022, 0.020),
                    (-0.36, 0.012, 0.014, 0.014),
                ],
                0.0,
                10,
                EdgeKind::Silhouette,
            );
            // EO/IR under-chin targeting ball turret
            b.add_sphere(0.22, -0.028, 0.0, 0.020, 8, EdgeKind::Accent);
            // Ultra-slender high-aspect ratio reconnaissance wings (20.1m span!)
            b.add_swept_wings(0.03, -0.03, 0.012, 0.500, -0.01, -0.04, 0.026, 0.0);
            // Iconic upward-canted V-tail + ventral fin + rear pusher propeller!
            for s in [-1.0_f32, 1.0] {
                let v0 = b.v(-0.28, 0.018, s * 0.012);
                let v1 = b.v(-0.35, 0.016, s * 0.012);
                let v2 = b.v(-0.34, 0.135, s * 0.125);
                let v3 = b.v(-0.39, 0.130, s * 0.125);
                b.edge(v0, v2, EdgeKind::Silhouette, None);
                b.edge(v1, v3, EdgeKind::Silhouette, None);
                b.edge(v2, v3, EdgeKind::Silhouette, None);
            }
            b.seg([-0.30, -0.005, 0.0], [-0.36, -0.075, 0.0], EdgeKind::Structural);
            b.add_prop_disc(-0.37, 0.012, 0.0, 0.068);
            ("MQ-9 / RQ-4 UAV", "HALE RECONNAISSANCE · 20.1m SPAN", true, 20.1)
        }

        WireframeKind::MilitaryTransportC17 => {
            // 53.0m L × 51.7m Span: high swept wing, 4 engines, gear sponsons, upswept rear ramp, T-tail
            b.add_x_tube(
                &[
                    (0.50, -0.01, 0.0, 0.0),
                    (0.43, 0.00, 0.056, 0.056),
                    (0.32, 0.00, 0.066, 0.065),
                    (-0.22, 0.00, 0.066, 0.065),
                    (-0.38, 0.032, 0.044, 0.042),
                    (-0.47, 0.056, 0.026, 0.028),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.445, 0.375, 0.016, 0.048, 0.044);
            for s in [-1.0_f32, 1.0] {
                b.add_box(0.02, -0.044, s * 0.074, 0.24, 0.044, 0.036, EdgeKind::Structural);
            }
            b.add_swept_wings(0.14, -0.065, 0.058, 0.492, -0.10, -0.18, 0.040, 0.055);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.125, 0.015, 0.022, s * 0.172, 0.024);
                b.add_nacelle(0.02, -0.075, 0.018, s * 0.312, 0.023);
            }
            b.add_tail(-0.26, -0.46, 0.060, 0.235, 0.14, 0.195, true, false);
            ("C-17 GLOBEMASTER III", "STRATEGIC AIRLIFTER · 53.0×51.7m", true, 53.0)
        }

        WireframeKind::MilitaryTransportC130 => {
            // 29.8m L × 40.4m Span: high dead-straight wing + 4 turboprops + external fuel pods + rear cargo ramp
            b.add_x_tube(
                &[
                    (0.38, -0.01, 0.0, 0.0),
                    (0.31, 0.00, 0.050, 0.048),
                    (0.22, 0.00, 0.056, 0.053),
                    (-0.16, 0.00, 0.056, 0.053),
                    (-0.37, 0.046, 0.022, 0.022),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.33, 0.26, 0.014, 0.044, 0.040);
            for s in [-1.0_f32, 1.0] {
                b.add_box(-0.02, -0.036, s * 0.062, 0.18, 0.036, 0.028, EdgeKind::Structural);
            }
            b.add_swept_wings(0.07, -0.055, 0.052, 0.500, 0.05, -0.03, 0.052, 0.0);
            for s in [-1.0_f32, 1.0] {
                b.add_nacelle(0.125, -0.035, 0.036, s * 0.152, 0.019);
                b.add_prop_disc(0.140, 0.036, s * 0.152, 0.058);
                b.add_nacelle(0.115, -0.035, 0.036, s * 0.292, 0.019);
                b.add_prop_disc(0.130, 0.036, s * 0.292, 0.058);
            }
            b.add_tail(-0.22, -0.37, 0.048, 0.215, 0.07, 0.175, false, false);
            ("C-130J HERCULES", "TACTICAL TURBOPROP · 29.8×40.4m", true, 40.4)
        }

        WireframeKind::HeliUtility => {
            // UH-60 Black Hawk / H145 / AW139 (19.8m): faceted cabin, twin engine cowlings, skids, tail rotor, animated 4-blade main rotor!
            b.add_x_tube(
                &[
                    (0.37, -0.022, 0.0, 0.0),
                    (0.28, -0.008, 0.048, 0.058),
                    (0.18, 0.002, 0.062, 0.070),
                    (-0.04, 0.002, 0.062, 0.070),
                    (-0.15, 0.016, 0.034, 0.032),
                    (-0.46, 0.042, 0.014, 0.014),
                ],
                0.0,
                10,
                EdgeKind::Silhouette,
            );
            b.add_cockpit_windows(0.31, 0.20, 0.005, 0.055, 0.056);
            // Twin turboshaft roof engine cowlings
            for s in [-1.0_f32, 1.0] {
                b.add_x_tube(
                    &[(0.16, 0.068, 0.020, 0.020), (-0.06, 0.068, 0.018, 0.018)],
                    s * 0.036,
                    8,
                    EdgeKind::Structural,
                );
                b.seg([0.28, -0.102, s * 0.080], [-0.08, -0.102, s * 0.080], EdgeKind::Structural);
                b.seg([0.20, -0.055, s * 0.055], [0.20, -0.102, s * 0.080], EdgeKind::Detail);
                b.seg([-0.02, -0.055, s * 0.055], [-0.02, -0.102, s * 0.080], EdgeKind::Detail);
            }
            // Swept tail fin + horizontal stabilizer + canted tail rotor
            b.seg([-0.42, 0.042, 0.0], [-0.48, 0.175, 0.0], EdgeKind::Silhouette);
            b.seg([-0.48, 0.175, 0.0], [-0.51, 0.165, 0.0], EdgeKind::Silhouette);
            b.seg([-0.51, 0.165, 0.0], [-0.46, 0.035, 0.0], EdgeKind::Silhouette);
            b.seg([-0.44, 0.045, -0.095], [-0.44, 0.045, 0.095], EdgeKind::Structural);
            b.add_prop_disc(-0.48, 0.155, 0.026, 0.068);
            // Rotor mast & swashplate
            b.add_vertical_frustum(0.10, 0.0, 0.060, 0.148, 0.018, 0.014, 8, EdgeKind::Silhouette, 2);

            let v_start = b.verts.len();
            for i in 0..4 {
                let a = (i as f32 / 4.0) * TAU;
                let (ca, sa) = (a.cos(), a.sin());
                // Tapered rotor blade with chord width
                let b0 = b.v(0.10 + 0.03 * ca - 0.012 * sa, 0.148, 0.03 * sa + 0.012 * ca);
                let b1 = b.v(0.10 + 0.03 * ca + 0.012 * sa, 0.148, 0.03 * sa - 0.012 * ca);
                let t0 = b.v(0.10 + 0.42 * ca - 0.012 * sa, 0.148, 0.42 * sa + 0.012 * ca);
                let t1 = b.v(0.10 + 0.42 * ca + 0.012 * sa, 0.148, 0.42 * sa - 0.012 * ca);
                b.edge(b0, t0, EdgeKind::Accent, None);
                b.edge(b1, t1, EdgeKind::Accent, None);
                b.edge(t0, t1, EdgeKind::Accent, None);
            }
            let rpts: Vec<[f32; 3]> = (0..24)
                .map(|i| {
                    let a = (i as f32 / 24.0) * TAU;
                    [0.10 + 0.42 * a.cos(), 0.148, 0.42 * a.sin()]
                })
                .collect();
            b.loop_pts(&rpts, EdgeKind::Detail, None);
            spin = Some(SpinSpec {
                axis: (Vec3::new(0.10, 0.148, 0.0), Vec3::Y),
                vert_start: v_start,
                speed_rad: 2.6,
            });
            ("UH-60 / H145 / AW139", "UTILITY ROTORCRAFT · 19.8m ROTOR", true, 19.8)
        }

        WireframeKind::HeliChinook => {
            // CH-47 Chinook (30.1m): faceted cargo fuselage, side fuel sponsons, forward & taller swept rear rotor pylons, twin 3-blade tandem rotors
            b.add_box(0.0, 0.0, 0.0, 0.56, 0.115, 0.115, EdgeKind::Silhouette);
            b.add_cockpit_windows(0.32, 0.24, -0.01, 0.048, 0.048);
            for s in [-1.0_f32, 1.0] {
                b.add_box(0.0, -0.036, s * 0.078, 0.46, 0.050, 0.040, EdgeKind::Structural);
                // Aft twin side-mounted T55 turboshaft pods
                b.add_x_tube(
                    &[(-0.14, 0.06, 0.022, 0.022), (-0.28, 0.06, 0.018, 0.018)],
                    s * 0.078,
                    8,
                    EdgeKind::Structural,
                );
            }
            // Forward & taller swept rear rotor pylons
            b.add_box(0.22, 0.095, 0.0, 0.085, 0.09, 0.062, EdgeKind::Silhouette);
            b.add_box(-0.24, 0.130, 0.0, 0.105, 0.155, 0.070, EdgeKind::Silhouette);
            for &(rx, ry) in &[(0.22_f32, 0.155_f32), (-0.24_f32, 0.215_f32)] {
                let rpts: Vec<[f32; 3]> = (0..20)
                    .map(|i| {
                        let a = (i as f32 / 20.0) * TAU;
                        [rx + 0.31 * a.cos(), ry, 0.31 * a.sin()]
                    })
                    .collect();
                b.loop_pts(&rpts, EdgeKind::Detail, None);
                for k in 0..3 {
                    let a = (k as f32 / 3.0) * TAU + rx;
                    b.seg([rx, ry, 0.0], [rx + 0.31 * a.cos(), ry, 0.31 * a.sin()], EdgeKind::Accent);
                }
            }
            ("CH-47 CHINOOK", "TANDEM HEAVY-LIFT · 30.1m OVERALL", true, 30.1)
        }

        _ => return None,
    };

    Some((meta.0, meta.1, meta.2, meta.3, spin))
}
