//! High-Fidelity Metre-Scale 3D Aircraft CAD Library (32 Real-World Airframes).
//! Built on `airframe_def.rs` + `SurfaceMeshBuilder` -> closed depth-occluding `ModelGeometry`
//! with true hidden-line silhouette emphasis, 24-segment superelliptic fuselages, Yehudi swept
//! wings, flap-track canoes, annular turbofan nacelles, and authentic military/rotorcraft detail.

use std::f32::consts::TAU;

use glam::Vec3;

use super::airframe_def::{
    add_2d_vectoring_nozzle, add_afterburner_nozzle, add_airfoil_loft, add_bubble_canopy,
    add_dorsal_mesa_array, add_dorsal_rotodome, add_fitted_cockpit_windshield, add_gear_sponson,
    add_horizontal_rotor, add_intake_duct, add_propeller_disc, add_single_empennage,
    add_stealth_flying_wing, add_supercritical_wings, add_superelliptic_fuselage,
    add_turbofan_nacelle, add_turboprop_assembly, add_twin_fins, add_wing_body_fairing,
    AirfoilStation, FuselageStation, WingSpec, WingtipStyle,
};
use super::geometry::{ModelGeometry, ModelProvenance, SurfaceMaterial, SurfaceMeshBuilder};
use super::{EdgeKind, WireframeKind};

/// Legacy compatibility handle kept for `buildings.rs` compatibility shim.
#[allow(dead_code)]
pub(crate) struct SpinSpec {
    pub axis: (Vec3, Vec3),
    pub vert_start: usize,
    pub speed_rad: f32,
}

