//! High-Fidelity Metre-Scale 3D Rail & Locomotive CAD Wireframe Library (3 Profiles).
//! Generates closed depth-occluding surface meshes (`SurfaceMeshBuilder`) paired with
//! face-linked technical silhouette edges for the Right Inspector & Technical Dossier:
//! 1. High-Speed Articulated EMU (TGV / Pendolino / Shinkansen bullet nose, 2-car consist)
//! 2. Modern Commuter / Metro EMU (flat-angled cab, double doors, HVAC pods, 3rd-rail shoes)
//! 3. Heavy Diesel-Electric Locomotive + Coach (Co-Co hood unit, radiator fans, intercity coach)
//!
//! Coordinates: right-handed metres, `+X` forward (lead nose), `+Y` up (rail top at `y = 0.0`),
//! `+Z` starboard/right. Standard gauge `1.435 m` (rail centers at `z = ±0.718 m`).

use std::f32::consts::TAU;
use std::sync::Arc;

use super::geometry::{ModelProvenance, SurfaceMaterial, SurfaceMeshBuilder};
use super::{EdgeKind, WireframeModel};

/// Standard gauge half-spacing in metres (`1.435 m / 2`).
const HALF_GAUGE: f32 = 0.718;

/// Public entry point dispatching by rail category code:
/// - `0` (HighSpeed) -> `build_high_speed_train_wireframe()`
/// - `3 | 4` (Commuter / Metro) -> `build_commuter_metro_wireframe()`
/// - `_` (InterCity / Regional / Freight) -> `build_locomotive_wireframe()`
pub fn build_train_wireframe(category_code: u8) -> WireframeModel {
    match category_code {
        0 => build_high_speed_train_wireframe(),
        3 | 4 => build_commuter_metro_wireframe(),
        _ => build_locomotive_wireframe(),
    }
}

