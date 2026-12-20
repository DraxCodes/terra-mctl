//! High-Fidelity Metre-Scale Architectural, Nuclear, Energy, Infrastructure & Ocean-Science Blueprints.
//! Every model is built via `SurfaceMeshBuilder` producing BOTH closed depth-occluding surface
//! triangles (`SurfaceMaterial` tagged for CPU hidden-line & 4× MSAA GPU CAD Skinned mode) AND
//! crisp face-linked technical/silhouette edges with explicit `ModelProvenance` metadata.

use std::f32::consts::TAU;

use glam::Vec3;

use crate::feeds::global_intel::{CoolingSystem, PowerPlant, PowerPlantKind, ReactorFamily};

use super::geometry::{ModelGeometry, ModelProvenance, SurfaceMaterial, SurfaceMeshBuilder};
use super::{EdgeKind, WireframeKind};

/// Helper: add a cooling tower array or once-through coastal seawall/river channel matching `CoolingSystem`.
fn add_cooling_infrastructure(
    b: &mut SurfaceMeshBuilder,
    cooling: CoolingSystem,
    site_w: f32,
    site_d: f32,
    rear_z: f32,
) {
    match cooling {
        CoolingSystem::NaturalDraftTowers(n) => {
            let count = (n as usize).clamp(1, 6);
            let spacing = (site_w * 0.78 / count as f32).clamp(62.0, 92.0);
            let x_start = -((count - 1) as f32) * spacing * 0.5;
            let r_base = if count <= 2 { 34.0 } else if count <= 4 { 27.0 } else { 22.0 };
            let height = if count <= 2 { 148.0 } else if count <= 4 { 126.0 } else { 108.0 };
            for i in 0..count {
                let x = x_start + i as f32 * spacing;
                b.add_hyperboloid_tower(x, rear_z, 0.0, height, r_base, 20, SurfaceMaterial::Concrete);
            }
        }
        CoolingSystem::MechanicalDraft(n) => {
            let banks = ((n as usize).clamp(1, 9)).min(6);
            let cols = if banks <= 3 { banks } else { 3 };
            let rows = (banks + cols - 1) / cols;
            for r in 0..rows {
                for c in 0..cols {
                    let idx = r * cols + c;
                    if idx >= banks {
                        break;
                    }
                    let bx = (c as f32 - (cols - 1) as f32 * 0.5) * 62.0;
                    let bz = rear_z - r as f32 * 28.0;
                    // Low forced-air mechanical-draft cell bank (16m H — NO hyperboloid!)
                    b.add_box(bx, 8.0, bz, 50.0, 16.0, 18.0, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
                    for f in 0..5 {
                        let fx = bx - 18.0 + f as f32 * 9.0;
                        b.add_cylinder_frustum(
                            fx, bz, 16.0, 20.0, 3.6, 4.1, 10,
                            SurfaceMaterial::Steel, EdgeKind::Accent, 5, false, true,
                        );
                    }
                }
            }
        }
        CoolingSystem::OnceThroughCoastal => {
            let sea_z = site_d * 0.5 + 24.0;
            // Stepped concrete coastal seawall + North Sea / Ocean intake & outfall channels
            b.add_box(0.0, 3.0, site_d * 0.5 + 2.0, site_w + 18.0, 6.0, 8.0, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_ground_slab(0.0, 0.5, sea_z, site_w + 18.0, 3.0, 42.0, SurfaceMaterial::WaterChannel, EdgeKind::Detail);
            // Twin pumphouse intake / outfall concrete flumes
            for &px in &[-site_w * 0.22, site_w * 0.22] {
                b.add_box(px, 5.5, site_d * 0.5 - 6.0, 22.0, 11.0, 18.0, SurfaceMaterial::Concrete, EdgeKind::Structural);
                b.add_box(px, 1.2, site_d * 0.5 + 14.0, 14.0, 2.4, 24.0, SurfaceMaterial::WaterChannel, EdgeKind::Accent);
            }
        }
        CoolingSystem::OnceThroughRiver => {
            let riv_z = rear_z - 12.0;
            b.add_ground_slab(0.0, 0.5, riv_z, site_w + 20.0, 2.8, 30.0, SurfaceMaterial::WaterChannel, EdgeKind::Detail);
            b.add_box(-site_w * 0.24, 5.0, rear_z + 6.0, 20.0, 10.0, 14.0, SurfaceMaterial::Concrete, EdgeKind::Structural);
            b.add_box(site_w * 0.24, 5.0, rear_z + 6.0, 20.0, 10.0, 14.0, SurfaceMaterial::Concrete, EdgeKind::Structural);
        }
        CoolingSystem::CoolingPond => {
            b.add_ground_slab(0.0, 0.6, rear_z - 8.0, site_w * 0.92, 2.4, 48.0, SurfaceMaterial::WaterChannel, EdgeKind::Accent);
            b.add_box(0.0, 2.0, rear_z + 18.0, site_w * 0.96, 4.0, 6.0, SurfaceMaterial::Concrete, EdgeKind::Structural);
        }
        CoolingSystem::Unknown => {}
    }
}

/// Helper: add a detailed prestressed concrete PWR/EPR containment drum + gleaming white hemispherical dome.
fn add_pwr_containment(
    b: &mut SurfaceMeshBuilder,
    cx: f32,
    cz: f32,
    radius: f32,
    cyl_h: f32,
    dome_h: f32,
    segs: usize,
) {
    // Concrete containment base plinth
    b.add_cylinder_frustum(cx, cz, 0.0, 3.0, radius * 1.07, radius * 1.05, segs, SurfaceMaterial::Concrete, EdgeKind::Structural, 6, true, true);
    // Prestressed concrete drum cylinder
    b.add_cylinder_frustum(cx, cz, 3.0, 3.0 + cyl_h, radius, radius, segs, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, false, false);
    // External polar-crane buttress ring collar
    b.add_cylinder_frustum(cx, cz, cyl_h, cyl_h + 4.5, radius * 1.035, radius * 1.035, segs, SurfaceMaterial::Concrete, EdgeKind::Accent, 6, false, true);
    // Smooth hemispherical dome
    b.add_dome(cx, 3.0 + cyl_h, cz, radius, dome_h, segs, 6, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
}

/// Helper: add HV substation gantry frames.
fn add_switchyard(b: &mut SurfaceMeshBuilder, cx: f32, cz: f32, count: usize) {
    for i in 0..count {
        let z = cz + i as f32 * 14.0;
        b.seg([cx - 18.0, 0.0, z], [cx - 18.0, 18.0, z], EdgeKind::Accent);
        b.seg([cx + 18.0, 0.0, z], [cx + 18.0, 18.0, z], EdgeKind::Accent);
        b.seg([cx - 20.0, 17.0, z], [cx + 20.0, 17.0, z], EdgeKind::Accent);
    }
    b.seg([cx - 14.0, 17.0, cz], [cx - 14.0, 17.0, cz + (count.saturating_sub(1) as f32) * 14.0], EdgeKind::Detail);
    b.seg([cx + 14.0, 17.0, cz], [cx + 14.0, 17.0, cz + (count.saturating_sub(1) as f32) * 14.0], EdgeKind::Detail);
}

/// Builds a curated real-world flagship or metadata-driven parametric `ModelGeometry` for ANY `PowerPlant`!
pub fn build_power_plant_geometry(plant: &PowerPlant) -> ModelGeometry {
    let mut b = SurfaceMeshBuilder::new();
    match plant.site_slug {
        // ====================================================================
        // CURATED REAL-WORLD FLAGSHIP NUCLEAR BLUEPRINTS
        // ====================================================================
        "npp_uk_sizewell_b" => {
            // Iconic Suffolk Coast Flagship: Single gleaming white hemispherical PWR dome,
            // blue-grey rectilinear wrap-around auxiliary/fuel building, parallel coastal turbine hall,
            // North Sea stepped seawall + intake/outfall pumphouse, subtle adjacent Sizewell A Magnox silhouette.
            // ZERO hyperbolic cooling towers!
            b.add_ground_slab(0.0, 0.0, 0.0, 320.0, 3.0, 210.0, SurfaceMaterial::Concrete, EdgeKind::Detail);

            // Sizewell B gleaming white PWR containment dome (r=24m, ~67m total apex height)
            add_pwr_containment(&mut b, -22.0, -8.0, 24.0, 40.0, 24.0, 24);
            // Iconic wrap-around blue-grey auxiliary, fuel handling & radwaste buildings
            b.add_curtain_wall_box(16.0, 16.0, -10.0, 56.0, 32.0, 62.0, 3, 6, 6, SurfaceMaterial::Steel, EdgeKind::Silhouette);
            b.add_curtain_wall_box(-48.0, 13.0, -28.0, 34.0, 26.0, 36.0, 2, 4, 3, SurfaceMaterial::Concrete, EdgeKind::Structural);
            b.add_box(2.0, 11.0, -48.0, 54.0, 22.0, 22.0, SurfaceMaterial::Steel, EdgeKind::Structural);

            // Long parallel coastal turbine hall (118m × 38m) with gabled bays & gantry crane ridge
            b.add_gabled_hall(18.0, 0.0, 46.0, 118.0, 24.0, 7.5, 38.0, 9, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            // Elevated steam main bridge linking dome/aux to turbine hall
            b.add_box(10.0, 22.0, 24.0, 28.0, 5.0, 12.0, SurfaceMaterial::Steel, EdgeKind::Accent);

            // Subtle decommissioned Sizewell A twin-Magnox hall silhouette to the south (-X) for Suffolk coast recognition
            b.add_curtain_wall_box(-112.0, 14.0, 6.0, 66.0, 28.0, 44.0, 2, 5, 3, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_gabled_hall(-112.0, 0.0, 48.0, 60.0, 18.0, 4.0, 28.0, 5, SurfaceMaterial::Concrete, SurfaceMaterial::HullDark, EdgeKind::Detail);

            // North Sea stepped seawall + intake/outfall pumphouse channels (ZERO cooling towers!)
            add_cooling_infrastructure(&mut b, CoolingSystem::OnceThroughCoastal, 310.0, 210.0, -80.0);
            // 400kV National Grid switchyard gantries inland (-Z)
            add_switchyard(&mut b, 112.0, -64.0, 4);

            return b.build(
                "SIZEWELL B PWR",
                "SNUPPS 4-LOOP · NORTH SEA · NO TOWERS",
                320.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Sizewell B Suffolk site plan (PWR dome + aux + turbine hall + Sizewell A context)",
                },
            );
        }

        "npp_uk_hinkley_point_c" => {
            b.add_ground_slab(0.0, 0.0, 0.0, 340.0, 3.0, 210.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for &x in &[-68.0_f32, 68.0] {
                add_pwr_containment(&mut b, x, -18.0, 27.0, 44.0, 26.0, 24);
                // Safeguard nuclear island wrap buildings around each EPR
                b.add_curtain_wall_box(x, 18.0, -56.0, 64.0, 36.0, 30.0, 3, 6, 3, SurfaceMaterial::Steel, EdgeKind::Structural);
                b.add_curtain_wall_box(x + 36.0, 15.0, -18.0, 22.0, 30.0, 42.0, 2, 2, 4, SurfaceMaterial::Concrete, EdgeKind::Structural);
                // Twin parallel EPR Arabelle turbine halls
                b.add_gabled_hall(x, 0.0, 44.0, 96.0, 26.0, 8.0, 40.0, 7, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            }
            add_cooling_infrastructure(&mut b, CoolingSystem::OnceThroughCoastal, 330.0, 210.0, -90.0);
            add_switchyard(&mut b, 0.0, -86.0, 2);
            return b.build(
                "HINKLEY POINT C",
                "TWIN EPR · BRISTOL CHANNEL · NO TOWERS",
                340.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "HPC twin-unit EPR layout with parallel turbine halls & seawall",
                },
            );
        }

        "npp_uk_heysham" => {
            // Two distinct twin-unit rectangular UK AGR monolith blocks (Heysham 1 & 2) — ZERO PWR domes, ZERO towers!
            b.add_ground_slab(0.0, 0.0, 0.0, 320.0, 3.0, 195.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for (idx, &x) in [-78.0_f32, 78.0].iter().enumerate() {
                let h = if idx == 0 { 52.0 } else { 58.0 };
                // Massive twin-unit AGR reactor box monolith
                b.add_curtain_wall_box(x, h * 0.5, -16.0, 96.0, h, 56.0, 4, 8, 4, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
                // Elevated charge-hall crane penthouse along reactor ridge
                b.add_box(x, h + 6.0, -16.0, 78.0, 12.0, 22.0, SurfaceMaterial::Steel, EdgeKind::Accent);
                // Parallel coastal turbine hall
                b.add_gabled_hall(x, 0.0, 44.0, 102.0, 23.0, 6.5, 36.0, 8, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            }
            // Shared central control & admin spine
            b.add_curtain_wall_box(0.0, 14.0, -16.0, 44.0, 28.0, 36.0, 3, 4, 3, SurfaceMaterial::Glazing, EdgeKind::Structural);
            add_cooling_infrastructure(&mut b, CoolingSystem::OnceThroughCoastal, 310.0, 195.0, -80.0);
            return b.build(
                "HEYSHAM 1 & 2 AGR",
                "TWIN UK AGR MONOLITHS · NO DOMES/TOWERS",
                320.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Heysham 1 & 2 rectangular twin-unit AGR halls on Irish Sea",
                },
            );
        }

        "npp_uk_torness" => {
            b.add_ground_slab(0.0, 0.0, 0.0, 250.0, 3.0, 180.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_curtain_wall_box(0.0, 29.0, -14.0, 106.0, 58.0, 56.0, 4, 9, 4, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_box(0.0, 64.0, -14.0, 84.0, 12.0, 22.0, SurfaceMaterial::Steel, EdgeKind::Accent);
            b.add_gabled_hall(0.0, 0.0, 44.0, 114.0, 23.0, 6.5, 38.0, 9, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            add_cooling_infrastructure(&mut b, CoolingSystem::OnceThroughCoastal, 240.0, 180.0, -76.0);
            return b.build(
                "TORNESS AGR",
                "COASTAL AGR MONOLITH · NO DOMES/TOWERS",
                250.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Torness twin-unit AGR hall on North Sea coast",
                },
            );
        }

        "npp_fr_gravelines" => {
            // 6 repeated coastal PWR containment domes in 3 paired blocks + North Sea intake canal!
            b.add_ground_slab(0.0, 0.0, 0.0, 460.0, 3.0, 220.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for i in 0..6 {
                let x = -165.0 + i as f32 * 66.0 + (i / 2) as f32 * 10.0 - 10.0;
                add_pwr_containment(&mut b, x, -16.0, 20.5, 35.0, 19.0, 20);
                b.add_box(x, 14.0, -48.0, 40.0, 28.0, 24.0, SurfaceMaterial::Steel, EdgeKind::Structural);
            }
            // Three twin-unit coastal turbine hall bays
            for p in 0..3 {
                let tx = -132.0 + p as f32 * 142.0 - 10.0;
                b.add_gabled_hall(tx, 0.0, 44.0, 118.0, 22.0, 6.0, 38.0, 8, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            }
            add_cooling_infrastructure(&mut b, CoolingSystem::OnceThroughCoastal, 450.0, 220.0, -90.0);
            return b.build(
                "GRAVELINES NPP",
                "6× CP1 PWR · NORTH SEA CANAL · NO TOWERS",
                460.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Gravelines 6-unit coastal PWR row (zero cooling towers)",
                },
            );
        }

        "npp_fr_flamanville" => {
            // 2 legacy coastal P4 PWR domes + noticeably larger Flamanville 3 EPR dome!
            b.add_ground_slab(0.0, 0.0, 0.0, 340.0, 3.0, 210.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            add_pwr_containment(&mut b, -98.0, -14.0, 21.0, 36.0, 19.0, 20);
            add_pwr_containment(&mut b, -34.0, -14.0, 21.0, 36.0, 19.0, 20);
            b.add_gabled_hall(-66.0, 0.0, 44.0, 116.0, 22.0, 6.0, 36.0, 8, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            // Noticeably larger Flamanville 3 EPR double-containment dome
            add_pwr_containment(&mut b, 74.0, -18.0, 28.0, 46.0, 27.0, 24);
            b.add_curtain_wall_box(74.0, 18.0, -58.0, 66.0, 36.0, 28.0, 3, 6, 2, SurfaceMaterial::Steel, EdgeKind::Structural);
            b.add_gabled_hall(74.0, 0.0, 46.0, 96.0, 26.0, 8.0, 40.0, 7, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            add_cooling_infrastructure(&mut b, CoolingSystem::OnceThroughCoastal, 330.0, 210.0, -90.0);
            return b.build(
                "FLAMANVILLE 1-3",
                "2× P4 PWR + 1× EPR · ENGLISH CHANNEL",
                340.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Flamanville 1-2 legacy PWRs paired with larger EPR unit 3",
                },
            );
        }

        "npp_fr_chooz_b" => {
            b.add_ground_slab(0.0, 0.0, 0.0, 340.0, 3.0, 260.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for &x in &[-58.0_f32, 58.0] {
                add_pwr_containment(&mut b, x, 38.0, 24.0, 41.0, 22.0, 22);
                b.add_gabled_hall(x, 0.0, 90.0, 88.0, 24.0, 7.0, 34.0, 6, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            }
            b.add_curtain_wall_box(0.0, 16.0, 34.0, 56.0, 32.0, 36.0, 3, 5, 3, SurfaceMaterial::Steel, EdgeKind::Structural);
            // Iconic twin 172m hyperboloid natural-draft cooling towers!
            b.add_hyperboloid_tower(-76.0, -64.0, 0.0, 172.0, 44.0, 24, SurfaceMaterial::Concrete);
            b.add_hyperboloid_tower(76.0, -64.0, 0.0, 172.0, 44.0, 24, SurfaceMaterial::Concrete);
            b.add_ground_slab(0.0, 0.5, -122.0, 340.0, 2.5, 24.0, SurfaceMaterial::WaterChannel, EdgeKind::Detail);
            return b.build(
                "CHOOZ B NPP",
                "2× N4 PWR · 2× 172m COOLING TOWERS",
                340.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Chooz B twin N4 PWR + twin 172m hyperboloid towers on Meuse",
                },
            );
        }

        "npp_us_byron" => {
            b.add_ground_slab(0.0, 0.0, 0.0, 320.0, 3.0, 250.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for &x in &[-52.0_f32, 52.0] {
                add_pwr_containment(&mut b, x, 34.0, 22.0, 38.0, 20.0, 22);
            }
            b.add_curtain_wall_box(0.0, 15.0, 28.0, 54.0, 30.0, 40.0, 3, 4, 3, SurfaceMaterial::Concrete, EdgeKind::Structural);
            b.add_gabled_hall(0.0, 0.0, 82.0, 158.0, 24.0, 7.0, 36.0, 10, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            // Twin iconic 151m hyperboloid natural-draft cooling towers
            b.add_hyperboloid_tower(-74.0, -62.0, 0.0, 151.0, 41.0, 24, SurfaceMaterial::Concrete);
            b.add_hyperboloid_tower(74.0, -62.0, 0.0, 151.0, 41.0, 24, SurfaceMaterial::Concrete);
            return b.build(
                "BYRON GENERATING STN",
                "2× WH 4-LOOP PWR · 2× 151m TOWERS",
                320.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Byron twin PWR + twin hyperboloid cooling towers",
                },
            );
        }

        "npp_ca_bruce" => {
            // Bruce A (4 CANDU) + Bruce B (4 CANDU) + twin iconic freestanding Vacuum Buildings on Lake Huron
            b.add_ground_slab(0.0, 0.0, 0.0, 440.0, 3.0, 220.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for &(bx, label_dir) in &[(-112.0_f32, 1.0_f32), (112.0_f32, -1.0_f32)] {
                for u in 0..4 {
                    let x = bx - 54.0 + u as f32 * 36.0;
                    b.add_curtain_wall_box(x, 22.0, -14.0, 32.0, 44.0, 42.0, 3, 2, 3, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
                }
                b.add_gabled_hall(bx, 0.0, 42.0, 154.0, 22.0, 6.0, 34.0, 10, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
                // Iconic cylindrical negative-pressure Vacuum Building (Ø51m) + pressure-relief bridge
                let vx = bx + label_dir * 86.0;
                b.add_cylinder_frustum(vx, -18.0, 0.0, 52.0, 24.0, 24.0, 20, SurfaceMaterial::WhiteDome, EdgeKind::Accent, 4, true, false);
                b.add_dome(vx, 52.0, -18.0, 24.0, 10.0, 20, 4, SurfaceMaterial::WhiteDome, EdgeKind::Accent);
                b.add_box((bx + vx) * 0.5, 36.0, -18.0, 38.0, 10.0, 12.0, SurfaceMaterial::Steel, EdgeKind::Accent);
            }
            add_cooling_infrastructure(&mut b, CoolingSystem::OnceThroughCoastal, 430.0, 220.0, -90.0);
            return b.build(
                "BRUCE NUCLEAR A & B",
                "8× CANDU · TWIN VACUUM BUILDINGS",
                440.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Bruce A/B 8-unit CANDU complex with twin negative-pressure vacuum buildings",
                },
            );
        }

        "npp_ua_zaporizhzhia" => {
            // 6 inline VVER-1000 containment domes along Kakhovka cooling pond + 2 cooling towers
            b.add_ground_slab(0.0, 0.0, 0.0, 450.0, 3.0, 250.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for i in 0..6 {
                let x = -155.0 + i as f32 * 62.0;
                add_pwr_containment(&mut b, x, 24.0, 21.0, 36.0, 14.0, 20);
                b.add_box(x, 12.0, 24.0, 48.0, 24.0, 44.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            }
            b.add_gabled_hall(0.0, 0.0, 74.0, 380.0, 23.0, 6.0, 32.0, 18, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_hyperboloid_tower(-105.0, -68.0, 0.0, 146.0, 39.0, 20, SurfaceMaterial::Concrete);
            b.add_hyperboloid_tower(105.0, -68.0, 0.0, 146.0, 39.0, 20, SurfaceMaterial::Concrete);
            b.add_ground_slab(0.0, 0.6, -110.0, 440.0, 2.5, 42.0, SurfaceMaterial::WaterChannel, EdgeKind::Accent);
            return b.build(
                "ZAPORIZHZHIA NPP",
                "6× VVER-1000 · COOLING POND + 2 TOWERS",
                450.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Zaporizhzhia 6-unit inline VVER-1000 layout",
                },
            );
        }

        "npp_us_palo_verde" => {
            // 3 desert hemispherical PWR domes + mechanical-draft forced-air cooling banks (NO hyperboloids!)
            b.add_ground_slab(0.0, 0.0, 0.0, 380.0, 3.0, 250.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for (i, &x) in [-112.0_f32, 0.0, 112.0].iter().enumerate() {
                let z = if i == 1 { 26.0 } else { 14.0 };
                add_pwr_containment(&mut b, x, z, 23.5, 40.0, 22.0, 22);
                b.add_gabled_hall(x, 0.0, z + 52.0, 74.0, 22.0, 6.0, 34.0, 6, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            }
            // 9 low forced-air mechanical-draft cooling tower banks
            add_cooling_infrastructure(&mut b, CoolingSystem::MechanicalDraft(9), 340.0, 250.0, -64.0);
            return b.build(
                "PALO VERDE NGS",
                "3× CE SYSTEM 80 PWR · MECH-DRAFT BANKS",
                380.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Palo Verde 3-unit desert PWR with forced-air cooling banks (no natural-draft towers)",
                },
            );
        }

        "npp_jp_kashiwazaki_kariwa" => {
            // 7 coastal BWR/ABWR monolith blocks (5 BWR-5 + 2 larger ABWR) + lattice exhaust stacks
            b.add_ground_slab(0.0, 0.0, 0.0, 470.0, 3.0, 220.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for i in 0..7 {
                let x = -180.0 + i as f32 * 60.0;
                let h = if i >= 5 { 56.0 } else { 48.0 };
                b.add_curtain_wall_box(x, h * 0.5, -14.0, 44.0, h, 44.0, 4, 4, 4, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
                b.add_box(x, h + 5.0, -14.0, 34.0, 10.0, 30.0, SurfaceMaterial::Steel, EdgeKind::Accent);
                b.add_gabled_hall(x, 0.0, 40.0, 46.0, 22.0, 5.5, 34.0, 4, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Structural);
                if i == 1 || i == 4 || i == 6 {
                    b.add_cylinder_frustum(x + 22.0, -52.0, 0.0, 102.0, 3.6, 2.2, 10, SurfaceMaterial::Steel, EdgeKind::Silhouette, 5, true, true);
                    b.add_lattice_tower_y(x + 22.0, -52.0, 0.0, 62.0, 11.0, 8.0, 6, EdgeKind::Detail);
                }
            }
            add_cooling_infrastructure(&mut b, CoolingSystem::OnceThroughCoastal, 460.0, 220.0, -90.0);
            return b.build(
                "KASHIWAZAKI-KARIWA",
                "5× BWR-5 + 2× ABWR · SEA OF JAPAN",
                470.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Kashiwazaki-Kariwa 7-unit coastal BWR/ABWR row",
                },
            );
        }

        "npp_ae_barakah" => {
            b.add_ground_slab(0.0, 0.0, 0.0, 380.0, 3.0, 210.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for i in 0..4 {
                let x = -120.0 + i as f32 * 80.0;
                add_pwr_containment(&mut b, x, -16.0, 23.0, 40.0, 21.0, 22);
                b.add_curtain_wall_box(x, 14.0, -50.0, 52.0, 28.0, 26.0, 2, 4, 2, SurfaceMaterial::Concrete, EdgeKind::Structural);
                b.add_gabled_hall(x, 0.0, 42.0, 64.0, 24.0, 6.0, 34.0, 5, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            }
            add_cooling_infrastructure(&mut b, CoolingSystem::OnceThroughCoastal, 370.0, 210.0, -90.0);
            return b.build(
                "BARAKAH NPP",
                "4× APR-1400 PWR · PERSIAN GULF",
                380.0,
                ModelProvenance::CuratedBlueprint {
                    reference: "Barakah 4-unit APR-1400 coastal alignment",
                },
            );
        }

        _ => {}
    }

    // ========================================================================
    // METADATA-DRIVEN PARAMETRIC NUCLEAR GENERATOR (EVERY OTHER NUCLEAR SITE)
    // ========================================================================
    if plant.kind == PowerPlantKind::Nuclear {
        return build_parametric_nuclear_geometry(plant);
    }

    // ========================================================================
    // SPLIT / CURATED NON-NUCLEAR POWER STATIONS
    // ========================================================================
    match plant.kind {
        PowerPlantKind::Hydro => {
            let is_arch = plant.site_slug == "pwr_us_hoover"
                || plant.site_slug == "pwr_cn_baihetan"
                || plant.site_slug == "pwr_ru_sayano_shushenskaya";
            if is_arch {
                build_arch_canyon_dam(plant)
            } else {
                build_gravity_spillway_dam(plant)
            }
        }
        PowerPlantKind::Solar => {
            if plant.site_slug == "pwr_ma_noor_ouarzazate" {
                build_solar_csp_tower(plant)
            } else {
                build_solar_pv_farm(plant)
            }
        }
        PowerPlantKind::Wind => {
            let is_offshore = plant.site_slug == "pwr_uk_dogger_bank"
                || plant.site_slug == "pwr_uk_hornsea"
                || plant.site_slug == "pwr_nl_hkz_wind";
            if is_offshore {
                build_offshore_wind_array(plant)
            } else {
                build_onshore_wind_farm(plant)
            }
        }
        PowerPlantKind::LngOilGas => {
            let n = plant.name.to_ascii_lowercase();
            if n.contains("lng") || n.contains("oil") {
                build_building_geometry(WireframeKind::LngTerminal)
                    .unwrap_or_else(|| build_parametric_nuclear_geometry(plant))
            } else {
                build_building_geometry(WireframeKind::CoalGasPowerPlant)
                    .unwrap_or_else(|| build_parametric_nuclear_geometry(plant))
            }
        }
        PowerPlantKind::Nuclear => unreachable!(),
    }
}

fn build_parametric_nuclear_geometry(plant: &PowerPlant) -> ModelGeometry {
    let mut b = SurfaceMeshBuilder::new();
    let units = (plant.reactors_or_units as usize).clamp(1, 8);

    if plant.reactor_family == ReactorFamily::FloatingKlt40s {
        return build_building_geometry(WireframeKind::NuclearFloatingBarge).unwrap();
    }

    let unit_spacing = match plant.reactor_family {
        ReactorFamily::Agr | ReactorFamily::Candu => 56.0,
        _ => 62.0,
    };
    let site_w = (units as f32 * unit_spacing + 90.0).max(210.0);
    let has_towers = plant.cooling_system.natural_draft_tower_count() > 0;
    let site_d = if has_towers { 245.0 } else { 195.0 };

    b.add_ground_slab(0.0, 0.0, 0.0, site_w, 3.0, site_d, SurfaceMaterial::Concrete, EdgeKind::Detail);

    let x_start = -((units - 1) as f32) * unit_spacing * 0.5;
    let reactor_z = if has_towers { 24.0 } else { -12.0 };
    let turb_z = reactor_z + 52.0;

    match plant.reactor_family {
        ReactorFamily::Agr => {
            for i in 0..units {
                let x = x_start + i as f32 * unit_spacing;
                b.add_curtain_wall_box(x, 26.0, reactor_z, 46.0, 52.0, 48.0, 4, 4, 4, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
                b.add_box(x, 57.0, reactor_z, 34.0, 10.0, 20.0, SurfaceMaterial::Steel, EdgeKind::Accent);
            }
        }
        ReactorFamily::Bwr => {
            for i in 0..units {
                let x = x_start + i as f32 * unit_spacing;
                b.add_curtain_wall_box(x, 25.0, reactor_z, 42.0, 50.0, 42.0, 4, 4, 4, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
                b.add_box(x, 55.0, reactor_z, 32.0, 10.0, 28.0, SurfaceMaterial::Steel, EdgeKind::Accent);
                if i % 2 == 0 {
                    b.add_cylinder_frustum(x + 22.0, reactor_z - 34.0, 0.0, 105.0, 3.6, 2.2, 10, SurfaceMaterial::Steel, EdgeKind::Silhouette, 5, true, true);
                    b.add_lattice_tower_y(x + 22.0, reactor_z - 34.0, 0.0, 62.0, 11.0, 8.0, 6, EdgeKind::Detail);
                }
            }
        }
        ReactorFamily::Candu => {
            for i in 0..units {
                let x = x_start + i as f32 * unit_spacing;
                b.add_curtain_wall_box(x, 21.0, reactor_z, 38.0, 42.0, 40.0, 3, 3, 3, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            }
            // Freestanding cylindrical Vacuum Building
            let vx = x_start + (units as f32) * unit_spacing - 10.0;
            b.add_cylinder_frustum(vx, reactor_z, 0.0, 48.0, 22.0, 22.0, 20, SurfaceMaterial::WhiteDome, EdgeKind::Accent, 4, true, false);
            b.add_dome(vx, 48.0, reactor_z, 22.0, 8.0, 20, 4, SurfaceMaterial::WhiteDome, EdgeKind::Accent);
        }
        ReactorFamily::Vver => {
            for i in 0..units {
                let x = x_start + i as f32 * unit_spacing;
                add_pwr_containment(&mut b, x, reactor_z, 21.0, 36.0, 14.0, 20);
                b.add_box(x, 12.0, reactor_z, 46.0, 24.0, 44.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            }
        }
        ReactorFamily::Epr => {
            for i in 0..units {
                let x = x_start + i as f32 * unit_spacing;
                add_pwr_containment(&mut b, x, reactor_z, 26.0, 44.0, 25.0, 22);
                b.add_box(x, 16.0, reactor_z - 34.0, 52.0, 32.0, 24.0, SurfaceMaterial::Steel, EdgeKind::Structural);
            }
        }
        _ => {
            for i in 0..units {
                let x = x_start + i as f32 * unit_spacing;
                add_pwr_containment(&mut b, x, reactor_z, 21.5, 37.0, 20.0, 20);
                b.add_box(x, 14.0, reactor_z - 32.0, 42.0, 28.0, 22.0, SurfaceMaterial::Steel, EdgeKind::Structural);
            }
        }
    }

    // Parallel turbine hall spanning unit row
    let hall_w = (units as f32 * unit_spacing + 18.0).min(site_w - 30.0);
    b.add_gabled_hall(0.0, 0.0, turb_z, hall_w, 22.0, 6.5, 34.0, (units * 2).max(5).min(16), SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);

    add_cooling_infrastructure(&mut b, plant.cooling_system, site_w, site_d, -68.0);
    add_switchyard(&mut b, site_w * 0.40, -10.0, 3);

    b.build(
        format!("{} ({})", plant.name.to_ascii_uppercase(), plant.reactor_family.label()),
        format!("{}× {} · {}", units, plant.reactor_family.label(), plant.cooling_system.label()),
        site_w,
        ModelProvenance::MetadataArchetype,
    )
}

fn build_arch_canyon_dam(plant: &PowerPlant) -> ModelGeometry {
    let mut b = SurfaceMeshBuilder::new();
    let segs = 16usize;
    let mut cf = Vec::with_capacity(segs + 1);
    let mut cb = Vec::with_capacity(segs + 1);
    let mut tf = Vec::with_capacity(segs + 1);
    let mut tb = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let t = (i as f32 / segs as f32) * 2.0 - 1.0;
        let z = t * 185.0;
        let arc_x = 48.0 * (1.0 - t * t);
        cf.push(b.v(arc_x + 11.0, 120.0, z));
        cb.push(b.v(arc_x - 11.0, 120.0, z));
        tf.push(b.v(arc_x + 36.0, 0.0, z));
        tb.push(b.v(arc_x - 58.0, 0.0, z));
    }
    for i in 0..segs {
        let ff = b.quad(tf[i], tf[i + 1], cf[i + 1], cf[i], SurfaceMaterial::Concrete);
        let fb = b.quad(tb[i + 1], tb[i], cb[i], cb[i + 1], SurfaceMaterial::Concrete);
        let ft = b.quad(cf[i], cf[i + 1], cb[i + 1], cb[i], SurfaceMaterial::Concrete);
        b.edge(cf[i], cf[i + 1], EdgeKind::Silhouette, ff, ft);
        b.edge(cb[i], cb[i + 1], EdgeKind::Silhouette, fb, ft);
        b.edge(tb[i], tb[i + 1], EdgeKind::Silhouette, fb, None);
        b.edge(cb[i], tb[i], EdgeKind::Structural, fb, None);
        b.edge(cf[i], tf[i], EdgeKind::Detail, ff, None);
    }
    b.add_curtain_wall_box(-74.0, 22.0, 0.0, 44.0, 44.0, 195.0, 3, 2, 8, SurfaceMaterial::Steel, EdgeKind::Accent);
    // Reservoir upstream water surface
    b.add_ground_slab(115.0, 108.0, 0.0, 140.0, 4.0, 340.0, SurfaceMaterial::WaterChannel, EdgeKind::Detail);
    // Intake towers
    for &z in &[-88.0_f32, -32.0, 32.0, 88.0] {
        b.add_cylinder_frustum(68.0, z, 20.0, 134.0, 8.5, 7.0, 12, SurfaceMaterial::Concrete, EdgeKind::Structural, 3, false, true);
    }
    b.build(
        plant.name.to_ascii_uppercase(),
        "ARCH-GRAVITY CANYON DAM · POWERHOUSE",
        380.0,
        ModelProvenance::CuratedBlueprint { reference: "Arch-gravity canyon dam & intake towers" },
    )
}

fn build_gravity_spillway_dam(plant: &PowerPlant) -> ModelGeometry {
    let mut b = SurfaceMeshBuilder::new();
    // Wide straight gravity concrete monolith with spillway bays + downstream powerhouse apron
    b.add_box(0.0, 48.0, 0.0, 74.0, 96.0, 420.0, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
    for i in 0..8 {
        let z = -158.0 + i as f32 * 45.0;
        b.add_box(-36.0, 46.0, z, 18.0, 88.0, 8.0, SurfaceMaterial::Concrete, EdgeKind::Structural);
    }
    b.add_gabled_hall(-72.0, 0.0, 0.0, 56.0, 36.0, 9.0, 360.0, 12, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Accent);
    b.add_ground_slab(100.0, 86.0, 0.0, 130.0, 4.0, 410.0, SurfaceMaterial::WaterChannel, EdgeKind::Detail);
    b.add_ground_slab(-130.0, 2.0, 0.0, 90.0, 3.0, 410.0, SurfaceMaterial::WaterChannel, EdgeKind::Detail);
    b.build(
        plant.name.to_ascii_uppercase(),
        "MEGA GRAVITY SPILLWAY DAM",
        420.0,
        ModelProvenance::MetadataArchetype,
    )
}

fn build_solar_csp_tower(plant: &PowerPlant) -> ModelGeometry {
    let mut b = SurfaceMeshBuilder::new();
    b.add_ground_slab(0.0, 0.0, 0.0, 320.0, 2.0, 320.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
    b.add_cylinder_frustum(0.0, 0.0, 0.0, 200.0, 14.0, 8.5, 16, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, true, false);
    b.add_cylinder_frustum(0.0, 0.0, 200.0, 242.0, 12.0, 12.0, 16, SurfaceMaterial::Copper, EdgeKind::Accent, 2, false, true);
    b.add_cylinder_frustum(48.0, 34.0, 0.0, 28.0, 14.0, 14.0, 12, SurfaceMaterial::Steel, EdgeKind::Structural, 3, true, true);
    b.add_cylinder_frustum(48.0, -34.0, 0.0, 28.0, 14.0, 14.0, 12, SurfaceMaterial::Steel, EdgeKind::Structural, 3, true, true);
    for &rad in &[74.0_f32, 112.0, 148.0] {
        let ring: Vec<[f32; 3]> = (0..28)
            .map(|i| {
                let a = (i as f32 / 28.0) * TAU;
                [rad * a.cos(), 3.0, rad * a.sin()]
            })
            .collect();
        b.loop_pts(&ring, EdgeKind::Detail);
    }
    b.build(
        plant.name.to_ascii_uppercase(),
        "CONCENTRATED SOLAR MOLTEN-SALT SPIRE",
        320.0,
        ModelProvenance::CuratedBlueprint { reference: "Noor Ouarzazate III CSP tower & heliostat field" },
    )
}

fn build_solar_pv_farm(plant: &PowerPlant) -> ModelGeometry {
    let mut b = SurfaceMeshBuilder::new();
    b.add_ground_slab(0.0, 0.0, 0.0, 300.0, 2.0, 220.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
    for r in 0..5 {
        let z = -76.0 + r as f32 * 36.0;
        for c in 0..4 {
            let x = -102.0 + c as f32 * 64.0;
            b.add_solar_panel_array(x, 0.0, z, 52.0, 16.0, 0.42, 6, SurfaceMaterial::SolarArray);
        }
    }
    // Inverter skids + HV step-up substation
    for i in 0..3 {
        let z = -54.0 + i as f32 * 54.0;
        b.add_box(126.0, 4.5, z, 18.0, 9.0, 14.0, SurfaceMaterial::Steel, EdgeKind::Structural);
    }
    add_switchyard(&mut b, 128.0, 74.0, 2);
    b.build(
        plant.name.to_ascii_uppercase(),
        "UTILITY-SCALE PV TRACKING FARM",
        300.0,
        ModelProvenance::MetadataArchetype,
    )
}

fn build_offshore_wind_array(plant: &PowerPlant) -> ModelGeometry {
    let mut b = SurfaceMeshBuilder::new();
    b.add_ground_slab(0.0, -8.0, 0.0, 380.0, 4.0, 280.0, SurfaceMaterial::WaterChannel, EdgeKind::Detail);
    // Central Offshore HVDC Converter Platform on 4-leg steel jacket
    b.add_box(0.0, 26.0, 0.0, 56.0, 24.0, 40.0, SurfaceMaterial::Steel, EdgeKind::Silhouette);
    b.add_box(0.0, 41.0, 12.0, 18.0, 3.0, 18.0, SurfaceMaterial::HullAccent, EdgeKind::Accent);
    for sx in [-22.0_f32, 22.0] {
        for sz in [-14.0_f32, 14.0] {
            b.add_cylinder_frustum(sx, sz, -10.0, 14.0, 3.2, 2.8, 8, SurfaceMaterial::HullAccent, EdgeKind::Structural, 4, true, false);
        }
    }
    // 4 surrounding 14MW offshore wind turbines
    for &(tx, tz) in &[(-125.0_f32, -78.0_f32), (125.0, -78.0), (-125.0, 78.0), (125.0, 78.0)] {
        b.add_cylinder_frustum(tx, tz, -10.0, 20.0, 5.5, 5.0, 10, SurfaceMaterial::HullAccent, EdgeKind::Accent, 5, true, true);
        b.add_cylinder_frustum(tx, tz, 20.0, 130.0, 4.4, 2.5, 12, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, false, true);
        b.add_box(tx - 4.0, 134.0, tz, 18.0, 8.0, 8.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
        for k in 0..3 {
            let a = (k as f32 / 3.0) * TAU + 0.5;
            let (ca, sa) = (a.cos(), a.sin());
            b.seg([tx + 5.0, 134.0, tz], [tx + 6.0, 134.0 + 78.0 * ca, tz + 78.0 * sa], EdgeKind::Accent);
        }
    }
    b.build(
        plant.name.to_ascii_uppercase(),
        "OFFSHORE WIND ARRAY + HVDC PLATFORM",
        380.0,
        ModelProvenance::MetadataArchetype,
    )
}

fn build_onshore_wind_farm(plant: &PowerPlant) -> ModelGeometry {
    let mut b = SurfaceMeshBuilder::new();
    b.add_ground_slab(0.0, 0.0, 0.0, 360.0, 3.0, 240.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
    for &(tx, tz) in &[(-120.0_f32, -40.0_f32), (-40.0, 30.0), (40.0, -35.0), (120.0, 40.0)] {
        b.add_cylinder_frustum(tx, tz, 0.0, 105.0, 4.2, 2.2, 12, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, true, true);
        b.add_box(tx - 3.0, 109.0, tz, 16.0, 7.0, 7.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
        for k in 0..3 {
            let a = (k as f32 / 3.0) * TAU + 0.3;
            let (ca, sa) = (a.cos(), a.sin());
            b.seg([tx + 5.0, 109.0, tz], [tx + 6.0, 109.0 + 62.0 * ca, tz + 62.0 * sa], EdgeKind::Accent);
        }
    }
    b.build(
        plant.name.to_ascii_uppercase(),
        "ONSHORE MULTI-TURBINE WIND BASE",
        360.0,
        ModelProvenance::MetadataArchetype,
    )
}

/// Builds a closed-surface metre-scale `ModelGeometry` for any building, energy, nuclear, or science `WireframeKind`.
pub(crate) fn build_building_geometry(kind: WireframeKind) -> Option<ModelGeometry> {
    let mut b = SurfaceMeshBuilder::new();

    match kind {
        WireframeKind::NuclearPwr => {
            b.add_ground_slab(0.0, 0.0, 0.0, 260.0, 3.0, 210.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            add_pwr_containment(&mut b, -52.0, 24.0, 24.0, 40.0, 23.0, 22);
            b.add_curtain_wall_box(12.0, 18.0, 28.0, 68.0, 36.0, 38.0, 3, 6, 3, SurfaceMaterial::Steel, EdgeKind::Structural);
            b.add_box(-52.0, 14.0, -32.0, 56.0, 28.0, 34.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_hyperboloid_tower(64.0, -38.0, 0.0, 145.0, 40.0, 20, SurfaceMaterial::Concrete);
            add_switchyard(&mut b, 58.0, 54.0, 3);
            Some(b.build("PWR / EPR NUCLEAR", "22-SEG CONTAINMENT + HYPERBOLOID", 260.0, ModelProvenance::Representative))
        }

        WireframeKind::NuclearBwr => {
            b.add_ground_slab(0.0, 0.0, 0.0, 220.0, 3.0, 165.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_curtain_wall_box(-44.0, 26.0, 8.0, 56.0, 52.0, 56.0, 4, 4, 4, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_box(-44.0, 58.0, 8.0, 46.0, 12.0, 44.0, SurfaceMaterial::Steel, EdgeKind::Accent);
            b.add_gabled_hall(38.0, 0.0, 12.0, 86.0, 24.0, 6.5, 44.0, 6, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_cylinder_frustum(-4.0, -48.0, 0.0, 120.0, 4.4, 2.6, 12, SurfaceMaterial::Steel, EdgeKind::Silhouette, 4, true, true);
            b.add_lattice_tower_y(-4.0, -48.0, 0.0, 74.0, 14.0, 10.0, 6, EdgeKind::Detail);
            Some(b.build("BWR NUCLEAR PLANT", "MONOLITH + 120m LATTICE STACK", 220.0, ModelProvenance::Representative))
        }

        WireframeKind::NuclearCandu => {
            b.add_ground_slab(0.0, 0.0, 0.0, 280.0, 3.0, 195.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for i in 0..4 {
                let x = -96.0 + i as f32 * 44.0;
                b.add_curtain_wall_box(x, 22.0, 20.0, 38.0, 44.0, 44.0, 3, 2, 3, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            }
            b.add_gabled_hall(-30.0, 0.0, -34.0, 180.0, 22.0, 6.0, 38.0, 10, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_cylinder_frustum(92.0, 20.0, 0.0, 52.0, 24.0, 24.0, 20, SurfaceMaterial::WhiteDome, EdgeKind::Accent, 4, true, false);
            b.add_dome(92.0, 52.0, 20.0, 24.0, 9.0, 20, 4, SurfaceMaterial::WhiteDome, EdgeKind::Accent);
            b.add_box(60.0, 36.0, 20.0, 34.0, 10.0, 12.0, SurfaceMaterial::Steel, EdgeKind::Accent);
            Some(b.build("CANDU MULTI-UNIT", "4× CALANDRIA VAULTS + VACUUM BLDG", 280.0, ModelProvenance::Representative))
        }

        WireframeKind::NuclearVver => {
            b.add_ground_slab(0.0, 0.0, 0.0, 270.0, 3.0, 210.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            add_pwr_containment(&mut b, -64.0, 26.0, 23.0, 38.0, 16.0, 20);
            b.add_box(-64.0, 13.0, 26.0, 56.0, 26.0, 52.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_gabled_hall(6.0, 0.0, 40.0, 74.0, 22.0, 6.0, 34.0, 5, SurfaceMaterial::Steel, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_hyperboloid_tower(64.0, -44.0, 0.0, 146.0, 39.0, 20, SurfaceMaterial::Concrete);
            b.add_hyperboloid_tower(-18.0, -54.0, 0.0, 140.0, 36.0, 20, SurfaceMaterial::Concrete);
            Some(b.build("VVER-1000 / 1200", "DOUBLE CONTAINMENT + TWIN TOWERS", 270.0, ModelProvenance::Representative))
        }

        WireframeKind::NuclearFloatingBarge => {
            b.add_box(0.0, -4.0, 0.0, 144.0, 12.0, 30.0, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
            b.add_box(0.0, -10.5, 0.0, 144.0, 3.0, 30.0, SurfaceMaterial::HullAccent, EdgeKind::Detail);
            b.add_curtain_wall_box(-10.0, 12.0, 0.0, 68.0, 20.0, 24.0, 2, 6, 2, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_curtain_wall_box(46.0, 15.0, 0.0, 30.0, 26.0, 26.0, 4, 3, 3, SurfaceMaterial::WhiteDome, EdgeKind::Structural);
            b.add_box(50.0, 31.0, 0.0, 12.0, 6.0, 34.0, SurfaceMaterial::Glazing, EdgeKind::Accent);
            b.add_cylinder_frustum(-6.0, -7.0, 22.0, 38.0, 2.6, 2.2, 10, SurfaceMaterial::Steel, EdgeKind::Accent, 2, false, true);
            b.add_cylinder_frustum(-6.0, 7.0, 22.0, 38.0, 2.6, 2.2, 10, SurfaceMaterial::Steel, EdgeKind::Accent, 2, false, true);
            Some(b.build("FLOATING NPP BARGE", "KLT-40S TWIN REACTOR · 144×30m", 144.0, ModelProvenance::CuratedBlueprint { reference: "Akademik Lomonosov 144×30m hull" }))
        }

        WireframeKind::HydroDam => {
            let dummy = PowerPlant {
                id: "pwr_us_hoover".into(), site_slug: "pwr_us_hoover", name: "Mega Hydro Dam".into(),
                country: String::new(), kind: PowerPlantKind::Hydro, lat_deg: 0.0, lon_deg: 0.0,
                capacity_mw: 0, reactors_or_units: 1, status: String::new(),
                reactor_family: ReactorFamily::NonNuclear, cooling_system: CoolingSystem::OnceThroughRiver,
                reactor_model: String::new(), operator: String::new(), thermal_mwt: 0,
                commissioned_year: 0, cooling_body: String::new(), live_renewable_pct: None,
                live_output_mw: None, live_power_pct: None, live_grid_carbon_gco2: None,
                live_site_wind_mps: None, live_site_irradiance_wm2: None,
                live_source_tag: None, wiki_summary: None,
            };
            Some(build_arch_canyon_dam(&dummy))
        }

        WireframeKind::OffshoreWindTurbine => {
            // Animated 15MW Offshore Wind Turbine (260m tip height)
            b.add_ground_slab(0.0, -2.0, 0.0, 180.0, 2.0, 180.0, SurfaceMaterial::WaterChannel, EdgeKind::Detail);
            b.add_cylinder_frustum(0.0, 0.0, -14.0, 22.0, 5.8, 5.2, 14, SurfaceMaterial::HullAccent, EdgeKind::Accent, 4, true, true);
            b.add_cylinder_frustum(0.0, 0.0, 22.0, 144.0, 4.8, 2.6, 16, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, false, true);
            b.add_box(-6.0, 149.0, 0.0, 22.0, 9.5, 9.5, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_x_tube(&[(5.0, 149.0, 4.2, 4.2), (12.0, 149.0, 0.0, 0.0)], 0.0, 10, SurfaceMaterial::HullAccent, EdgeKind::Accent);
            let spin_start = b.vert_count();
            for k in 0..3 {
                let a = (k as f32 / 3.0) * TAU + 0.4;
                let (ca, sa) = (a.cos(), a.sin());
                let h = b.v(9.0, 149.0, 0.0);
                let m1 = b.v(10.0, 149.0 + 46.0 * ca + 4.8 * sa, 46.0 * sa - 4.8 * ca);
                let m2 = b.v(10.0, 149.0 + 46.0 * ca - 3.6 * sa, 46.0 * sa + 3.6 * ca);
                let tip = b.v(11.0, 149.0 + 112.0 * ca, 112.0 * sa);
                b.tri(h, m1, tip, SurfaceMaterial::Composite);
                b.tri(h, tip, m2, SurfaceMaterial::Composite);
                b.edge(h, m1, EdgeKind::Silhouette, None, None);
                b.edge(m1, tip, EdgeKind::Silhouette, None, None);
                b.edge(h, m2, EdgeKind::Accent, None, None);
                b.edge(m2, tip, EdgeKind::Accent, None, None);
            }
            Some(b.build_with_spin(
                "OFFSHORE WIND 15MW", "V236 CLASS · 260m TIP HEIGHT", 260.0,
                ModelProvenance::Representative,
                Some((Vec3::new(9.0, 149.0, 0.0), Vec3::X)), spin_start, 0.9,
            ))
        }

        WireframeKind::SolarPowerTower => {
            let dummy = PowerPlant {
                id: "pwr_ma_noor_ouarzazate".into(), site_slug: "pwr_ma_noor_ouarzazate",
                name: "Concentrated Solar".into(), country: String::new(), kind: PowerPlantKind::Solar,
                lat_deg: 0.0, lon_deg: 0.0, capacity_mw: 0, reactors_or_units: 1, status: String::new(),
                reactor_family: ReactorFamily::NonNuclear, cooling_system: CoolingSystem::Unknown,
                reactor_model: String::new(), operator: String::new(), thermal_mwt: 0,
                commissioned_year: 0, cooling_body: String::new(), live_renewable_pct: None,
                live_output_mw: None, live_power_pct: None, live_grid_carbon_gco2: None,
                live_site_wind_mps: None, live_site_irradiance_wm2: None,
                live_source_tag: None, wiki_summary: None,
            };
            Some(build_solar_csp_tower(&dummy))
        }

        WireframeKind::LngTerminal => {
            b.add_ground_slab(0.0, 0.0, 0.0, 240.0, 3.0, 175.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            for &z in &[-40.0_f32, 40.0] {
                b.add_cylinder_frustum(-58.0, z, 0.0, 44.0, 32.0, 32.0, 20, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette, 4, true, false);
                b.add_dome(-58.0, 44.0, z, 32.0, 11.0, 20, 4, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            }
            for i in 0..4 {
                let x = 14.0 + i as f32 * 22.0;
                b.add_cylinder_frustum(x, -18.0, 0.0, 56.0 + (i % 3) as f32 * 10.0, 5.2, 4.6, 10, SurfaceMaterial::Steel, EdgeKind::Structural, 3, true, true);
            }
            b.add_curtain_wall_box(42.0, 12.0, 42.0, 96.0, 24.0, 38.0, 2, 6, 2, SurfaceMaterial::Steel, EdgeKind::Detail);
            b.seg([90.0, 0.0, -48.0], [116.0, 96.0, -60.0], EdgeKind::Accent);
            b.seg([98.0, 0.0, -48.0], [116.0, 96.0, -60.0], EdgeKind::Detail);
            Some(b.build("LNG LIQUEFACTION HUB", "20-SEG CRYO TANKS + PROCESS TRAIN", 240.0, ModelProvenance::Representative))
        }

        WireframeKind::CoalGasPowerPlant => {
            b.add_ground_slab(0.0, 0.0, 0.0, 220.0, 3.0, 160.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_curtain_wall_box(-28.0, 26.0, 18.0, 92.0, 52.0, 54.0, 3, 6, 3, SurfaceMaterial::Steel, EdgeKind::Silhouette);
            b.add_gabled_hall(56.0, 0.0, 18.0, 66.0, 24.0, 6.0, 48.0, 5, SurfaceMaterial::Concrete, SurfaceMaterial::Steel, EdgeKind::Structural);
            for &x in &[-52.0_f32, -4.0] {
                b.add_cylinder_frustum(x, -42.0, 0.0, 118.0, 7.2, 4.4, 14, SurfaceMaterial::Concrete, EdgeKind::Accent, 4, true, true);
            }
            for i in 0..4 {
                b.add_box(18.0 + i as f32 * 22.0, 12.0, -44.0, 16.0, 24.0, 34.0, SurfaceMaterial::Steel, EdgeKind::Detail);
            }
            Some(b.build("THERMAL / CCGT PLANT", "TURBINE HALL + TWIN HRSG STACKS", 220.0, ModelProvenance::Representative))
        }

        WireframeKind::DatacenterCampus => {
            b.add_ground_slab(0.0, 0.0, 0.0, 200.0, 2.5, 150.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_curtain_wall_box(-8.0, 14.0, 12.0, 154.0, 28.0, 84.0, 2, 10, 4, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_curtain_wall_box(76.0, 11.0, 22.0, 18.0, 22.0, 34.0, 2, 2, 3, SurfaceMaterial::Glazing, EdgeKind::Accent);
            for row in 0..2 {
                let z = -8.0 + row as f32 * 38.0;
                for c in 0..5 {
                    let x = -60.0 + c as f32 * 26.0;
                    b.add_box(x, 31.0, z, 18.0, 6.0, 16.0, SurfaceMaterial::Steel, EdgeKind::Structural);
                }
            }
            for i in 0..6 {
                let x = -68.0 + i as f32 * 24.0;
                b.add_box(x, 5.5, -54.0, 16.0, 11.0, 10.0, SurfaceMaterial::Steel, EdgeKind::Structural);
                b.seg([x, 11.0, -54.0], [x, 24.0, -54.0], EdgeKind::Accent);
            }
            b.add_lattice_tower_y(78.0, -52.0, 0.0, 74.0, 12.0, 3.5, 6, EdgeKind::Accent);
            Some(b.build("HYPERSCALE DATACENTER", "SINGLE-STOREY CAMPUS + CHILLERS", 200.0, ModelProvenance::MetadataArchetype))
        }

        WireframeKind::DatacenterCarrierHotel => {
            // Urban multi-storey telecom carrier hotel tower with rooftop microwave mast!
            b.add_ground_slab(0.0, 0.0, 0.0, 96.0, 3.0, 96.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_curtain_wall_box(0.0, 12.0, 0.0, 74.0, 24.0, 68.0, 3, 6, 5, SurfaceMaterial::Concrete, EdgeKind::Structural);
            b.add_curtain_wall_box(0.0, 60.0, 0.0, 56.0, 72.0, 52.0, 10, 5, 5, SurfaceMaterial::Steel, EdgeKind::Silhouette);
            // Rooftop mechanical penthouse & dense antenna mast
            b.add_box(0.0, 102.0, 0.0, 34.0, 12.0, 28.0, SurfaceMaterial::Concrete, EdgeKind::Structural);
            b.add_lattice_tower_y(-8.0, 0.0, 108.0, 158.0, 8.5, 2.2, 5, EdgeKind::Accent);
            b.add_parabolic_dish(10.0, 116.0, 8.0, 5.5, 1.8, 0.65, 12, SurfaceMaterial::WhiteDome);
            Some(b.build("URBAN CARRIER HOTEL", "MULTI-STOREY IXP + TELECOM MAST", 158.0, ModelProvenance::MetadataArchetype))
        }

        WireframeKind::CableLandingStation => {
            b.add_ground_slab(0.0, 0.0, 0.0, 92.0, 2.5, 68.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_curtain_wall_box(-8.0, 12.0, 4.0, 48.0, 24.0, 34.0, 2, 5, 3, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            b.add_box(-14.0, 26.5, 4.0, 18.0, 5.0, 12.0, SurfaceMaterial::Steel, EdgeKind::Structural);
            for &z in &[-8.0_f32, 0.0, 8.0] {
                b.seg([16.0, 2.0, z], [44.0, 2.0, z], EdgeKind::Accent);
            }
            b.add_box(38.0, 3.0, 0.0, 10.0, 6.0, 24.0, SurfaceMaterial::Copper, EdgeKind::Accent);
            b.add_box(-18.0, 6.0, -24.0, 22.0, 12.0, 10.0, SurfaceMaterial::Steel, EdgeKind::Structural);
            b.add_cylinder_frustum(22.0, -18.0, 0.0, 15.0, 2.0, 1.6, 8, SurfaceMaterial::Steel, EdgeKind::Structural, 2, true, true);
            b.add_parabolic_dish(22.0, 16.0, -18.0, 10.5, 3.2, 0.55, 14, SurfaceMaterial::WhiteDome);
            Some(b.build("CABLE LANDING STATION", "SUBSEA FIBER CLS + PFE + CONDUIT", 92.0, ModelProvenance::Representative))
        }

        WireframeKind::FinancialHub => {
            b.add_ground_slab(0.0, 0.0, 0.0, 96.0, 4.0, 74.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_box(0.0, 4.0, 0.0, 86.0, 4.0, 64.0, SurfaceMaterial::Concrete, EdgeKind::Structural);
            b.add_curtain_wall_box(-5.0, 23.0, 0.0, 66.0, 34.0, 48.0, 3, 6, 4, SurfaceMaterial::Concrete, EdgeKind::Silhouette);
            for i in 0..8 {
                let z = -24.0 + i as f32 * 6.85;
                b.add_cylinder_frustum(35.0, z, 6.0, 38.0, 1.5, 1.3, 10, SurfaceMaterial::WhiteDome, EdgeKind::Accent, 5, true, true);
            }
            b.add_box(35.0, 39.5, 0.0, 4.5, 3.0, 54.0, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            let p0 = b.v(37.0, 41.0, -27.0);
            let p1 = b.v(37.0, 41.0, 27.0);
            let p2 = b.v(37.0, 52.0, 0.0);
            b.tri(p0, p1, p2, SurfaceMaterial::WhiteDome);
            b.edge(p0, p1, EdgeKind::Silhouette, None, None);
            b.edge(p1, p2, EdgeKind::Silhouette, None, None);
            b.edge(p2, p0, EdgeKind::Silhouette, None, None);
            b.add_cylinder_frustum(-5.0, 0.0, 40.0, 47.0, 18.5, 18.5, 20, SurfaceMaterial::WhiteDome, EdgeKind::Structural, 4, false, false);
            b.add_dome(-5.0, 47.0, 0.0, 18.5, 16.0, 20, 5, SurfaceMaterial::Copper, EdgeKind::Silhouette);
            Some(b.build("FINANCIAL EXCHANGE", "CENTRAL BANK / TRADING FLOOR", 96.0, ModelProvenance::Representative))
        }

        WireframeKind::SkyscraperTower => {
            b.add_ground_slab(0.0, 0.0, 0.0, 140.0, 6.0, 140.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_curtain_wall_box(0.0, 32.0, 0.0, 96.0, 64.0, 96.0, 4, 6, 6, SurfaceMaterial::Concrete, EdgeKind::Structural);
            b.add_curtain_wall_box(0.0, 152.0, 0.0, 68.0, 176.0, 68.0, 14, 5, 5, SurfaceMaterial::Glazing, EdgeKind::Silhouette);
            b.add_curtain_wall_box(0.0, 278.0, 0.0, 46.0, 76.0, 46.0, 6, 4, 4, SurfaceMaterial::Glazing, EdgeKind::Silhouette);
            b.add_cylinder_frustum(0.0, 0.0, 316.0, 344.0, 28.0, 10.0, 4, SurfaceMaterial::Steel, EdgeKind::Accent, 1, false, true);
            b.seg([0.0, 344.0, 0.0], [0.0, 392.0, 0.0], EdgeKind::Accent);
            Some(b.build("FINANCIAL TOWER", "SUPERTALL EXCHANGE HQ · 392m", 392.0, ModelProvenance::Representative))
        }

        WireframeKind::WeatherStationAwos => {
            b.add_ground_slab(0.0, 0.0, 0.0, 8.0, 0.25, 8.0, SurfaceMaterial::Concrete, EdgeKind::Detail);
            b.add_lattice_tower_y(0.0, 0.0, 0.0, 9.2, 1.0, 0.35, 7, EdgeKind::Silhouette);
            b.seg([-1.8, 9.0, 0.0], [1.8, 9.0, 0.0], EdgeKind::Silhouette);
            b.add_box(0.5, 4.0, 0.0, 0.85, 1.1, 0.85, SurfaceMaterial::WhiteDome, EdgeKind::Structural);
            b.add_curtain_wall_box(2.6, 2.2, 2.0, 1.4, 1.4, 1.4, 4, 2, 2, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_cylinder_frustum(-2.4, 1.8, 0.0, 1.8, 0.45, 0.45, 10, SurfaceMaterial::Steel, EdgeKind::Structural, 5, true, true);
            b.add_box(-2.2, 1.0, -2.2, 1.4, 2.0, 1.1, SurfaceMaterial::Steel, EdgeKind::Structural);
            b.seg([-2.2, 2.0, -2.2], [-2.2, 6.8, -2.2], EdgeKind::Accent);
            let spin_start = b.vert_count();
            for k in 0..3 {
                let a = (k as f32 / 3.0) * TAU;
                let tx = 1.8 + 0.9 * a.cos();
                let tz = 0.9 * a.sin();
                b.seg([1.8, 9.4, 0.0], [tx, 9.4, tz], EdgeKind::Accent);
                b.add_sphere(tx, 9.4, tz, 0.14, 8, 4, SurfaceMaterial::HullAccent, EdgeKind::Accent);
            }
            Some(b.build_with_spin(
                "AWOS / ASOS METAR", "10m LATTICE MAST + CEILOMETER", 10.0,
                ModelProvenance::Representative,
                Some((Vec3::new(1.8, 9.4, 0.0), Vec3::Y)), spin_start, 3.4,
            ))
        }

        WireframeKind::RadiationSensor => {
            b.add_cylinder_frustum(0.0, 0.0, 0.0, 1.2, 0.45, 0.08, 3, SurfaceMaterial::Steel, EdgeKind::Structural, 1, true, false);
            b.add_box(0.0, 1.4, 0.0, 0.42, 0.48, 0.34, SurfaceMaterial::Composite, EdgeKind::Silhouette);
            b.add_box(0.0, 1.72, 0.0, 0.62, 0.06, 0.46, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            b.seg([0.18, 1.75, 0.16], [0.18, 2.15, 0.16], EdgeKind::Accent);
            Some(b.build("SAFECAST GM MONITOR", "GEIGER-MUELLER TELEMETRY NODE", 2.0, ModelProvenance::Representative))
        }

        WireframeKind::OceanWeatherBuoy => {
            b.add_ground_slab(0.0, 0.0, 0.0, 6.0, 0.08, 6.0, SurfaceMaterial::WaterChannel, EdgeKind::Detail);
            b.add_cylinder_frustum(0.0, 0.0, -0.35, 0.45, 1.35, 1.55, 18, SurfaceMaterial::HullAccent, EdgeKind::Silhouette, 3, false, true);
            b.add_cylinder_frustum(0.0, 0.0, -0.85, -0.35, 0.68, 1.35, 18, SurfaceMaterial::HullDark, EdgeKind::Structural, 3, true, false);
            b.add_cylinder_frustum(0.0, 0.0, -2.4, -0.85, 0.18, 0.24, 8, SurfaceMaterial::Steel, EdgeKind::Detail, 4, true, false);
            b.add_lattice_tower_y(0.0, 0.0, 0.45, 3.0, 1.0, 0.44, 4, EdgeKind::Silhouette);
            for k in 0..3 {
                let a = (k as f32 / 3.0) * TAU;
                b.add_box(0.65 * a.cos(), 1.6, 0.65 * a.sin(), 0.35, 0.62, 0.35, SurfaceMaterial::SolarArray, EdgeKind::Accent);
            }
            b.seg([-0.85, 3.0, 0.0], [0.85, 3.0, 0.0], EdgeKind::Accent);
            b.add_sphere(0.0, 3.35, 0.0, 0.16, 10, 5, SurfaceMaterial::HullAccent, EdgeKind::Accent);
            Some(b.build("NOAA 3m DISCUS BUOY", "NDBC / DART OCEAN MET STATION", 6.0, ModelProvenance::Representative))
        }

        WireframeKind::OceanArgoFloat => {
            b.add_cylinder_frustum(0.0, 0.0, 0.0, 1.35, 0.16, 0.16, 16, SurfaceMaterial::HullAccent, EdgeKind::Silhouette, 4, true, false);
            b.add_dome(0.0, 1.35, 0.0, 0.16, 0.14, 16, 4, SurfaceMaterial::WhiteDome, EdgeKind::Silhouette);
            b.add_cylinder_frustum(0.0, 0.0, 0.22, 0.28, 0.34, 0.34, 16, SurfaceMaterial::Steel, EdgeKind::Accent, 4, true, true);
            b.add_cylinder_frustum(0.08, 0.0, 1.48, 1.85, 0.04, 0.035, 8, SurfaceMaterial::Copper, EdgeKind::Accent, 4, false, true);
            b.seg([-0.05, 1.49, 0.0], [-0.05, 2.25, 0.0], EdgeKind::Accent);
            Some(b.build("ARGO PROFILING FLOAT", "2000m AUTONOMOUS CTD DRIFTER · 2m", 2.2, ModelProvenance::Representative))
        }

        _ => None,
    }
}

/// Legacy compatibility shim for `MeshBuilder` callers.
#[allow(dead_code)]
pub(crate) fn build_building_model(
    kind: WireframeKind,
    _b: &mut super::mesh::MeshBuilder,
) -> Option<(&'static str, &'static str, bool, f32, Option<super::aircraft::SpinSpec>)> {
    let _ = kind;
    None
}