/// Builds a closed-surface metre-scale `ModelGeometry` for any of the 32 aircraft `WireframeKind`s.
pub(crate) fn build_aircraft_geometry(kind: WireframeKind) -> Option<ModelGeometry> {
    let mut b = SurfaceMeshBuilder::new();
    let mut spin_axis: Option<(Vec3, Vec3)> = None;
    let mut spin_vert_start = usize::MAX;
    let mut spin_speed_rad = 0.0_f32;

    let prov = ModelProvenance::CuratedBlueprint {
        reference: "Jane's / OEM 3-view dimensioned airframe geometry",
    };

    let (designation, subtitle, scale_m) = match kind {
        // ====================================================================
        // COMMERCIAL AIRLINERS (11)
        // ====================================================================
        WireframeKind::Boeing737 => {
            // B737-800 / MAX 8: 39.5m L × 35.8m Span, r=1.88m
            let fus = [
                FuselageStation::oval(19.75, -0.38, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(18.6, -0.22, 0.88, 0.82, 0.92, 2.0),
                FuselageStation::oval(17.1, -0.05, 1.56, 1.48, 1.56, 2.0).with_ring(EdgeKind::Detail),
                FuselageStation::oval(15.2, 0.0, 1.88, 1.88, 1.88, 2.08),
                FuselageStation::oval(8.0, 0.0, 1.90, 1.88, 1.88, 2.1),
                FuselageStation::oval(-4.0, 0.0, 1.90, 1.88, 1.88, 2.1),
                FuselageStation::oval(-10.5, 0.08, 1.78, 1.74, 1.76, 2.05).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-15.5, 0.44, 1.18, 0.98, 1.06, 2.0),
                FuselageStation::oval(-19.1, 0.72, 0.42, 0.36, 0.38, 2.0),
                FuselageStation::oval(-19.75, 0.78, 0.16, 0.14, 0.14, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 17.55, 16.05, 42.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 5.4, -4.6, -1.52, 0.95, 0.82, 2.25, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 4.5,
                    y_root: -1.10,
                    z_root: 1.78,
                    root_chord: 7.4,
                    z_kink: 5.8,
                    kink_sweep: 2.35,
                    kink_chord: 4.2,
                    z_tip: 17.5,
                    tip_sweep: 8.6,
                    tip_chord: 1.45,
                    dihedral_rise: 1.85,
                    root_tc: 0.13,
                    tip_tc: 0.08,
                    camber: 0.022,
                    flap_fairings: 3,
                    wingtip: WingtipStyle::SplitScimitar {
                        upper_h: 2.45,
                        lower_h: 1.15,
                        sweep: 1.25,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    4.95,
                    -2.25,
                    s * 4.85,
                    3.95,
                    1.08,
                    Some((3.3, -1.02, s * 4.85)),
                    true,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -11.2,
                1.05,
                6.8,
                2.25,
                7.65,
                5.4,
                -14.2,
                0.78,
                7.15,
                3.9,
                1.35,
                2.9,
                0.92,
                true,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("B737-800 / MAX", "NARROWBODY TWINJET · 39.5×35.8m", 39.5)
        }

        WireframeKind::AirbusA320 => {
            // A320neo: 37.6m L × 35.8m Span, r=1.98m
            let fus = [
                FuselageStation::oval(18.8, -0.24, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(17.9, -0.10, 1.06, 1.00, 1.08, 2.0),
                FuselageStation::oval(16.6, 0.0, 1.72, 1.66, 1.74, 2.05).with_ring(EdgeKind::Detail),
                FuselageStation::oval(14.5, 0.0, 2.06, 1.96, 1.98, 2.15),
                FuselageStation::oval(7.0, 0.0, 2.06, 1.96, 1.98, 2.15),
                FuselageStation::oval(-4.5, 0.0, 2.06, 1.96, 1.98, 2.15),
                FuselageStation::oval(-10.5, 0.14, 1.88, 1.76, 1.80, 2.1).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-15.5, 0.56, 1.12, 0.96, 1.02, 2.0),
                FuselageStation::oval(-18.8, 0.86, 0.18, 0.16, 0.16, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 17.0, 15.65, 44.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 5.6, -4.4, -1.62, 0.98, 0.85, 2.38, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 4.7,
                    y_root: -1.16,
                    z_root: 1.88,
                    root_chord: 7.3,
                    z_kink: 5.9,
                    kink_sweep: 2.4,
                    kink_chord: 4.1,
                    z_tip: 17.4,
                    tip_sweep: 8.4,
                    tip_chord: 1.48,
                    dihedral_rise: 1.80,
                    root_tc: 0.13,
                    tip_tc: 0.08,
                    camber: 0.024,
                    flap_fairings: 3,
                    wingtip: WingtipStyle::Sharklet {
                        height: 2.45,
                        sweep: 1.25,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    5.25,
                    -2.38,
                    s * 5.65,
                    3.85,
                    1.21,
                    Some((3.4, -1.02, s * 5.65)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -11.1,
                1.18,
                6.2,
                2.15,
                7.65,
                4.9,
                -13.9,
                0.86,
                6.25,
                3.65,
                1.25,
                2.6,
                0.78,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("A320neo", "NARROWBODY TWINJET · 37.6×35.8m", 37.6)
        }

        WireframeKind::Boeing747 => {
            // B747-400 / -8: 70.7m L × 64.4m Span, iconic upper-deck hump + 4 engines
            let fus = [
                FuselageStation::oval(35.35, -0.55, 0.06, 0.06, 0.06, 2.0),
                FuselageStation::oval(33.8, -0.15, 1.45, 1.45, 1.65, 2.05),
                FuselageStation::oval(31.2, 0.65, 2.65, 2.25, 2.48, 2.15).with_ring(EdgeKind::Detail),
                FuselageStation::oval(27.5, 1.25, 3.85, 2.95, 3.10, 2.25),
                FuselageStation::oval(20.0, 1.32, 4.10, 3.25, 3.25, 2.28),
                FuselageStation::oval(10.0, 1.20, 3.92, 3.25, 3.25, 2.28).with_ring(EdgeKind::Detail),
                FuselageStation::oval(1.5, 0.25, 3.30, 3.25, 3.25, 2.15),
                FuselageStation::oval(-16.0, 0.20, 3.22, 3.18, 3.18, 2.12),
                FuselageStation::oval(-26.0, 0.72, 2.28, 1.98, 2.05, 2.08).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-32.5, 1.32, 0.96, 0.85, 0.88, 2.0),
                FuselageStation::oval(-35.35, 1.62, 0.24, 0.22, 0.22, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 30.8, 28.4, 34.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 15.0, -5.8, -2.55, 1.6, 1.35, 3.95, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 12.6,
                    y_root: -1.65,
                    z_root: 3.10,
                    root_chord: 16.5,
                    z_kink: 12.6,
                    kink_sweep: 8.6,
                    kink_chord: 8.8,
                    z_tip: 31.8,
                    tip_sweep: 23.8,
                    tip_chord: 2.65,
                    dihedral_rise: 3.25,
                    root_tc: 0.13,
                    tip_tc: 0.075,
                    camber: 0.022,
                    flap_fairings: 4,
                    wingtip: WingtipStyle::CantedWinglet {
                        height: 2.35,
                        sweep: 1.5,
                        out_cant: 0.85,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    8.2,
                    -3.45,
                    s * 10.6,
                    5.4,
                    1.52,
                    Some((5.2, -1.25, s * 10.6)),
                    true,
                    SurfaceMaterial::WhiteDome,
                );
                add_turbofan_nacelle(
                    &mut b,
                    -0.4,
                    -2.45,
                    s * 20.6,
                    5.0,
                    1.46,
                    Some((-3.1, -0.35, s * 20.6)),
                    true,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -20.5,
                2.0,
                14.2,
                4.2,
                14.6,
                10.6,
                -25.2,
                1.4,
                11.1,
                8.2,
                2.6,
                5.8,
                1.4,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("B747-400 / -8", "QUAD-ENGINE JUMBO · 70.7×64.4m", 70.7)
        }

        WireframeKind::Boeing757 => {
            // B757-200: 47.3m L × 38.1m Span — iconic slender "flying pencil"
            let fus = [
                FuselageStation::oval(23.65, -0.38, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(22.3, -0.22, 0.92, 0.86, 0.94, 2.0),
                FuselageStation::oval(20.6, -0.02, 1.62, 1.56, 1.62, 2.04).with_ring(EdgeKind::Detail),
                FuselageStation::oval(17.8, 0.0, 2.00, 1.90, 1.88, 2.12),
                FuselageStation::oval(8.0, 0.0, 2.00, 1.90, 1.88, 2.12),
                FuselageStation::oval(-10.5, 0.0, 2.00, 1.90, 1.88, 2.12),
                FuselageStation::oval(-15.5, 0.16, 1.72, 1.56, 1.58, 2.06).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-20.5, 0.56, 1.02, 0.86, 0.92, 2.0),
                FuselageStation::oval(-23.65, 0.82, 0.18, 0.16, 0.16, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 21.1, 19.3, 40.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 6.2, -5.2, -1.62, 0.98, 0.86, 2.35, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 5.5,
                    y_root: -1.16,
                    z_root: 1.80,
                    root_chord: 8.6,
                    z_kink: 6.8,
                    kink_sweep: 2.9,
                    kink_chord: 4.8,
                    z_tip: 18.6,
                    tip_sweep: 9.8,
                    tip_chord: 1.65,
                    dihedral_rise: 1.95,
                    root_tc: 0.125,
                    tip_tc: 0.08,
                    camber: 0.022,
                    flap_fairings: 3,
                    wingtip: WingtipStyle::CantedWinglet {
                        height: 2.45,
                        sweep: 1.2,
                        out_cant: 0.55,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    5.6,
                    -2.42,
                    s * 5.65,
                    4.45,
                    1.18,
                    Some((3.4, -1.02, s * 5.65)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -15.2,
                1.10,
                7.6,
                2.55,
                9.2,
                6.0,
                -18.0,
                0.85,
                7.6,
                4.2,
                1.45,
                3.2,
                0.95,
                true,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("B757-200 / -300", "SLENDER NARROWBODY · 47.3×38.1m", 47.3)
        }

        WireframeKind::Boeing767 => {
            // B767-300ER / KC-46: 54.9m L × 47.6m Span, widebody twin (distinctly wider than B757!)
            let fus = [
                FuselageStation::oval(27.45, -0.40, 0.05, 0.05, 0.05, 2.0),
                FuselageStation::oval(26.0, -0.22, 1.18, 1.14, 1.16, 2.0),
                FuselageStation::oval(24.0, -0.04, 2.08, 2.02, 2.04, 2.06).with_ring(EdgeKind::Detail),
                FuselageStation::oval(20.6, 0.0, 2.70, 2.66, 2.52, 2.16),
                FuselageStation::oval(9.5, 0.0, 2.70, 2.66, 2.52, 2.16),
                FuselageStation::oval(-10.5, 0.0, 2.70, 2.66, 2.52, 2.16),
                FuselageStation::oval(-17.5, 0.22, 2.28, 2.05, 2.02, 2.10).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-23.8, 0.72, 1.24, 1.04, 1.08, 2.0),
                FuselageStation::oval(-27.45, 1.04, 0.22, 0.20, 0.20, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 24.7, 22.8, 38.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 8.2, -6.4, -2.08, 1.35, 1.12, 3.05, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 7.4,
                    y_root: -1.45,
                    z_root: 2.38,
                    root_chord: 11.4,
                    z_kink: 8.6,
                    kink_sweep: 4.1,
                    kink_chord: 6.4,
                    z_tip: 23.4,
                    tip_sweep: 13.8,
                    tip_chord: 2.05,
                    dihedral_rise: 2.45,
                    root_tc: 0.13,
                    tip_tc: 0.08,
                    camber: 0.022,
                    flap_fairings: 3,
                    wingtip: WingtipStyle::CantedWinglet {
                        height: 3.15,
                        sweep: 1.55,
                        out_cant: 0.65,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    6.8,
                    -2.95,
                    s * 7.85,
                    5.15,
                    1.46,
                    Some((4.2, -1.25, s * 7.85)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -17.8,
                1.48,
                9.6,
                3.1,
                11.4,
                7.6,
                -21.4,
                1.05,
                9.3,
                5.3,
                1.85,
                4.2,
                1.15,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("B767-300ER / KC-46", "WIDEBODY TWINJET · 54.9×47.6m", 54.9)
        }

        WireframeKind::Boeing777 => {
            // B777-300ER / 9X: 73.9m L × 64.8m Span, massive GE90 nacelles, blade tailcone, raked tips
            let fus = [
                FuselageStation::oval(36.95, -0.42, 0.05, 0.05, 0.05, 2.0),
                FuselageStation::oval(35.3, -0.22, 1.25, 1.22, 1.25, 2.0),
                FuselageStation::oval(32.9, -0.02, 2.42, 2.38, 2.40, 2.06).with_ring(EdgeKind::Detail),
                FuselageStation::oval(29.0, 0.0, 3.10, 3.10, 3.10, 2.10),
                FuselageStation::oval(10.0, 0.0, 3.10, 3.10, 3.10, 2.10),
                FuselageStation::oval(-16.0, 0.0, 3.10, 3.10, 3.10, 2.10),
                FuselageStation::oval(-23.5, 0.25, 2.55, 2.28, 2.20, 2.08).with_ring(EdgeKind::Detail),
                // Signature B777 horizontally-flattened blade tailcone
                FuselageStation::oval(-31.8, 0.88, 1.18, 0.92, 0.42, 2.1),
                FuselageStation::oval(-36.95, 1.22, 0.34, 0.28, 0.06, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 33.6, 31.4, 38.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 11.2, -7.8, -2.55, 1.55, 1.25, 3.72, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 10.6,
                    y_root: -1.68,
                    z_root: 2.95,
                    root_chord: 15.8,
                    z_kink: 11.2,
                    kink_sweep: 6.4,
                    kink_chord: 8.6,
                    z_tip: 29.0,
                    tip_sweep: 18.8,
                    tip_chord: 2.45,
                    dihedral_rise: 3.15,
                    root_tc: 0.13,
                    tip_tc: 0.075,
                    camber: 0.023,
                    flap_fairings: 4,
                    wingtip: WingtipStyle::RakedTip {
                        ext_span: 3.4,
                        sweep: 3.4,
                        tip_chord: 1.05,
                        rise: 0.65,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    9.8,
                    -3.65,
                    s * 10.1,
                    6.85,
                    1.98,
                    Some((6.0, -1.25, s * 10.1)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -24.2,
                1.65,
                11.8,
                3.65,
                13.2,
                9.2,
                -28.4,
                1.18,
                10.75,
                6.8,
                2.25,
                4.9,
                1.25,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("B777-300ER / 9X", "LONG-RANGE WIDEBODY · 73.9×64.8m", 73.9)
        }

        WireframeKind::Boeing787 => {
            // B787-9 Dreamliner: 62.8m L × 60.1m Span, smooth curved nose, 4-pane wrap, high-flex raked wing, chevrons
            let fus = [
                FuselageStation::oval(31.4, -0.46, 0.05, 0.05, 0.05, 2.0),
                FuselageStation::oval(29.8, -0.24, 1.18, 1.12, 1.22, 2.05),
                FuselageStation::oval(27.0, -0.02, 2.38, 2.25, 2.32, 2.12).with_ring(EdgeKind::Detail),
                FuselageStation::oval(22.5, 0.0, 2.98, 2.92, 2.89, 2.16),
                FuselageStation::oval(9.0, 0.0, 2.98, 2.92, 2.89, 2.16),
                FuselageStation::oval(-12.5, 0.0, 2.98, 2.92, 2.89, 2.16),
                FuselageStation::oval(-20.5, 0.28, 2.36, 2.15, 2.10, 2.10).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-27.8, 0.86, 1.10, 0.94, 0.88, 2.05),
                FuselageStation::oval(-31.4, 1.15, 0.20, 0.18, 0.16, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 28.4, 26.2, 40.0, 4, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 9.6, -6.8, -2.35, 1.48, 1.20, 3.45, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 8.8,
                    y_root: -1.55,
                    z_root: 2.75,
                    root_chord: 13.6,
                    z_kink: 9.8,
                    kink_sweep: 5.2,
                    kink_chord: 7.4,
                    z_tip: 26.4,
                    tip_sweep: 15.8,
                    tip_chord: 2.15,
                    dihedral_rise: 4.10,
                    root_tc: 0.13,
                    tip_tc: 0.072,
                    camber: 0.025,
                    flap_fairings: 4,
                    wingtip: WingtipStyle::RakedTip {
                        ext_span: 3.65,
                        sweep: 3.55,
                        tip_chord: 0.92,
                        rise: 1.05,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    8.3,
                    -3.25,
                    s * 9.5,
                    6.1,
                    1.78,
                    Some((5.0, -1.05, s * 9.5)),
                    true,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -20.4,
                1.55,
                10.4,
                3.2,
                11.8,
                8.2,
                -24.2,
                1.10,
                9.65,
                5.8,
                1.95,
                4.2,
                1.15,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("B787-9 DREAMLINER", "COMPOSITE WIDEBODY · 62.8×60.1m", 62.8)
        }

        WireframeKind::AirbusA330 => {
            // A330-300 / neo: 63.7m L × 64.0m Span, widebody twin + tall canted winglets
            let fus = [
                FuselageStation::oval(31.85, -0.32, 0.05, 0.05, 0.05, 2.0),
                FuselageStation::oval(30.4, -0.14, 1.38, 1.32, 1.40, 2.05),
                FuselageStation::oval(28.2, 0.0, 2.42, 2.34, 2.38, 2.10).with_ring(EdgeKind::Detail),
                FuselageStation::oval(24.5, 0.0, 2.84, 2.80, 2.82, 2.14),
                FuselageStation::oval(9.0, 0.0, 2.84, 2.80, 2.82, 2.14),
                FuselageStation::oval(-13.5, 0.0, 2.84, 2.80, 2.82, 2.14),
                FuselageStation::oval(-20.8, 0.25, 2.32, 2.08, 2.08, 2.10).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-28.0, 0.85, 1.15, 0.96, 0.98, 2.0),
                FuselageStation::oval(-31.85, 1.18, 0.22, 0.20, 0.20, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 29.0, 26.8, 42.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 9.8, -6.5, -2.25, 1.42, 1.16, 3.38, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 9.0,
                    y_root: -1.48,
                    z_root: 2.68,
                    root_chord: 13.5,
                    z_kink: 10.6,
                    kink_sweep: 5.5,
                    kink_chord: 7.4,
                    z_tip: 31.2,
                    tip_sweep: 18.2,
                    tip_chord: 2.25,
                    dihedral_rise: 3.15,
                    root_tc: 0.13,
                    tip_tc: 0.078,
                    camber: 0.023,
                    flap_fairings: 3,
                    wingtip: WingtipStyle::CantedWinglet {
                        height: 3.25,
                        sweep: 1.7,
                        out_cant: 0.82,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    8.1,
                    -3.15,
                    s * 9.85,
                    5.75,
                    1.64,
                    Some((5.0, -1.10, s * 9.85)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -20.8,
                1.52,
                10.2,
                3.25,
                12.2,
                7.8,
                -24.8,
                1.10,
                9.75,
                5.9,
                1.95,
                4.2,
                1.10,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("A330-300 / neo", "WIDEBODY TWINJET · 63.7×64.0m", 64.0)
        }

        WireframeKind::AirbusA340 => {
            // A340-600: 75.4m L × 63.5m Span, unmistakable long slender 4-engine quad widebody!
            let fus = [
                FuselageStation::oval(37.7, -0.32, 0.05, 0.05, 0.05, 2.0),
                FuselageStation::oval(36.2, -0.14, 1.38, 1.32, 1.40, 2.05),
                FuselageStation::oval(33.8, 0.0, 2.42, 2.34, 2.38, 2.10).with_ring(EdgeKind::Detail),
                FuselageStation::oval(29.8, 0.0, 2.84, 2.80, 2.82, 2.14),
                FuselageStation::oval(10.0, 0.0, 2.84, 2.80, 2.82, 2.14),
                FuselageStation::oval(-18.5, 0.0, 2.84, 2.80, 2.82, 2.14),
                FuselageStation::oval(-26.5, 0.25, 2.32, 2.08, 2.08, 2.10).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-33.8, 0.85, 1.15, 0.96, 0.98, 2.0),
                FuselageStation::oval(-37.7, 1.18, 0.22, 0.20, 0.20, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 34.7, 32.5, 42.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 10.6, -7.2, -2.25, 1.42, 1.16, 3.38, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 9.8,
                    y_root: -1.48,
                    z_root: 2.68,
                    root_chord: 14.5,
                    z_kink: 11.4,
                    kink_sweep: 6.2,
                    kink_chord: 7.9,
                    z_tip: 31.0,
                    tip_sweep: 18.8,
                    tip_chord: 2.25,
                    dihedral_rise: 3.10,
                    root_tc: 0.13,
                    tip_tc: 0.078,
                    camber: 0.023,
                    flap_fairings: 4,
                    wingtip: WingtipStyle::CantedWinglet {
                        height: 3.05,
                        sweep: 1.65,
                        out_cant: 0.78,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            // 4× Trent 500 engines (distinct split from twin A330!)
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    8.2,
                    -3.05,
                    s * 9.85,
                    5.35,
                    1.38,
                    Some((5.2, -1.05, s * 9.85)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
                add_turbofan_nacelle(
                    &mut b,
                    1.6,
                    -2.10,
                    s * 19.6,
                    5.15,
                    1.32,
                    Some((-1.2, -0.25, s * 19.6)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -25.8,
                1.52,
                11.0,
                3.45,
                13.0,
                8.2,
                -30.2,
                1.10,
                10.2,
                6.2,
                2.05,
                4.4,
                1.15,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("A340-600", "QUAD-ENGINE WIDEBODY · 75.4×63.5m", 75.4)
        }

        WireframeKind::AirbusA350 => {
            // A350-900 XWB: 66.8m L × 64.8m Span, curved visor windshield, sweeping scimitar sharklets
            let fus = [
                FuselageStation::oval(33.4, -0.38, 0.05, 0.05, 0.05, 2.0),
                FuselageStation::oval(31.8, -0.18, 1.32, 1.24, 1.36, 2.06),
                FuselageStation::oval(29.0, 0.0, 2.48, 2.38, 2.44, 2.14).with_ring(EdgeKind::Detail),
                FuselageStation::oval(24.6, 0.0, 3.06, 2.96, 2.98, 2.18),
                FuselageStation::oval(9.5, 0.0, 3.06, 2.96, 2.98, 2.18),
                FuselageStation::oval(-14.5, 0.0, 3.06, 2.96, 2.98, 2.18),
                FuselageStation::oval(-22.2, 0.28, 2.42, 2.16, 2.14, 2.12).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-29.5, 0.88, 1.12, 0.96, 0.90, 2.04),
                FuselageStation::oval(-33.4, 1.18, 0.22, 0.20, 0.18, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 30.2, 28.0, 44.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 10.2, -7.2, -2.38, 1.48, 1.22, 3.55, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 9.4,
                    y_root: -1.55,
                    z_root: 2.82,
                    root_chord: 14.2,
                    z_kink: 10.8,
                    kink_sweep: 5.8,
                    kink_chord: 7.7,
                    z_tip: 31.4,
                    tip_sweep: 18.6,
                    tip_chord: 2.18,
                    dihedral_rise: 3.45,
                    root_tc: 0.13,
                    tip_tc: 0.075,
                    camber: 0.025,
                    flap_fairings: 4,
                    wingtip: WingtipStyle::Sharklet {
                        height: 4.15,
                        sweep: 2.35,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    8.6,
                    -3.32,
                    s * 10.1,
                    6.25,
                    1.82,
                    Some((5.2, -1.10, s * 10.1)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -22.4,
                1.56,
                10.6,
                3.25,
                12.2,
                8.2,
                -26.2,
                1.12,
                9.85,
                5.9,
                1.95,
                4.2,
                1.15,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("A350-900 XWB", "CARBON WIDEBODY TWIN · 66.8×64.8m", 66.8)
        }

        WireframeKind::AirbusA380 => {
            // A380-800: 72.7m L × 79.8m Span, unmistakable tall full-length double-deck cross-section + 4 engines
            let fus = [
                FuselageStation::oval(36.35, -0.25, 0.06, 0.06, 0.06, 2.0),
                FuselageStation::oval(34.5, 0.05, 2.05, 1.75, 1.92, 2.2),
                FuselageStation::oval(31.2, 0.65, 3.65, 2.95, 3.12, 2.45).with_ring(EdgeKind::Detail),
                FuselageStation::oval(25.5, 0.95, 4.55, 3.55, 3.57, 2.65),
                FuselageStation::oval(10.0, 0.95, 4.55, 3.55, 3.57, 2.65),
                FuselageStation::oval(-16.0, 0.95, 4.55, 3.55, 3.57, 2.65),
                FuselageStation::oval(-25.0, 1.15, 3.45, 2.75, 2.72, 2.45).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-32.8, 1.65, 1.45, 1.25, 1.22, 2.15),
                FuselageStation::oval(-36.35, 1.95, 0.30, 0.26, 0.24, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 24, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 32.8, 30.6, 36.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 13.8, -8.5, -2.85, 1.85, 1.45, 4.45, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 12.2,
                    y_root: -1.85,
                    z_root: 3.42,
                    root_chord: 18.8,
                    z_kink: 14.2,
                    kink_sweep: 8.8,
                    kink_chord: 10.6,
                    z_tip: 39.2,
                    tip_sweep: 23.6,
                    tip_chord: 3.45,
                    dihedral_rise: 3.85,
                    root_tc: 0.135,
                    tip_tc: 0.08,
                    camber: 0.023,
                    flap_fairings: 5,
                    wingtip: WingtipStyle::CantedWinglet {
                        height: 2.65,
                        sweep: 1.5,
                        out_cant: 0.52,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    8.6,
                    -3.55,
                    s * 12.8,
                    6.1,
                    1.78,
                    Some((5.0, -1.25, s * 12.8)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
                add_turbofan_nacelle(
                    &mut b,
                    0.8,
                    -2.45,
                    s * 24.4,
                    5.7,
                    1.70,
                    Some((-2.4, -0.35, s * 24.4)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -22.4,
                2.55,
                14.4,
                4.9,
                16.2,
                10.2,
                -26.2,
                1.85,
                14.9,
                8.8,
                3.1,
                6.2,
                1.8,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("A380-800", "DOUBLE-DECK SUPERJUMBO · 72.7×79.8m", 79.8)
        }

        // ====================================================================
        // REGIONAL, BUSINESS, TURBOPROP & GENERAL AVIATION (5)
        // ====================================================================
        WireframeKind::RegionalJet => {
            // Embraer E190-E2 / Airbus A220-300: 36.2m L × 28.7m Span, underwing twinjet
            let fus = [
                FuselageStation::oval(18.1, -0.32, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(16.9, -0.16, 0.85, 0.78, 0.82, 2.02),
                FuselageStation::oval(15.2, -0.02, 1.38, 1.30, 1.32, 2.08).with_ring(EdgeKind::Detail),
                FuselageStation::oval(12.2, 0.0, 1.56, 1.48, 1.50, 2.12),
                FuselageStation::oval(-9.5, 0.0, 1.56, 1.48, 1.50, 2.12),
                FuselageStation::oval(-14.2, 0.35, 1.05, 0.88, 0.90, 2.04).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-18.1, 0.72, 0.16, 0.14, 0.14, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 20, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 15.8, 14.3, 44.0, 4, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 4.6, -3.6, -1.25, 0.72, 0.64, 1.85, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 3.8,
                    y_root: -0.92,
                    z_root: 1.42,
                    root_chord: 5.8,
                    z_kink: 4.5,
                    kink_sweep: 1.75,
                    kink_chord: 3.4,
                    z_tip: 14.0,
                    tip_sweep: 6.8,
                    tip_chord: 1.28,
                    dihedral_rise: 1.45,
                    root_tc: 0.125,
                    tip_tc: 0.08,
                    camber: 0.022,
                    flap_fairings: 2,
                    wingtip: WingtipStyle::Sharklet {
                        height: 1.75,
                        sweep: 0.92,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    4.15,
                    -1.95,
                    s * 4.45,
                    3.25,
                    0.92,
                    Some((2.8, -0.82, s * 4.45)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -10.8,
                0.98,
                5.4,
                1.95,
                6.45,
                4.3,
                -13.6,
                0.76,
                5.35,
                3.1,
                1.08,
                2.25,
                0.65,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("E190-E2 / A220", "UNDERWING REGIONAL JET · 36.2×28.7m", 36.2)
        }

        WireframeKind::RegionalJetAft => {
            // CRJ-900 / ERJ-145 / MD-80 / B717: 36.2m L × 24.9m Span — T-tail + twin AFT fuselage-mounted engines!
            let fus = [
                FuselageStation::oval(18.1, -0.28, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(16.9, -0.14, 0.78, 0.72, 0.76, 2.02),
                FuselageStation::oval(15.2, -0.02, 1.24, 1.18, 1.22, 2.06).with_ring(EdgeKind::Detail),
                FuselageStation::oval(12.2, 0.0, 1.38, 1.34, 1.35, 2.08),
                FuselageStation::oval(-10.5, 0.0, 1.38, 1.34, 1.35, 2.08),
                FuselageStation::oval(-14.6, 0.32, 0.92, 0.80, 0.82, 2.04).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-18.1, 0.68, 0.16, 0.14, 0.14, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 20, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 15.8, 14.3, 44.0, 4, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 2.8, -4.6, -1.10, 0.62, 0.56, 1.65, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 1.8,
                    y_root: -0.82,
                    z_root: 1.28,
                    root_chord: 4.8,
                    z_kink: 4.2,
                    kink_sweep: 2.05,
                    kink_chord: 2.9,
                    z_tip: 12.1,
                    tip_sweep: 6.3,
                    tip_chord: 1.15,
                    dihedral_rise: 1.25,
                    root_tc: 0.115,
                    tip_tc: 0.075,
                    camber: 0.02,
                    flap_fairings: 2,
                    wingtip: WingtipStyle::CantedWinglet {
                        height: 1.48,
                        sweep: 0.85,
                        out_cant: 0.38,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            // Twin aft fuselage-mounted turbofan nacelles (distinct split from underwing E190/A220!)
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    -6.8,
                    0.56,
                    s * 2.28,
                    4.1,
                    0.76,
                    Some((-7.6, 0.48, s * 1.18)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            // High swept T-tail
            add_single_empennage(
                &mut b,
                -11.6,
                1.05,
                5.4,
                2.15,
                5.95,
                4.5,
                -15.4,
                6.78,
                4.65,
                2.85,
                1.05,
                2.35,
                0.0,
                true,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("CRJ / ERJ-145 / MD-80", "AFT-MOUNT T-TAIL JET · 36.2×24.9m", 36.2)
        }

        WireframeKind::BusinessJet => {
            // Gulfstream G650 / Global 7500: 30.4m L × 30.4m Span, aft engines + T-tail
            let fus = [
                FuselageStation::oval(15.2, -0.22, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(14.1, -0.10, 0.72, 0.68, 0.72, 2.02),
                FuselageStation::oval(12.5, 0.0, 1.18, 1.15, 1.18, 2.06).with_ring(EdgeKind::Detail),
                FuselageStation::oval(9.5, 0.0, 1.28, 1.26, 1.28, 2.08),
                FuselageStation::oval(-7.6, 0.0, 1.28, 1.26, 1.28, 2.08),
                FuselageStation::oval(-11.8, 0.30, 0.85, 0.75, 0.76, 2.04).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-15.2, 0.65, 0.14, 0.12, 0.12, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 20, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 13.0, 11.4, 46.0, 4, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 3.2, -4.0, -1.04, 0.56, 0.50, 1.52, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 2.4,
                    y_root: -0.78,
                    z_root: 1.20,
                    root_chord: 5.8,
                    z_kink: 4.8,
                    kink_sweep: 2.5,
                    kink_chord: 3.4,
                    z_tip: 14.8,
                    tip_sweep: 8.6,
                    tip_chord: 1.32,
                    dihedral_rise: 1.35,
                    root_tc: 0.115,
                    tip_tc: 0.072,
                    camber: 0.02,
                    flap_fairings: 2,
                    wingtip: WingtipStyle::Sharklet {
                        height: 1.85,
                        sweep: 1.05,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(
                    &mut b,
                    -5.2,
                    0.58,
                    s * 2.25,
                    4.2,
                    0.78,
                    Some((-6.2, 0.45, s * 1.12)),
                    false,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -9.8,
                0.98,
                5.4,
                2.05,
                6.25,
                4.2,
                -13.2,
                7.05,
                5.35,
                2.85,
                1.05,
                2.4,
                0.0,
                false,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("G650 / GLOBAL 7500", "ULTRA-LONG BUSINESS JET · 30.4m", 30.4)
        }

        WireframeKind::TurbopropRegional => {
            // ATR 72 / Dash 8 Q400: 27.2m L × 27.1m Span, high straight wing + T-tail + twin 6-blade turboprops
            let fus = [
                FuselageStation::oval(13.6, -0.32, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(12.6, -0.18, 0.78, 0.72, 0.76, 2.02),
                FuselageStation::oval(11.1, -0.02, 1.28, 1.22, 1.26, 2.08).with_ring(EdgeKind::Detail),
                FuselageStation::oval(8.2, 0.0, 1.46, 1.40, 1.43, 2.15),
                FuselageStation::oval(-7.2, 0.0, 1.46, 1.40, 1.43, 2.15),
                FuselageStation::oval(-10.8, 0.34, 0.92, 0.78, 0.80, 2.05).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-13.6, 0.68, 0.16, 0.14, 0.14, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 20, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 11.7, 10.3, 46.0, 4, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                add_gear_sponson(&mut b, -0.6, -0.95, s * 1.48, 4.4, 0.50, 0.42, SurfaceMaterial::Composite);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 2.2,
                    y_root: 1.24,
                    z_root: 1.15,
                    root_chord: 3.1,
                    z_kink: 5.5,
                    kink_sweep: 0.25,
                    kink_chord: 2.65,
                    z_tip: 13.55,
                    tip_sweep: 0.95,
                    tip_chord: 1.48,
                    dihedral_rise: 0.18,
                    root_tc: 0.14,
                    tip_tc: 0.10,
                    camber: 0.02,
                    flap_fairings: 2,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            for s in [-1.0_f32, 1.0] {
                add_turboprop_assembly(
                    &mut b,
                    4.2,
                    0.92,
                    s * 4.25,
                    4.2,
                    0.56,
                    1.96,
                    6,
                    true,
                    SurfaceMaterial::WhiteDome,
                );
            }
            add_single_empennage(
                &mut b,
                -9.2,
                1.05,
                4.2,
                2.0,
                5.4,
                2.6,
                -11.6,
                6.35,
                4.55,
                2.1,
                1.15,
                0.7,
                0.0,
                true,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            ("ATR 72 / Q400", "HIGH-WING TURBOPROP · 27.2×27.1m", 27.2)
        }

        WireframeKind::GeneralAviationProp => {
            // Cessna 172 / SR22: 8.3m L × 11.0m Span, strut-braced high wing + fixed tricycle gear + animated nose prop!
            let fus = [
                FuselageStation::oval(3.95, -0.05, 0.28, 0.30, 0.26, 2.2),
                FuselageStation::oval(2.85, 0.0, 0.50, 0.48, 0.52, 2.3).with_ring(EdgeKind::Detail),
                FuselageStation::oval(1.65, 0.14, 0.72, 0.58, 0.58, 2.35),
                FuselageStation::oval(-0.35, 0.10, 0.68, 0.54, 0.56, 2.25),
                FuselageStation::oval(-2.85, 0.12, 0.34, 0.26, 0.26, 2.1).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-4.15, 0.16, 0.08, 0.08, 0.06, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 16, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 2.35, 1.15, 62.0, 4, SurfaceMaterial::Glazing);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 1.55,
                    y_root: 0.78,
                    z_root: 0.45,
                    root_chord: 1.62,
                    z_kink: 2.5,
                    kink_sweep: 0.0,
                    kink_chord: 1.56,
                    z_tip: 5.5,
                    tip_sweep: 0.22,
                    tip_chord: 1.15,
                    dihedral_rise: 0.18,
                    root_tc: 0.13,
                    tip_tc: 0.11,
                    camber: 0.022,
                    flap_fairings: 0,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            // Wing struts + fixed tricycle gear + wheel pants
            for s in [-1.0_f32, 1.0] {
                b.seg([0.55, -0.38, s * 0.50], [0.82, 0.84, s * 2.85], EdgeKind::Structural);
                b.seg([0.05, -0.44, s * 0.42], [-0.15, -1.28, s * 1.18], EdgeKind::Structural);
                add_gear_sponson(&mut b, -0.15, -1.32, s * 1.18, 0.58, 0.20, 0.13, SurfaceMaterial::HullAccent);
            }
            b.seg([2.95, -0.42, 0.0], [3.05, -1.26, 0.0], EdgeKind::Structural);
            add_gear_sponson(&mut b, 3.05, -1.30, 0.0, 0.48, 0.18, 0.12, SurfaceMaterial::HullAccent);
            add_single_empennage(
                &mut b,
                -2.65,
                0.28,
                1.55,
                0.68,
                1.78,
                0.85,
                -3.05,
                0.22,
                1.82,
                1.08,
                0.65,
                0.22,
                0.0,
                true,
                SurfaceMaterial::HullAccent,
                SurfaceMaterial::Composite,
            );
            // Animated nose propeller
            let v_start = b.vert_count();
            add_propeller_disc(&mut b, 4.12, -0.05, 0.0, 0.96, 2, false);
            spin_axis = Some((Vec3::new(4.12, -0.05, 0.0), Vec3::X));
            spin_vert_start = v_start;
            spin_speed_rad = 18.0;
            ("CESSNA 172 / GA", "SINGLE-ENGINE PROP · 8.3×11.0m", 11.0)
        }

        // ====================================================================
        // MILITARY FIGHTERS (6)
        // ====================================================================
        WireframeKind::FighterF35 => {
            // F-35A Lightning II: 15.7m L × 10.7m Span — chined stealth body, DSI intakes, single nozzle, canted twin tails
            let fus = [
                FuselageStation::chined(7.85, 0.0, 0.04, 0.04, 0.04, 0.25),
                FuselageStation::chined(6.0, 0.05, 0.36, 0.32, 0.56, 0.40),
                FuselageStation::chined(3.6, 0.18, 0.62, 0.52, 0.98, 0.46).with_ring(EdgeKind::Detail),
                FuselageStation::chined(0.6, 0.18, 0.72, 0.62, 1.38, 0.42),
                FuselageStation::chined(-3.8, 0.12, 0.66, 0.58, 1.35, 0.38).with_ring(EdgeKind::Detail),
                FuselageStation::chined(-6.6, 0.06, 0.52, 0.48, 0.66, 0.15),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 20, 0.0, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
            add_bubble_canopy(&mut b, 5.15, 3.15, 0.85, 0.54, 0.92, 0.52, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                add_intake_duct(&mut b, 3.35, 0.45, 0.04, s * 1.12, 0.68, 0.62, SurfaceMaterial::HullDark);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 1.4,
                    y_root: 0.08,
                    z_root: 1.08,
                    root_chord: 5.1,
                    z_kink: 3.1,
                    kink_sweep: 1.6,
                    kink_chord: 3.4,
                    z_tip: 5.35,
                    tip_sweep: 3.4,
                    tip_chord: 1.65,
                    dihedral_rise: 0.0,
                    root_tc: 0.065,
                    tip_tc: 0.045,
                    camber: 0.006,
                    flap_fairings: 0,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::HullDark,
                SurfaceMaterial::Steel,
            );
            // Horizontal stabilators
            for s in [-1.0_f32, 1.0] {
                let hs = [
                    AirfoilStation::wing(-4.4, 0.06, s * 0.85, 2.7, 0.055, 0.0),
                    AirfoilStation::wing(-6.1, 0.06, s * 3.4, 1.35, 0.045, 0.0),
                ];
                add_airfoil_loft(&mut b, &hs, SurfaceMaterial::HullDark, EdgeKind::Silhouette, false);
            }
            add_twin_fins(&mut b, -3.55, 0.48, 0.92, 3.25, 1.55, 2.85, 2.0, 1.35, SurfaceMaterial::HullDark);
            add_afterburner_nozzle(&mut b, -6.55, 1.3, 0.06, 0.0, 0.58, 0.46);
            ("F-35A LIGHTNING II", "5TH-GEN STEALTH FIGHTER · 15.7×10.7m", 15.7)
        }

        WireframeKind::FighterF22 => {
            // F-22A Raptor: 18.9m L × 13.6m Span — diamond wing, caret intakes, canted twin tails, TWIN 2D vectoring nozzles!
            let fus = [
                FuselageStation::chined(9.45, 0.0, 0.04, 0.04, 0.04, 0.28),
                FuselageStation::chined(7.2, 0.06, 0.42, 0.36, 0.68, 0.42),
                FuselageStation::chined(4.4, 0.16, 0.72, 0.56, 1.18, 0.52).with_ring(EdgeKind::Detail),
                FuselageStation::chined(0.8, 0.16, 0.80, 0.66, 1.82, 0.46),
                FuselageStation::chined(-4.8, 0.12, 0.72, 0.62, 1.88, 0.40).with_ring(EdgeKind::Detail),
                FuselageStation::chined(-7.9, 0.08, 0.58, 0.50, 1.65, 0.28),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 20, 0.0, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
            add_bubble_canopy(&mut b, 6.2, 3.8, 1.1, 0.64, 0.98, 0.58, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                add_intake_duct(&mut b, 3.65, 0.4, 0.02, s * 1.48, 0.82, 0.86, SurfaceMaterial::HullDark);
                // Twin 2D rectangular thrust-vectoring nozzles (split from single-engine F-35!)
                add_2d_vectoring_nozzle(&mut b, -7.8, 1.65, 0.08, s * 0.74, 0.66, 1.06);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 1.8,
                    y_root: 0.10,
                    z_root: 1.45,
                    root_chord: 6.4,
                    z_kink: 4.0,
                    kink_sweep: 2.8,
                    kink_chord: 3.9,
                    z_tip: 6.78,
                    tip_sweep: 5.1,
                    tip_chord: 1.45,
                    dihedral_rise: 0.0,
                    root_tc: 0.058,
                    tip_tc: 0.04,
                    camber: 0.004,
                    flap_fairings: 0,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::HullDark,
                SurfaceMaterial::Steel,
            );
            for s in [-1.0_f32, 1.0] {
                let hs = [
                    AirfoilStation::wing(-5.2, 0.06, s * 1.38, 3.3, 0.05, 0.0),
                    AirfoilStation::wing(-7.3, 0.06, s * 4.45, 1.5, 0.04, 0.0),
                ];
                add_airfoil_loft(&mut b, &hs, SurfaceMaterial::HullDark, EdgeKind::Silhouette, false);
            }
            add_twin_fins(&mut b, -4.1, 0.56, 1.42, 3.95, 1.78, 3.35, 2.35, 1.58, SurfaceMaterial::HullDark);
            ("F-22A RAPTOR", "AIR DOMINANCE STEALTH · 18.9×13.6m", 18.9)
        }

        WireframeKind::FighterF16 => {
            // F-16C Viper: 15.0m L × 9.5m Span — chin intake, bubble canopy, LEX strakes, wingtip rails
            let fus = [
                FuselageStation::oval(7.5, -0.08, 0.03, 0.03, 0.03, 2.0),
                FuselageStation::oval(5.2, -0.02, 0.42, 0.38, 0.46, 2.0),
                FuselageStation::oval(2.4, 0.0, 0.62, 0.52, 0.78, 2.1).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-2.8, 0.0, 0.60, 0.52, 0.80, 2.1),
                FuselageStation::oval(-6.2, 0.0, 0.48, 0.44, 0.56, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 18, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            add_intake_duct(&mut b, 3.85, 0.25, -0.58, 0.0, 0.56, 0.92, SurfaceMaterial::Composite);
            add_bubble_canopy(&mut b, 4.4, 2.2, -0.25, 0.48, 0.92, 0.46, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                // Forward LEX strakes
                let lex = [
                    AirfoilStation::wing(3.6, 0.02, s * 0.46, 2.4, 0.06, 0.0),
                    AirfoilStation::wing(0.8, 0.02, s * 1.32, 1.8, 0.05, 0.0),
                ];
                add_airfoil_loft(&mut b, &lex, SurfaceMaterial::Composite, EdgeKind::Silhouette, false);
                let hs = [
                    AirfoilStation::wing(-4.2, 0.0, s * 0.56, 2.4, 0.05, 0.0),
                    AirfoilStation::wing(-5.9, -0.08, s * 2.85, 1.15, 0.04, 0.0),
                ];
                add_airfoil_loft(&mut b, &hs, SurfaceMaterial::Composite, EdgeKind::Silhouette, false);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 1.2,
                    y_root: 0.0,
                    z_root: 0.72,
                    root_chord: 4.8,
                    z_kink: 2.5,
                    kink_sweep: 1.4,
                    kink_chord: 3.0,
                    z_tip: 4.72,
                    tip_sweep: 2.65,
                    tip_chord: 1.15,
                    dihedral_rise: 0.0,
                    root_tc: 0.055,
                    tip_tc: 0.04,
                    camber: 0.008,
                    flap_fairings: 0,
                    wingtip: WingtipStyle::TipRail {
                        length: 2.55,
                        radius: 0.085,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            add_single_empennage(
                &mut b,
                -3.2,
                0.45,
                3.4,
                1.45,
                3.75,
                2.1,
                -4.2,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                true,
                SurfaceMaterial::HullDark,
                SurfaceMaterial::Composite,
            );
            add_afterburner_nozzle(&mut b, -6.15, 1.35, 0.0, 0.0, 0.46, 0.36);
            ("F-16C VIPER", "MULTIROLE FIGHTER · 15.0×9.5m", 15.0)
        }

        WireframeKind::FighterF15 => {
            // F-15E Strike Eagle: 19.4m L × 13.1m Span — boxy side intakes, upright twin vertical tails, twin nozzles
            let fus = [
                FuselageStation::oval(9.7, -0.04, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(6.4, 0.02, 0.56, 0.52, 0.62, 2.05),
                FuselageStation::oval(2.8, 0.12, 0.80, 0.66, 0.92, 2.25).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-4.2, 0.10, 0.78, 0.66, 1.56, 2.5),
                FuselageStation::oval(-8.3, 0.04, 0.64, 0.56, 1.52, 2.3),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 18, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            add_bubble_canopy(&mut b, 6.2, 3.6, 0.2, 0.62, 1.08, 0.58, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                add_intake_duct(&mut b, 3.6, -5.2, 0.06, s * 1.48, 1.06, 0.92, SurfaceMaterial::Composite);
                add_afterburner_nozzle(&mut b, -8.25, 1.45, 0.04, s * 0.78, 0.56, 0.44);
                let hs = [
                    AirfoilStation::wing(-5.2, 0.0, s * 1.38, 3.6, 0.055, 0.0),
                    AirfoilStation::wing(-7.5, 0.0, s * 4.35, 1.55, 0.045, 0.0),
                ];
                add_airfoil_loft(&mut b, &hs, SurfaceMaterial::Composite, EdgeKind::Silhouette, false);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 1.5,
                    y_root: 0.24,
                    z_root: 1.48,
                    root_chord: 6.4,
                    z_kink: 3.8,
                    kink_sweep: 2.3,
                    kink_chord: 4.1,
                    z_tip: 6.55,
                    tip_sweep: 4.65,
                    tip_chord: 1.95,
                    dihedral_rise: 0.0,
                    root_tc: 0.06,
                    tip_tc: 0.042,
                    camber: 0.006,
                    flap_fairings: 0,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            // Upright twin tails (distinct from canted F/A-18!)
            add_twin_fins(&mut b, -4.4, 0.66, 1.42, 4.05, 1.85, 3.85, 1.95, 0.14, SurfaceMaterial::HullDark);
            ("F-15E STRIKE EAGLE", "HEAVY TWIN-TAIL FIGHTER · 19.4×13.1m", 19.4)
        }

        WireframeKind::FighterF18 => {
            // F/A-18E/F Super Hornet: 18.3m L × 13.6m Span — dramatic sweeping LEX, canted twin tails, wingtip rails!
            let fus = [
                FuselageStation::oval(9.15, -0.05, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(6.0, 0.02, 0.48, 0.46, 0.52, 2.05),
                FuselageStation::oval(2.4, 0.10, 0.68, 0.58, 0.86, 2.2).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-4.2, 0.08, 0.66, 0.58, 1.38, 2.35),
                FuselageStation::oval(-7.8, 0.04, 0.56, 0.50, 1.34, 2.2),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 18, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            add_bubble_canopy(&mut b, 5.8, 3.4, 0.3, 0.54, 0.98, 0.52, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                // Iconic sweeping F/A-18 Leading-Edge Extensions (LEX)
                let lex = [
                    AirfoilStation::wing(5.2, 0.10, s * 0.52, 3.6, 0.06, 0.0),
                    AirfoilStation::wing(1.5, 0.08, s * 1.62, 3.2, 0.055, 0.0),
                ];
                add_airfoil_loft(&mut b, &lex, SurfaceMaterial::Composite, EdgeKind::Silhouette, false);
                // Swept cheek intakes under LEX
                add_intake_duct(&mut b, 2.8, -4.6, -0.18, s * 1.18, 0.78, 0.76, SurfaceMaterial::Composite);
                add_afterburner_nozzle(&mut b, -7.75, 1.4, 0.04, s * 0.64, 0.48, 0.38);
                let hs = [
                    AirfoilStation::wing(-4.9, 0.0, s * 1.22, 3.3, 0.05, 0.0),
                    AirfoilStation::wing(-6.8, -0.14, s * 4.25, 1.35, 0.04, 0.0),
                ];
                add_airfoil_loft(&mut b, &hs, SurfaceMaterial::Composite, EdgeKind::Silhouette, false);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 1.4,
                    y_root: 0.08,
                    z_root: 1.25,
                    root_chord: 4.8,
                    z_kink: 3.9,
                    kink_sweep: 1.45,
                    kink_chord: 3.2,
                    z_tip: 6.8,
                    tip_sweep: 2.95,
                    tip_chord: 1.45,
                    dihedral_rise: -0.15,
                    root_tc: 0.055,
                    tip_tc: 0.04,
                    camber: 0.005,
                    flap_fairings: 0,
                    wingtip: WingtipStyle::TipRail {
                        length: 2.85,
                        radius: 0.09,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            // Strongly outward-canted F/A-18 twin tails (split from upright F-15!)
            add_twin_fins(&mut b, -3.55, 0.56, 1.05, 3.35, 1.62, 3.45, 2.0, 1.42, SurfaceMaterial::HullDark);
            ("F/A-18E/F SUPER HORNET", "CARRIER MULTIROLE · 18.3×13.6m", 18.3)
        }

        WireframeKind::FighterTyphoon => {
            // Eurofighter Typhoon / Rafale / Gripen: 16.0m L × 11.0m Span — close-coupled canards + full cranked delta
            let fus = [
                FuselageStation::oval(8.0, -0.06, 0.03, 0.03, 0.03, 2.0),
                FuselageStation::oval(5.4, 0.0, 0.44, 0.40, 0.48, 2.05),
                FuselageStation::oval(1.6, 0.02, 0.68, 0.58, 0.88, 2.15).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-4.2, 0.0, 0.64, 0.56, 0.96, 2.15),
                FuselageStation::oval(-6.8, 0.0, 0.52, 0.46, 0.88, 2.1),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 18, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            add_intake_duct(&mut b, 2.6, -2.5, -0.58, 0.0, 0.56, 1.38, SurfaceMaterial::Composite);
            add_bubble_canopy(&mut b, 4.8, 2.6, 0.0, 0.52, 0.92, 0.46, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                // Close-coupled foreplane canards
                let canard = [
                    AirfoilStation::wing(4.5, 0.22, s * 0.48, 1.55, 0.055, 0.0),
                    AirfoilStation::wing(3.1, 0.22, s * 2.48, 0.48, 0.04, 0.0),
                ];
                add_airfoil_loft(&mut b, &canard, SurfaceMaterial::Composite, EdgeKind::Accent, false);
                add_afterburner_nozzle(&mut b, -6.75, 1.25, 0.0, s * 0.44, 0.38, 0.32);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 1.4,
                    y_root: -0.10,
                    z_root: 0.78,
                    root_chord: 7.4,
                    z_kink: 3.1,
                    kink_sweep: 3.3,
                    kink_chord: 3.9,
                    z_tip: 5.5,
                    tip_sweep: 6.2,
                    tip_chord: 1.02,
                    dihedral_rise: 0.0,
                    root_tc: 0.055,
                    tip_tc: 0.038,
                    camber: 0.004,
                    flap_fairings: 0,
                    wingtip: WingtipStyle::TipRail {
                        length: 2.2,
                        radius: 0.08,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullAccent,
            );
            add_single_empennage(
                &mut b,
                -3.2,
                0.56,
                3.6,
                1.25,
                3.75,
                2.35,
                -4.5,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                true,
                SurfaceMaterial::HullDark,
                SurfaceMaterial::Composite,
            );
            ("TYPHOON / RAFALE", "CANARD-DELTA FIGHTER · 16.0×11.0m", 16.0)
        }

        // ====================================================================
        // SPECIAL MISSION, BOMBERS, UAVs & AIRLIFTERS (8)
        // ====================================================================
        WireframeKind::MilitaryAwacs => {
            // E-3 Sentry AWACS: 46.6m L × 44.4m Span — 4 engines + ANIMATED rotating dorsal 9.1m rotodome!
            let fus = [
                FuselageStation::oval(23.3, -0.35, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(21.8, -0.18, 0.96, 0.92, 0.96, 2.02),
                FuselageStation::oval(19.6, -0.02, 1.72, 1.66, 1.68, 2.06).with_ring(EdgeKind::Detail),
                FuselageStation::oval(16.8, 0.0, 1.98, 1.92, 1.90, 2.10),
                FuselageStation::oval(-13.5, 0.0, 1.98, 1.92, 1.90, 2.10),
                FuselageStation::oval(-19.5, 0.42, 1.15, 0.98, 0.98, 2.04).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-23.3, 0.78, 0.20, 0.18, 0.18, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 22, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 20.5, 18.8, 42.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 5.2, -5.0, -1.60, 0.96, 0.85, 2.32, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 4.2,
                    y_root: -1.12,
                    z_root: 1.82,
                    root_chord: 9.6,
                    z_kink: 8.6,
                    kink_sweep: 5.1,
                    kink_chord: 5.6,
                    z_tip: 22.2,
                    tip_sweep: 13.8,
                    tip_chord: 2.35,
                    dihedral_rise: 2.15,
                    root_tc: 0.125,
                    tip_tc: 0.08,
                    camber: 0.02,
                    flap_fairings: 3,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullDark,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(&mut b, 4.6, -2.05, s * 7.25, 4.2, 1.02, Some((2.2, -0.78, s * 7.25)), false, SurfaceMaterial::Steel);
                add_turbofan_nacelle(&mut b, -0.4, -1.45, s * 13.8, 4.0, 0.98, Some((-2.6, -0.25, s * 13.8)), false, SurfaceMaterial::Steel);
            }
            add_single_empennage(
                &mut b,
                -14.2,
                1.12,
                8.2,
                2.8,
                9.6,
                6.2,
                -17.8,
                0.82,
                7.9,
                4.8,
                1.6,
                3.4,
                0.95,
                false,
                SurfaceMaterial::HullDark,
                SurfaceMaterial::Composite,
            );
            let v_start = add_dorsal_rotodome(&mut b, -6.2, 1.92, 6.2, 4.55, 1.45);
            spin_axis = Some((Vec3::new(-6.2, 6.2, 0.0), Vec3::Y));
            spin_vert_start = v_start;
            spin_speed_rad = 1.05;
            ("E-3 SENTRY AWACS", "ROTATING ROTODOME · 46.6×44.4m", 46.6)
        }

        WireframeKind::MilitaryAwacsWedgetail => {
            // E-7A Wedgetail / E-737: 33.6m L × 35.8m Span — B737 airframe + FIXED dorsal MESA radar plank!
            let fus = [
                FuselageStation::oval(16.8, -0.36, 0.04, 0.04, 0.04, 2.0),
                FuselageStation::oval(15.6, -0.20, 0.88, 0.82, 0.92, 2.0),
                FuselageStation::oval(14.1, -0.04, 1.56, 1.48, 1.56, 2.0).with_ring(EdgeKind::Detail),
                FuselageStation::oval(12.2, 0.0, 1.88, 1.88, 1.88, 2.08),
                FuselageStation::oval(-8.2, 0.0, 1.88, 1.88, 1.88, 2.08),
                FuselageStation::oval(-13.2, 0.44, 1.15, 0.96, 1.02, 2.0).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-16.8, 0.78, 0.16, 0.14, 0.14, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 22, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 14.55, 13.05, 42.0, 6, SurfaceMaterial::Glazing);
            add_wing_body_fairing(&mut b, 4.4, -4.2, -1.50, 0.92, 0.80, 2.22, SurfaceMaterial::Composite);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 3.6,
                    y_root: -1.08,
                    z_root: 1.78,
                    root_chord: 7.2,
                    z_kink: 5.8,
                    kink_sweep: 2.35,
                    kink_chord: 4.1,
                    z_tip: 17.4,
                    tip_sweep: 8.6,
                    tip_chord: 1.42,
                    dihedral_rise: 1.85,
                    root_tc: 0.13,
                    tip_tc: 0.08,
                    camber: 0.022,
                    flap_fairings: 3,
                    wingtip: WingtipStyle::CantedWinglet {
                        height: 2.45,
                        sweep: 1.15,
                        out_cant: 0.55,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullDark,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(&mut b, 4.1, -2.22, s * 4.85, 3.85, 1.06, Some((2.5, -1.0, s * 4.85)), false, SurfaceMaterial::Steel);
            }
            add_single_empennage(
                &mut b,
                -8.8,
                1.05,
                6.6,
                2.25,
                7.65,
                5.3,
                -11.8,
                0.78,
                7.15,
                3.8,
                1.35,
                2.8,
                0.92,
                true,
                SurfaceMaterial::HullDark,
                SurfaceMaterial::Composite,
            );
            // Fixed dorsal MESA "top-hat" phased-array plank (distinct split from E-3 rotodome!)
            add_dorsal_mesa_array(&mut b, -3.2, 1.88, 10.6, 2.95, 1.05, 2.45);
            ("E-7A WEDGETAIL AEW&C", "DORSAL MESA ARRAY · 33.6×35.8m", 35.8)
        }

        WireframeKind::MilitaryBomberB2 => {
            // B-2 Spirit / B-21 Raider: 21.0m L × 52.4m Span — W-sawtooth stealth flying wing
            add_stealth_flying_wing(&mut b, 52.4, 10.5, -10.5, 3.85);
            ("B-2 SPIRIT / B-21", "STEALTH FLYING WING · 52.4m SPAN", 52.4)
        }

        WireframeKind::MilitaryUavReaper => {
            // MQ-9 Reaper: 11.0m L × 20.1m Span — SATCOM nose, chin ball, straight wing, V-tail, animated rear pusher prop!
            let fus = [
                FuselageStation::oval(5.5, 0.04, 0.05, 0.05, 0.05, 2.0),
                FuselageStation::oval(4.45, 0.16, 0.70, 0.56, 0.58, 2.1).with_ring(EdgeKind::Detail),
                FuselageStation::oval(2.2, 0.02, 0.52, 0.48, 0.54, 2.1),
                FuselageStation::oval(-1.8, 0.02, 0.46, 0.44, 0.46, 2.05),
                FuselageStation::oval(-4.8, 0.12, 0.28, 0.26, 0.26, 2.0).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-5.45, 0.12, 0.14, 0.14, 0.14, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 18, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            b.add_sphere(4.15, -0.52, 0.0, 0.30, 12, 6, SurfaceMaterial::Glazing, EdgeKind::Accent);
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 0.65,
                    y_root: 0.20,
                    z_root: 0.42,
                    root_chord: 1.32,
                    z_kink: 4.5,
                    kink_sweep: 0.35,
                    kink_chord: 1.02,
                    z_tip: 10.05,
                    tip_sweep: 0.85,
                    tip_chord: 0.55,
                    dihedral_rise: 0.35,
                    root_tc: 0.12,
                    tip_tc: 0.09,
                    camber: 0.02,
                    flap_fairings: 0,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullDark,
            );
            // Upward V-tail + ventral stabilizer fin
            add_twin_fins(&mut b, -3.2, 0.16, 0.20, 1.4, 0.78, 2.05, 1.15, 2.25, SurfaceMaterial::Composite);
            add_airfoil_loft(
                &mut b,
                &[
                    AirfoilStation::fin(-3.65, -0.10, 0.0, 1.05, 0.07),
                    AirfoilStation::fin(-4.35, -1.25, 0.0, 0.45, 0.05),
                ],
                SurfaceMaterial::HullDark,
                EdgeKind::Structural,
                false,
            );
            let v_start = b.vert_count();
            add_propeller_disc(&mut b, -5.58, 0.12, 0.0, 1.38, 3, true);
            spin_axis = Some((Vec3::new(-5.58, 0.12, 0.0), Vec3::X));
            spin_vert_start = v_start;
            spin_speed_rad = 14.0;
            ("MQ-9 REAPER UAV", "MALE TURBOPROP UAV · 11.0×20.1m", 20.1)
        }

        WireframeKind::MilitaryUavGlobalHawk => {
            // RQ-4 Global Hawk / MQ-4C Triton: 14.5m L × 39.9m Span — whale SATCOM nose, DORSAL JET pod, ultra-high-aspect wing, V-tail!
            let fus = [
                FuselageStation::oval(7.25, 0.05, 0.06, 0.06, 0.06, 2.0),
                FuselageStation::oval(5.8, 0.34, 1.16, 0.72, 0.88, 2.15).with_ring(EdgeKind::Detail),
                FuselageStation::oval(3.2, 0.12, 0.82, 0.68, 0.78, 2.1),
                FuselageStation::oval(-1.8, 0.0, 0.68, 0.62, 0.68, 2.1),
                FuselageStation::oval(-5.6, 0.10, 0.48, 0.42, 0.46, 2.0).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-7.25, 0.18, 0.16, 0.14, 0.14, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 20, 0.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            // Under-nose sensor fairing
            add_gear_sponson(&mut b, 4.9, -0.58, 0.0, 2.2, 0.32, 0.36, SurfaceMaterial::Glazing);
            // Dorsal Rolls-Royce AE 3007 turbofan engine pod (distinct split from prop MQ-9!)
            add_turbofan_nacelle(
                &mut b,
                -1.8,
                1.08,
                0.0,
                4.2,
                0.56,
                Some((-3.4, 0.32, 0.0)),
                false,
                SurfaceMaterial::WhiteDome,
            );
            // Ultra-high-aspect 39.9m reconnaissance glider wing
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 1.05,
                    y_root: -0.18,
                    z_root: 0.60,
                    root_chord: 2.25,
                    z_kink: 8.5,
                    kink_sweep: 0.85,
                    kink_chord: 1.62,
                    z_tip: 19.95,
                    tip_sweep: 2.15,
                    tip_chord: 0.72,
                    dihedral_rise: 1.55,
                    root_tc: 0.13,
                    tip_tc: 0.09,
                    camber: 0.024,
                    flap_fairings: 0,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::WhiteDome,
                SurfaceMaterial::HullDark,
            );
            add_twin_fins(&mut b, -4.6, 0.36, 0.32, 2.15, 0.95, 2.85, 1.85, 3.05, SurfaceMaterial::WhiteDome);
            ("RQ-4 GLOBAL HAWK / TRITON", "HALE JET UAV · 14.5×39.9m", 39.9)
        }

        WireframeKind::MilitaryTransportC17 => {
            // C-17 Globemaster III: 53.0m L × 51.7m Span — fat boxy high-wing jet, sponsons, upswept ramp, 4 jets, winglets, T-tail
            let fus = [
                FuselageStation::oval(26.5, -0.32, 0.06, 0.06, 0.06, 2.0),
                FuselageStation::oval(24.6, -0.05, 1.88, 1.78, 1.86, 2.15),
                FuselageStation::oval(21.4, 0.05, 3.25, 2.95, 3.12, 2.45).with_ring(EdgeKind::Detail),
                FuselageStation::oval(15.5, 0.0, 3.65, 3.45, 3.43, 2.65),
                FuselageStation::oval(-10.5, 0.0, 3.65, 3.45, 3.43, 2.65),
                FuselageStation::oval(-17.8, 1.25, 2.85, 2.05, 2.52, 2.45).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-24.2, 2.45, 1.35, 1.05, 1.15, 2.15),
                FuselageStation::oval(-26.5, 2.85, 0.42, 0.38, 0.40, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 22, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 23.0, 20.6, 44.0, 6, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                add_gear_sponson(&mut b, 0.4, -2.05, s * 3.55, 11.8, 1.25, 1.05, SurfaceMaterial::HullDark);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 8.6,
                    y_root: 2.85,
                    z_root: 2.95,
                    root_chord: 11.8,
                    z_kink: 10.6,
                    kink_sweep: 4.5,
                    kink_chord: 7.4,
                    z_tip: 25.4,
                    tip_sweep: 12.6,
                    tip_chord: 3.15,
                    dihedral_rise: -1.15,
                    root_tc: 0.135,
                    tip_tc: 0.09,
                    camber: 0.022,
                    flap_fairings: 4,
                    wingtip: WingtipStyle::CantedWinglet {
                        height: 2.95,
                        sweep: 1.45,
                        out_cant: 0.65,
                    },
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullDark,
            );
            for s in [-1.0_f32, 1.0] {
                add_turbofan_nacelle(&mut b, 7.6, 0.85, s * 8.6, 5.4, 1.38, Some((5.0, 2.35, s * 8.6)), false, SurfaceMaterial::Steel);
                add_turbofan_nacelle(&mut b, 2.4, 0.45, s * 15.6, 5.2, 1.34, Some((-0.2, 1.95, s * 15.6)), false, SurfaceMaterial::Steel);
            }
            add_single_empennage(
                &mut b,
                -15.6,
                3.25,
                11.8,
                5.4,
                13.8,
                8.2,
                -21.2,
                16.6,
                9.9,
                5.6,
                2.4,
                3.8,
                -0.4,
                true,
                SurfaceMaterial::HullDark,
                SurfaceMaterial::Composite,
            );
            ("C-17 GLOBEMASTER III", "STRATEGIC JET AIRLIFTER · 53.0×51.7m", 53.0)
        }

        WireframeKind::MilitaryTransportA400M => {
            // Airbus A400M Atlas: 45.1m L × 42.4m Span — high SWEPT wing, 4× 8-blade scimitar turboprops, tall swept T-tail!
            let fus = [
                FuselageStation::oval(22.55, -0.35, 0.05, 0.05, 0.05, 2.0),
                FuselageStation::oval(20.9, -0.10, 1.55, 1.42, 1.52, 2.15),
                FuselageStation::oval(18.2, 0.05, 2.65, 2.45, 2.58, 2.45).with_ring(EdgeKind::Detail),
                FuselageStation::oval(12.5, 0.0, 2.92, 2.75, 2.82, 2.65),
                FuselageStation::oval(-8.5, 0.0, 2.92, 2.75, 2.82, 2.65),
                FuselageStation::oval(-15.5, 1.05, 2.18, 1.65, 1.98, 2.40).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-20.8, 2.15, 1.05, 0.85, 0.90, 2.15),
                FuselageStation::oval(-22.55, 2.45, 0.35, 0.30, 0.32, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 22, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 19.6, 17.5, 44.0, 6, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                add_gear_sponson(&mut b, 0.2, -1.78, s * 2.88, 9.6, 1.02, 0.92, SurfaceMaterial::HullDark);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 6.8,
                    y_root: 2.38,
                    z_root: 2.35,
                    root_chord: 8.6,
                    z_kink: 8.8,
                    kink_sweep: 2.8,
                    kink_chord: 6.0,
                    z_tip: 21.2,
                    tip_sweep: 8.2,
                    tip_chord: 2.85,
                    dihedral_rise: -0.75,
                    root_tc: 0.14,
                    tip_tc: 0.095,
                    camber: 0.022,
                    flap_fairings: 3,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullDark,
            );
            // 4× 8-blade swept scimitar TP400 turboprops (distinct split from 4-jet C-17!)
            for s in [-1.0_f32, 1.0] {
                add_turboprop_assembly(&mut b, 7.6, 1.98, s * 7.2, 6.2, 0.88, 2.66, 8, true, SurfaceMaterial::HullDark);
                add_turboprop_assembly(&mut b, 4.9, 1.62, s * 13.4, 5.8, 0.84, 2.66, 8, true, SurfaceMaterial::HullDark);
            }
            add_single_empennage(
                &mut b,
                -13.2,
                2.65,
                8.8,
                4.1,
                11.8,
                6.2,
                -18.2,
                14.1,
                9.5,
                4.6,
                2.1,
                3.2,
                -0.3,
                true,
                SurfaceMaterial::HullDark,
                SurfaceMaterial::Composite,
            );
            ("A400M ATLAS", "4-TURBOPROP T-TAIL AIRLIFTER · 45.1×42.4m", 45.1)
        }

        WireframeKind::MilitaryTransportC130 => {
            // C-130J Hercules: 29.8m L × 40.4m Span — boxy cargo body, high dead-straight wing, 4 turboprops
            let fus = [
                FuselageStation::oval(14.9, -0.32, 0.05, 0.05, 0.05, 2.0),
                FuselageStation::oval(13.6, -0.10, 1.25, 1.15, 1.22, 2.2),
                FuselageStation::oval(11.4, 0.0, 2.05, 1.88, 1.92, 2.65).with_ring(EdgeKind::Detail),
                FuselageStation::oval(7.0, 0.0, 2.05, 1.92, 1.92, 2.75),
                FuselageStation::oval(-5.5, 0.0, 2.05, 1.92, 1.92, 2.75),
                FuselageStation::oval(-10.8, 0.92, 1.38, 1.05, 1.22, 2.35).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-14.9, 1.65, 0.42, 0.35, 0.36, 2.1),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 20, 0.0, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 12.6, 10.9, 48.0, 6, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                add_gear_sponson(&mut b, -0.6, -1.35, s * 1.98, 6.8, 0.72, 0.62, SurfaceMaterial::HullDark);
            }
            add_supercritical_wings(
                &mut b,
                WingSpec {
                    x_root_le: 2.6,
                    y_root: 1.72,
                    z_root: 1.55,
                    root_chord: 4.95,
                    z_kink: 8.5,
                    kink_sweep: 0.25,
                    kink_chord: 4.45,
                    z_tip: 20.2,
                    tip_sweep: 1.15,
                    tip_chord: 2.55,
                    dihedral_rise: 0.25,
                    root_tc: 0.15,
                    tip_tc: 0.11,
                    camber: 0.02,
                    flap_fairings: 2,
                    wingtip: WingtipStyle::None,
                },
                SurfaceMaterial::Composite,
                SurfaceMaterial::HullDark,
            );
            for s in [-1.0_f32, 1.0] {
                add_turboprop_assembly(&mut b, 4.9, 1.28, s * 5.8, 4.8, 0.74, 2.06, 6, false, SurfaceMaterial::HullDark);
                add_turboprop_assembly(&mut b, 4.6, 1.28, s * 11.4, 4.6, 0.72, 2.06, 6, false, SurfaceMaterial::HullDark);
            }
            add_single_empennage(
                &mut b,
                -8.6,
                1.82,
                6.2,
                2.55,
                8.85,
                2.45,
                -11.8,
                1.52,
                8.05,
                3.65,
                1.65,
                0.75,
                0.0,
                true,
                SurfaceMaterial::HullDark,
                SurfaceMaterial::Composite,
            );
            ("C-130J HERCULES", "TACTICAL TURBOPROP · 29.8×40.4m", 40.4)
        }

        // ====================================================================
        // ROTORCRAFT (2)
        // ====================================================================
        WireframeKind::HeliUtility => {
            // UH-60 Black Hawk / H145 / AW139: 19.8m overall × 16.4m rotor dia
            let fus = [
                FuselageStation::oval(6.3, -0.34, 0.06, 0.06, 0.06, 2.0),
                FuselageStation::oval(5.2, -0.14, 0.92, 0.78, 0.98, 2.2),
                FuselageStation::oval(3.2, 0.02, 1.25, 1.15, 1.24, 2.4).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-0.4, 0.02, 1.22, 1.12, 1.22, 2.4),
                FuselageStation::oval(-2.8, 0.25, 0.68, 0.58, 0.62, 2.2).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-9.1, 0.95, 0.24, 0.22, 0.22, 2.0),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 18, 0.0, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 5.4, 3.6, 58.0, 4, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                // Roof turboshaft pods
                add_gear_sponson(&mut b, 1.5, 1.24, s * 0.62, 3.4, 0.42, 0.42, SurfaceMaterial::Steel);
                // Landing skids + cross tubes
                b.seg([4.6, -1.78, s * 1.38], [-1.2, -1.78, s * 1.38], EdgeKind::Silhouette);
                b.seg([4.6, -1.78, s * 1.38], [5.25, -1.32, s * 1.38], EdgeKind::Structural);
                b.seg([3.4, -0.92, s * 0.85], [3.4, -1.78, s * 1.38], EdgeKind::Structural);
                b.seg([0.0, -0.92, s * 0.85], [0.0, -1.78, s * 1.38], EdgeKind::Structural);
                // Tail horizontal stabilizer
                let hs = [
                    AirfoilStation::wing(-7.3, 0.82, 0.0, 1.35, 0.08, 0.0),
                    AirfoilStation::wing(-7.8, 0.85, s * 2.15, 0.85, 0.06, 0.0),
                ];
                add_airfoil_loft(&mut b, &hs, SurfaceMaterial::HullDark, EdgeKind::Silhouette, false);
            }
            // Swept tail fin + canted 4-blade tail rotor
            add_airfoil_loft(
                &mut b,
                &[
                    AirfoilStation::fin(-7.9, 0.90, 0.0, 1.32, 0.11),
                    AirfoilStation::fin(-8.9, 3.25, 0.0, 0.82, 0.09),
                ],
                SurfaceMaterial::HullDark,
                EdgeKind::Silhouette,
                false,
            );
            // Tail rotor blades + ring (in XY plane at z = +0.42)
            for k in 0..4 {
                let a = (k as f32 / 4.0) * TAU;
                b.seg([-9.1, 2.85, 0.42], [-9.1 + 1.55 * a.cos(), 2.85 + 1.55 * a.sin(), 0.42], EdgeKind::Accent);
            }
            let tr: Vec<[f32; 3]> = (0..16)
                .map(|i| {
                    let a = (i as f32 / 16.0) * TAU;
                    [-9.1 + 1.55 * a.cos(), 2.85 + 1.55 * a.sin(), 0.42]
                })
                .collect();
            b.loop_pts(&tr, EdgeKind::Detail);
            // Rotor mast
            b.add_cylinder_frustum(1.65, 0.0, 1.15, 2.48, 0.24, 0.18, 10, SurfaceMaterial::Steel, EdgeKind::Silhouette, 2, true, true);
            let v_start = add_horizontal_rotor(&mut b, 1.65, 2.52, 0.0, 8.18, 4, 0.25);
            spin_axis = Some((Vec3::new(1.65, 2.52, 0.0), Vec3::Y));
            spin_vert_start = v_start;
            spin_speed_rad = 2.8;
            ("UH-60 / H145 / AW139", "UTILITY ROTORCRAFT · 19.8m", 19.8)
        }

        WireframeKind::HeliChinook => {
            // CH-47 Chinook: 30.1m overall × 18.3m rotor dia — tandem heavy-lift cargo + side sponsons + dual 3-blade rotors
            let fus = [
                FuselageStation::oval(7.8, -0.35, 0.08, 0.08, 0.08, 2.1),
                FuselageStation::oval(6.7, -0.05, 1.48, 1.38, 1.65, 2.45),
                FuselageStation::oval(5.2, 0.0, 1.72, 1.65, 1.90, 2.85).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-4.4, 0.0, 1.72, 1.65, 1.90, 2.85),
                FuselageStation::oval(-6.4, 0.35, 1.42, 1.18, 1.52, 2.5).with_ring(EdgeKind::Detail),
                FuselageStation::oval(-7.8, 0.85, 0.72, 0.62, 0.95, 2.2),
            ];
            add_superelliptic_fuselage(&mut b, &fus, 20, 0.0, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
            add_fitted_cockpit_windshield(&mut b, &fus, 7.2, 5.4, 56.0, 4, SurfaceMaterial::Glazing);
            for s in [-1.0_f32, 1.0] {
                add_gear_sponson(&mut b, -0.2, -0.88, s * 2.02, 11.4, 0.62, 0.56, SurfaceMaterial::HullDark);
                // Twin aft side-mounted T55 turboshaft pods
                add_gear_sponson(&mut b, -5.6, 1.48, s * 1.92, 3.6, 0.56, 0.56, SurfaceMaterial::Steel);
                // Quad wheel struts
                for x in [4.3, -5.0] {
                    b.seg([x, -1.0, s * 1.92], [x, -2.18, s * 1.92], EdgeKind::Structural);
                    b.add_box(x, -2.25, s * 1.92, 0.78, 0.58, 0.38, SurfaceMaterial::HullDark, EdgeKind::Accent);
                }
            }
            // Forward & taller swept aft rotor pylons
            add_airfoil_loft(
                &mut b,
                &[
                    AirfoilStation::fin(6.9, 1.32, 0.0, 2.5, 0.32),
                    AirfoilStation::fin(6.5, 2.75, 0.0, 1.9, 0.30),
                ],
                SurfaceMaterial::HullDark,
                EdgeKind::Silhouette,
                false,
            );
            add_airfoil_loft(
                &mut b,
                &[
                    AirfoilStation::fin(-4.3, 1.35, 0.0, 3.2, 0.30),
                    AirfoilStation::fin(-5.1, 3.32, 0.0, 2.4, 0.28),
                ],
                SurfaceMaterial::HullDark,
                EdgeKind::Silhouette,
                false,
            );
            // Dual counter-phase 3-blade tandem rotors
            add_horizontal_rotor(&mut b, 5.9, 2.86, 0.0, 9.15, 3, 0.15);
            add_horizontal_rotor(&mut b, -5.9, 3.42, 0.0, 9.15, 3, 1.20);
            ("CH-47 CHINOOK", "TANDEM HEAVY-LIFT · 30.1m OVERALL", 30.1)
        }

        _ => return None,
    };

    Some(b.build_with_spin(
        designation,
        subtitle,
        scale_m,
        prov,
        spin_axis,
        spin_vert_start,
        spin_speed_rad,
    ))
}
