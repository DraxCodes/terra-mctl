//! High-Fidelity Orbital Spacecraft, Space Stations, Launch Vehicles, NASA DSN & NEO Wireframes.
//! Includes a NASA-dimensioned International Space Station (108.5m ITS truss, SARJ rotary joints,
//! 8 dual-blanket SAW + iROSA solar wings, 6 EATCS + 4 PVR accordion radiators, full 14-module
//! USOS + ROS pressurized stack, docked Crew Dragon & Soyuz, and Canadarm2).

use std::f32::consts::TAU;

use super::mesh::MeshBuilder;
use super::{EdgeKind, WireframeKind};

pub(crate) fn build_space_model(
    kind: WireframeKind,
    b: &mut MeshBuilder,
) -> Option<(&'static str, &'static str, bool, f32)> {
    match kind {
        WireframeKind::SpaceIss => {
            // =========================================================================
            // INTERNATIONAL SPACE STATION (NASA Baseline: 108.5m span × 73m module stack)
            // Coordinate frame: +X = Forward (velocity), +Y = Zenith, +Z = Starboard
            // =========================================================================

            // 1. INTEGRATED TRUSS STRUCTURE (ITS): S6 <-> S0 <-> P6 triangulated Warren lattice
            // Central S0 truss (heavier structural core mounted atop Destiny)
            b.add_truss_beam_z(0.06, 0.048, -0.088, 0.088, 0.044, 0.042, 6, EdgeKind::Silhouette, EdgeKind::Structural);
            // S0 -> Destiny four-strut structural mounting cradle
            for sx in [-0.025_f32, 0.025] {
                for sz in [-0.045_f32, 0.045] {
                    b.seg([0.06 + sx, 0.027, sz], [0.08 + sx * 0.6, 0.018, sz * 0.45], EdgeKind::Structural);
                }
            }
            // P1 & S1 thermal trusses
            b.add_truss_beam_z(0.06, 0.048, 0.088, 0.228, 0.038, 0.036, 5, EdgeKind::Silhouette, EdgeKind::Detail);
            b.add_truss_beam_z(0.06, 0.048, -0.228, -0.088, 0.038, 0.036, 5, EdgeKind::Silhouette, EdgeKind::Detail);

            // Iconic 10-ft octagonal SARJ (Solar Alpha Rotary Joint) rings at S3/S4 & P3/P4
            for side in [-1.0_f32, 1.0_f32] {
                let z_sarj = side * 0.246;
                b.add_z_tube(
                    &[
                        (z_sarj - 0.014, 0.048, 0.034, 0.034),
                        (z_sarj + 0.014, 0.048, 0.034, 0.034),
                    ],
                    0.06,
                    10,
                    EdgeKind::Accent,
                );
            }

            // Outboard S3/S4/S5/S6 & P3/P4/P5/P6 trusses
            b.add_truss_beam_z(0.06, 0.048, 0.260, 0.492, 0.034, 0.032, 7, EdgeKind::Silhouette, EdgeKind::Detail);
            b.add_truss_beam_z(0.06, 0.048, -0.492, -0.260, 0.034, 0.032, 7, EdgeKind::Silhouette, EdgeKind::Detail);

            // 2. EIGHT GIANT DUAL-BLANKET SOLAR ARRAY WINGS (SAW, 34m × 12m each) + iROSA OVERLAYS
            // Mounted in 4 outboard pairs at P6 (-0.462), P4 (-0.348), S4 (+0.348), S6 (+0.462)
            // Pitched at -28° SARJ alpha angle so all 8 wide dual-blanket arrays tilt cleanly toward
            // an orbital 3/4 camera (+20° elevation), showcasing every panel bay, coilable mast & iROSA!
            let sarj_pitch = -0.48_f32; // -27.5° SARJ alpha sun-tracking angle (faces camera cleanly!)
            for &(z_wing, has_irosa, beta_tilt) in &[
                (-0.462_f32, true, 0.16_f32),
                (-0.348, true, -0.14),
                (0.348, true, 0.14),
                (0.462, false, -0.16),
            ] {
                // Beta Gimbal Assembly (BGA) cylindrical drive housing seated directly on the truss
                let (sp, cp) = sarj_pitch.sin_cos();
                b.add_x_tube(
                    &[
                        (0.06 - 0.036 * cp, 0.048 - 0.036 * sp, 0.015, 0.015),
                        (0.06 + 0.036 * cp, 0.048 + 0.036 * sp, 0.015, 0.015),
                    ],
                    z_wing,
                    8,
                    EdgeKind::Structural,
                );
                // Forward & Aft dual-blanket photovoltaic wings (each 34m long × 12m wide!)
                b.add_solar_wing_sarj(0.06, 0.048, z_wing, 0.036, 0.345, 0.042, 0.013, 7, sarj_pitch, beta_tilt, has_irosa);
                b.add_solar_wing_sarj(0.06, 0.048, z_wing, -0.036, -0.345, 0.042, 0.013, 7, sarj_pitch, beta_tilt, has_irosa);
                // Outboard Photovoltaic Thermal Control Radiators (PVR) mounted directly to the BGA aft face
                b.add_radiator_panel_x(0.044, -0.072, 0.048, z_wing, 0.024, 4);
                b.seg([0.06, 0.048, z_wing], [0.044, 0.048, z_wing], EdgeKind::Structural);
            }

            // 3. SIX MAIN EATCS AMMONIA THERMAL RADIATORS (3 Starboard on S1, 3 Port on P1, directly attached aft!)
            for &side in &[-1.0_f32, 1.0_f32] {
                for &z_off in &[0.118_f32, 0.156, 0.194] {
                    // Structural truss attachment boom from S1/P1 aft chord to radiator root
                    b.seg([0.044, 0.048, side * z_off], [0.022, 0.048, side * z_off], EdgeKind::Silhouette);
                    b.add_radiator_panel_x(0.022, -0.168, 0.048, side * z_off, 0.026, 6);
                }
            }

            // 4. FULL PRESSURIZED MODULE STACK (USOS + ROS) ALONG X AXIS (12-segment cylinders + docking collars)
            // Forward Crew Dragon capsule docked to PMA-2/IDA-2 on Harmony Node 2!
            b.add_x_tube(
                &[
                    (0.355, 0.0, 0.006, 0.006),
                    (0.340, 0.0, 0.018, 0.018),
                    (0.312, 0.0, 0.022, 0.022),
                    (0.282, 0.0, 0.022, 0.022),
                    (0.268, 0.0, 0.014, 0.014), // PMA-2 tapered docking adapter
                ],
                0.0,
                10,
                EdgeKind::Accent,
            );
            // Harmony (Node 2) -> Destiny (US Lab) -> Unity (Node 1) -> PMA-1
            b.add_x_tube(
                &[
                    (0.262, 0.0, 0.024, 0.024), // Harmony Node 2 fwd
                    (0.188, 0.0, 0.024, 0.024), // Harmony Node 2 aft
                    (0.178, 0.0, 0.018, 0.018), // CBM collar
                    (0.168, 0.0, 0.025, 0.025), // Destiny US Lab fwd
                    (0.062, 0.0, 0.025, 0.025), // Destiny US Lab aft
                    (0.052, 0.0, 0.018, 0.018), // CBM collar
                    (0.042, 0.0, 0.025, 0.025), // Unity Node 1 fwd
                    (-0.026, 0.0, 0.025, 0.025), // Unity Node 1 aft
                    (-0.048, 0.0, 0.015, 0.015), // PMA-1 cone
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            // Russian Orbital Segment: Zarya (FGB) -> Zvezda (Service Module) -> Docked Progress/Soyuz
            b.add_x_tube(
                &[
                    (-0.052, 0.0, 0.022, 0.022), // Zarya fwd
                    (-0.105, 0.0, 0.025, 0.025), // Zarya main hull
                    (-0.168, 0.0, 0.020, 0.020), // Zarya aft
                    (-0.180, 0.0, 0.016, 0.016), // Zvezda transfer sphere
                    (-0.205, 0.0, 0.024, 0.024), // Zvezda work compartment
                    (-0.288, 0.0, 0.024, 0.024), // Zvezda aft
                    (-0.305, 0.0, 0.014, 0.014), // Aft docking cone
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            // Docked Soyuz / Progress at Zvezda aft + twin solar wings!
            b.add_x_tube(
                &[
                    (-0.308, 0.0, 0.013, 0.013),
                    (-0.335, 0.0, 0.015, 0.015),
                    (-0.368, 0.0, 0.014, 0.014),
                ],
                0.0,
                8,
                EdgeKind::Accent,
            );
            for side in [-1.0_f32, 1.0_f32] {
                let sw = [
                    [-0.355, 0.0, side * 0.016],
                    [-0.332, 0.0, side * 0.016],
                    [-0.332, 0.0, side * 0.072],
                    [-0.355, 0.0, side * 0.072],
                ];
                b.loop_pts(&sw, EdgeKind::Accent, None);
            }
            // Zvezda Service Module iconic twin solar arrays (±Z)
            for side in [-1.0_f32, 1.0_f32] {
                let zw = [
                    [-0.258, 0.008, side * 0.026],
                    [-0.222, 0.008, side * 0.026],
                    [-0.222, 0.008, side * 0.145],
                    [-0.258, 0.008, side * 0.145],
                ];
                b.loop_pts(&zw, EdgeKind::Accent, None);
                b.seg([-0.240, 0.008, side * 0.026], [-0.240, 0.008, side * 0.145], EdgeKind::Detail);
            }

            // 5. LATERAL & NADIR MODULES: Columbus (ESA), Kibo + JEM-EF + ELM-PS (JAXA), Quest, Tranquility + Cupola, Nauka + Prichal!
            // Columbus (ESA Lab, Starboard off Harmony Node 2)
            b.add_z_tube(
                &[
                    (0.024, 0.0, 0.024, 0.024),
                    (0.105, 0.0, 0.025, 0.025),
                    (0.122, 0.0, 0.018, 0.018),
                ],
                0.224,
                10,
                EdgeKind::Silhouette,
            );
            // Kibo (JAXA Lab, Port off Harmony) + JEM Exposed Facility pallet + ELM-PS upper cylinder
            b.add_z_tube(
                &[
                    (-0.024, 0.0, 0.024, 0.024),
                    (-0.140, 0.0, 0.025, 0.025),
                    (-0.152, 0.0, 0.018, 0.018),
                ],
                0.224,
                10,
                EdgeKind::Silhouette,
            );
            b.add_box(0.224, -0.005, -0.188, 0.044, 0.026, 0.064, EdgeKind::Accent); // JEM-EF pallet
            b.add_vertical_frustum(0.224, -0.095, 0.024, 0.072, 0.022, 0.022, 8, EdgeKind::Structural, 2); // ELM-PS

            // Quest Joint Airlock (Starboard off Unity) + Tranquility Node 3 (Port off Unity) + Cupola dome (Nadir)!
            b.add_z_tube(
                &[(0.024, 0.0, 0.020, 0.020), (0.078, 0.0, 0.015, 0.015)],
                0.008,
                8,
                EdgeKind::Structural,
            );
            b.add_z_tube(
                &[(-0.024, 0.0, 0.024, 0.024), (-0.092, 0.0, 0.024, 0.024)],
                0.008,
                10,
                EdgeKind::Structural,
            );
            // Iconic 7-window Cupola observation dome nadir of Tranquility!
            b.add_vertical_frustum(0.008, -0.065, -0.042, -0.024, 0.014, 0.018, 7, EdgeKind::Accent, 1);
            // Leonardo PMM nadir of Unity
            b.add_vertical_frustum(0.008, 0.0, -0.092, -0.024, 0.022, 0.022, 8, EdgeKind::Structural, 2);
            // Nauka MLM + Prichal spherical docking node nadir of Zvezda!
            b.add_vertical_frustum(-0.205, 0.0, -0.132, -0.024, 0.022, 0.022, 10, EdgeKind::Structural, 2);
            b.add_sphere(-0.205, -0.155, 0.0, 0.022, 8, EdgeKind::Accent);

            // 6. CANADARM2 (SSRMS) articulated 2-boom robotic arm on Mobile Base System
            b.seg([0.08, 0.070, 0.04], [0.14, 0.135, 0.09], EdgeKind::Accent);
            b.seg([0.14, 0.135, 0.09], [0.19, 0.095, 0.15], EdgeKind::Accent);

            Some(("ISS (ZARYA)", "NASA BASELINE · 108.5×73m · 14 MODULES", true, 108.5))
        }

        WireframeKind::SpaceTiangong => {
            // Chinese Space Station (CSS Tiangong, 55m × 39m): T-shaped Tianhe + Wentian + Mengtian + Shenzhou/Tianzhou
            // Tianhe core module along X + aft Tianzhou cargo + fwd Shenzhou crew capsule
            b.add_x_tube(
                &[
                    (0.36, 0.0, 0.018, 0.018), // Shenzhou fwd
                    (0.26, 0.0, 0.026, 0.026), // Node sphere
                    (0.20, 0.0, 0.036, 0.036), // Tianhe small dia
                    (0.04, 0.0, 0.044, 0.044), // Tianhe main hull
                    (-0.18, 0.0, 0.044, 0.044),
                    (-0.24, 0.0, 0.034, 0.034), // Tianzhou cargo
                    (-0.38, 0.0, 0.034, 0.034),
                ],
                0.0,
                12,
                EdgeKind::Silhouette,
            );
            // Wentian (+Z) and Mengtian (-Z) laboratory modules forming the iconic T-shape!
            b.add_z_tube(
                &[(0.03, 0.0, 0.038, 0.038), (0.36, 0.0, 0.040, 0.040), (0.39, 0.0, 0.026, 0.026)],
                0.22,
                12,
                EdgeKind::Silhouette,
            );
            b.add_z_tube(
                &[(-0.03, 0.0, 0.038, 0.038), (-0.36, 0.0, 0.040, 0.040), (-0.39, 0.0, 0.026, 0.026)],
                0.22,
                12,
                EdgeKind::Silhouette,
            );
            // Massive flexible dual-axis solar arrays at Wentian & Mengtian tips (55m span!)
            for side in [-1.0_f32, 1.0_f32] {
                b.add_solar_wing_y(0.22, side * 0.42, 0.025, 0.34, 0.046, 0.012, 7, 0.28, false);
                b.add_solar_wing_y(0.22, side * 0.42, -0.025, -0.34, 0.046, 0.012, 7, 0.28, false);
                // Tianhe core mid-body solar wings
                let tw = [
                    [-0.14, 0.0, side * 0.048],
                    [-0.06, 0.0, side * 0.048],
                    [-0.06, 0.0, side * 0.22],
                    [-0.14, 0.0, side * 0.22],
                ];
                b.loop_pts(&tw, EdgeKind::Accent, None);
            }
            Some(("CSS TIANGONG", "TIANHE + WENTIAN + MENGTIAN · 55m", true, 55.0))
        }

        WireframeKind::SpaceHubble => {
            // Hubble Space Telescope (13.2m L × 4.2m Dia): optical baffle tube, aft equipment section, angled aperture door, twin solar wings, high-gain dish booms
            b.add_x_tube(
                &[
                    (0.42, 0.0, 0.115, 0.115), // Front light shield rim
                    (0.10, 0.0, 0.115, 0.115), // Optical tube
                    (0.06, 0.0, 0.160, 0.160), // Aft shroud step
                    (-0.34, 0.0, 0.160, 0.160), // Equipment bays
                    (-0.38, 0.0, 0.130, 0.130), // Aft bulkhead
                ],
                0.0,
                14,
                EdgeKind::Silhouette,
            );
            // Iconic hinged open aperture door at +X front!
            let door = [
                [0.42, 0.115, -0.08],
                [0.42, 0.115, 0.08],
                [0.54, 0.21, 0.08],
                [0.54, 0.21, -0.08],
            ];
            b.loop_pts(&door, EdgeKind::Accent, None);
            // Twin rigid solar array wings (SA3)
            for side in [-1.0_f32, 1.0_f32] {
                b.seg([-0.02, 0.0, side * 0.16], [-0.02, 0.0, side * 0.24], EdgeKind::Silhouette);
                let wing = [
                    [-0.11, 0.0, side * 0.24],
                    [0.07, 0.0, side * 0.24],
                    [0.07, 0.0, side * 0.52],
                    [-0.11, 0.0, side * 0.52],
                ];
                b.loop_pts(&wing, EdgeKind::Accent, None);
                for k in 1..5 {
                    let zk = side * (0.24 + k as f32 * 0.056);
                    b.seg([-0.11, 0.0, zk], [0.07, 0.0, zk], EdgeKind::Detail);
                }
            }
            // Twin high-gain S-band dish antennas on dorsal & ventral booms
            for s in [-1.0_f32, 1.0_f32] {
                b.seg([0.14, s * 0.115, 0.0], [0.14, s * 0.34, 0.0], EdgeKind::Structural);
                let dish: Vec<[f32; 3]> = (0..10)
                    .map(|i| {
                        let a = (i as f32 / 10.0) * TAU;
                        [0.14 + 0.055 * a.cos(), s * 0.35, 0.055 * a.sin()]
                    })
                    .collect();
                b.loop_pts(&dish, EdgeKind::Accent, None);
            }
            Some(("HUBBLE (HST)", "2.4m SPACE TELESCOPE · 13.2×4.2m", true, 13.2))
        }

        WireframeKind::SpaceStarlink => {
            // Starlink v2 Mini flat-panel spacecraft chassis + dual phased-array tiles + twin deployable solar wings
            b.add_box(0.0, 0.0, 0.0, 0.28, 0.045, 0.18, EdgeKind::Silhouette);
            // Phased-array Ka/Ku-band antenna tiles on nadir belly
            for ix in [-0.07_f32, 0.07] {
                b.add_box(ix, -0.028, 0.0, 0.11, 0.012, 0.14, EdgeKind::Accent);
            }
            // Optical inter-satellite laser link turrets
            for iz in [-0.07_f32, 0.07] {
                b.add_vertical_frustum(0.11, iz, 0.022, 0.062, 0.016, 0.014, 6, EdgeKind::Accent, 2);
            }
            // Twin long flat solar array blankets
            for side in [-1.0_f32, 1.0_f32] {
                let wing = [
                    [-0.12, 0.02, side * 0.10],
                    [0.12, 0.02, side * 0.10],
                    [0.12, 0.02, side * 0.50],
                    [-0.12, 0.02, side * 0.50],
                ];
                b.loop_pts(&wing, EdgeKind::Accent, None);
                for k in 1..6 {
                    let zk = side * (0.10 + k as f32 * 0.066);
                    b.seg([-0.12, 0.02, zk], [0.12, 0.02, zk], EdgeKind::Detail);
                }
            }
            Some(("STARLINK V2", "LEO LASER-MESH FLAT-PANEL · 10.2m", true, 10.2))
        }

        WireframeKind::SpaceGnss => {
            // GPS III / Galileo MEO Navigation Spacecraft: octagonal bus + nadir L-band helical antenna array + twin solar wings
            b.add_vertical_frustum(0.0, 0.0, -0.14, 0.14, 0.14, 0.14, 8, EdgeKind::Silhouette, 1);
            // Iconic ring of 12 nadir-pointing L-band helical navigation antennas!
            for i in 0..8 {
                let a = (i as f32 / 8.0) * TAU;
                let rx = 0.095 * a.cos();
                let rz = 0.095 * a.sin();
                b.add_vertical_frustum(rx, rz, -0.24, -0.14, 0.014, 0.018, 6, EdgeKind::Accent, 3);
            }
            b.add_vertical_frustum(0.0, 0.0, -0.25, -0.14, 0.022, 0.026, 6, EdgeKind::Accent, 2);
            // Twin large multi-bay solar arrays
            for side in [-1.0_f32, 1.0_f32] {
                b.seg([0.0, 0.0, side * 0.14], [0.0, 0.0, side * 0.21], EdgeKind::Silhouette);
                let wing = [
                    [-0.095, 0.0, side * 0.21],
                    [0.095, 0.0, side * 0.21],
                    [0.095, 0.0, side * 0.52],
                    [-0.095, 0.0, side * 0.52],
                ];
                b.loop_pts(&wing, EdgeKind::Accent, None);
                for k in 1..5 {
                    let zk = side * (0.21 + k as f32 * 0.062);
                    b.seg([-0.095, 0.0, zk], [0.095, 0.0, zk], EdgeKind::Detail);
                }
                b.seg([0.0, 0.0, side * 0.21], [0.0, 0.0, side * 0.52], EdgeKind::Detail);
            }
            Some(("GNSS / GPS III", "MEO HELICAL L-BAND NAV · 20.0m", true, 20.0))
        }

        WireframeKind::SpaceSatellite => {
            // High-Fidelity 3-Axis GEO / Earth-Obs Spacecraft: multi-deck bus, twin solar arrays, dual parabolic reflectors, nadir optical baffle
            b.add_box(0.0, 0.0, 0.0, 0.20, 0.24, 0.20, EdgeKind::Silhouette);
            b.add_box(0.0, 0.14, 0.0, 0.14, 0.05, 0.14, EdgeKind::Structural);
            // Thermal radiator louver ribs on bus faces
            for k in -2..=2 {
                let y = k as f32 * 0.04;
                b.seg_n([0.101, y, -0.08], [0.101, y, 0.08], EdgeKind::Detail, [1.0, 0.0, 0.0]);
                b.seg_n([-0.101, y, -0.08], [-0.101, y, 0.08], EdgeKind::Detail, [-1.0, 0.0, 0.0]);
            }
            // Articulated twin 4-panel solar wings
            for side in [-1.0_f32, 1.0_f32] {
                b.seg([0.0, 0.0, side * 0.10], [0.0, 0.0, side * 0.18], EdgeKind::Silhouette);
                let wing = [
                    [-0.095, 0.0, side * 0.18],
                    [0.095, 0.0, side * 0.18],
                    [0.095, 0.0, side * 0.52],
                    [-0.095, 0.0, side * 0.52],
                ];
                b.loop_pts(&wing, EdgeKind::Accent, None);
                for k in 1..5 {
                    let zk = side * (0.18 + k as f32 * 0.068);
                    b.seg([-0.095, 0.0, zk], [0.095, 0.0, zk], EdgeKind::Detail);
                }
                b.seg([0.0, 0.0, side * 0.18], [0.0, 0.0, side * 0.52], EdgeKind::Detail);
            }
            // Twin side-mounted Ku/Ka parabolic reflectors
            b.add_parabolic_dish(0.18, 0.02, 0.0, 0.10, 0.032, 1.35, 12);
            // Nadir Earth-observation optical baffle / telemetry horn
            b.add_vertical_frustum(0.0, 0.0, -0.22, -0.12, 0.065, 0.045, 10, EdgeKind::Accent, 2);
            Some(("ORBITAL SPACECRAFT", "3-AXIS BUS + DUAL REFLECTORS", false, 18.0))
        }

        WireframeKind::SpaceLaunchRocket => {
            // Heavy-Lift Orbital Launch Vehicle (Falcon 9 / Ariane 6 class, 70m) on concrete flame-trench pad + lattice strongback tower!
            // Launch pad concrete apron + flame trench
            b.add_box(0.0, -0.44, 0.0, 0.58, 0.04, 0.44, EdgeKind::Detail);
            // Core booster stage + interstage + upper stage + ogive payload fairing (14-seg smooth cylinder)
            b.add_vertical_frustum(0.04, 0.0, -0.42, 0.06, 0.042, 0.042, 14, EdgeKind::Silhouette, 2);
            b.add_vertical_frustum(0.04, 0.0, 0.06, 0.14, 0.042, 0.042, 14, EdgeKind::Accent, 2); // Interstage
            b.add_vertical_frustum(0.04, 0.0, 0.14, 0.28, 0.042, 0.042, 14, EdgeKind::Silhouette, 2);
            // Payload fairing cylinder + ogive nosecone
            b.add_vertical_frustum(0.04, 0.0, 0.28, 0.37, 0.056, 0.056, 14, EdgeKind::Silhouette, 2);
            b.add_dome(0.04, 0.37, 0.0, 0.056, 0.11, 14, 4);
            // 4 folded landing legs + 4 titanium grid fins!
            for k in 0..4 {
                let a = (k as f32 / 4.0) * TAU + 0.785;
                let (ca, sa) = (a.cos(), a.sin());
                b.seg([0.04 + 0.042 * ca, -0.26, 0.042 * sa], [0.04 + 0.066 * ca, -0.42, 0.066 * sa], EdgeKind::Accent);
                b.add_box(0.04 + 0.054 * ca, 0.04, 0.054 * sa, 0.022, 0.028, 0.022, EdgeKind::Accent);
            }
            // Lattice strongback / transporter-erector tower + swing umbilical arms!
            b.add_lattice_tower_y(-0.14, 0.0, -0.42, 0.42, 0.085, 0.065, 9, EdgeKind::Structural);
            for &y_arm in &[0.10_f32, 0.24, 0.34] {
                b.seg([-0.10, y_arm, -0.02], [0.0, y_arm, -0.02], EdgeKind::Accent);
                b.seg([-0.10, y_arm, 0.02], [0.0, y_arm, 0.02], EdgeKind::Accent);
            }
            // 4 lightning protection masts at pad corners
            for sx in [-0.24_f32, 0.24] {
                for sz in [-0.18_f32, 0.18] {
                    b.seg([sx, -0.42, sz], [sx, 0.24, sz], EdgeKind::Detail);
                }
            }
            Some(("ORBITAL LAUNCHER", "HEAVY-LIFT PAD + STRONGBACK · 70m", true, 70.0))
        }

        WireframeKind::DsnRadioDish => {
            // NASA 70m Deep Space Network Parabolic Dish (DSS-14 / 43 / 63): concrete pedestal + azimuth track + alidade truss + 70m parabolic reflector
            b.add_vertical_frustum(0.0, 0.0, -0.38, -0.18, 0.22, 0.20, 14, EdgeKind::Silhouette, 2);
            // Azimuth alidade truss cradle
            b.add_lattice_tower_y(0.0, 0.0, -0.18, 0.02, 0.26, 0.16, 3, EdgeKind::Structural);
            // Massive 70m 16-rib parabolic reflector tilted toward deep space (35°) + quadripod subreflector!
            b.add_parabolic_dish(0.02, 0.04, 0.0, 0.42, 0.14, 0.58, 16);
            // Rear counterweight gear wheel arc
            b.add_box(-0.08, -0.04, 0.0, 0.12, 0.12, 0.14, EdgeKind::Detail);
            Some(("NASA DSN 70m DISH", "DEEP SPACE PARABOLIC ARRAY · 70m", true, 70.0))
        }

        WireframeKind::AsteroidNeo(archetype) => {
            // High-resolution radar shape model: Bennu (0), Itokawa peanut (1), or Eros elongated (2)
            let rings = 10usize;
            let segs = 16usize;
            let mut prev: Vec<usize> = Vec::new();
            for r in 0..=rings {
                let phi = ((r as f32 / rings as f32) - 0.5) * std::f32::consts::PI;
                let mut cur = Vec::with_capacity(segs);
                for s in 0..segs {
                    let th = (s as f32 / segs as f32) * TAU;
                    let (mut sx, mut sy, mut sz) = match archetype % 3 {
                        0 => (0.36, 0.32, 0.34),
                        1 => (0.48, 0.23, 0.25),
                        _ => (0.50, 0.20, 0.21),
                    };
                    let u = phi.cos() * th.cos();
                    let v = phi.sin();
                    let w = phi.cos() * th.sin();
                    if archetype % 3 == 1 {
                        let pinch = 1.0 - 0.36 * (-((u - 0.16) * 4.2).powi(2)).exp();
                        sy *= pinch;
                        sz *= pinch;
                    }
                    if archetype % 3 == 0 {
                        let bulge = 1.0 + 0.15 * (1.0 - v.abs()).powi(2);
                        sx *= bulge;
                        sz *= bulge;
                    }
                    let jitter = 1.0
                        + 0.075 * ((s as f32 * 2.7 + r as f32 * 1.9 + archetype as f32).sin())
                        + 0.04 * ((s as f32 * 5.1 - r as f32 * 3.3).cos());
                    cur.push(b.v(u * sx * jitter, v * sy * jitter, w * sz * jitter));
                }
                for s in 0..segs {
                    let sn = (s + 1) % segs;
                    let ek = if r == rings / 2 {
                        EdgeKind::Accent
                    } else if r % 2 == 0 {
                        EdgeKind::Structural
                    } else {
                        EdgeKind::Detail
                    };
                    b.edge(cur[s], cur[sn], ek, None);
                    if !prev.is_empty() {
                        b.edge(
                            prev[s],
                            cur[s],
                            if s % 2 == 0 { EdgeKind::Silhouette } else { EdgeKind::Detail },
                            None,
                        );
                    }
                }
                prev = cur;
            }
            Some(("NEAR-EARTH ASTEROID", "HIGH-RES RADAR SHAPE MODEL", false, 350.0))
        }

        _ => None,
    }
}