/// 1. High-Speed Articulated 2-Car EMU (bullet/TGV/Pendolino aerodynamic nose, Jacobs bogie,
/// raised & stowed pantographs, flush ribbon windows, illuminated headlight accents).
pub fn build_high_speed_train_wireframe() -> WireframeModel {
    let mut b = SurfaceMeshBuilder::new();
    let rail_len = 46.0_f32;
    add_rail_track(&mut b, -23.6, 24.0, 2.2);

    // ---- CAR 1: Leading Power / Cab Car (x: +23.0 .. +0.55) ----
    // Stations ordered front (+X) to rear (-X) for outward CCW winding.
    // Lower skirt rises slightly to expose the articulated bogie cutouts cleanly.
    let car1_stations = [
        // Sculpted duckbill / bullet nose cone
        RailStation::new(23.00, 0.72, 0.96, 1.12, 1.24, 0.28, 0.42, 0.34, 0.14).ring(EdgeKind::Accent),
        RailStation::new(22.20, 0.58, 1.05, 1.48, 1.66, 0.68, 0.88, 0.72, 0.38).ring(EdgeKind::Structural),
        RailStation::new(20.90, 0.50, 1.20, 1.98, 2.24, 1.04, 1.22, 1.02, 0.62).ring(EdgeKind::Detail),
        RailStation::new(19.20, 0.52, 1.36, 2.52, 2.86, 1.28, 1.40, 1.20, 0.82).ring(EdgeKind::Structural),
        RailStation::new(17.10, 0.68, 1.50, 3.06, 3.52, 1.38, 1.46, 1.28, 0.96).ring(EdgeKind::Detail),
        RailStation::new(15.20, 0.82, 1.56, 3.38, 3.92, 1.42, 1.48, 1.32, 1.02).ring(EdgeKind::Structural),
        // Main aerodynamic passenger/power body
        RailStation::new(12.00, 0.82, 1.56, 3.42, 3.98, 1.42, 1.48, 1.32, 1.02),
        RailStation::new(6.80, 0.82, 1.56, 3.42, 3.98, 1.42, 1.48, 1.32, 1.02).ring(EdgeKind::Detail),
        RailStation::new(2.20, 0.82, 1.56, 3.42, 3.98, 1.42, 1.48, 1.32, 1.02).ring(EdgeKind::Detail),
        RailStation::new(0.55, 0.82, 1.56, 3.36, 3.90, 1.38, 1.45, 1.28, 0.98).ring(EdgeKind::Structural),
    ];
    add_rail_loft(&mut b, &car1_stations, SurfaceMaterial::WhiteDome, SurfaceMaterial::Composite);
    // Aerodynamic lower belly equipment fairing between bogies
    b.add_box(7.35, 0.60, 0.0, 8.20, 0.46, 2.74, SurfaceMaterial::HullDark, EdgeKind::Structural);

    // Lower aerodynamic nose cowcatcher / snowplow skirt
    b.add_polygon_prism(
        &[
            [22.45, -0.45],
            [22.45, 0.45],
            [20.80, 1.08],
            [18.20, 1.32],
            [18.20, -1.32],
            [20.80, -1.08],
        ],
        0.22,
        0.54,
        SurfaceMaterial::HullDark,
        EdgeKind::Structural,
    );
    // Retractable nose coupler hatch seam
    b.loop_pts(
        &[
            [23.02, 0.80, -0.26],
            [23.02, 0.80, 0.26],
            [22.70, 1.12, 0.32],
            [22.70, 1.12, -0.32],
        ],
        EdgeKind::Detail,
    );

    // Swept wrap-around cockpit windshield glazing (sits cleanly proud of the nose loft)
    add_sloped_windshield_band(
        &mut b,
        [18.92, 2.60, 1.18],
        [16.98, 3.22, 1.29],
        [19.30, 2.90, 0.0],
        [17.18, 3.58, 0.0],
        SurfaceMaterial::Glazing,
    );
    // Windshield center divider & wiper cue
    b.seg([19.32, 2.92, 0.0], [17.20, 3.60, 0.0], EdgeKind::Structural);
    b.seg([19.20, 2.86, 0.34], [18.18, 3.25, 0.08], EdgeKind::Detail);

    // Illuminated LED twin headlight clusters & cheek ditch lights
    for s in [-1.0_f32, 1.0] {
        b.add_box(21.45, 1.34, s * 0.86, 0.90, 0.16, 0.24, SurfaceMaterial::Glazing, EdgeKind::Accent);
        b.loop_pts(
            &[
                [21.95, 1.24, s * 0.72],
                [21.95, 1.44, s * 0.72],
                [20.92, 1.62, s * 1.02],
                [20.92, 1.40, s * 1.02],
            ],
            EdgeKind::Accent,
        );
        // Sweeping lower marker lamp
        b.seg([22.55, 0.92, s * 0.44], [21.75, 0.86, s * 0.88], EdgeKind::Accent);
        // Speed stripe running along nose to rear of Car 1
        b.seg([22.30, 1.06, s * 0.88], [17.10, 1.54, s * 1.47], EdgeKind::Accent);
        b.seg([17.10, 1.54, s * 1.47], [0.55, 1.54, s * 1.47], EdgeKind::Accent);
    }
    // Roof top cyclops headlamp
    b.add_box(16.70, 3.70, 0.0, 0.42, 0.14, 0.36, SurfaceMaterial::Glazing, EdgeKind::Accent);

    // Flush ribbon side windows & boarding doors on Car 1
    add_window_ribbon(&mut b, 13.8, 2.8, 2.18, 2.94, 1.455, 6, SurfaceMaterial::Glazing);
    add_boarding_door(&mut b, 1.60, 0.90, 3.00, 1.02, 1.465, false);

    // Roof aerodynamic shroud fairing + recessed pantograph well
    b.add_box(9.6, 4.08, 0.0, 9.2, 0.28, 1.54, SurfaceMaterial::Composite, EdgeKind::Structural);
    b.add_box(3.4, 3.96, 0.0, 3.6, 0.14, 1.72, SurfaceMaterial::HullDark, EdgeKind::Structural);
    // Raised high-speed single-arm pantograph
    add_pantograph(&mut b, 3.25, 4.04, 1.24, 1.40, true);
    // High-voltage roof busbar line & ceramic insulators
    b.seg([1.90, 4.18, 0.42], [-18.2, 4.18, 0.42], EdgeKind::Accent);
    for &ix in &[5.10_f32, 1.45, -2.0, -16.8] {
        b.add_cylinder_frustum(ix, 0.42, 3.96, 4.18, 0.09, 0.07, 8, SurfaceMaterial::WhiteDome, EdgeKind::Detail, 4, false, true);
    }

    // ---- ARTICULATED INTER-CAR GANGWAY BELLOWS (x: +0.55 .. -0.55) ----
    add_gangway_bellows(&mut b, 0.0, 1.10, 0.56, 3.74, 2.48, 5);

    // ---- CAR 2: Articulated Passenger Coach (x: -0.55 .. -22.8) ----
    let car2_stations = [
        RailStation::new(-0.55, 0.82, 1.56, 3.36, 3.90, 1.38, 1.45, 1.28, 0.98).ring(EdgeKind::Structural),
        RailStation::new(-2.20, 0.82, 1.56, 3.42, 3.98, 1.42, 1.48, 1.32, 1.02).ring(EdgeKind::Detail),
        RailStation::new(-8.50, 0.82, 1.56, 3.42, 3.98, 1.42, 1.48, 1.32, 1.02).ring(EdgeKind::Detail),
        RailStation::new(-14.80, 0.82, 1.56, 3.42, 3.98, 1.42, 1.48, 1.32, 1.02).ring(EdgeKind::Detail),
        RailStation::new(-20.40, 0.82, 1.56, 3.40, 3.94, 1.40, 1.46, 1.30, 1.00).ring(EdgeKind::Structural),
        // Subtle tapered rear end cap
        RailStation::new(-22.20, 0.82, 1.52, 3.24, 3.74, 1.28, 1.35, 1.20, 0.90).ring(EdgeKind::Structural),
        RailStation::new(-22.85, 0.84, 1.48, 3.06, 3.50, 1.12, 1.20, 1.06, 0.78).ring(EdgeKind::Detail),
    ];
    add_rail_loft(&mut b, &car2_stations, SurfaceMaterial::WhiteDome, SurfaceMaterial::Composite);
    // Lower belly fairing between Jacobs and rear bogie
    b.add_box(-8.70, 0.60, 0.0, 11.20, 0.46, 2.74, SurfaceMaterial::HullDark, EdgeKind::Structural);

    // Side speed stripe, ribbon windows & doors on Car 2
    for s in [-1.0_f32, 1.0] {
        b.seg([-0.55, 1.54, s * 1.47], [-20.40, 1.54, s * 1.46], EdgeKind::Accent);
        b.seg([-20.40, 1.54, s * 1.46], [-22.85, 1.48, s * 1.20], EdgeKind::Accent);
        // Rear red tail marker lamps
        b.add_box(-22.86, 1.48, s * 0.88, 0.08, 0.22, 0.28, SurfaceMaterial::HullAccent, EdgeKind::Accent);
    }
    add_window_ribbon(&mut b, -2.8, -17.6, 2.18, 2.94, 1.455, 8, SurfaceMaterial::Glazing);
    add_boarding_door(&mut b, -1.65, 0.90, 3.00, 1.02, 1.465, false);
    add_boarding_door(&mut b, -19.15, 0.90, 3.00, 1.02, 1.465, false);

    // Roof HVAC blister pods + stowed backup pantograph
    b.add_box(-8.5, 4.08, 0.0, 5.4, 0.24, 1.48, SurfaceMaterial::HullDark, EdgeKind::Structural);
    b.add_box(-18.6, 3.96, 0.0, 3.2, 0.12, 1.60, SurfaceMaterial::HullDark, EdgeKind::Structural);
    add_pantograph(&mut b, -18.6, 4.02, 0.34, 1.32, false);
    // Rear inter-car gangway seal
    add_gangway_bellows(&mut b, -23.0, 0.32, 0.90, 3.22, 1.85, 2);

    // ---- 3 BOGIES (Lead + Shared Jacobs Articulated + Rear) ----
    add_bogie(&mut b, 14.50, 0.46, 2.75, 2, true);
    add_bogie(&mut b, 0.00, 0.46, 2.85, 2, true);
    add_bogie(&mut b, -17.40, 0.46, 2.75, 2, true);

    let geo = b.build(
        "HIGH-SPEED EMU",
        "ARTICULATED 2-CAR · 320 KM/H · 46m",
        rail_len,
        ModelProvenance::Representative,
    );
    Arc::new(geo).to_wireframe_model(true)
}

