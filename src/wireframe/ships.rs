//! High-Fidelity 3D Dimensioned Naval & Commercial Vessel Wireframe Library (12 Real-World Ships).
//! Features lofted multi-station hulls with bulbous bows, flared sheer lines, TEU stacks, Moss cryo spheres,
//! deck jib cranes, mega-cruise balcony decks, Ro-Ro ramps, Aegis SPY phased-array masts, aircraft carrier
//! angled flight decks, and nuclear attack submarines.

use std::f32::consts::TAU;

use super::mesh::MeshBuilder;
use super::{EdgeKind, WireframeKind};

pub(crate) fn build_ship_model(
    kind: WireframeKind,
    b: &mut MeshBuilder,
) -> Option<(&'static str, &'static str, bool, f32)> {
    match kind {
        WireframeKind::ShipContainer => {
            // ULCV 400m × 61m (24,000 TEU): lofted flared hull + bulbous bow + 6 stepped TEU stacks + twin-island bridge & funnel
            b.add_ship_hull_loft(
                &[
                    (0.50, 0.032, -0.052, 0.004, 0.002),
                    (0.42, 0.018, -0.062, 0.058, 0.038),
                    (0.30, 0.006, -0.064, 0.084, 0.072),
                    (0.00, 0.004, -0.064, 0.086, 0.078),
                    (-0.32, 0.006, -0.064, 0.084, 0.074),
                    (-0.46, 0.012, -0.056, 0.068, 0.048),
                    (-0.50, 0.014, -0.044, 0.056, 0.034),
                ],
                true,
            );
            // Stepped TEU container bays with individual container tier lines!
            for &(bx, bl, bh) in &[
                (0.32_f32, 0.095_f32, 0.064_f32),
                (0.20, 0.105, 0.088),
                (0.07, 0.105, 0.098),
                (-0.06, 0.105, 0.098),
                (-0.27, 0.105, 0.088),
                (-0.40, 0.095, 0.074),
            ] {
                b.add_curtain_wall_box(bx, 0.005 + bh * 0.5, 0.0, bl, bh, 0.152, 3, 2, 4, EdgeKind::Structural);
            }
            // Forward breakwater wave shield
            b.seg([0.41, 0.018, -0.056], [0.38, 0.056, -0.052], EdgeKind::Accent);
            b.seg([0.41, 0.018, 0.056], [0.38, 0.056, 0.052], EdgeKind::Accent);
            b.seg([0.38, 0.056, -0.052], [0.38, 0.056, 0.052], EdgeKind::Accent);
            // Towering navigation bridge island + overhanging bridge wings + radar mast + aft funnel!
            b.add_curtain_wall_box(-0.17, 0.095, 0.0, 0.056, 0.18, 0.135, 5, 1, 3, EdgeKind::Silhouette);
            b.add_box(-0.17, 0.175, 0.0, 0.030, 0.024, 0.215, EdgeKind::Accent);
            b.seg([-0.17, 0.187, 0.0], [-0.17, 0.255, 0.0], EdgeKind::Accent);
            b.seg([-0.17, 0.235, -0.036], [-0.17, 0.235, 0.036], EdgeKind::Accent);
            b.add_box(-0.34, 0.135, 0.0, 0.048, 0.11, 0.045, EdgeKind::Structural);
            Some(("ULCV CONTAINER", "24,000 TEU CLASS · 400×61m", true, 400.0))
        }

        WireframeKind::ShipOilTanker => {
            // VLCC 335m × 60m: wide full-form hull + bulbous bow + centerline pipeway + midships cargo manifold + hose cranes + aft tiered bridge
            b.add_ship_hull_loft(
                &[
                    (0.50, 0.026, -0.056, 0.006, 0.003),
                    (0.42, 0.014, -0.064, 0.072, 0.058),
                    (0.28, 0.006, -0.066, 0.098, 0.090),
                    (0.00, 0.005, -0.066, 0.100, 0.094),
                    (-0.32, 0.006, -0.066, 0.098, 0.090),
                    (-0.46, 0.012, -0.058, 0.074, 0.054),
                    (-0.50, 0.014, -0.044, 0.060, 0.036),
                ],
                true,
            );
            // Main deck cargo pipe trunk + transverse tank bulkheads
            for z in [-0.018_f32, 0.0, 0.018] {
                b.seg([0.36, 0.016, z], [-0.34, 0.016, z], EdgeKind::Accent);
            }
            for &x in &[0.26_f32, 0.14, 0.02, -0.10, -0.22] {
                b.seg([x, 0.007, -0.092], [x, 0.007, 0.092], EdgeKind::Detail);
            }
            // Midships manifold gantry + twin hose-handling cranes
            b.add_box(0.02, 0.028, 0.0, 0.075, 0.042, 0.175, EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                b.seg([0.04, 0.008, s * 0.062], [0.04, 0.095, s * 0.062], EdgeKind::Structural);
                b.seg([0.04, 0.095, s * 0.062], [0.12, 0.070, s * 0.088], EdgeKind::Accent);
            }
            // Aft tiered white accommodation block + wide bridge wings + funnel
            b.add_curtain_wall_box(-0.39, 0.080, 0.0, 0.115, 0.150, 0.148, 5, 2, 3, EdgeKind::Silhouette);
            b.add_box(-0.36, 0.148, 0.0, 0.036, 0.024, 0.215, EdgeKind::Accent);
            b.add_box(-0.45, 0.135, 0.0, 0.042, 0.095, 0.042, EdgeKind::Structural);
            b.seg([-0.36, 0.160, 0.0], [-0.36, 0.225, 0.0], EdgeKind::Accent);
            Some(("VLCC OIL TANKER", "300K DWT CRUDE · 335×60m", true, 335.0))
        }

        WireframeKind::ShipLngMoss => {
            // Moss-type LNG Carrier 290m × 48m: lofted hull + 4 high-res spherical aluminum cryo tanks + pipe catwalk bridge + aft superstructure
            b.add_ship_hull_loft(
                &[
                    (0.49, 0.028, -0.050, 0.005, 0.002),
                    (0.39, 0.012, -0.058, 0.066, 0.052),
                    (0.24, 0.004, -0.060, 0.088, 0.078),
                    (-0.28, 0.004, -0.060, 0.088, 0.078),
                    (-0.44, 0.010, -0.052, 0.068, 0.048),
                    (-0.49, 0.012, -0.040, 0.054, 0.032),
                ],
                true,
            );
            // 4 iconic 40m-diameter Moss cryo spheres with equatorial support skirts!
            for &x in &[0.27_f32, 0.10, -0.07, -0.24] {
                b.add_sphere(x, 0.042, 0.0, 0.072, 12, EdgeKind::Accent);
                b.add_vertical_frustum(x, 0.0, 0.004, 0.026, 0.068, 0.070, 12, EdgeKind::Structural, 2);
            }
            // Overhead cryogenic pipe catwalk linking all 4 dome tops
            b.add_box(0.015, 0.122, 0.0, 0.62, 0.016, 0.028, EdgeKind::Silhouette);
            b.add_curtain_wall_box(-0.39, 0.085, 0.0, 0.115, 0.155, 0.145, 5, 2, 3, EdgeKind::Silhouette);
            b.add_box(-0.36, 0.155, 0.0, 0.032, 0.024, 0.195, EdgeKind::Accent);
            Some(("MOSS LNG CARRIER", "4× SPHERICAL CRYO TANKS · 290m", true, 290.0))
        }

        WireframeKind::ShipBulkCarrier => {
            // Capesize / Handymax Geared Bulk Carrier (225m × 32m): 5 raised hatch coamings + 4 towering centerline jib cranes!
            b.add_ship_hull_loft(
                &[
                    (0.49, 0.028, -0.052, 0.005, 0.002),
                    (0.40, 0.012, -0.060, 0.062, 0.048),
                    (0.26, 0.004, -0.062, 0.082, 0.074),
                    (-0.30, 0.004, -0.062, 0.082, 0.074),
                    (-0.45, 0.010, -0.054, 0.064, 0.044),
                    (-0.49, 0.012, -0.042, 0.050, 0.030),
                ],
                true,
            );
            // 5 raised corrugated steel cargo hold hatch covers
            for i in 0..5 {
                let x = 0.28 - i as f32 * 0.135;
                b.add_box(x, 0.020, 0.0, 0.100, 0.028, 0.122, EdgeKind::Structural);
            }
            // 4 iconic tall deck cargo crane pedestals + angled lattice booms!
            for i in 0..4 {
                let x = 0.212 - i as f32 * 0.135;
                b.add_vertical_frustum(x, 0.0, 0.005, 0.105, 0.014, 0.011, 8, EdgeKind::Silhouette, 2);
                b.add_box(x, 0.112, 0.0, 0.026, 0.022, 0.022, EdgeKind::Accent);
                // Angled jib boom + wire topping lift
                b.seg([x, 0.112, 0.0], [x + 0.095, 0.185, 0.018], EdgeKind::Accent);
                b.seg([x, 0.145, 0.0], [x + 0.095, 0.185, 0.018], EdgeKind::Detail);
            }
            b.add_curtain_wall_box(-0.40, 0.082, 0.0, 0.105, 0.148, 0.135, 5, 2, 3, EdgeKind::Silhouette);
            b.add_box(-0.37, 0.148, 0.0, 0.032, 0.022, 0.185, EdgeKind::Accent);
            Some(("BULK CARRIER", "GEARED 5-HOLD + 4× CRANES · 225m", true, 225.0))
        }

        WireframeKind::ShipCruiseLiner => {
            // Mega Cruise Liner (340m × 45m): sleek bow + 14 tiered balcony decks + forward panoramic bridge + twin funnels + lifeboats!
            b.add_ship_hull_loft(
                &[
                    (0.50, 0.034, -0.042, 0.004, 0.002),
                    (0.40, 0.024, -0.048, 0.056, 0.040),
                    (0.24, 0.018, -0.050, 0.078, 0.068),
                    (-0.34, 0.018, -0.050, 0.078, 0.068),
                    (-0.48, 0.020, -0.042, 0.062, 0.044),
                ],
                true,
            );
            // Multi-tier cabin superstructure with crisp balcony deck lines!
            b.add_curtain_wall_box(-0.04, 0.088, 0.0, 0.78, 0.135, 0.142, 6, 10, 2, EdgeKind::Silhouette);
            // Forward sloped panoramic navigation bridge + wings
            b.add_box(0.32, 0.125, 0.0, 0.075, 0.042, 0.185, EdgeKind::Accent);
            // Upper lido pool deck + glass solarium dome + twin sculpted funnels!
            b.add_box(-0.06, 0.172, 0.0, 0.56, 0.034, 0.115, EdgeKind::Structural);
            b.add_dome(0.14, 0.188, 0.0, 0.048, 0.030, 10, 2);
            b.add_vertical_frustum(-0.14, 0.0, 0.188, 0.258, 0.038, 0.024, 8, EdgeKind::Accent, 2);
            b.add_vertical_frustum(-0.24, 0.0, 0.188, 0.250, 0.034, 0.022, 8, EdgeKind::Accent, 2);
            // Row of lifeboats tucked along promenade deck on both sides
            for s in [-1.0_f32, 1.0] {
                for k in 0..6 {
                    let x = 0.20 - k as f32 * 0.11;
                    b.add_box(x, 0.032, s * 0.078, 0.046, 0.018, 0.016, EdgeKind::Detail);
                }
            }
            Some(("MEGA CRUISE LINER", "14-DECK PASSENGER SHIP · 340m", true, 340.0))
        }

        WireframeKind::ShipRoRoFerry => {
            // Ro-Pax Vehicle & Passenger Ferry / PCTC Car Carrier (200m × 32m): tall enclosed garage hull + stern ramp + panoramic bridge!
            b.add_ship_hull_loft(
                &[
                    (0.48, 0.030, -0.048, 0.005, 0.002),
                    (0.38, 0.020, -0.056, 0.068, 0.052),
                    (0.24, 0.016, -0.058, 0.086, 0.076),
                    (-0.42, 0.016, -0.058, 0.086, 0.076),
                    (-0.48, 0.018, -0.046, 0.078, 0.062),
                ],
                true,
            );
            // High enclosed multi-level vehicle garage box spanning full length
            b.add_curtain_wall_box(-0.04, 0.095, 0.0, 0.82, 0.155, 0.168, 4, 8, 2, EdgeKind::Silhouette);
            // Forward wrap-around bridge + twin angled funnels
            b.add_box(0.34, 0.185, 0.0, 0.075, 0.034, 0.195, EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                b.add_box(-0.22, 0.215, s * 0.042, 0.055, 0.085, 0.028, EdgeKind::Structural);
            }
            // Iconic angled stern vehicle loading ramp!
            let ramp = [
                [-0.46, 0.018, -0.056],
                [-0.46, 0.018, 0.056],
                [-0.53, 0.135, 0.052],
                [-0.53, 0.135, -0.052],
            ];
            b.loop_pts(&ramp, EdgeKind::Accent, None);
            Some(("RO-RO / CAR FERRY", "MULTI-DECK VEHICLE CARRIER · 200m", true, 200.0))
        }

        WireframeKind::ShipTugboat => {
            // Offshore AHTS / Harbor Escort Tugboat (38m × 13m): heavy rubber-fendered bow, high 360° wheelhouse, twin stacks, aft towing winch
            b.add_ship_hull_loft(
                &[
                    (0.44, 0.055, -0.068, 0.030, 0.018),
                    (0.32, 0.040, -0.082, 0.135, 0.105),
                    (0.05, 0.022, -0.084, 0.160, 0.138),
                    (-0.36, 0.018, -0.078, 0.148, 0.120),
                    (-0.44, 0.018, -0.062, 0.125, 0.092),
                ],
                false,
            );
            // Forward deckhouse + towering panoramic 360° glass bridge
            b.add_box(0.08, 0.082, 0.0, 0.30, 0.115, 0.20, EdgeKind::Silhouette);
            b.add_curtain_wall_box(0.12, 0.172, 0.0, 0.18, 0.075, 0.16, 1, 4, 4, EdgeKind::Accent);
            // Twin side exhaust funnels + tall radar/fi-fi monitor mast
            for s in [-1.0_f32, 1.0] {
                b.add_vertical_frustum(-0.04, s * 0.062, 0.140, 0.245, 0.018, 0.015, 8, EdgeKind::Structural, 2);
            }
            b.seg([0.12, 0.210, 0.0], [0.10, 0.34, 0.0], EdgeKind::Accent);
            b.seg([0.10, 0.295, -0.055], [0.10, 0.295, 0.055], EdgeKind::Accent);
            // Heavy aft towing winch drum & stern roller on low open working deck
            b.add_z_tube(&[(-0.055, 0.048, 0.032, 0.032), (0.055, 0.048, 0.032, 0.032)], -0.18, 8, EdgeKind::Accent);
            Some(("ESCORT / AHTS TUG", "OFFSHORE TOWING VESSEL · 38×13m", true, 38.0))
        }

        WireframeKind::ShipYacht => {
            // Luxury Superyacht (85m × 14m): razor-sharp raked clipper bow, sleek terraced decks, radar arch, aft swim terrace & helipad!
            b.add_ship_hull_loft(
                &[
                    (0.50, 0.042, -0.036, 0.004, 0.002),
                    (0.34, 0.028, -0.044, 0.056, 0.042),
                    (0.06, 0.016, -0.046, 0.088, 0.072),
                    (-0.36, 0.010, -0.042, 0.084, 0.068),
                    (-0.48, 0.002, -0.034, 0.072, 0.056),
                ],
                false,
            );
            // 3 sleek stepped white superstructure decks
            b.add_box(-0.06, 0.052, 0.0, 0.56, 0.058, 0.135, EdgeKind::Silhouette);
            b.add_box(-0.02, 0.102, 0.0, 0.42, 0.046, 0.112, EdgeKind::Silhouette);
            b.add_box(0.02, 0.145, 0.0, 0.24, 0.040, 0.088, EdgeKind::Structural);
            // Swept radar mast arch + twin SATCOM radomes
            b.seg([0.04, 0.165, 0.0], [-0.04, 0.265, 0.0], EdgeKind::Accent);
            for s in [-1.0_f32, 1.0] {
                b.add_sphere(0.00, 0.185, s * 0.030, 0.016, 6, EdgeKind::Accent);
            }
            // Bow helipad circle
            let hp: Vec<[f32; 3]> = (0..12)
                .map(|i| {
                    let a = (i as f32 / 12.0) * TAU;
                    [0.29 + 0.045 * a.cos(), 0.032, 0.045 * a.sin()]
                })
                .collect();
            b.loop_pts(&hp, EdgeKind::Accent, None);
            Some(("SUPERYACHT", "TERRACED MOTOR YACHT · 85×14m", true, 85.0))
        }

        WireframeKind::ShipNavalFrigate => {
            // Aegis Guided-Missile Destroyer / FREMM Frigate (155m × 20m): stealth tumblehome hull, 127mm gun, VLS cells, octagonal SPY phased-array bridge, lattice mast, twin funnels, helideck!
            b.add_ship_hull_loft(
                &[
                    (0.50, 0.036, -0.038, 0.004, 0.002),
                    (0.34, 0.022, -0.048, 0.050, 0.056),
                    (0.10, 0.012, -0.050, 0.066, 0.074),
                    (-0.30, 0.008, -0.050, 0.064, 0.072),
                    (-0.48, 0.006, -0.042, 0.058, 0.064),
                ],
                true,
            );
            // Foredeck 127mm Mk-45 stealth turret + elevated gun barrel
            b.add_box(0.32, 0.038, 0.0, 0.048, 0.030, 0.034, EdgeKind::Accent);
            b.seg([0.34, 0.044, 0.0], [0.42, 0.060, 0.0], EdgeKind::Accent);
            // 64-cell Mk-41 VLS missile deck grid
            b.add_curtain_wall_box(0.22, 0.022, 0.0, 0.082, 0.012, 0.058, 1, 4, 4, EdgeKind::Detail);
            // Sloped Aegis SPY-1D phased-array deckhouse + integrated stealth pyramid mast
            b.add_box(0.08, 0.074, 0.0, 0.145, 0.115, 0.100, EdgeKind::Silhouette);
            b.add_lattice_tower_y(0.08, 0.0, 0.132, 0.275, 0.052, 0.014, 4, EdgeKind::Accent);
            b.seg([0.08, 0.225, -0.065], [0.08, 0.225, 0.065], EdgeKind::Accent);
            // Twin low-RCS angled gas-turbine exhaust funnels + CIWS dome + aft helicopter hangar + helideck!
            b.add_box(-0.07, 0.068, 0.0, 0.075, 0.095, 0.066, EdgeKind::Structural);
            b.add_box(-0.16, 0.058, 0.0, 0.065, 0.078, 0.062, EdgeKind::Structural);
            b.add_box(-0.27, 0.048, 0.0, 0.125, 0.076, 0.086, EdgeKind::Silhouette);
            let hc: Vec<[f32; 3]> = (0..14)
                .map(|i| {
                    let a = (i as f32 / 14.0) * TAU;
                    [-0.41 + 0.048 * a.cos(), 0.010, 0.048 * a.sin()]
                })
                .collect();
            b.loop_pts(&hc, EdgeKind::Accent, None);
            Some(("NAVAL DESTROYER", "AEGIS / FREMM CLASS · 155×20m", true, 155.0))
        }

        WireframeKind::ShipAircraftCarrier => {
            // Nuclear Supercarrier (Ford / Nimitz class, 333m × 78m): unmistakable angled cantilevered flight deck, 4 catapults, starboard island + radar mast!
            b.add_ship_hull_loft(
                &[
                    (0.48, 0.025, -0.058, 0.008, 0.004),
                    (0.32, 0.025, -0.066, 0.062, 0.054),
                    (0.00, 0.025, -0.066, 0.074, 0.068),
                    (-0.34, 0.025, -0.066, 0.072, 0.064),
                    (-0.48, 0.025, -0.054, 0.060, 0.046),
                ],
                true,
            );
            // Iconic cantilevered angled flight deck outline (+Z = starboard, -Z = port angled landing strip!)
            let fdeck = [
                [0.49, 0.055, 0.042],   // Bow stbd
                [0.49, 0.055, -0.046],  // Bow port
                [0.24, 0.055, -0.065],  // Port bow sponson
                [0.14, 0.055, -0.142],  // Angled deck forward port corner!
                [-0.36, 0.055, -0.128], // Angled deck aft port corner!
                [-0.49, 0.055, -0.068], // Stern port
                [-0.49, 0.055, 0.095],  // Stern stbd
                [0.24, 0.055, 0.105],   // Stbd mid sponson
            ];
            let fd_top = b.loop_pts(&fdeck, EdgeKind::Silhouette, Some([0.0, 1.0, 0.0]));
            let fdeck_bot: Vec<[f32; 3]> = fdeck.iter().map(|p| [p[0], 0.036, p[2]]).collect();
            let fd_bot = b.loop_pts(&fdeck_bot, EdgeKind::Detail, Some([0.0, -1.0, 0.0]));
            for i in 0..fd_top.len() {
                b.edge(fd_top[i], fd_bot[i], EdgeKind::Structural, None);
            }
            // 4 steam/EMALS catapult tracks + angled landing runway centerline!
            b.seg([0.46, 0.057, 0.015], [0.16, 0.057, 0.022], EdgeKind::Accent);
            b.seg([0.46, 0.057, -0.018], [0.16, 0.057, -0.012], EdgeKind::Accent);
            b.seg([0.12, 0.057, -0.108], [-0.46, 0.057, -0.022], EdgeKind::Accent);
            // Starboard Island Superstructure (aft-placed Ford-class) + dual-band radar faces + mast
            b.add_box(-0.18, 0.115, 0.088, 0.115, 0.118, 0.036, EdgeKind::Silhouette);
            b.add_box(-0.18, 0.185, 0.088, 0.055, 0.036, 0.030, EdgeKind::Accent);
            b.seg([-0.18, 0.203, 0.088], [-0.18, 0.275, 0.088], EdgeKind::Accent);
            b.seg([-0.18, 0.248, 0.055], [-0.18, 0.248, 0.121], EdgeKind::Accent);
            Some(("NUCLEAR SUPERCARRIER", "ANGLED FLIGHT DECK · 333×78m", true, 333.0))
        }

        WireframeKind::ShipSubmarine => {
            // Nuclear Attack / SSBN Submarine (115m × 10m): hydrodynamic Albacore teardrop hull + sail + diving planes + cruciform stern + pump-jet!
            b.add_x_tube(
                &[
                    (0.50, 0.00, 0.0, 0.0),
                    (0.46, 0.00, 0.042, 0.042),
                    (0.38, 0.00, 0.068, 0.068),
                    (0.24, 0.00, 0.076, 0.076),
                    (-0.16, 0.00, 0.076, 0.076),
                    (-0.32, 0.00, 0.052, 0.052),
                    (-0.44, 0.00, 0.024, 0.024),
                    (-0.49, 0.00, 0.0, 0.0),
                ],
                0.0,
                14,
                EdgeKind::Silhouette,
            );
            // Tall streamlined conning tower / sail + fairwater diving planes + periscope & radar masts!
            b.add_x_tube(
                &[
                    (0.24, 0.115, 0.065, 0.008),
                    (0.20, 0.115, 0.068, 0.022),
                    (0.06, 0.115, 0.068, 0.022),
                    (0.02, 0.115, 0.062, 0.008),
                ],
                0.0,
                8,
                EdgeKind::Silhouette,
            );
            for s in [-1.0_f32, 1.0] {
                // Fairwater diving planes
                b.add_box(0.16, 0.125, s * 0.065, 0.055, 0.010, 0.090, EdgeKind::Accent);
                // Stern horizontal stabilizers
                b.add_box(-0.40, 0.0, s * 0.075, 0.065, 0.010, 0.110, EdgeKind::Silhouette);
            }
            // Periscope, photonics mast & snorkel
            b.seg([0.16, 0.180, 0.0], [0.16, 0.255, 0.0], EdgeKind::Accent);
            b.seg([0.12, 0.180, 0.0], [0.12, 0.235, 0.0], EdgeKind::Structural);
            b.seg([0.08, 0.180, 0.0], [0.08, 0.215, 0.0], EdgeKind::Detail);
            // Upper & lower stern vertical rudders + shrouded pump-jet ring
            b.add_box(-0.40, 0.068, 0.0, 0.068, 0.088, 0.012, EdgeKind::Silhouette);
            b.add_box(-0.40, -0.060, 0.0, 0.062, 0.072, 0.012, EdgeKind::Structural);
            b.add_x_tube(&[(-0.46, 0.0, 0.036, 0.036), (-0.49, 0.0, 0.032, 0.032)], 0.0, 10, EdgeKind::Accent);
            Some(("NUCLEAR SUBMARINE", "SSN / SSBN TEARDROP HULL · 115m", true, 115.0))
        }

        WireframeKind::ShipFishingTrawler => {
            // Commercial Stern Factory Trawler (62m × 13m): lofted high-bow hull, whaleback shelter, forward bridge, radar tripod, winch deck, aft A-frame trawl gantry!
            b.add_ship_hull_loft(
                &[
                    (0.46, 0.052, -0.058, 0.008, 0.004),
                    (0.34, 0.034, -0.068, 0.095, 0.074),
                    (0.10, 0.018, -0.072, 0.120, 0.102),
                    (-0.34, 0.015, -0.068, 0.114, 0.094),
                    (-0.45, 0.015, -0.052, 0.102, 0.078),
                ],
                false,
            );
            b.add_box(0.28, 0.055, 0.0, 0.24, 0.052, 0.175, EdgeKind::Silhouette);
            b.add_curtain_wall_box(0.12, 0.102, 0.0, 0.19, 0.135, 0.155, 2, 3, 3, EdgeKind::Silhouette);
            b.seg([0.12, 0.170, 0.0], [0.10, 0.295, 0.0], EdgeKind::Accent);
            b.seg([0.10, 0.255, -0.052], [0.10, 0.255, 0.052], EdgeKind::Accent);
            // Iconic aft A-frame stern trawl gantry + net drums!
            b.add_z_tube(&[(-0.075, 0.045, 0.028, 0.028), (0.075, 0.045, 0.028, 0.028)], -0.18, 8, EdgeKind::Structural);
            for s in [-1.0_f32, 1.0] {
                b.seg([-0.34, 0.016, s * 0.102], [-0.40, 0.215, s * 0.088], EdgeKind::Accent);
                b.seg([-0.44, 0.016, s * 0.102], [-0.40, 0.215, s * 0.088], EdgeKind::Accent);
            }
            b.seg([-0.40, 0.215, -0.088], [-0.40, 0.215, 0.088], EdgeKind::Accent);
            Some(("FACTORY TRAWLER", "STERN GANTRY FISHING · 62×13m", true, 62.0))
        }

        _ => None,
    }
}
