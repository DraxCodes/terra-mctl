//! High-Fidelity Metre-Scale Orbital Spacecraft, Space Stations, Launch Vehicles, NASA DSN,
//! NEOs & Autonomous Ocean Glider Blueprints (`SurfaceMeshBuilder`).

use std::f32::consts::{PI, TAU};

use super::geometry::{ModelGeometry, ModelProvenance, SurfaceMaterial, SurfaceMeshBuilder};
use super::{EdgeKind, WireframeKind};

pub(crate) fn build_space_geometry(kind: WireframeKind) -> Option<ModelGeometry> {
    let mut b = SurfaceMeshBuilder::new();
    match kind {
        WireframeKind::SpaceIss => {
            // NASA Baseline ISS: 108.5m truss span × 73m module stack
            let s = 108.5_f32;
            // Integrated Truss Structure (S0, P1/S1, SARJs, P3-P6, S3-S6)
            b.add_truss_beam_z(0.06 * s, 0.048 * s, -0.088 * s, 0.088 * s, 0.044 * s, 0.042 * s, 6, EdgeKind::Silhouette, EdgeKind::Structural);
            b.add_truss_beam_z(0.06 * s, 0.048 * s, 0.088 * s, 0.228 * s, 0.038 * s, 0.036 * s, 5, EdgeKind::Silhouette, EdgeKind::Detail);
            b.add_truss_beam_z(0.06 * s, 0.048 * s, -0.228 * s, -0.088 * s, 0.038 * s, 0.036 * s, 5, EdgeKind::Silhouette, EdgeKind::Detail);
            b.add_truss_beam_z(0.06 * s, 0.048 * s, 0.260 * s, 0.492 * s, 0.034 * s, 0.032 * s, 7, EdgeKind::Silhouette, EdgeKind::Detail);
            b.add_truss_beam_z(0.06 * s, 0.048 * s, -0.492 * s, -0.260 * s, 0.034 * s, 0.032 * s, 7, EdgeKind::Silhouette, EdgeKind::Detail);

            // SARJ octagonal rotary joints
            for side in [-1.0_f32, 1.0] {
                let zs = side * 0.246 * s;
                b.add_z_tube(&[(zs - 0.014 * s, 0.048 * s, 0.034 * s, 0.034 * s), (zs + 0.014 * s, 0.048 * s, 0.034 * s, 0.034 * s)], 0.06 * s, 10, SurfaceMaterial::Steel, EdgeKind::Accent);
            }

            // 8 Giant Dual-Blanket SAW Solar Wings + iROSA overlays
            let sarj_pitch = -0.48_f32;
            for &(z_wing, has_irosa, beta_tilt) in &[
                (-0.462_f32, true, 0.16_f32),
                (-0.348, true, -0.14),
                (0.348, true, 0.14),
                (0.462, false, -0.16),
            ] {
                b.add_solar_wing_sarj(0.06 * s, 0.048 * s, z_wing * s, 0.036 * s, 0.345 * s, 0.042 * s, 0.013 * s, 7, sarj_pitch, beta_tilt, has_irosa);
                b.add_solar_wing_sarj(0.06 * s, 0.048 * s, z_wing * s, -0.036 * s, -0.345 * s, 0.042 * s, 0.013 * s, 7, sarj_pitch, beta_tilt, has_irosa);
                b.add_box(-0.014 * s, 0.048 * s, z_wing * s, 0.11 * s, 0.004 * s, 0.024 * s, SurfaceMaterial::WhiteDome, EdgeKind::Structural);
            }

            // 6 Main EATCS Thermal Radiators (S1 & P1)
            for &side in &[-1.0_f32, 1.0] {
                for &z_off in &[0.118_f32, 0.156, 0.194] {
                    b.seg([0.044 * s, 0.048 * s, side * z_off * s], [0.022 * s, 0.048 * s, side * z_off * s], EdgeKind::Silhouette);
                    b.add_box(-0.073 * s, 0.048 * s, side * z_off * s, 0.19 * s, 0.004 * s, 0.026 * s, SurfaceMaterial::WhiteDome, EdgeKind::Structural);
                }
            }

            // Main pressurized USOS + ROS module stack along X
            b.add_x_tube(
                &[
                    (0.355 * s, 0.0, 0.006 * s, 0.006 * s),
                    (0.320 * s, 0.0, 0.022 * s, 0.022 * s),
                    (0.280 * s, 0.0, 0.022 * s, 0.022 * s),
                    (0.268 * s, 0.0, 0.015 * s, 0.015 * s),
                ],
                0.0, 10, SurfaceMaterial::WhiteDome, EdgeKind::Accent,
            );
            b.add_x_tube(
                &[
                    (0.262 * s, 0.0, 0.024 * s, 0.024 * s),
                    (0.050 * s, 0.0, 0.025 * s, 0.025 * s),
                    (-0.048 * s, 0.0, 0.020 * s, 0.020 * s),
                    (-0.168 * s, 0.0, 0.024 * s, 0.024 * s),
                    (-0.288 * s, 0.0, 0.024 * s, 0.024 * s),
                    (-0.365 * s, 0.0, 0.014 * s, 0.014 * s),
                ],
                0.0, 12, SurfaceMaterial::Composite, EdgeKind::Silhouette,
            );
            // Columbus (ESA) & Kibo (JAXA) lateral modules
            b.add_z_tube(&[(0.024 * s, 0.0, 0.024 * s, 0.024 * s), (0.122 * s, 0.0, 0.020 * s, 0.020 * s)], 0.224 * s, 10, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_z_tube(&[(-0.024 * s, 0.0, 0.024 * s, 0.024 * s), (-0.152 * s, 0.0, 0.020 * s, 0.020 * s)], 0.224 * s, 10, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_box(0.224 * s, -0.005 * s, -0.188 * s, 0.044 * s, 0.026 * s, 0.064 * s, SurfaceMaterial::Steel, EdgeKind::Accent);
            b.add_cylinder_frustum(0.224 * s, -0.095 * s, 0.024 * s, 0.072 * s, 0.022 * s, 0.022 * s, 8, SurfaceMaterial::WhiteDome, EdgeKind::Structural, 4, false, true);
            // Quest, Tranquility, Cupola, Nauka & Prichal
            b.add_z_tube(&[(0.024 * s, 0.0, 0.020 * s, 0.020 * s), (0.078 * s, 0.0, 0.015 * s, 0.015 * s)], 0.008 * s, 8, SurfaceMaterial::Composite, EdgeKind::Structural);
            b.add_z_tube(&[(-0.024 * s, 0.0, 0.024 * s, 0.024 * s), (-0.092 * s, 0.0, 0.024 * s, 0.024 * s)], 0.008 * s, 10, SurfaceMaterial::Composite, EdgeKind::Structural);
            b.add_cylinder_frustum(0.008 * s, -0.065 * s, -0.042 * s, -0.024 * s, 0.014 * s, 0.018 * s, 7, SurfaceMaterial::Glazing, EdgeKind::Accent, 1, true, false);
            b.add_cylinder_frustum(-0.205 * s, 0.0, -0.132 * s, -0.024 * s, 0.022 * s, 0.022 * s, 10, SurfaceMaterial::Composite, EdgeKind::Structural, 5, false, false);
            b.add_sphere(-0.205 * s, -0.155 * s, 0.0, 0.022 * s, 10, 6, SurfaceMaterial::WhiteDome, EdgeKind::Accent);
            // Zvezda twin solar arrays
            for side in [-1.0_f32, 1.0] {
                b.add_box(-0.240 * s, 0.008 * s, side * 0.086 * s, 0.036 * s, 0.003 * s, 0.118 * s, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            }
            // Canadarm2
            b.seg([0.08 * s, 0.070 * s, 0.04 * s], [0.14 * s, 0.135 * s, 0.09 * s], EdgeKind::Accent);
            b.seg([0.14 * s, 0.135 * s, 0.09 * s], [0.19 * s, 0.095 * s, 0.15 * s], EdgeKind::Accent);

            Some(b.build("ISS (ZARYA)", "NASA BASELINE · 108.5×73m · 14 MODULES", s, ModelProvenance::CuratedBlueprint { reference: "NASA ISS Configuration R16 baseline" }))
        }

        WireframeKind::SpaceTiangong => {
            let s = 55.0_f32;
            b.add_x_tube(
                &[
                    (0.36 * s, 0.0, 0.018 * s, 0.018 * s),
                    (0.24 * s, 0.0, 0.030 * s, 0.030 * s),
                    (0.04 * s, 0.0, 0.044 * s, 0.044 * s),
                    (-0.18 * s, 0.0, 0.044 * s, 0.044 * s),
                    (-0.38 * s, 0.0, 0.034 * s, 0.034 * s),
                ],
                0.0, 12, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette,
            );
            b.add_z_tube(&[(0.03 * s, 0.0, 0.038 * s, 0.038 * s), (0.39 * s, 0.0, 0.036 * s, 0.036 * s)], 0.22 * s, 12, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_z_tube(&[(-0.03 * s, 0.0, 0.038 * s, 0.038 * s), (-0.39 * s, 0.0, 0.036 * s, 0.036 * s)], 0.22 * s, 12, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            for side in [-1.0_f32, 1.0] {
                b.add_solar_wing_sarj(0.22 * s, 0.0, side * 0.42 * s, 0.025 * s, 0.34 * s, 0.046 * s, 0.012 * s, 7, 1.57, 0.25, false);
                b.add_solar_wing_sarj(0.22 * s, 0.0, side * 0.42 * s, -0.025 * s, -0.34 * s, 0.046 * s, 0.012 * s, 7, 1.57, 0.25, false);
                b.add_box(-0.10 * s, 0.0, side * 0.135 * s, 0.08 * s, 0.004 * s, 0.17 * s, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            }
            Some(b.build("CSS TIANGONG", "TIANHE + WENTIAN + MENGTIAN · 55m", s, ModelProvenance::CuratedBlueprint { reference: "CMSA T-shaped CSS configuration" }))
        }

        WireframeKind::SpaceHubble => {
            let s = 13.2_f32;
            b.add_x_tube(
                &[
                    (0.42 * s, 0.0, 0.115 * s, 0.115 * s),
                    (0.10 * s, 0.0, 0.115 * s, 0.115 * s),
                    (0.06 * s, 0.0, 0.160 * s, 0.160 * s),
                    (-0.34 * s, 0.0, 0.160 * s, 0.160 * s),
                    (-0.38 * s, 0.0, 0.130 * s, 0.130 * s),
                ],
                0.0, 16, SurfaceMaterial::Composite, EdgeKind::Silhouette,
            );
            b.add_box(0.48 * s, 0.16 * s, 0.0, 0.12 * s, 0.01 * s, 0.16 * s, SurfaceMaterial::WhiteDome, EdgeKind::Accent);
            for side in [-1.0_f32, 1.0] {
                b.seg([-0.02 * s, 0.0, side * 0.16 * s], [-0.02 * s, 0.0, side * 0.24 * s], EdgeKind::Silhouette);
                b.add_box(-0.02 * s, 0.0, side * 0.38 * s, 0.18 * s, 0.01 * s, 0.28 * s, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            }
            for sgn in [-1.0_f32, 1.0] {
                b.seg([0.14 * s, sgn * 0.115 * s, 0.0], [0.14 * s, sgn * 0.34 * s, 0.0], EdgeKind::Structural);
                b.add_parabolic_dish(0.14 * s, sgn * 0.34 * s, 0.0, 0.06 * s, 0.02 * s, if sgn > 0.0 { 0.3 } else { 2.8 }, 10, SurfaceMaterial::WhiteDome);
            }
            Some(b.build("HUBBLE (HST)", "2.4m SPACE TELESCOPE · 13.2×4.2m", s, ModelProvenance::CuratedBlueprint { reference: "NASA HST external baseline" }))
        }

        WireframeKind::SpaceJwst => {
            // Iconic 21m × 14m diamond Kapton 5-layer sunshield + 6.5m golden hexagonal primary mirror!
            let s = 21.2_f32;
            for layer in 0..5 {
                let y = -0.10 * s + layer as f32 * 0.016 * s;
                let sc = 1.0 - layer as f32 * 0.03;
                b.add_polygon_prism(
                    &[
                        [0.50 * s * sc, 0.0],
                        [0.0, 0.33 * s * sc],
                        [-0.50 * s * sc, 0.0],
                        [0.0, -0.33 * s * sc],
                    ],
                    y, y + 0.005 * s,
                    if layer == 4 { SurfaceMaterial::WhiteDome } else { SurfaceMaterial::Composite },
                    if layer == 0 || layer == 4 { EdgeKind::Silhouette } else { EdgeKind::Detail },
                );
            }
            // Golden hexagonal primary mirror (6.5m) facing +X
            b.add_cylinder_frustum(0.06 * s, 0.0, 0.14 * s, 0.32 * s, 0.15 * s, 0.15 * s, 6, SurfaceMaterial::Copper, EdgeKind::Accent, 1, true, true);
            // Tripod secondary mirror support boom
            b.seg([0.08 * s, 0.36 * s, 0.0], [0.28 * s, 0.22 * s, 0.0], EdgeKind::Silhouette);
            b.seg([0.08 * s, 0.10 * s, 0.12 * s], [0.28 * s, 0.22 * s, 0.0], EdgeKind::Silhouette);
            b.seg([0.08 * s, 0.10 * s, -0.12 * s], [0.28 * s, 0.22 * s, 0.0], EdgeKind::Silhouette);
            b.add_sphere(0.28 * s, 0.22 * s, 0.0, 0.025 * s, 8, 4, SurfaceMaterial::Copper, EdgeKind::Accent);
            // Spacecraft bus & solar array underneath sunshield
            b.add_box(0.0, -0.18 * s, 0.0, 0.18 * s, 0.09 * s, 0.14 * s, SurfaceMaterial::Steel, EdgeKind::Structural);
            b.add_box(-0.22 * s, -0.18 * s, 0.0, 0.18 * s, 0.01 * s, 0.09 * s, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            Some(b.build("JWST OBSERVATORY", "6.5m GOLD MIRROR + SUNSHIELD · 21m", s, ModelProvenance::CuratedBlueprint { reference: "NASA JWST sunshield & primary mirror geometry" }))
        }

        WireframeKind::SpaceStarlink => {
            let s = 10.2_f32;
            b.add_box(0.0, 0.0, 0.0, 0.28 * s, 0.045 * s, 0.18 * s, SurfaceMaterial::Steel, EdgeKind::Silhouette);
            for ix in [-0.07_f32, 0.07] {
                b.add_box(ix * s, -0.028 * s, 0.0, 0.11 * s, 0.012 * s, 0.14 * s, SurfaceMaterial::Composite, EdgeKind::Accent);
            }
            for side in [-1.0_f32, 1.0] {
                b.add_box(0.0, 0.02 * s, side * 0.30 * s, 0.24 * s, 0.008 * s, 0.40 * s, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            }
            Some(b.build("STARLINK V2", "LEO LASER-MESH FLAT-PANEL · 10.2m", s, ModelProvenance::Representative))
        }

        WireframeKind::SpaceConstellation => {
            // OneWeb / Kuiper trapezoidal communications bus with twin canted solar wings & dual phased arrays
            let s = 8.4_f32;
            b.add_box(0.0, 0.0, 0.0, 0.24 * s, 0.18 * s, 0.18 * s, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            b.add_box(0.0, -0.10 * s, 0.0, 0.20 * s, 0.02 * s, 0.14 * s, SurfaceMaterial::Copper, EdgeKind::Accent);
            for side in [-1.0_f32, 1.0] {
                b.seg([0.0, 0.0, side * 0.09 * s], [0.0, 0.0, side * 0.16 * s], EdgeKind::Silhouette);
                b.add_box(0.0, 0.0, side * 0.36 * s, 0.16 * s, 0.008 * s, 0.38 * s, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            }
            Some(b.build("ONEWEB / KUIPER", "LEO BROADBAND CONSTELLATION · 8.4m", s, ModelProvenance::Representative))
        }

        WireframeKind::SpaceGnss => {
            let s = 20.0_f32;
            b.add_cylinder_frustum(0.0, 0.0, -0.14 * s, 0.14 * s, 0.14 * s, 0.14 * s, 8, SurfaceMaterial::Composite, EdgeKind::Silhouette, 1, true, true);
            for i in 0..8 {
                let a = (i as f32 / 8.0) * TAU;
                b.add_cylinder_frustum(0.095 * s * a.cos(), 0.095 * s * a.sin(), -0.24 * s, -0.14 * s, 0.014 * s, 0.018 * s, 6, SurfaceMaterial::Copper, EdgeKind::Accent, 3, true, false);
            }
            for side in [-1.0_f32, 1.0] {
                b.seg([0.0, 0.0, side * 0.14 * s], [0.0, 0.0, side * 0.21 * s], EdgeKind::Silhouette);
                b.add_box(0.0, 0.0, side * 0.365 * s, 0.19 * s, 0.008 * s, 0.31 * s, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            }
            Some(b.build("GNSS / GPS III", "MEO HELICAL L-BAND NAV · 20.0m", s, ModelProvenance::Representative))
        }

        WireframeKind::SpaceSatellite => {
            let s = 18.0_f32;
            b.add_box(0.0, 0.0, 0.0, 0.20 * s, 0.24 * s, 0.20 * s, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            b.add_box(0.0, 0.14 * s, 0.0, 0.14 * s, 0.05 * s, 0.14 * s, SurfaceMaterial::Steel, EdgeKind::Structural);
            for side in [-1.0_f32, 1.0] {
                b.seg([0.0, 0.0, side * 0.10 * s], [0.0, 0.0, side * 0.18 * s], EdgeKind::Silhouette);
                b.add_box(0.0, 0.0, side * 0.35 * s, 0.19 * s, 0.008 * s, 0.34 * s, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            }
            b.add_parabolic_dish(0.18 * s, 0.02 * s, 0.0, 0.10 * s, 0.032 * s, 1.35, 12, SurfaceMaterial::WhiteDome);
            b.add_cylinder_frustum(0.0, 0.0, -0.22 * s, -0.12 * s, 0.065 * s, 0.045 * s, 10, SurfaceMaterial::Copper, EdgeKind::Accent, 5, true, false);
            Some(b.build("ORBITAL SPACECRAFT", "3-AXIS BUS + DUAL REFLECTORS", s, ModelProvenance::Representative))
        }

        WireframeKind::SpaceLaunchRocket => {
            let s = 70.0_f32;
            b.add_ground_slab(0.0, 0.0, 0.0, 42.0, 2.8, 32.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_cylinder_frustum(3.0, 0.0, 0.0, 36.0, 2.8, 2.8, 16, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, true, false);
            b.add_cylinder_frustum(3.0, 0.0, 36.0, 42.0, 2.8, 2.8, 16, SurfaceMaterial::HullDark, EdgeKind::Accent, 4, false, false);
            b.add_cylinder_frustum(3.0, 0.0, 42.0, 52.0, 2.8, 2.8, 16, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, false, false);
            b.add_cylinder_frustum(3.0, 0.0, 52.0, 61.0, 3.8, 3.8, 16, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, true, false);
            b.add_dome(3.0, 61.0, 0.0, 3.8, 9.0, 16, 4, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            for k in 0..4 {
                let a = (k as f32 / 4.0) * TAU + 0.785;
                let (ca, sa) = (a.cos(), a.sin());
                b.seg([3.0 + 2.8 * ca, 12.0, 2.8 * sa], [3.0 + 4.8 * ca, 0.0, 4.8 * sa], EdgeKind::Accent);
                b.add_box(3.0 + 3.8 * ca, 34.0, 3.8 * sa, 1.5, 2.0, 1.5, SurfaceMaterial::HullDark, EdgeKind::Accent);
            }
            b.add_lattice_tower_y(-10.0, 0.0, 0.0, 64.0, 6.0, 4.5, 9, EdgeKind::Structural);
            Some(b.build("ORBITAL LAUNCHER", "HEAVY-LIFT PAD + STRONGBACK · 70m", s, ModelProvenance::Representative))
        }

        WireframeKind::DsnRadioDish => {
            let s = 70.0_f32;
            b.add_ground_slab(0.0, 0.0, 0.0, 52.0, 2.0, 52.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_cylinder_frustum(0.0, 0.0, 0.0, 16.0, 16.5, 15.0, 16, SurfaceMaterial::Concrete, EdgeKind::Silhouette, 4, true, true);
            b.add_lattice_tower_y(0.0, 0.0, 16.0, 32.0, 18.0, 12.0, 3, EdgeKind::Structural);
            b.add_parabolic_dish(2.0, 34.0, 0.0, 34.0, 11.0, 0.58, 20, SurfaceMaterial::WhiteDome);
            b.add_box(-7.0, 26.0, 0.0, 9.0, 9.0, 11.0, SurfaceMaterial::Steel, EdgeKind::Detail);
            Some(b.build("NASA DSN 70m DISH", "DEEP SPACE PARABOLIC ARRAY · 70m", s, ModelProvenance::CuratedBlueprint { reference: "NASA JPL 70m DSS-14/43/63 antenna" }))
        }

        WireframeKind::OceanGlider => {
            // Autonomous Winged Underwater Ocean Glider (Slocum / Seaglider class, 2.2m L × 1.2m wingspan)
            let s = 2.2_f32;
            b.add_x_tube(
                &[
                    (0.50 * s, 0.0, 0.0, 0.0),
                    (0.38 * s, 0.0, 0.068 * s, 0.068 * s),
                    (0.24 * s, 0.0, 0.082 * s, 0.082 * s),
                    (-0.28 * s, 0.0, 0.082 * s, 0.082 * s),
                    (-0.42 * s, 0.0, 0.056 * s, 0.056 * s),
                    (-0.50 * s, 0.0, 0.0, 0.0),
                ],
                0.0, 16, SurfaceMaterial::HullAccent, EdgeKind::Silhouette,
            );
            // Swept buoyancy-glide wings (±Z)
            for side in [-1.0_f32, 1.0] {
                b.add_polygon_prism(
                    &[
                        [0.08 * s, side * 0.06 * s],
                        [-0.08 * s, side * 0.06 * s],
                        [-0.24 * s, side * 0.42 * s],
                        [-0.14 * s, side * 0.42 * s],
                    ],
                    -0.012 * s, 0.012 * s, SurfaceMaterial::Composite, EdgeKind::Accent,
                );
            }
            // Swept dorsal tail fin + Iridium comms mast
            b.add_box(-0.34 * s, 0.14 * s, 0.0, 0.16 * s, 0.22 * s, 0.014 * s, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
            b.seg([-0.38 * s, 0.24 * s, 0.0], [-0.46 * s, 0.44 * s, 0.0], EdgeKind::Accent);
            // Nose CTD salinity/temperature payload collar
            b.add_x_tube(&[(0.32 * s, 0.0, 0.086 * s, 0.086 * s), (0.28 * s, 0.0, 0.086 * s, 0.086 * s)], 0.0, 14, SurfaceMaterial::Steel, EdgeKind::Accent);
            Some(b.build("AUTONOMOUS OCEAN GLIDER", "SLOCUM / SEAGLIDER WINGED AUV · 2.2m", s, ModelProvenance::Representative))
        }

        WireframeKind::AsteroidNeo(archetype) => {
            let s = 350.0_f32;
            let rings = 10usize;
            let segs = 16usize;
            let mut prev: Vec<u32> = Vec::new();
            for r in 0..=rings {
                let phi = ((r as f32 / rings as f32) - 0.5) * PI;
                let mut cur = Vec::with_capacity(segs);
                for sg in 0..segs {
                    let th = (sg as f32 / segs as f32) * TAU;
                    let (mut sx, mut sy, mut sz) = match archetype % 3 {
                        0 => (126.0, 112.0, 118.0),
                        1 => (168.0, 80.0, 88.0),
                        _ => (175.0, 70.0, 74.0),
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
                        + 0.075 * ((sg as f32 * 2.7 + r as f32 * 1.9 + archetype as f32).sin())
                        + 0.04 * ((sg as f32 * 5.1 - r as f32 * 3.3).cos());
                    cur.push(b.v(u * sx * jitter, v * sy * jitter, w * sz * jitter));
                }
                if !prev.is_empty() {
                    for sg in 0..segs {
                        let sn = (sg + 1) % segs;
                        let f = b.quad(prev[sn], prev[sg], cur[sg], cur[sn], SurfaceMaterial::Concrete);
                        let ek = if r == rings / 2 { EdgeKind::Accent } else if r % 2 == 0 { EdgeKind::Structural } else { EdgeKind::Detail };
                        b.edge(cur[sg], cur[sn], ek, f, None);
                        if sg % 2 == 0 {
                            b.edge(prev[sg], cur[sg], EdgeKind::Detail, f, None);
                        }
                    }
                }
                prev = cur;
            }
            Some(b.build("NEAR-EARTH ASTEROID", "HIGH-RES RADAR SHAPE MODEL", s, ModelProvenance::Representative))
        }

        _ => None,
    }
}

/// Legacy compatibility shim.
#[allow(dead_code)]
pub(crate) fn build_space_model(
    _kind: WireframeKind,
    _b: &mut super::mesh::MeshBuilder,
) -> Option<(&'static str, &'static str, bool, f32)> {
    None
}