/// 2. Modern Commuter / EMU / Metro Railcar (flat-angled cab, wide sliding double doors,
/// panoramic windows, twin roof HVAC pods, single-arm pantograph & third-rail collector shoes).
pub fn build_commuter_metro_wireframe() -> WireframeModel {
    let mut b = SurfaceMeshBuilder::new();
    let car_len = 23.2_f32;
    add_rail_track(&mut b, -12.6, 13.0, 1.8);

    // ---- MAIN BODY + FLAT-ANGLED CAB ----
    let stations = [
        // Steeply raked flat-front urban cab face
        RailStation::new(11.35, 0.78, 1.82, 2.75, 3.16, 1.24, 1.36, 1.26, 0.96).ring(EdgeKind::Silhouette),
        RailStation::new(10.85, 0.74, 1.72, 3.10, 3.58, 1.42, 1.50, 1.40, 1.12).ring(EdgeKind::Structural),
        RailStation::new(9.85, 0.74, 1.66, 3.24, 3.74, 1.46, 1.525, 1.44, 1.16).ring(EdgeKind::Detail),
        // Uniform urban passenger carbody
        RailStation::new(3.00, 0.74, 1.66, 3.24, 3.74, 1.46, 1.525, 1.44, 1.16),
        RailStation::new(-3.00, 0.74, 1.66, 3.24, 3.74, 1.46, 1.525, 1.44, 1.16),
        RailStation::new(-10.80, 0.74, 1.66, 3.24, 3.74, 1.46, 1.525, 1.44, 1.16).ring(EdgeKind::Structural),
        RailStation::new(-11.45, 0.74, 1.66, 3.20, 3.68, 1.40, 1.48, 1.38, 1.10).ring(EdgeKind::Silhouette),
    ];
    add_rail_loft(&mut b, &stations, SurfaceMaterial::Composite, SurfaceMaterial::Steel);

    // Panoramic flat-angled cab windshield + LED headsign destination display
    b.add_box(11.08, 2.42, 0.0, 0.56, 1.06, 2.48, SurfaceMaterial::Glazing, EdgeKind::Accent);
    // Windshield divider & twin wipers
    b.seg([11.38, 1.88, 0.0], [10.80, 2.95, 0.0], EdgeKind::Structural);
    b.seg([11.34, 1.94, 0.60], [11.08, 2.52, 0.18], EdgeKind::Detail);
    b.seg([11.34, 1.94, -0.60], [11.08, 2.52, -0.18], EdgeKind::Detail);
    // Illuminated LED route/destination header box
    b.add_box(10.82, 3.16, 0.0, 0.34, 0.28, 1.62, SurfaceMaterial::HullDark, EdgeKind::Accent);
    // Anti-climber ribbed front bumper & recessed twin LED headlights
    b.add_box(11.42, 0.90, 0.0, 0.26, 0.30, 2.66, SurfaceMaterial::HullDark, EdgeKind::Structural);
    for s in [-1.0_f32, 1.0] {
        b.add_box(11.39, 1.38, s * 1.00, 0.14, 0.24, 0.44, SurfaceMaterial::Glazing, EdgeKind::Accent);
        b.add_box(11.39, 1.12, s * 0.96, 0.14, 0.14, 0.28, SurfaceMaterial::HullAccent, EdgeKind::Accent);
        // Side metro stripe along waist
        b.seg([11.12, 1.62, s * 1.46], [-11.45, 1.62, s * 1.49], EdgeKind::Accent);
        b.seg([11.12, 1.48, s * 1.46], [-11.45, 1.48, s * 1.49], EdgeKind::Accent);
    }

    // Automatic Scharfenberg front coupler
    add_coupler(&mut b, 11.72, 0.88, 0.42);
    // Rear inter-car gangway bellows diaphragm
    add_gangway_bellows(&mut b, -11.68, 0.48, 0.82, 3.30, 2.02, 3);

    // ---- 3 WIDE DOUBLE-LEAF SLIDING DOORS + PANORAMIC SIDE WINDOWS ----
    for &dx in &[5.95_f32, 0.0, -5.95] {
        add_boarding_door(&mut b, dx, 0.72, 2.94, 1.42, 1.525, true);
    }
    // Passenger windows between door bays
    add_window_ribbon(&mut b, 9.15, 7.05, 1.88, 2.92, 1.52, 1, SurfaceMaterial::Glazing);
    add_window_ribbon(&mut b, 4.85, 1.12, 1.88, 2.92, 1.52, 2, SurfaceMaterial::Glazing);
    add_window_ribbon(&mut b, -1.12, -4.85, 1.88, 2.92, 1.52, 2, SurfaceMaterial::Glazing);
    add_window_ribbon(&mut b, -7.05, -10.30, 1.88, 2.92, 1.52, 2, SurfaceMaterial::Glazing);

    // ---- TWIN ROOF HVAC PODS, ANTENNAS & PANTOGRAPH ----
    for &hx in &[3.65_f32, -3.45] {
        b.add_box(hx, 3.92, 0.0, 4.30, 0.36, 1.98, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
        // Roof louver grille lines
        for z in [-0.72_f32, -0.36, 0.0, 0.36, 0.72] {
            b.seg([hx - 1.85, 4.11, z], [hx + 1.85, 4.11, z], EdgeKind::Detail);
        }
        // Corner vent fans
        for sx in [-1.1_f32, 1.1] {
            b.add_cylinder_frustum(hx + sx, 0.0, 4.08, 4.14, 0.42, 0.42, 10, SurfaceMaterial::Steel, EdgeKind::Detail, 5, false, true);
        }
    }
    // CBTC / GSM-R shark-fin cab antennas
    b.add_box(9.10, 3.88, 0.0, 0.56, 0.28, 0.16, SurfaceMaterial::Steel, EdgeKind::Accent);
    b.add_box(8.15, 3.84, 0.35, 0.32, 0.20, 0.12, SurfaceMaterial::Steel, EdgeKind::Detail);

    // Overhead single-arm urban pantograph (rear roof)
    b.add_box(-8.55, 3.82, 0.0, 2.65, 0.14, 1.56, SurfaceMaterial::HullDark, EdgeKind::Structural);
    add_pantograph(&mut b, -8.55, 3.90, 1.08, 1.28, true);

    // ---- UNDERFRAME EQUIPMENT BOXES ----
    b.add_box(1.90, 0.48, 0.0, 2.85, 0.54, 2.18, SurfaceMaterial::HullDark, EdgeKind::Structural);
    b.add_box(-1.85, 0.48, 0.0, 3.20, 0.54, 2.26, SurfaceMaterial::HullDark, EdgeKind::Structural);

    // ---- TWIN METRO BOGIES + THIRD-RAIL COLLECTOR SHOES ----
    for &bx in &[6.85_f32, -6.85] {
        add_bogie(&mut b, bx, 0.42, 2.20, 2, false);
        // Lateral third-rail pickup beams & contact paddles on both sides
        for s in [-1.0_f32, 1.0] {
            let z_beam = s * 1.04;
            b.add_box(bx, 0.30, z_beam, 1.38, 0.09, 0.10, SurfaceMaterial::Steel, EdgeKind::Structural);
            b.add_box(bx, 0.17, s * 1.15, 0.52, 0.07, 0.20, SurfaceMaterial::Copper, EdgeKind::Accent);
            b.seg([bx, 0.30, s * 0.78], [bx, 0.30, z_beam], EdgeKind::Accent);
        }
    }

    let geo = b.build(
        "COMMUTER / METRO EMU",
        "DUAL-POWER RAILCAR · 23×3.05m",
        car_len,
        ModelProvenance::Representative,
    );
    Arc::new(geo).to_wireframe_model(true)
}

/// 3. Classic Heavy Intercity / Freight Diesel-Electric Locomotive + Passenger Coach
/// (Co-Co twin 3-axle trucks, narrow long hood, safety cab windshield, roof exhaust & radiator fans,
/// knuckle coupler, and fluted intercity coach car).
pub fn build_locomotive_wireframe() -> WireframeModel {
    let mut b = SurfaceMeshBuilder::new();
    let total_len = 44.0_f32;
    add_rail_track(&mut b, -22.6, 23.0, 2.2);

    // ====================================================================
    // HEAVY DIESEL-ELECTRIC LOCOMOTIVE (x: +21.8 .. +1.4)
    // ====================================================================
    // Steel main underframe deck / side walkways
    b.add_box(11.60, 1.38, 0.0, 20.40, 0.30, 3.04, SurfaceMaterial::HullDark, EdgeKind::Silhouette);

    // Angled front & rear snowplow / pilot blades
    b.add_polygon_prism(
        &[
            [22.05, 0.0],
            [21.65, 1.38],
            [20.95, 1.38],
            [20.95, -1.38],
            [21.65, -1.38],
        ],
        0.22,
        1.24,
        SurfaceMaterial::HullDark,
        EdgeKind::Structural,
    );
    // Front & rear deck end handrails + ditch lights
    for &ex in &[21.68_f32, 1.52] {
        b.seg([ex, 1.53, -1.42], [ex, 2.48, -1.42], EdgeKind::Detail);
        b.seg([ex, 1.53, 1.42], [ex, 2.48, 1.42], EdgeKind::Detail);
        b.seg([ex, 2.48, -1.42], [ex, 2.48, -0.52], EdgeKind::Detail);
        b.seg([ex, 2.48, 1.42], [ex, 2.48, 0.52], EdgeKind::Detail);
    }
    for s in [-1.0_f32, 1.0] {
        b.add_box(21.74, 1.62, s * 0.78, 0.14, 0.18, 0.18, SurfaceMaterial::Glazing, EdgeKind::Accent);
        // Side walkway safety handrails along narrow long hood
        b.seg([13.70, 2.46, s * 1.46], [1.62, 2.46, s * 1.46], EdgeKind::Detail);
        for sx in (0..7).map(|i| 13.5 - i as f32 * 1.95) {
            b.seg([sx, 1.53, s * 1.46], [sx, 2.46, s * 1.46], EdgeKind::Detail);
        }
        // Frame accent stripe
        b.seg([21.65, 1.38, s * 1.53], [1.55, 1.38, s * 1.53], EdgeKind::Accent);
    }

    // Short low front nose hood
    b.add_box(19.05, 2.22, 0.0, 3.25, 1.42, 2.86, SurfaceMaterial::HullAccent, EdgeKind::Silhouette);
    // Front nose bevel chamfer & twin vertical headlight bezel
    b.add_box(20.68, 2.52, 0.0, 0.14, 0.52, 0.36, SurfaceMaterial::Glazing, EdgeKind::Accent);

    // Wide Elevated Safety Cab (x: 17.45 .. 13.80)
    let cab_stations = [
        RailStation::new(17.48, 1.52, 2.88, 3.92, 4.30, 1.48, 1.50, 1.44, 1.18).ring(EdgeKind::Silhouette),
        RailStation::new(16.95, 1.52, 2.94, 4.02, 4.38, 1.50, 1.52, 1.46, 1.20).ring(EdgeKind::Structural),
        RailStation::new(13.80, 1.52, 2.94, 4.02, 4.38, 1.50, 1.52, 1.46, 1.20).ring(EdgeKind::Silhouette),
    ];
    add_rail_loft(&mut b, &cab_stations, SurfaceMaterial::HullAccent, SurfaceMaterial::HullDark);
    // Dual-pane armored cab windshield + illuminated brow number boards
    for s in [-1.0_f32, 1.0] {
        b.add_box(17.30, 3.38, s * 0.62, 0.42, 0.68, 1.02, SurfaceMaterial::Glazing, EdgeKind::Accent);
        // Side sliding cab window
        b.add_box(15.35, 3.34, s * 1.49, 1.82, 0.72, 0.08, SurfaceMaterial::Glazing, EdgeKind::Accent);
        // Number board lights
        b.add_box(17.24, 3.96, s * 0.76, 0.24, 0.22, 0.58, SurfaceMaterial::WhiteDome, EdgeKind::Accent);
    }
    // Roof air horn cluster & amber beacon
    b.add_box(15.60, 4.48, 0.0, 0.78, 0.20, 0.44, SurfaceMaterial::Steel, EdgeKind::Structural);
    b.add_cylinder_frustum(16.65, 0.0, 4.38, 4.56, 0.14, 0.10, 8, SurfaceMaterial::Copper, EdgeKind::Accent, 4, false, true);

    // Long Narrow Diesel Hood Unit (x: 13.80 .. 2.35)
    b.add_box(8.08, 2.86, 0.0, 11.45, 2.66, 2.12, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
    // Hood top crown cap
    b.add_box(8.08, 4.24, 0.0, 11.35, 0.18, 1.96, SurfaceMaterial::HullAccent, EdgeKind::Structural);
    // Dynamic brake blister + side louver vents
    b.add_box(11.45, 3.68, 0.0, 3.25, 1.10, 2.52, SurfaceMaterial::HullDark, EdgeKind::Structural);
    for s in [-1.0_f32, 1.0] {
        // Louvered engine bay access doors along long hood
        for i in 0..5 {
            let x = 12.6 - i as f32 * 2.1;
            b.seg([x, 1.62, s * 1.08], [x, 4.02, s * 1.08], EdgeKind::Detail);
        }
        // Rear radiator intake grille slats
        for y in [3.15_f32, 3.40, 3.65, 3.90] {
            b.seg([6.85, y, s * 1.09], [2.75, y, s * 1.09], EdgeKind::Detail);
        }
    }
    // Twin roof exhaust stacks (turbo muffler + pipe)
    b.add_box(9.15, 4.44, 0.0, 1.42, 0.30, 0.72, SurfaceMaterial::Steel, EdgeKind::Structural);
    for &ex in &[9.48_f32, 8.80] {
        b.add_cylinder_frustum(ex, 0.0, 4.56, 4.78, 0.18, 0.15, 8, SurfaceMaterial::Steel, EdgeKind::Accent, 4, false, true);
    }
    // Flared Rear Radiator Section + 3 Circular Roof Cooling Fan Grids
    b.add_box(4.85, 3.84, 0.0, 4.95, 0.92, 2.74, SurfaceMaterial::HullDark, EdgeKind::Silhouette);
    for &fx in &[6.35_f32, 4.85, 3.35] {
        b.add_cylinder_frustum(fx, 0.0, 4.28, 4.42, 0.62, 0.60, 12, SurfaceMaterial::Steel, EdgeKind::Accent, 6, false, true);
        // Fan blade cross ribs
        b.seg([fx - 0.56, 4.43, 0.0], [fx + 0.56, 4.43, 0.0], EdgeKind::Detail);
        b.seg([fx, 4.43, -0.56], [fx, 4.43, 0.56], EdgeKind::Detail);
    }

    // Slung central heavy diesel fuel tank & twin air reservoirs
    b.add_box(10.80, 0.76, 0.0, 5.40, 0.94, 2.66, SurfaceMaterial::HullDark, EdgeKind::Structural);
    for s in [-1.0_f32, 1.0] {
        b.add_x_tube(
            &[
                (12.80, 1.08, 0.22, 0.22),
                (9.20, 1.08, 0.22, 0.22),
            ],
            s * 1.38,
            8,
            SurfaceMaterial::Steel,
            EdgeKind::Detail,
        );
    }

    // Heavy Co-Co Twin 3-Axle Locomotive Trucks (6 wheelsets total!) + bolster pedestals
    for &tx in &[16.05_f32, 5.45] {
        add_bogie(&mut b, tx, 0.52, 3.80, 3, false);
        b.add_box(tx, 1.09, 0.0, 1.10, 0.34, 1.56, SurfaceMaterial::HullDark, EdgeKind::Structural);
    }

    // Front heavy knuckle coupler
    add_coupler(&mut b, 22.10, 0.92, 0.48);

    // ---- INTER-CAR COUPLER & AIR HOSES (loco <-> coach) ----
    add_coupler(&mut b, 0.85, 0.94, 0.78);
    b.seg([1.45, 0.68, 0.36], [0.25, 0.68, 0.36], EdgeKind::Detail);
    b.seg([1.45, 0.68, -0.36], [0.25, 0.68, -0.36], EdgeKind::Detail);

    // ====================================================================
    // INTERCITY FLUTED PASSENGER COACH (x: +0.15 .. -21.85)
    // ====================================================================
    let coach_stations = [
        RailStation::new(0.15, 0.88, 1.72, 3.40, 4.02, 1.44, 1.52, 1.42, 1.06).ring(EdgeKind::Silhouette),
        RailStation::new(-1.80, 0.86, 1.72, 3.44, 4.06, 1.48, 1.53, 1.44, 1.08).ring(EdgeKind::Detail),
        RailStation::new(-10.85, 0.86, 1.72, 3.44, 4.06, 1.48, 1.53, 1.44, 1.08).ring(EdgeKind::Detail),
        RailStation::new(-19.90, 0.86, 1.72, 3.44, 4.06, 1.48, 1.53, 1.44, 1.08).ring(EdgeKind::Detail),
        RailStation::new(-21.85, 0.88, 1.72, 3.40, 4.02, 1.44, 1.52, 1.42, 1.06).ring(EdgeKind::Silhouette),
    ];
    add_rail_loft(&mut b, &coach_stations, SurfaceMaterial::Composite, SurfaceMaterial::Steel);

    // Classic stainless-steel lower fluting & accent livery stripe
    for s in [-1.0_f32, 1.0] {
        b.seg([0.15, 1.70, s * 1.54], [-21.85, 1.70, s * 1.54], EdgeKind::Accent);
        for y in [1.14_f32, 1.32, 1.50] {
            b.seg([0.10, y, s * 1.515], [-21.80, y, s * 1.515], EdgeKind::Detail);
        }
        // Rear red tail markers
        b.add_box(-21.88, 1.68, s * 1.05, 0.08, 0.22, 0.24, SurfaceMaterial::HullAccent, EdgeKind::Accent);
    }
    // Framed row of 9 coach windows + end vestibule doors
    add_window_ribbon(&mut b, -2.55, -19.15, 2.02, 2.94, 1.52, 9, SurfaceMaterial::Glazing);
    add_boarding_door(&mut b, -1.10, 0.94, 3.06, 0.96, 1.53, false);
    add_boarding_door(&mut b, -20.60, 0.94, 3.06, 0.96, 1.53, false);

    // Vestibule end diaphragms & underbody HVAC/battery boxes
    add_gangway_bellows(&mut b, 0.36, 0.24, 0.96, 3.55, 1.88, 2);
    add_gangway_bellows(&mut b, -22.05, 0.24, 0.96, 3.55, 1.88, 2);
    b.add_box(-10.85, 0.56, 0.0, 7.60, 0.58, 2.28, SurfaceMaterial::HullDark, EdgeKind::Structural);

    // Twin standard 2-axle passenger bogies
    add_bogie(&mut b, -4.15, 0.44, 2.55, 2, false);
    add_bogie(&mut b, -17.55, 0.44, 2.55, 2, false);

    let geo = b.build(
        "DIESEL-ELECTRIC CONSIST",
        "CO-CO LOCO + COACH · 44m",
        total_len,
        ModelProvenance::Representative,
    );
    Arc::new(geo).to_wireframe_model(true)
}

// ============================================================================
// SHARED PROCEDURAL RAIL CAD HELPERS
// ============================================================================

/// Cross-section station for a watertight symmetric 8-point railcar loft ordered front (`+X`) to rear (`-X`).
#[derive(Clone, Copy)]
struct RailStation {
    x: f32,
    y_floor: f32,
    y_waist: f32,
    y_shoulder: f32,
    y_roof: f32,
    hw_floor: f32,
    hw_waist: f32,
    hw_shoulder: f32,
    hw_roof: f32,
    ring_kind: Option<EdgeKind>,
}

impl RailStation {
    #[allow(clippy::too_many_arguments)]
    fn new(
        x: f32,
        y_floor: f32,
        y_waist: f32,
        y_shoulder: f32,
        y_roof: f32,
        hw_floor: f32,
        hw_waist: f32,
        hw_shoulder: f32,
        hw_roof: f32,
    ) -> Self {
        Self {
            x,
            y_floor,
            y_waist,
            y_shoulder,
            y_roof,
            hw_floor,
            hw_waist,
            hw_shoulder,
            hw_roof,
            ring_kind: None,
        }
    }

    fn ring(mut self, kind: EdgeKind) -> Self {
        self.ring_kind = Some(kind);
        self
    }

    fn pts(self) -> [[f32; 3]; 8] {
        // Ordered around YZ plane: bottom-starboard -> waist -> shoulder -> roof-starboard
        // -> roof-port -> shoulder-port -> waist-port -> bottom-port.
        [
            [self.x, self.y_floor, self.hw_floor],
            [self.x, self.y_waist, self.hw_waist],
            [self.x, self.y_shoulder, self.hw_shoulder],
            [self.x, self.y_roof, self.hw_roof],
            [self.x, self.y_roof, -self.hw_roof],
            [self.x, self.y_shoulder, -self.hw_shoulder],
            [self.x, self.y_waist, -self.hw_waist],
            [self.x, self.y_floor, -self.hw_floor],
        ]
    }
}

/// Lofts a closed watertight railcar shell along `X` with verified outward CCW normals and face-linked edges.
fn add_rail_loft(
    b: &mut SurfaceMeshBuilder,
    stations: &[RailStation],
    body_mat: SurfaceMaterial,
    roof_mat: SurfaceMaterial,
) {
    if stations.len() < 2 {
        return;
    }
    let n = 8usize;
    let rings: Vec<[u32; 8]> = stations
        .iter()
        .map(|s| {
            let p = s.pts();
            let mut ids = [0u32; 8];
            for k in 0..n {
                ids[k] = b.v(p[k][0], p[k][1], p[k][2]);
            }
            ids
        })
        .collect();

    let mut side_faces: Vec<[Option<u32>; 8]> = Vec::with_capacity(stations.len() - 1);
    for i in 0..stations.len() - 1 {
        let mut sf = [None; 8];
        for k in 0..n {
            let kn = (k + 1) % n;
            let mat = match k {
                3 => roof_mat,                  // roof crown
                7 => SurfaceMaterial::HullDark, // underfloor belly
                _ => body_mat,
            };
            // Winding verified for x[i] > x[i+1]: quad(a, d, c, b) points outward.
            sf[k] = b.quad(rings[i][k], rings[i][kn], rings[i + 1][kn], rings[i + 1][k], mat);
        }
        side_faces.push(sf);

        // Longitudinal silhouette/crease edges
        for k in 0..n {
            let prev_k = (k + n - 1) % n;
            let ek = match k {
                0 | 2 | 3 | 4 | 5 | 7 => EdgeKind::Silhouette,
                _ => EdgeKind::Structural,
            };
            b.edge(rings[i][k], rings[i + 1][k], ek, sf[prev_k], sf[k]);
        }
    }

    // End caps (front +X and rear -X)
    let first = &stations[0];
    let fc = b.v(first.x, (first.y_floor + first.y_roof) * 0.5, 0.0);
    let mut front_faces = [None; 8];
    for k in 0..n {
        let kn = (k + 1) % n;
        front_faces[k] = b.tri(fc, rings[0][kn], rings[0][k], body_mat);
    }

    let last_i = stations.len() - 1;
    let last = &stations[last_i];
    let rc = b.v(last.x, (last.y_floor + last.y_roof) * 0.5, 0.0);
    let mut rear_faces = [None; 8];
    for k in 0..n {
        let kn = (k + 1) % n;
        rear_faces[k] = b.tri(rc, rings[last_i][k], rings[last_i][kn], body_mat);
    }

    // Cross-section structural ring edges
    for (i, st) in stations.iter().enumerate() {
        let ek = if i == 0 || i == last_i {
            Some(EdgeKind::Silhouette)
        } else {
            st.ring_kind
        };
        if let Some(kind) = ek {
            for k in 0..n {
                let kn = (k + 1) % n;
                let fa = if i < last_i { side_faces[i][k] } else { rear_faces[k] };
                let fb = if i > 0 { side_faces[i - 1][k] } else { front_faces[k] };
                b.edge(rings[i][k], rings[i][kn], kind, fa, fb);
            }
        }
    }
}

/// Adds sleek standard-gauge rails (`z = ±0.718 m`) with subtle cross-sleeper ticks.
fn add_rail_track(b: &mut SurfaceMeshBuilder, x_min: f32, x_max: f32, sleeper_step: f32) {
    for s in [-1.0_f32, 1.0] {
        let z = s * HALF_GAUGE;
        b.seg([x_min, 0.0, z], [x_max, 0.0, z], EdgeKind::Structural);
        b.seg([x_min, -0.10, z], [x_max, -0.10, z], EdgeKind::Detail);
    }
    let mut x = x_min + sleeper_step * 0.5;
    while x < x_max {
        b.seg([x, -0.10, -1.16], [x, -0.10, 1.16], EdgeKind::Detail);
        x += sleeper_step;
    }
}

/// Adds a single transverse wheelset (steel axle + twin flanged wheels) resting squarely on `y = 0.0`.
fn add_wheelset(b: &mut SurfaceMeshBuilder, cx: f32, radius: f32) {
    // Central transverse axle
    b.add_z_tube(
        &[
            (-HALF_GAUGE - 0.14, radius, 0.085, 0.085),
            (HALF_GAUGE + 0.14, radius, 0.085, 0.085),
        ],
        cx,
        8,
        SurfaceMaterial::Steel,
        EdgeKind::Structural,
    );
    // Left & right steel wheels with flange cue
    for s in [-1.0_f32, 1.0] {
        let z_in = s * (HALF_GAUGE - 0.075);
        let z_out = s * (HALF_GAUGE + 0.075);
        let (za, zb) = if s > 0.0 { (z_in, z_out) } else { (z_out, z_in) };
        b.add_z_tube(
            &[(za, radius, radius, radius), (zb, radius, radius, radius)],
            cx,
            12,
            SurfaceMaterial::Steel,
            EdgeKind::Silhouette,
        );
        // Wheel rim accent circle on outside face
        let pts: Vec<[f32; 3]> = (0..12)
            .map(|i| {
                let a = (i as f32 / 12.0) * TAU;
                [
                    cx + radius * 0.72 * a.cos(),
                    radius + radius * 0.72 * a.sin(),
                    s * (HALF_GAUGE + 0.082),
                ]
            })
            .collect();
        b.loop_pts(&pts, EdgeKind::Detail);
    }
}

/// Adds a multi-axle rail bogie truck (`axles`: 2 for passenger/EMU, 3 for Co-Co locomotive).
fn add_bogie(
    b: &mut SurfaceMeshBuilder,
    cx: f32,
    wheel_r: f32,
    wheelbase: f32,
    axles: usize,
    with_yaw_dampers: bool,
) {
    let frame_y = wheel_r + 0.18;
    let frame_len = wheelbase + wheel_r * 2.15;

    for i in 0..axles {
        let t = if axles <= 1 {
            0.0
        } else {
            i as f32 / (axles - 1) as f32 - 0.5
        };
        let ax = cx + t * wheelbase;
        add_wheelset(b, ax, wheel_r);
        // Axleboxes
        for s in [-1.0_f32, 1.0] {
            b.add_box(ax, wheel_r, s * (HALF_GAUGE + 0.24), 0.26, 0.24, 0.20, SurfaceMaterial::HullDark, EdgeKind::Detail);
        }
    }

    // Left & right longitudinal side frames
    for s in [-1.0_f32, 1.0] {
        b.add_box(cx, frame_y, s * (HALF_GAUGE + 0.24), frame_len, 0.24, 0.20, SurfaceMaterial::HullDark, EdgeKind::Structural);
        // Secondary coil / air spring pods
        b.add_cylinder_frustum(cx, s * (HALF_GAUGE + 0.24), frame_y + 0.10, frame_y + 0.34, 0.20, 0.20, 8, SurfaceMaterial::Steel, EdgeKind::Accent, 4, false, true);
        if with_yaw_dampers {
            b.seg(
                [cx - 0.24, frame_y + 0.02, s * (HALF_GAUGE + 0.36)],
                [cx - 1.08, frame_y + 0.14, s * (HALF_GAUGE + 0.36)],
                EdgeKind::Accent,
            );
            b.seg(
                [cx + 0.24, frame_y + 0.02, s * (HALF_GAUGE + 0.36)],
                [cx + 1.08, frame_y + 0.14, s * (HALF_GAUGE + 0.36)],
                EdgeKind::Accent,
            );
        }
    }
    // Central transverse bolster beam
    b.add_box(cx, frame_y + 0.08, 0.0, 0.62, 0.26, (HALF_GAUGE + 0.28) * 2.0, SurfaceMaterial::HullDark, EdgeKind::Structural);
}

/// Adds a single-arm Z-type overhead rail pantograph (either raised or stowed).
fn add_pantograph(
    b: &mut SurfaceMeshBuilder,
    cx: f32,
    base_y: f32,
    height: f32,
    pan_width: f32,
    raised: bool,
) {
    // Base frame + 3 ceramic insulators
    for &(ix, iz) in &[(-0.78_f32, -0.45_f32), (-0.78, 0.45), (0.65, 0.0)] {
        b.add_cylinder_frustum(cx + ix, iz, base_y, base_y + 0.18, 0.08, 0.06, 8, SurfaceMaterial::WhiteDome, EdgeKind::Detail, 4, false, true);
    }
    let y0 = base_y + 0.18;
    let knee_x = cx - (if raised { 0.92 } else { 0.96 });
    let knee_y = y0 + height * 0.52;
    let head_x = cx + (if raised { 0.14 } else { 0.68 });
    let head_y = y0 + height;
    let hw = pan_width * 0.5;

    // Lower arm + control rod
    b.seg([cx + 0.58, y0, -0.22], [knee_x, knee_y, -0.22], EdgeKind::Accent);
    b.seg([cx + 0.58, y0, 0.22], [knee_x, knee_y, 0.22], EdgeKind::Accent);
    b.seg([knee_x, knee_y, -0.22], [knee_x, knee_y, 0.22], EdgeKind::Structural);
    b.seg([cx + 0.58, y0, -0.22], [cx + 0.58, y0, 0.22], EdgeKind::Structural);

    // Upper twin V-arms to collector head
    b.seg([knee_x, knee_y, -0.22], [head_x, head_y, -0.34], EdgeKind::Accent);
    b.seg([knee_x, knee_y, 0.22], [head_x, head_y, 0.34], EdgeKind::Accent);
    // Diagonal bracing rod
    b.seg([cx + 0.22, y0, 0.0], [knee_x, knee_y, 0.0], EdgeKind::Detail);

    // Twin parallel carbon collector strips + curved end horns
    for dx in [-0.14_f32, 0.14] {
        b.seg([head_x + dx, head_y, -hw * 0.80], [head_x + dx, head_y, hw * 0.80], EdgeKind::Accent);
        b.seg([head_x + dx, head_y, hw * 0.80], [head_x + dx, head_y - 0.12, hw], EdgeKind::Accent);
        b.seg([head_x + dx, head_y, -hw * 0.80], [head_x + dx, head_y - 0.12, -hw], EdgeKind::Accent);
    }
}

/// Adds ribbed pleated inter-car gangway bellows centered at `cx`.
fn add_gangway_bellows(
    b: &mut SurfaceMeshBuilder,
    cx: f32,
    length: f32,
    y_bot: f32,
    y_top: f32,
    width: f32,
    ribs: usize,
) {
    let cy = (y_bot + y_top) * 0.5;
    let ly = y_top - y_bot;
    b.add_box(cx, cy, 0.0, length, ly, width, SurfaceMaterial::HullDark, EdgeKind::Structural);
    let hz = width * 0.5 + 0.015;
    for r in 1..ribs {
        let rx = cx - length * 0.5 + length * (r as f32 / ribs as f32);
        b.loop_pts(
            &[
                [rx, y_bot, hz],
                [rx, y_top, hz],
                [rx, y_top, -hz],
                [rx, y_bot, -hz],
            ],
            EdgeKind::Detail,
        );
    }
}

/// Adds a flush side passenger window ribbon with vertical mullions on both sides of the carbody.
#[allow(clippy::too_many_arguments)]
fn add_window_ribbon(
    b: &mut SurfaceMeshBuilder,
    x_front: f32,
    x_rear: f32,
    y_bot: f32,
    y_top: f32,
    half_z: f32,
    bays: usize,
    mat: SurfaceMaterial,
) {
    let cx = (x_front + x_rear) * 0.5;
    let lx = (x_front - x_rear).abs();
    let cy = (y_bot + y_top) * 0.5;
    let ly = y_top - y_bot;
    for s in [-1.0_f32, 1.0] {
        let z = s * (half_z + 0.015);
        b.add_box(cx, cy, z, lx, ly, 0.04, mat, EdgeKind::Structural);
        for i in 1..bays {
            let x = x_front - lx * (i as f32 / bays as f32);
            b.seg([x, y_bot, z + s * 0.025], [x, y_top, z + s * 0.025], EdgeKind::Detail);
        }
    }
}

/// Adds a side boarding door outline (with optional double-leaf center split & door glazing).
fn add_boarding_door(
    b: &mut SurfaceMeshBuilder,
    cx: f32,
    y_bot: f32,
    y_top: f32,
    width: f32,
    half_z: f32,
    double_leaf: bool,
) {
    let hw = width * 0.5;
    for s in [-1.0_f32, 1.0] {
        let z = s * (half_z + 0.025);
        b.loop_pts(
            &[
                [cx - hw, y_bot, z],
                [cx + hw, y_bot, z],
                [cx + hw, y_top, z],
                [cx - hw, y_top, z],
            ],
            EdgeKind::Structural,
        );
        // Illuminated threshold accent line
        b.seg([cx - hw, y_bot + 0.04, z], [cx + hw, y_bot + 0.04, z], EdgeKind::Accent);
        if double_leaf {
            b.seg([cx, y_bot, z], [cx, y_top, z], EdgeKind::Detail);
            for dx in [-hw * 0.48, hw * 0.48] {
                b.add_box(cx + dx, (y_bot + y_top) * 0.5 + 0.34, z, hw * 0.58, 0.86, 0.03, SurfaceMaterial::Glazing, EdgeKind::Detail);
            }
        } else {
            b.add_box(cx, (y_bot + y_top) * 0.5 + 0.38, z, width * 0.52, 0.78, 0.03, SurfaceMaterial::Glazing, EdgeKind::Detail);
        }
    }
}

/// Adds a heavy automatic/knuckle coupler shaft & head.
fn add_coupler(b: &mut SurfaceMeshBuilder, cx: f32, cy: f32, length: f32) {
    b.add_box(cx, cy, 0.0, length, 0.22, 0.24, SurfaceMaterial::Steel, EdgeKind::Structural);
    b.add_box(cx + length * 0.42, cy, 0.0, 0.26, 0.34, 0.42, SurfaceMaterial::HullDark, EdgeKind::Accent);
}

/// Adds a swept wrap-around aerodynamic windshield glazing surface across a tapered nose.
fn add_sloped_windshield_band(
    b: &mut SurfaceMeshBuilder,
    bot_side: [f32; 3],
    top_side: [f32; 3],
    bot_ctr: [f32; 3],
    top_ctr: [f32; 3],
    mat: SurfaceMaterial,
) {
    let bl = b.v(bot_side[0], bot_side[1], -bot_side[2]);
    let br = b.v(bot_side[0], bot_side[1], bot_side[2]);
    let bc = b.v(bot_ctr[0], bot_ctr[1], bot_ctr[2]);
    let tl = b.v(top_side[0], top_side[1], -top_side[2]);
    let tr = b.v(top_side[0], top_side[1], top_side[2]);
    let tc = b.v(top_ctr[0], top_ctr[1], top_ctr[2]);

    let f_r = b.quad(bc, tc, tr, br, mat);
    let f_l = b.quad(bl, tl, tc, bc, mat);
    b.edge(bl, bc, EdgeKind::Accent, f_l, None);
    b.edge(bc, br, EdgeKind::Accent, f_r, None);
    b.edge(tl, tc, EdgeKind::Accent, f_l, None);
    b.edge(tc, tr, EdgeKind::Accent, f_r, None);
    b.edge(bl, tl, EdgeKind::Accent, f_l, None);
    b.edge(br, tr, EdgeKind::Accent, f_r, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_valid_model(m: &WireframeModel, name: &str) {
        assert!(!m.verts.is_empty(), "{name}: verts must be non-empty");
        assert!(!m.edges.is_empty(), "{name}: edges must be non-empty");
        assert!(m.scale_meters > 1.0 && m.scale_meters.is_finite(), "{name}: scale_meters invalid");
        assert!(!m.designation.is_empty(), "{name}: designation empty");
        for (i, v) in m.verts.iter().enumerate() {
            assert!(
                v[0].is_finite() && v[1].is_finite() && v[2].is_finite(),
                "{name}: non-finite vertex at {i}: {v:?}"
            );
        }
        for (i, e) in m.edges.iter().enumerate() {
            assert!(e.a < m.verts.len() && e.b < m.verts.len(), "{name}: edge {i} index out of bounds");
            if let Some(n) = e.normal {
                assert!(
                    n[0].is_finite() && n[1].is_finite() && n[2].is_finite(),
                    "{name}: edge {i} non-finite normal: {n:?}"
                );
            }
        }
        let geo = m.surface_geo.as_ref().expect("surface_geo must be populated");
        assert!(!geo.triangles.is_empty(), "{name}: surface triangles must be non-empty");
        assert_eq!(geo.triangles.len(), geo.normals.len());
        assert_eq!(geo.triangles.len(), geo.tri_materials.len());
        for (i, n) in geo.normals.iter().enumerate() {
            assert!(
                n[0].is_finite() && n[1].is_finite() && n[2].is_finite(),
                "{name}: triangle {i} non-finite normal"
            );
        }
    }

    #[test]
    fn train_wireframes_are_valid_and_distinct() {
        let hsr = build_high_speed_train_wireframe();
        let metro = build_commuter_metro_wireframe();
        let loco = build_locomotive_wireframe();

        assert_valid_model(&hsr, "high_speed");
        assert_valid_model(&metro, "commuter_metro");
        assert_valid_model(&loco, "locomotive");

        // Verify distinct designations & category dispatch
        assert_eq!(build_train_wireframe(0).designation, hsr.designation);
        assert_eq!(build_train_wireframe(3).designation, metro.designation);
        assert_eq!(build_train_wireframe(4).designation, metro.designation);
        assert_eq!(build_train_wireframe(1).designation, loco.designation);
        assert_eq!(build_train_wireframe(2).designation, loco.designation);
        assert_eq!(build_train_wireframe(5).designation, loco.designation);
        assert_ne!(hsr.designation, metro.designation);
        assert_ne!(hsr.designation, loco.designation);
        assert_ne!(metro.designation, loco.designation);
    }
}
