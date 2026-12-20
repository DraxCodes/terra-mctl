//! High-Fidelity Metre-Scale Naval & Commercial Vessel Blueprint Library (12 Real-World Ships).
//! Generates closed watertight lofted hulls (`SurfaceMeshBuilder`) with bulbous bows, flared sheer lines,
//! TEU container stacks, Moss cryo spheres, jib cranes, cruise balcony decks, Aegis SPY masts,
//! carrier angled flight decks, nuclear attack submarines, and live AIS length/beam scaling.

use std::f32::consts::TAU;
use std::sync::Arc;

use crate::feeds::ships::Ship;

use super::geometry::{ModelGeometry, ModelProvenance, SurfaceMaterial, SurfaceMeshBuilder};
use super::{classify_ship_wireframe_detailed, EdgeKind, WireframeKind, WireframeModel};

/// Builds a closed-surface metre-scale `ModelGeometry` for any ship `WireframeKind`.
/// Coordinates: `+X` bow, `+Y` up, `+Z` port (normalized around base hull length `base_len_m` metres).
pub(crate) fn build_ship_geometry(kind: WireframeKind) -> Option<ModelGeometry> {
    let mut b = SurfaceMeshBuilder::new();
    match kind {
        WireframeKind::ShipContainer => {
            let l = 400.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.50 * l, 0.032 * l, -0.052 * l, 0.004 * l, 0.002 * l),
                    (0.42 * l, 0.018 * l, -0.062 * l, 0.058 * l, 0.038 * l),
                    (0.30 * l, 0.006 * l, -0.064 * l, 0.084 * l, 0.072 * l),
                    (0.00 * l, 0.004 * l, -0.064 * l, 0.086 * l, 0.078 * l),
                    (-0.32 * l, 0.006 * l, -0.064 * l, 0.084 * l, 0.074 * l),
                    (-0.46 * l, 0.012 * l, -0.056 * l, 0.068 * l, 0.048 * l),
                    (-0.50 * l, 0.014 * l, -0.044 * l, 0.056 * l, 0.034 * l),
                ],
                SurfaceMaterial::HullDark, SurfaceMaterial::Steel, true,
            );
            for (idx, &(bx, bl, bh)) in [
                (0.32_f32, 0.095_f32, 0.064_f32),
                (0.20, 0.105, 0.088),
                (0.07, 0.105, 0.098),
                (-0.06, 0.105, 0.098),
                (-0.27, 0.105, 0.088),
                (-0.40, 0.095, 0.074),
            ].iter().enumerate() {
                let mat = if idx % 2 == 0 { SurfaceMaterial::HullAccent } else { SurfaceMaterial::Steel };
                b.add_curtain_wall_box(bx * l, (0.005 + bh * 0.5) * l, 0.0, bl * l, bh * l, 0.152 * l, 3, 2, 4, mat, EdgeKind::Structural);
            }
            // Twin-island navigation bridge & funnel
            b.add_curtain_wall_box(-0.17 * l, 0.095 * l, 0.0, 0.056 * l, 0.18 * l, 0.135 * l, 5, 1, 3, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_box(-0.17 * l, 0.175 * l, 0.0, 0.030 * l, 0.024 * l, 0.215 * l, SurfaceMaterial::Glazing, EdgeKind::Accent);
            b.seg([-0.17 * l, 0.187 * l, 0.0], [-0.17 * l, 0.255 * l, 0.0], EdgeKind::Accent);
            b.add_box(-0.34 * l, 0.135 * l, 0.0, 0.048 * l, 0.11 * l, 0.045 * l, SurfaceMaterial::HullAccent, EdgeKind::Structural);
            Some(b.build("ULCV CONTAINER", "24,000 TEU CLASS · 400×61m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipOilTanker => {
            let l = 335.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.50 * l, 0.026 * l, -0.056 * l, 0.006 * l, 0.003 * l),
                    (0.42 * l, 0.014 * l, -0.064 * l, 0.072 * l, 0.058 * l),
                    (0.28 * l, 0.006 * l, -0.066 * l, 0.098 * l, 0.090 * l),
                    (0.00 * l, 0.005 * l, -0.066 * l, 0.100 * l, 0.094 * l),
                    (-0.32 * l, 0.006 * l, -0.066 * l, 0.098 * l, 0.090 * l),
                    (-0.46 * l, 0.012 * l, -0.058 * l, 0.074 * l, 0.054 * l),
                    (-0.50 * l, 0.014 * l, -0.044 * l, 0.060 * l, 0.036 * l),
                ],
                SurfaceMaterial::HullDark, SurfaceMaterial::HullAccent, true,
            );
            for z in [-0.018_f32, 0.0, 0.018] {
                b.seg([0.36 * l, 0.016 * l, z * l], [-0.34 * l, 0.016 * l, z * l], EdgeKind::Accent);
            }
            b.add_box(0.02 * l, 0.028 * l, 0.0, 0.075 * l, 0.042 * l, 0.175 * l, SurfaceMaterial::Steel, EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                b.seg([0.04 * l, 0.008 * l, s * 0.062 * l], [0.04 * l, 0.095 * l, s * 0.062 * l], EdgeKind::Structural);
                b.seg([0.04 * l, 0.095 * l, s * 0.062 * l], [0.12 * l, 0.070 * l, s * 0.088 * l], EdgeKind::Accent);
            }
            b.add_curtain_wall_box(-0.39 * l, 0.080 * l, 0.0, 0.115 * l, 0.150 * l, 0.148 * l, 5, 2, 3, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_box(-0.36 * l, 0.148 * l, 0.0, 0.036 * l, 0.024 * l, 0.215 * l, SurfaceMaterial::Glazing, EdgeKind::Accent);
            b.add_box(-0.45 * l, 0.135 * l, 0.0, 0.042 * l, 0.095 * l, 0.042 * l, SurfaceMaterial::HullAccent, EdgeKind::Structural);
            Some(b.build("VLCC OIL TANKER", "300K DWT CRUDE · 335×60m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipLngMoss => {
            let l = 290.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.49 * l, 0.028 * l, -0.050 * l, 0.005 * l, 0.002 * l),
                    (0.39 * l, 0.012 * l, -0.058 * l, 0.066 * l, 0.052 * l),
                    (0.24 * l, 0.004 * l, -0.060 * l, 0.088 * l, 0.078 * l),
                    (-0.28 * l, 0.004 * l, -0.060 * l, 0.088 * l, 0.078 * l),
                    (-0.44 * l, 0.010 * l, -0.052 * l, 0.068 * l, 0.048 * l),
                    (-0.49 * l, 0.012 * l, -0.040 * l, 0.054 * l, 0.032 * l),
                ],
                SurfaceMaterial::HullDark, SurfaceMaterial::Steel, true,
            );
            for &x in &[0.27_f32, 0.10, -0.07, -0.24] {
                b.add_sphere(x * l, 0.042 * l, 0.0, 0.072 * l, 14, 8, SurfaceMaterial::WhiteDome, EdgeKind::Accent);
                b.add_cylinder_frustum(x * l, 0.0, 0.004 * l, 0.026 * l, 0.068 * l, 0.070 * l, 12, SurfaceMaterial::Steel, EdgeKind::Structural, 4, false, false);
            }
            b.add_box(0.015 * l, 0.122 * l, 0.0, 0.62 * l, 0.016 * l, 0.028 * l, SurfaceMaterial::Steel, EdgeKind::Silhouette);
            b.add_curtain_wall_box(-0.39 * l, 0.085 * l, 0.0, 0.115 * l, 0.155 * l, 0.145 * l, 5, 2, 3, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_box(-0.36 * l, 0.155 * l, 0.0, 0.032 * l, 0.024 * l, 0.195 * l, SurfaceMaterial::Glazing, EdgeKind::Accent);
            Some(b.build("MOSS LNG CARRIER", "4× SPHERICAL CRYO TANKS · 290m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipBulkCarrier => {
            let l = 225.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.49 * l, 0.028 * l, -0.052 * l, 0.005 * l, 0.002 * l),
                    (0.40 * l, 0.012 * l, -0.060 * l, 0.062 * l, 0.048 * l),
                    (0.26 * l, 0.004 * l, -0.062 * l, 0.082 * l, 0.074 * l),
                    (-0.30 * l, 0.004 * l, -0.062 * l, 0.082 * l, 0.074 * l),
                    (-0.45 * l, 0.010 * l, -0.054 * l, 0.064 * l, 0.044 * l),
                    (-0.49 * l, 0.012 * l, -0.042 * l, 0.050 * l, 0.030 * l),
                ],
                SurfaceMaterial::HullDark, SurfaceMaterial::HullAccent, true,
            );
            for i in 0..5 {
                let x = (0.28 - i as f32 * 0.135) * l;
                b.add_box(x, 0.020 * l, 0.0, 0.100 * l, 0.028 * l, 0.122 * l, SurfaceMaterial::Steel, EdgeKind::Structural);
            }
            for i in 0..4 {
                let x = (0.212 - i as f32 * 0.135) * l;
                b.add_cylinder_frustum(x, 0.0, 0.005 * l, 0.105 * l, 0.014 * l, 0.011 * l, 8, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, false, true);
                b.add_box(x, 0.112 * l, 0.0, 0.026 * l, 0.022 * l, 0.022 * l, SurfaceMaterial::HullAccent, EdgeKind::Accent);
                b.seg([x, 0.112 * l, 0.0], [x + 0.095 * l, 0.185 * l, 0.018 * l], EdgeKind::Accent);
                b.seg([x, 0.145 * l, 0.0], [x + 0.095 * l, 0.185 * l, 0.018 * l], EdgeKind::Detail);
            }
            b.add_curtain_wall_box(-0.40 * l, 0.082 * l, 0.0, 0.105 * l, 0.148 * l, 0.135 * l, 5, 2, 3, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            Some(b.build("BULK CARRIER", "GEARED 5-HOLD + 4× CRANES · 225m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipCruiseLiner => {
            let l = 340.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.50 * l, 0.034 * l, -0.042 * l, 0.004 * l, 0.002 * l),
                    (0.40 * l, 0.024 * l, -0.048 * l, 0.056 * l, 0.040 * l),
                    (0.24 * l, 0.018 * l, -0.050 * l, 0.078 * l, 0.068 * l),
                    (-0.34 * l, 0.018 * l, -0.050 * l, 0.078 * l, 0.068 * l),
                    (-0.48 * l, 0.020 * l, -0.042 * l, 0.062 * l, 0.044 * l),
                ],
                SurfaceMaterial::WhiteDome, SurfaceMaterial::Composite, true,
            );
            b.add_curtain_wall_box(-0.04 * l, 0.088 * l, 0.0, 0.78 * l, 0.135 * l, 0.142 * l, 6, 10, 2, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_box(0.32 * l, 0.125 * l, 0.0, 0.075 * l, 0.042 * l, 0.185 * l, SurfaceMaterial::Glazing, EdgeKind::Accent);
            b.add_box(-0.06 * l, 0.172 * l, 0.0, 0.56 * l, 0.034 * l, 0.115 * l, SurfaceMaterial::Composite, EdgeKind::Structural);
            b.add_dome(0.14 * l, 0.188 * l, 0.0, 0.048 * l, 0.030 * l, 12, 3, SurfaceMaterial::Glazing, EdgeKind::Accent);
            b.add_cylinder_frustum(-0.14 * l, 0.0, 0.188 * l, 0.258 * l, 0.038 * l, 0.024 * l, 10, SurfaceMaterial::HullAccent, EdgeKind::Accent, 3, false, true);
            b.add_cylinder_frustum(-0.24 * l, 0.0, 0.188 * l, 0.250 * l, 0.034 * l, 0.022 * l, 10, SurfaceMaterial::HullAccent, EdgeKind::Accent, 3, false, true);
            Some(b.build("MEGA CRUISE LINER", "14-DECK PASSENGER SHIP · 340m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipRoRoFerry => {
            let l = 200.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.48 * l, 0.030 * l, -0.048 * l, 0.005 * l, 0.002 * l),
                    (0.38 * l, 0.020 * l, -0.056 * l, 0.068 * l, 0.052 * l),
                    (0.24 * l, 0.016 * l, -0.058 * l, 0.086 * l, 0.076 * l),
                    (-0.42 * l, 0.016 * l, -0.058 * l, 0.086 * l, 0.076 * l),
                    (-0.48 * l, 0.018 * l, -0.046 * l, 0.078 * l, 0.062 * l),
                ],
                SurfaceMaterial::HullDark, SurfaceMaterial::Steel, true,
            );
            b.add_curtain_wall_box(-0.04 * l, 0.095 * l, 0.0, 0.82 * l, 0.155 * l, 0.168 * l, 4, 8, 2, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_box(0.34 * l, 0.185 * l, 0.0, 0.075 * l, 0.034 * l, 0.195 * l, SurfaceMaterial::Glazing, EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                b.add_box(-0.22 * l, 0.215 * l, s * 0.042 * l, 0.055 * l, 0.085 * l, 0.028 * l, SurfaceMaterial::HullAccent, EdgeKind::Structural);
            }
            b.loop_pts(&[
                [-0.46 * l, 0.018 * l, -0.056 * l],
                [-0.46 * l, 0.018 * l, 0.056 * l],
                [-0.53 * l, 0.135 * l, 0.052 * l],
                [-0.53 * l, 0.135 * l, -0.052 * l],
            ], EdgeKind::Accent);
            Some(b.build("RO-RO / CAR FERRY", "MULTI-DECK VEHICLE CARRIER · 200m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipTugboat => {
            let l = 38.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.44 * l, 0.055 * l, -0.068 * l, 0.030 * l, 0.018 * l),
                    (0.32 * l, 0.040 * l, -0.082 * l, 0.135 * l, 0.105 * l),
                    (0.05 * l, 0.022 * l, -0.084 * l, 0.160 * l, 0.138 * l),
                    (-0.36 * l, 0.018 * l, -0.078 * l, 0.148 * l, 0.120 * l),
                    (-0.44 * l, 0.018 * l, -0.062 * l, 0.125 * l, 0.092 * l),
                ],
                SurfaceMaterial::HullDark, SurfaceMaterial::Steel, false,
            );
            b.add_box(0.08 * l, 0.082 * l, 0.0, 0.30 * l, 0.115 * l, 0.20 * l, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_curtain_wall_box(0.12 * l, 0.172 * l, 0.0, 0.18 * l, 0.075 * l, 0.16 * l, 1, 4, 4, SurfaceMaterial::Glazing, EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                b.add_cylinder_frustum(-0.04 * l, s * 0.062 * l, 0.140 * l, 0.245 * l, 0.018 * l, 0.015 * l, 8, SurfaceMaterial::HullAccent, EdgeKind::Structural, 4, false, true);
            }
            b.seg([0.12 * l, 0.210 * l, 0.0], [0.10 * l, 0.34 * l, 0.0], EdgeKind::Accent);
            b.add_z_tube(&[(-0.055 * l, 0.048 * l, 0.032 * l, 0.032 * l), (0.055 * l, 0.048 * l, 0.032 * l, 0.032 * l)], -0.18 * l, 10, SurfaceMaterial::Steel, EdgeKind::Accent);
            Some(b.build("ESCORT / AHTS TUG", "OFFSHORE TOWING VESSEL · 38×13m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipYacht => {
            let l = 85.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.50 * l, 0.042 * l, -0.036 * l, 0.004 * l, 0.002 * l),
                    (0.34 * l, 0.028 * l, -0.044 * l, 0.056 * l, 0.042 * l),
                    (0.06 * l, 0.016 * l, -0.046 * l, 0.088 * l, 0.072 * l),
                    (-0.36 * l, 0.010 * l, -0.042 * l, 0.084 * l, 0.068 * l),
                    (-0.48 * l, 0.002 * l, -0.034 * l, 0.072 * l, 0.056 * l),
                ],
                SurfaceMaterial::WhiteDome, SurfaceMaterial::Composite, false,
            );
            b.add_box(-0.06 * l, 0.052 * l, 0.0, 0.56 * l, 0.058 * l, 0.135 * l, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_box(-0.02 * l, 0.102 * l, 0.0, 0.42 * l, 0.046 * l, 0.112 * l, SurfaceMaterial::Glazing, EdgeKind::Silhouette);
            b.add_box(0.02 * l, 0.145 * l, 0.0, 0.24 * l, 0.040 * l, 0.088 * l, SurfaceMaterial::WhiteDome, EdgeKind::Structural);
            b.seg([0.04 * l, 0.165 * l, 0.0], [-0.04 * l, 0.265 * l, 0.0], EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                b.add_sphere(0.0, 0.185 * l, s * 0.030 * l, 0.016 * l, 8, 5, SurfaceMaterial::WhiteDome, EdgeKind::Accent);
            }
            Some(b.build("SUPERYACHT", "TERRACED MOTOR YACHT · 85×14m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipNavalFrigate => {
            let l = 155.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.50 * l, 0.036 * l, -0.038 * l, 0.004 * l, 0.002 * l),
                    (0.34 * l, 0.022 * l, -0.048 * l, 0.050 * l, 0.056 * l),
                    (0.10 * l, 0.012 * l, -0.050 * l, 0.066 * l, 0.074 * l),
                    (-0.30 * l, 0.008 * l, -0.050 * l, 0.064 * l, 0.072 * l),
                    (-0.48 * l, 0.006 * l, -0.042 * l, 0.058 * l, 0.064 * l),
                ],
                SurfaceMaterial::Steel, SurfaceMaterial::HullDark, true,
            );
            b.add_box(0.32 * l, 0.038 * l, 0.0, 0.048 * l, 0.030 * l, 0.034 * l, SurfaceMaterial::Steel, EdgeKind::Accent);
            b.seg([0.34 * l, 0.044 * l, 0.0], [0.42 * l, 0.060 * l, 0.0], EdgeKind::Accent);
            b.add_box(0.08 * l, 0.074 * l, 0.0, 0.145 * l, 0.115 * l, 0.100 * l, SurfaceMaterial::Steel, EdgeKind::Silhouette);
            b.add_lattice_tower_y(0.08 * l, 0.0, 0.132 * l, 0.275 * l, 0.052 * l, 0.014 * l, 4, EdgeKind::Accent);
            b.add_box(-0.07 * l, 0.068 * l, 0.0, 0.075 * l, 0.095 * l, 0.066 * l, SurfaceMaterial::Steel, EdgeKind::Structural);
            b.add_box(-0.16 * l, 0.058 * l, 0.0, 0.065 * l, 0.078 * l, 0.062 * l, SurfaceMaterial::Steel, EdgeKind::Structural);
            b.add_box(-0.27 * l, 0.048 * l, 0.0, 0.125 * l, 0.076 * l, 0.086 * l, SurfaceMaterial::Steel, EdgeKind::Silhouette);
            let hc: Vec<[f32; 3]> = (0..14)
                .map(|i| {
                    let a = (i as f32 / 14.0) * TAU;
                    [(-0.41 + 0.048 * a.cos()) * l, 0.012 * l, 0.048 * a.sin() * l]
                })
                .collect();
            b.loop_pts(&hc, EdgeKind::Accent);
            Some(b.build("NAVAL DESTROYER", "AEGIS / FREMM CLASS · 155×20m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipAircraftCarrier => {
            let l = 333.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.48 * l, 0.025 * l, -0.058 * l, 0.008 * l, 0.004 * l),
                    (0.32 * l, 0.025 * l, -0.066 * l, 0.062 * l, 0.054 * l),
                    (0.00 * l, 0.025 * l, -0.066 * l, 0.074 * l, 0.068 * l),
                    (-0.34 * l, 0.025 * l, -0.066 * l, 0.072 * l, 0.064 * l),
                    (-0.48 * l, 0.025 * l, -0.054 * l, 0.060 * l, 0.046 * l),
                ],
                SurfaceMaterial::Steel, SurfaceMaterial::HullDark, true,
            );
            // Iconic cantilevered angled flight deck prism
            b.add_polygon_prism(
                &[
                    [0.49 * l, 0.042 * l],
                    [0.49 * l, -0.046 * l],
                    [0.24 * l, -0.065 * l],
                    [0.14 * l, -0.142 * l],
                    [-0.36 * l, -0.128 * l],
                    [-0.49 * l, -0.068 * l],
                    [-0.49 * l, 0.095 * l],
                    [0.24 * l, 0.105 * l],
                ],
                0.036 * l, 0.056 * l, SurfaceMaterial::HullDark, EdgeKind::Silhouette,
            );
            b.seg([0.46 * l, 0.058 * l, 0.015 * l], [0.16 * l, 0.058 * l, 0.022 * l], EdgeKind::Accent);
            b.seg([0.46 * l, 0.058 * l, -0.018 * l], [0.16 * l, 0.058 * l, -0.012 * l], EdgeKind::Accent);
            b.seg([0.12 * l, 0.058 * l, -0.108 * l], [-0.46 * l, 0.058 * l, -0.022 * l], EdgeKind::Accent);
            b.add_box(-0.18 * l, 0.115 * l, 0.088 * l, 0.115 * l, 0.118 * l, 0.036 * l, SurfaceMaterial::Steel, EdgeKind::Silhouette);
            b.add_box(-0.18 * l, 0.185 * l, 0.088 * l, 0.055 * l, 0.036 * l, 0.030 * l, SurfaceMaterial::Glazing, EdgeKind::Accent);
            b.seg([-0.18 * l, 0.203 * l, 0.088 * l], [-0.18 * l, 0.275 * l, 0.088 * l], EdgeKind::Accent);
            Some(b.build("NUCLEAR SUPERCARRIER", "ANGLED FLIGHT DECK · 333×78m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipSubmarine => {
            let l = 115.0_f32;
            b.add_x_tube(
                &[
                    (0.50 * l, 0.0, 0.0, 0.0),
                    (0.46 * l, 0.0, 0.042 * l, 0.042 * l),
                    (0.38 * l, 0.0, 0.068 * l, 0.068 * l),
                    (0.24 * l, 0.0, 0.076 * l, 0.076 * l),
                    (-0.16 * l, 0.0, 0.076 * l, 0.076 * l),
                    (-0.32 * l, 0.0, 0.052 * l, 0.052 * l),
                    (-0.44 * l, 0.0, 0.024 * l, 0.024 * l),
                    (-0.49 * l, 0.0, 0.0, 0.0),
                ],
                0.0, 16, SurfaceMaterial::HullDark, EdgeKind::Silhouette,
            );
            b.add_x_tube(
                &[
                    (0.24 * l, 0.115 * l, 0.065 * l, 0.008 * l),
                    (0.20 * l, 0.115 * l, 0.068 * l, 0.022 * l),
                    (0.06 * l, 0.115 * l, 0.068 * l, 0.022 * l),
                    (0.02 * l, 0.115 * l, 0.062 * l, 0.008 * l),
                ],
                0.0, 10, SurfaceMaterial::HullDark, EdgeKind::Silhouette,
            );
            for s in [-1.0_f32, 1.0] {
                b.add_box(0.16 * l, 0.125 * l, s * 0.065 * l, 0.055 * l, 0.010 * l, 0.090 * l, SurfaceMaterial::Steel, EdgeKind::Accent);
                b.add_box(-0.40 * l, 0.0, s * 0.075 * l, 0.065 * l, 0.010 * l, 0.110 * l, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
            }
            b.seg([0.16 * l, 0.180 * l, 0.0], [0.16 * l, 0.255 * l, 0.0], EdgeKind::Accent);
            b.add_box(-0.40 * l, 0.068 * l, 0.0, 0.068 * l, 0.088 * l, 0.012 * l, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
            b.add_box(-0.40 * l, -0.060 * l, 0.0, 0.062 * l, 0.072 * l, 0.012 * l, SurfaceMaterial::HullDark, EdgeKind::Structural);
            Some(b.build("NUCLEAR SUBMARINE", "SSN / SSBN TEARDROP HULL · 115m", l, ModelProvenance::Representative))
        }

        WireframeKind::ShipFishingTrawler => {
            let l = 62.0_f32;
            b.add_ship_hull_loft(
                &[
                    (0.46 * l, 0.052 * l, -0.058 * l, 0.008 * l, 0.004 * l),
                    (0.34 * l, 0.034 * l, -0.068 * l, 0.095 * l, 0.074 * l),
                    (0.10 * l, 0.018 * l, -0.072 * l, 0.120 * l, 0.102 * l),
                    (-0.34 * l, 0.015 * l, -0.068 * l, 0.114 * l, 0.094 * l),
                    (-0.45 * l, 0.015 * l, -0.052 * l, 0.102 * l, 0.078 * l),
                ],
                SurfaceMaterial::HullAccent, SurfaceMaterial::Steel, false,
            );
            b.add_box(0.28 * l, 0.055 * l, 0.0, 0.24 * l, 0.052 * l, 0.175 * l, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_curtain_wall_box(0.12 * l, 0.102 * l, 0.0, 0.19 * l, 0.135 * l, 0.155 * l, 2, 3, 3, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.seg([0.12 * l, 0.170 * l, 0.0], [0.10 * l, 0.295 * l, 0.0], EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                b.seg([-0.34 * l, 0.016 * l, s * 0.102 * l], [-0.40 * l, 0.215 * l, s * 0.088 * l], EdgeKind::Accent);
                b.seg([-0.44 * l, 0.016 * l, s * 0.102 * l], [-0.40 * l, 0.215 * l, s * 0.088 * l], EdgeKind::Accent);
            }
            b.seg([-0.40 * l, 0.215 * l, -0.088 * l], [-0.40 * l, 0.215 * l, 0.088 * l], EdgeKind::Accent);
            Some(b.build("FACTORY TRAWLER", "STERN GANTRY FISHING · 62×13m", l, ModelProvenance::Representative))
        }

        _ => None,
    }
}

/// Returns a `WireframeModel` for a live AIS vessel, anisotropically scaling hull length & beam
/// from real reported AIS `length_m` and `beam_m` when present (tagged `MetadataArchetype`)!
pub fn get_ship_wireframe_for_vessel(ship: &Ship) -> Arc<WireframeModel> {
    let type_hint = match ship.ship_type {
        80..=89 => "tanker",
        70..=79 => "cargo container",
        60..=69 => "passenger cruise",
        52 | 31 | 32 => "tug",
        36 | 37 => "yacht",
        30 => "fishing trawler",
        35 => "navy military",
        _ => "vessel",
    };
    let kind = classify_ship_wireframe_detailed(ship.category, ship.ship_type, type_hint, &ship.name);
    let Some(mut geo) = build_ship_geometry(kind) else {
        return super::get_wireframe(kind);
    };

    if let Some(len) = ship.length_m.filter(|&l| (12..=480).contains(&l)) {
        let target_l = len as f32;
        let base_l = geo.scale_meters.max(10.0);
        let sx = (target_l / base_l).clamp(0.35, 3.0);
        let (_, bh) = geo.bounds();
        let base_beam = (bh[2] * 2.0).max(2.0);
        let sz = if let Some(beam) = ship.beam_m.filter(|&w| (3..=90).contains(&w)) {
            ((beam as f32) / base_beam).clamp(0.45, 2.4)
        } else {
            sx
        };
        let sy = (sx * 0.65 + sz * 0.35).clamp(0.45, 2.5);
        geo.scale_axes(sx, sy, sz);
        geo.scale_meters = target_l;
        geo.provenance = ModelProvenance::MetadataArchetype;
        if let Some(beam) = ship.beam_m.filter(|&w| (3..=90).contains(&w)) {
            geo.subtitle = format!("AIS DIMENSIONED · {}×{}m", len, beam);
        } else {
            geo.subtitle = format!("AIS LENGTH · {}m", len);
        }
    }

    Arc::new(Arc::new(geo).to_wireframe_model(true))
}

/// Legacy compatibility shim.
#[allow(dead_code)]
pub(crate) fn build_ship_model(
    _kind: WireframeKind,
    _b: &mut super::mesh::MeshBuilder,
) -> Option<(&'static str, &'static str, bool, f32)> {
    None
}
