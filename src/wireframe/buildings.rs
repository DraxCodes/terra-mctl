//! High-Fidelity 3D Architectural, Energy, Nuclear, Infrastructure & Ocean-Science Wireframes (18 Models).
//! Features 16-segment nuclear containment domes & hyperboloid cooling towers, hyperscale datacenters,
//! subsea cable landing stations, neoclassical financial exchanges, modern curtain-wall skyscrapers,
//! NOAA 3m discus weather buoys, autonomous Argo profiling floats, and AWOS weather stations.

use std::f32::consts::TAU;

use glam::Vec3;

use super::aircraft::SpinSpec;
use super::mesh::MeshBuilder;
use super::{EdgeKind, WireframeKind};

pub(crate) fn build_building_model(
    kind: WireframeKind,
    b: &mut MeshBuilder,
) -> Option<(&'static str, &'static str, bool, f32, Option<SpinSpec>)> {
    let mut spin: Option<SpinSpec> = None;

    let meta = match kind {
        // ====================================================================
        // NUCLEAR REACTORS (5 DISTINCT ARCHITECTURES — 16-SEG HIGH-FIDELITY!)
        // ====================================================================
        WireframeKind::NuclearPwr => {
            b.add_box(0.0, -0.22, 0.0, 0.98, 0.02, 0.76, EdgeKind::Detail);
            // 16-segment prestressed concrete containment cylinder + hemispherical dome + polar crane ring!
            b.add_vertical_frustum(-0.22, 0.06, -0.21, 0.04, 0.128, 0.128, 16, EdgeKind::Silhouette, 2);
            b.add_dome(-0.22, 0.04, 0.06, 0.128, 0.118, 16, 5);
            // Auxiliary fuel handling building + turbine hall with structural roof bays + HV switchyard!
            b.add_curtain_wall_box(0.06, -0.105, 0.10, 0.32, 0.21, 0.19, 2, 5, 2, EdgeKind::Structural);
            b.add_box(-0.22, -0.14, -0.15, 0.24, 0.14, 0.16, EdgeKind::Detail);
            // 16-segment hyperboloid natural-draft cooling tower (145m H)
            b.add_hyperboloid_tower(0.24, -0.12, -0.21, 0.49, 0.175, 16);
            // HV transmission substation gantry frames
            for &z in &[0.24_f32, 0.30] {
                b.seg([0.16, -0.21, z], [0.16, -0.05, z], EdgeKind::Accent);
                b.seg([0.34, -0.21, z], [0.34, -0.05, z], EdgeKind::Accent);
                b.seg([0.16, -0.06, z], [0.34, -0.06, z], EdgeKind::Accent);
            }
            ("PWR / EPR NUCLEAR", "16-SEG CONTAINMENT + HYPERBOLOID", true, 220.0)
        }

        WireframeKind::NuclearBwr => {
            b.add_box(0.0, -0.22, 0.0, 0.96, 0.02, 0.70, EdgeKind::Detail);
            // Tall reinforced concrete BWR reactor monolith with recessed upper refueling floor + bridge crane
            b.add_curtain_wall_box(-0.18, -0.05, 0.02, 0.25, 0.32, 0.25, 4, 4, 4, EdgeKind::Silhouette);
            b.add_box(-0.18, 0.145, 0.02, 0.21, 0.075, 0.21, EdgeKind::Accent);
            // Wide turbine hall + condenser bay
            b.add_curtain_wall_box(0.15, -0.11, 0.04, 0.36, 0.20, 0.22, 2, 6, 3, EdgeKind::Structural);
            // Slender 120m exhaust stack inside braced steel lattice collar!
            b.add_vertical_frustum(-0.02, -0.21, -0.21, 0.39, 0.022, 0.014, 10, EdgeKind::Silhouette, 2);
            b.add_lattice_tower_y(-0.02, -0.21, -0.21, 0.22, 0.068, 0.052, 6, EdgeKind::Detail);
            ("BWR NUCLEAR PLANT", "MONOLITH + 120m LATTICE STACK", true, 180.0)
        }

        WireframeKind::NuclearCandu => {
            b.add_box(0.0, -0.22, 0.0, 0.98, 0.02, 0.74, EdgeKind::Detail);
            for i in 0..4 {
                let x = -0.34 + i as f32 * 0.16;
                b.add_curtain_wall_box(x, -0.08, 0.11, 0.15, 0.26, 0.18, 3, 2, 2, EdgeKind::Silhouette);
            }
            b.add_curtain_wall_box(-0.10, -0.12, -0.12, 0.66, 0.18, 0.19, 2, 8, 2, EdgeKind::Structural);
            // Iconic freestanding 16-segment cylindrical Vacuum Building (Ø51m) + pressure-relief bridge!
            b.add_vertical_frustum(0.34, 0.09, -0.21, 0.06, 0.135, 0.135, 16, EdgeKind::Accent, 2);
            b.add_dome(0.34, 0.06, 0.09, 0.135, 0.042, 16, 3);
            b.add_box(0.20, 0.01, 0.10, 0.15, 0.056, 0.068, EdgeKind::Accent);
            ("CANDU MULTI-UNIT", "4× CALANDRIA VAULTS + VACUUM BLDG", true, 260.0)
        }

        WireframeKind::NuclearVver => {
            b.add_box(0.0, -0.22, 0.0, 0.98, 0.02, 0.76, EdgeKind::Detail);
            b.add_vertical_frustum(-0.26, 0.09, -0.21, 0.03, 0.122, 0.122, 16, EdgeKind::Silhouette, 2);
            b.add_dome(-0.26, 0.03, 0.09, 0.122, 0.078, 16, 4);
            b.add_box(-0.26, -0.15, 0.09, 0.30, 0.11, 0.28, EdgeKind::Detail);
            b.add_curtain_wall_box(-0.02, -0.12, 0.14, 0.26, 0.17, 0.16, 2, 4, 2, EdgeKind::Structural);
            b.add_hyperboloid_tower(0.22, -0.14, -0.21, 0.50, 0.155, 14);
            b.add_hyperboloid_tower(-0.08, -0.18, -0.21, 0.48, 0.145, 14);
            ("VVER-1000 / 1200", "DOUBLE CONTAINMENT + TWIN TOWERS", true, 250.0)
        }

        WireframeKind::NuclearFloatingBarge => {
            b.add_box(0.0, -0.06, 0.0, 0.96, 0.09, 0.24, EdgeKind::Silhouette);
            b.add_curtain_wall_box(-0.08, 0.06, 0.0, 0.46, 0.15, 0.19, 2, 6, 2, EdgeKind::Silhouette);
            b.add_curtain_wall_box(0.30, 0.075, 0.0, 0.20, 0.185, 0.20, 4, 3, 3, EdgeKind::Structural);
            b.add_box(0.32, 0.185, 0.0, 0.075, 0.048, 0.24, EdgeKind::Accent);
            b.add_vertical_frustum(-0.04, -0.045, 0.135, 0.23, 0.018, 0.016, 8, EdgeKind::Accent, 2);
            b.add_vertical_frustum(-0.04, 0.045, 0.135, 0.23, 0.018, 0.016, 8, EdgeKind::Accent, 2);
            b.add_box(-0.19, 0.175, 0.0, 0.065, 0.085, 0.21, EdgeKind::Detail);
            ("FLOATING NPP BARGE", "KLT-40S TWIN REACTOR · 144×30m", true, 144.0)
        }

        // ====================================================================
        // MEGA POWER & ENERGY (5)
        // ====================================================================
        WireframeKind::HydroDam => {
            // Arch-gravity concrete dam with buttresses, spillway gates, intake towers & powerhouse hall
            let segs = 14usize;
            let mut crest_f = Vec::new();
            let mut crest_b = Vec::new();
            let mut toe_f = Vec::new();
            let mut toe_b = Vec::new();
            for i in 0..=segs {
                let t = (i as f32 / segs as f32) * 2.0 - 1.0;
                let z = t * 0.49;
                let arc_x = 0.13 * (1.0 - t * t);
                crest_f.push(b.v(arc_x + 0.03, 0.25, z));
                crest_b.push(b.v(arc_x - 0.03, 0.25, z));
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
            b.add_curtain_wall_box(-0.24, -0.15, 0.0, 0.15, 0.14, 0.50, 2, 2, 7, EdgeKind::Accent);
            for &z in &[-0.28_f32, -0.10, 0.10, 0.28] {
                b.add_vertical_frustum(0.17, z, -0.10, 0.29, 0.022, 0.018, 8, EdgeKind::Structural, 2);
            }
            ("MEGA HYDRO DAM", "ARCH-GRAVITY + POWERHOUSE", true, 400.0)
        }

        WireframeKind::OffshoreWindTurbine => {
            // 15MW Offshore Wind Turbine (260m tip height): monopile + yellow transition piece + boat landing + 14-seg tower + nacelle + cooling fin + 3 sculpted airfoil blades!
            b.add_vertical_frustum(0.0, 0.0, -0.45, -0.32, 0.034, 0.031, 12, EdgeKind::Accent, 2);
            // Transition platform grating collar
            b.add_vertical_frustum(0.0, 0.0, -0.33, -0.31, 0.056, 0.056, 12, EdgeKind::Structural, 3);
            b.add_vertical_frustum(0.0, 0.0, -0.31, 0.11, 0.028, 0.015, 14, EdgeKind::Silhouette, 2);
            // Nacelle housing + rear heli-hoist platform + hub nose cone
            b.add_box(-0.02, 0.13, 0.0, 0.115, 0.048, 0.048, EdgeKind::Silhouette);
            b.add_box(-0.075, 0.16, 0.0, 0.040, 0.012, 0.052, EdgeKind::Detail);
            b.add_x_tube(&[(0.038, 0.13, 0.022, 0.022), (0.074, 0.13, 0.0, 0.0)], 0.0, 10, EdgeKind::Accent);
            let wl: Vec<[f32; 3]> = (0..18)
                .map(|i| {
                    let a = (i as f32 / 18.0) * TAU;
                    [0.20 * a.cos(), -0.39, 0.20 * a.sin()]
                })
                .collect();
            b.loop_pts(&wl, EdgeKind::Detail, None);

            let v_start = b.verts.len();
            for k in 0..3 {
                let a = (k as f32 / 3.0) * TAU + 0.4;
                let (ca, sa) = (a.cos(), a.sin());
                // Sculpted tapered 3-point chord blade
                let h = b.v(0.054, 0.13, 0.0);
                let r1 = b.v(0.056, 0.13 + 0.08 * ca + 0.016 * sa, 0.08 * sa - 0.016 * ca);
                let r2 = b.v(0.056, 0.13 + 0.14 * ca - 0.022 * sa, 0.14 * sa + 0.022 * ca);
                let m1 = b.v(0.060, 0.13 + 0.26 * ca + 0.008 * sa, 0.26 * sa - 0.008 * ca);
                let m2 = b.v(0.060, 0.13 + 0.26 * ca - 0.014 * sa, 0.26 * sa + 0.014 * ca);
                let tip = b.v(0.064, 0.13 + 0.39 * ca, 0.39 * sa);
                b.edge(h, r1, EdgeKind::Silhouette, None);
                b.edge(r1, m1, EdgeKind::Silhouette, None);
                b.edge(m1, tip, EdgeKind::Silhouette, None);
                b.edge(h, r2, EdgeKind::Accent, None);
                b.edge(r2, m2, EdgeKind::Accent, None);
                b.edge(m2, tip, EdgeKind::Accent, None);
                b.edge(m1, m2, EdgeKind::Detail, None);
            }
            spin = Some(SpinSpec {
                axis: (Vec3::new(0.054, 0.13, 0.0), Vec3::X),
                vert_start: v_start,
                speed_rad: 0.9,
            });
            ("OFFSHORE WIND 15MW", "V236 CLASS · 260m TIP HEIGHT", true, 260.0)
        }

        WireframeKind::SolarPowerTower => {
            // Tapered central spire + glowing molten-salt receiver drum + thermal storage tanks + heliostat rings
            b.add_vertical_frustum(0.0, 0.0, -0.26, 0.28, 0.044, 0.026, 12, EdgeKind::Silhouette, 2);
            b.add_vertical_frustum(0.0, 0.0, 0.28, 0.39, 0.038, 0.038, 12, EdgeKind::Accent, 1);
            // Hot & cold molten-salt storage tanks beside base
            b.add_vertical_frustum(0.14, 0.10, -0.26, -0.17, 0.042, 0.042, 10, EdgeKind::Structural, 2);
            b.add_vertical_frustum(0.14, -0.10, -0.26, -0.17, 0.042, 0.042, 10, EdgeKind::Structural, 2);
            for &rad in &[0.22_f32, 0.34, 0.46] {
                let ring: Vec<[f32; 3]> = (0..24)
                    .map(|i| {
                        let a = (i as f32 / 24.0) * TAU;
                        [rad * a.cos(), -0.26, rad * a.sin()]
                    })
                    .collect();
                b.loop_pts(&ring, EdgeKind::Detail, None);
            }
            ("CONCENTRATED SOLAR", "MOLTEN-SALT SPIRE + HELIOSTATS", true, 300.0)
        }

        WireframeKind::LngTerminal => {
            b.add_box(0.0, -0.20, 0.0, 0.96, 0.02, 0.70, EdgeKind::Detail);
            for &z in &[-0.15_f32, 0.15] {
                b.add_vertical_frustum(-0.22, z, -0.19, 0.05, 0.128, 0.128, 16, EdgeKind::Silhouette, 2);
                b.add_dome(-0.22, 0.05, z, 0.128, 0.048, 16, 3);
            }
            for i in 0..4 {
                let x = 0.06 + i as f32 * 0.08;
                b.add_vertical_frustum(x, -0.06, -0.19, 0.14 + (i % 3) as f32 * 0.04, 0.020, 0.018, 8, EdgeKind::Structural, 2);
            }
            b.add_curtain_wall_box(0.18, -0.10, 0.15, 0.36, 0.14, 0.15, 2, 5, 2, EdgeKind::Detail);
            b.seg([0.36, -0.19, -0.18], [0.46, 0.30, -0.23], EdgeKind::Accent);
            b.seg([0.40, -0.19, -0.18], [0.46, 0.30, -0.23], EdgeKind::Detail);
            ("LNG LIQUEFACTION HUB", "16-SEG CRYO TANKS + PROCESS TRAIN", true, 240.0)
        }

        WireframeKind::CoalGasPowerPlant => {
            // Combined-Cycle Gas / Thermal Power Station: main turbine hall + boiler house + twin tall HRSG stacks + HV switchyard
            b.add_box(0.0, -0.22, 0.0, 0.96, 0.02, 0.70, EdgeKind::Detail);
            b.add_curtain_wall_box(-0.12, -0.06, 0.08, 0.42, 0.30, 0.24, 3, 6, 3, EdgeKind::Silhouette);
            b.add_curtain_wall_box(0.24, -0.11, 0.08, 0.26, 0.20, 0.22, 2, 4, 2, EdgeKind::Structural);
            for &x in &[-0.24_f32, -0.02] {
                b.add_vertical_frustum(x, -0.16, -0.21, 0.36, 0.032, 0.020, 12, EdgeKind::Accent, 2);
            }
            // Air-cooled condenser A-frame fin banks
            for i in 0..4 {
                let x = 0.08 + i as f32 * 0.085;
                b.add_box(x, -0.13, -0.18, 0.065, 0.10, 0.16, EdgeKind::Detail);
            }
            ("THERMAL / CCGT PLANT", "TURBINE HALL + TWIN HRSG STACKS", true, 200.0)
        }

        // ====================================================================
        // BUILDINGS, DATACENTERS, FINANCIAL EXCHANGES & INFRASTRUCTURE (6)
        // ====================================================================
        WireframeKind::DatacenterCampus => {
            // Hyperscale Tier-1 Colocation Campus (180m × 96m): 2-story precast curtain-wall hall, 10 rooftop CRAC chiller bays, 6 backup gensets, HV substation & lattice fiber tower!
            b.add_box(0.0, -0.15, 0.0, 0.98, 0.02, 0.78, EdgeKind::Detail);
            b.add_curtain_wall_box(-0.04, -0.03, 0.04, 0.78, 0.22, 0.44, 2, 8, 4, EdgeKind::Silhouette);
            // Front glazed reception/NOC entrance atrium
            b.add_curtain_wall_box(0.39, -0.06, 0.08, 0.09, 0.16, 0.18, 2, 2, 3, EdgeKind::Accent);
            // Rooftop parapet wall + 2×5 mechanical chiller / CRAH units
            for row in 0..2 {
                let z = -0.06 + row as f32 * 0.20;
                for c in 0..5 {
                    let x = -0.32 + c as f32 * 0.14;
                    b.add_box(x, 0.105, z, 0.10, 0.048, 0.09, EdgeKind::Structural);
                }
            }
            // Adjacent backup diesel generator yard (6 gensets + exhaust stacks)
            for i in 0..6 {
                let x = -0.36 + i as f32 * 0.125;
                b.add_box(x, -0.105, -0.29, 0.088, 0.068, 0.056, EdgeKind::Structural);
                b.seg([x, -0.07, -0.29], [x, 0.045, -0.29], EdgeKind::Accent);
            }
            // Corner telecom / microwave lattice tower
            b.add_lattice_tower_y(0.39, -0.28, -0.14, 0.32, 0.062, 0.018, 6, EdgeKind::Accent);
            ("HYPERSCALE DATACENTER", "COLOCATION HALL + CHILLERS + GENSET", true, 180.0)
        }

        WireframeKind::CableLandingStation => {
            // Subsea Fiber-Optic Cable Landing Station (CLS): hardened coastal terminal building, Power Feed Equipment (PFE) yard, beach manhole conduit & satellite backup dish!
            b.add_box(0.0, -0.18, 0.0, 0.92, 0.02, 0.68, EdgeKind::Detail);
            b.add_curtain_wall_box(-0.08, -0.05, 0.04, 0.48, 0.24, 0.34, 2, 5, 3, EdgeKind::Silhouette);
            // Rooftop HVAC + security perimeter fence posts
            b.add_box(-0.14, 0.095, 0.04, 0.18, 0.05, 0.12, EdgeKind::Structural);
            // Coastal subsea conduit ducts running into beach manhole vault!
            for &z in &[-0.08_f32, 0.0, 0.08] {
                b.seg([0.16, -0.16, z], [0.44, -0.16, z], EdgeKind::Accent);
            }
            b.add_box(0.38, -0.145, 0.0, 0.10, 0.05, 0.24, EdgeKind::Accent);
            // Backup HV PFE transformer bank + C-band SATCOM dish
            b.add_box(-0.18, -0.11, -0.24, 0.22, 0.12, 0.10, EdgeKind::Structural);
            b.add_parabolic_dish(0.22, -0.02, -0.18, 0.105, 0.032, 0.55, 12);
            b.add_vertical_frustum(0.22, -0.18, -0.17, -0.02, 0.020, 0.016, 8, EdgeKind::Structural, 2);
            ("CABLE LANDING STATION", "SUBSEA FIBER CLS + PFE + CONDUIT", true, 90.0)
        }

        WireframeKind::FinancialHub => {
            // Neoclassical Stock Exchange / Central Bank Temple: stepped grand stairs, 8 fluted portico columns, triangular pediment, coffered dome!
            b.add_box(0.0, -0.24, 0.0, 0.90, 0.04, 0.68, EdgeKind::Detail);
            b.add_box(0.0, -0.20, 0.0, 0.82, 0.04, 0.60, EdgeKind::Structural);
            b.add_curtain_wall_box(-0.05, -0.01, 0.0, 0.66, 0.34, 0.48, 3, 6, 4, EdgeKind::Silhouette);
            // 8 fluted classical portico columns across front facade
            for i in 0..8 {
                let z = -0.24 + i as f32 * 0.0685;
                b.add_vertical_frustum(0.35, z, -0.18, 0.14, 0.015, 0.013, 8, EdgeKind::Accent, 2);
            }
            // Entablature & classical triangular pediment
            b.add_box(0.35, 0.155, 0.0, 0.045, 0.03, 0.54, EdgeKind::Silhouette);
            let p0 = b.v(0.37, 0.17, -0.27);
            let p1 = b.v(0.37, 0.17, 0.27);
            let p2 = b.v(0.37, 0.28, 0.0);
            b.edge(p0, p1, EdgeKind::Silhouette, None);
            b.edge(p1, p2, EdgeKind::Silhouette, None);
            b.edge(p2, p0, EdgeKind::Silhouette, None);
            // 16-segment central coffered dome + lantern cupola!
            b.add_vertical_frustum(-0.05, 0.0, 0.16, 0.22, 0.185, 0.185, 16, EdgeKind::Structural, 2);
            b.add_dome(-0.05, 0.22, 0.0, 0.185, 0.16, 16, 4);
            b.add_vertical_frustum(-0.05, 0.0, 0.38, 0.43, 0.035, 0.030, 8, EdgeKind::Accent, 2);
            ("FINANCIAL EXCHANGE", "CENTRAL BANK / TRADING FLOOR", true, 90.0)
        }

        WireframeKind::SkyscraperTower => {
            // Iconic Supertall Financial Skyscraper (380m): podium plaza + 3 stepped curtain-wall tiers + diagrid crown + broadcast spire!
            b.add_box(0.0, -0.44, 0.0, 0.52, 0.04, 0.52, EdgeKind::Detail);
            b.add_curtain_wall_box(0.0, -0.34, 0.0, 0.38, 0.16, 0.38, 3, 5, 5, EdgeKind::Structural);
            b.add_curtain_wall_box(0.0, -0.06, 0.0, 0.26, 0.40, 0.26, 10, 4, 4, EdgeKind::Silhouette);
            b.add_curtain_wall_box(0.0, 0.22, 0.0, 0.18, 0.18, 0.18, 5, 3, 3, EdgeKind::Silhouette);
            // Tapered glass lantern crown + illuminated spire mast
            b.add_vertical_frustum(0.0, 0.0, 0.31, 0.38, 0.11, 0.045, 4, EdgeKind::Accent, 1);
            b.seg([0.0, 0.38, 0.0], [0.0, 0.50, 0.0], EdgeKind::Accent);
            ("FINANCIAL TOWER", "SUPERTALL EXCHANGE HQ · 380m", true, 380.0)
        }

        // ====================================================================
        // WEATHER, RADIATION & OCEAN SCIENCE INSTRUMENTS (4)
        // ====================================================================
        WireframeKind::WeatherStationAwos => {
            b.add_box(0.0, -0.34, 0.0, 0.80, 0.02, 0.80, EdgeKind::Detail);
            b.add_lattice_tower_y(0.0, 0.0, -0.33, 0.36, 0.082, 0.026, 7, EdgeKind::Silhouette);
            b.seg([-0.15, 0.34, 0.0], [0.15, 0.34, 0.0], EdgeKind::Silhouette);
            b.seg([-0.15, 0.34, 0.0], [-0.15, 0.39, 0.0], EdgeKind::Structural);
            b.seg([-0.22, 0.39, 0.0], [-0.08, 0.39, 0.0], EdgeKind::Accent);
            b.add_box(0.05, -0.06, 0.0, 0.075, 0.095, 0.075, EdgeKind::Structural);
            let sp = [[-0.02, 0.09, -0.07], [-0.13, 0.01, -0.07], [-0.13, 0.01, 0.07], [-0.02, 0.09, 0.07]];
            b.loop_pts(&sp, EdgeKind::Accent, None);
            b.add_curtain_wall_box(0.24, -0.17, 0.18, 0.13, 0.12, 0.13, 4, 2, 2, EdgeKind::Silhouette);
            for s in [-0.05_f32, 0.05] {
                for t in [-0.05_f32, 0.05] {
                    b.seg([0.24 + s, -0.33, 0.18 + t], [0.24 + s, -0.23, 0.18 + t], EdgeKind::Detail);
                }
            }
            b.add_vertical_frustum(-0.24, 0.18, -0.33, -0.19, 0.036, 0.036, 10, EdgeKind::Structural, 2);
            b.add_vertical_frustum(-0.24, 0.18, -0.23, -0.16, 0.058, 0.082, 10, EdgeKind::Detail, 1);
            b.add_box(-0.22, -0.25, -0.22, 0.12, 0.16, 0.10, EdgeKind::Structural);
            b.seg([-0.22, -0.17, -0.22], [-0.22, 0.26, -0.22], EdgeKind::Accent);

            let v_start = b.verts.len();
            for k in 0..3 {
                let a = (k as f32 / 3.0) * TAU;
                let tx = 0.15 + 0.078 * a.cos();
                let tz = 0.078 * a.sin();
                b.seg([0.15, 0.39, 0.0], [tx, 0.39, tz], EdgeKind::Accent);
                b.add_sphere(tx, 0.39, tz, 0.012, 6, EdgeKind::Accent);
            }
            spin = Some(SpinSpec {
                axis: (Vec3::new(0.15, 0.39, 0.0), Vec3::Y),
                vert_start: v_start,
                speed_rad: 3.4,
            });
            ("AWOS / ASOS METAR", "10m LATTICE MAST + CEILOMETER", true, 10.0)
        }

        WireframeKind::RadiationSensor => {
            b.add_vertical_frustum(0.0, 0.0, -0.35, 0.12, 0.19, 0.028, 3, EdgeKind::Structural, 1);
            b.add_box(0.0, 0.18, 0.0, 0.17, 0.19, 0.13, EdgeKind::Silhouette);
            let gm: Vec<[f32; 3]> = (0..14)
                .map(|i| {
                    let a = (i as f32 / 14.0) * TAU;
                    [0.086, 0.18 + 0.058 * a.sin(), 0.058 * a.cos()]
                })
                .collect();
            b.loop_pts(&gm, EdgeKind::Accent, None);
            b.add_box(0.0, 0.32, 0.0, 0.24, 0.022, 0.19, EdgeKind::Accent);
            b.seg([0.07, 0.33, 0.06], [0.07, 0.45, 0.06], EdgeKind::Accent);
            ("SAFECAST GM MONITOR", "GEIGER-MUELLER TELEMETRY NODE", true, 2.0)
        }

        WireframeKind::OceanWeatherBuoy => {
            // NOAA NDBC 3m Aluminum Discus Weather & Tsunami Buoy: 16-seg discus hull, 4-leg mast, anemometers, solar panels, strobe beacon, submerged mooring bridle!
            b.add_vertical_frustum(0.0, 0.0, -0.14, -0.04, 0.25, 0.28, 16, EdgeKind::Silhouette, 2);
            b.add_vertical_frustum(0.0, 0.0, -0.22, -0.14, 0.12, 0.25, 16, EdgeKind::Structural, 2);
            // Submerged stabilizer counterweight & mooring chain
            b.add_vertical_frustum(0.0, 0.0, -0.44, -0.22, 0.032, 0.042, 8, EdgeKind::Detail, 2);
            // Waterline reference ring
            let wl: Vec<[f32; 3]> = (0..20)
                .map(|i| {
                    let a = (i as f32 / 20.0) * TAU;
                    [0.36 * a.cos(), -0.09, 0.36 * a.sin()]
                })
                .collect();
            b.loop_pts(&wl, EdgeKind::Detail, None);
            // 4-leg aluminum instrument lattice tower + 3 angled solar panels + top anemometer & strobe!
            b.add_lattice_tower_y(0.0, 0.0, -0.04, 0.34, 0.18, 0.08, 4, EdgeKind::Silhouette);
            for k in 0..3 {
                let a = (k as f32 / 3.0) * TAU;
                let (ca, sa) = (a.cos(), a.sin());
                b.add_box(0.11 * ca, 0.14, 0.11 * sa, 0.055, 0.10, 0.055, EdgeKind::Accent);
            }
            b.seg([-0.14, 0.34, 0.0], [0.14, 0.34, 0.0], EdgeKind::Accent);
            b.add_sphere(0.0, 0.39, 0.0, 0.025, 8, EdgeKind::Accent);
            ("NOAA 3m DISCUS BUOY", "NDBC / DART OCEAN MET STATION", true, 6.0)
        }

        WireframeKind::OceanArgoFloat => {
            // Autonomous Argo Profiling Float / Slocum Glider: sleek cylindrical aluminum pressure hull, collar, hydraulic bladder, CTD sensor mast & Iridium whip antenna!
            b.add_vertical_frustum(0.0, 0.0, -0.34, 0.18, 0.068, 0.068, 14, EdgeKind::Silhouette, 2);
            b.add_dome(0.0, 0.18, 0.0, 0.068, 0.055, 14, 3);
            // Stabilizer damper disc collar + aft hydraulic buoyancy bladder
            b.add_vertical_frustum(0.0, 0.0, -0.38, -0.34, 0.048, 0.068, 12, EdgeKind::Structural, 2);
            b.add_vertical_frustum(0.0, 0.0, -0.26, -0.24, 0.135, 0.135, 16, EdgeKind::Accent, 2);
            // Top CTD salinity/temp conductivity cell + tall Iridium/Argos satellite antenna!
            b.add_vertical_frustum(0.032, 0.0, 0.22, 0.36, 0.016, 0.014, 8, EdgeKind::Accent, 2);
            b.seg([-0.02, 0.23, 0.0], [-0.02, 0.46, 0.0], EdgeKind::Accent);
            ("ARGO PROFILING FLOAT", "2000m AUTONOMOUS CTD DRIFTER · 2m", true, 2.0)
        }

        _ => return None,
    };

    Some((meta.0, meta.1, meta.2, meta.3, spin))
}
