//! Native Styled Tabbed Technical Dossier & Full-Article Reader Modals + Expanded Inspector Helpers.
//! Features:
//! - Tabbed Engineering Dossier (`Overview` | `3D Blueprint` | `Systems & Schematic` | `Live & News`)
//! - Sticky header with `[FLY TO SITE]`, `[CLOSE]`, copyable coordinates & responsive single-column < 760 pt
//! - Event-driven cache for corroborating news matching (zero per-frame keyword allocations)
//! - Rich per-family engineering vector schematics (PWR coastal vs tower, EPR, UK AGR, BWR, CANDU, VVER,
//!   Fast Breeder, Floating KLT-40S, Hydro, Offshore Wind HVDC, Solar PV/CSP, Datacenter, Subsea CLS)
//! - FlightAware-style live Aviation Card with route progress bar, ETA UTC, Flight Phase badge,
//!   altitude sparkline from `ac.trail`, full ADS-B telemetry grid & origin/destination METAR lookup!

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{DateTime, Datelike, Duration, Timelike, Utc};
use egui::{
    Align, Align2, Area, Button, Color32, Context, CornerRadius, FontId, Frame, Grid, Id, Key,
    Layout, Margin, Order, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::config::StyleTheme;
use crate::feeds::aircraft::{lookup_aircraft_spec, Aircraft};
use crate::feeds::events::{LocationPrecision, NewsItem};
use crate::feeds::global_intel::{
    CoolingSystem, PowerPlant, PowerPlantKind, RadiationSensor, ReactorFamily,
};
use crate::feeds::satellites::ISS_NORAD_ID;
use crate::feeds::weather::WeatherStation;
use crate::feeds::{SelectedTarget, TelemetryState};
use crate::geo_data::GeoDataset;
use crate::hud::{HudAction, HudPalette};
use crate::wireframe::{
    classify_aircraft_wireframe, classify_datacenter_wireframe, classify_financial_hub_wireframe,
    classify_satellite_wireframe, draw_wireframe_viewport, get_power_plant_wireframe,
    get_ship_wireframe_for_vessel, get_wireframe, WireframeKind, WireframeModel,
};

/// Real-world nuclear architecture metadata synced directly with `PowerPlant` IAEA PRIS fields.
#[derive(Debug, Clone)]
pub struct ReactorTechProfile {
    pub family: &'static str,
    pub design_label: String,
    pub coolant: &'static str,
    pub moderator: &'static str,
    pub containment: &'static str,
    pub cooling_system: String,
    pub operator: String,
    pub cooling_body: String,
    pub thermal_mwt: u32,
    pub commissioned_year: u16,
    pub thermal_efficiency: f32,
    pub schematic_kind: ReactorSchematicKind,
    pub cooling_enum: CoolingSystem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactorSchematicKind {
    Pwr,
    Epr,
    Agr,
    Bwr,
    Candu,
    Vver,
    FastBreeder,
    FloatingBarge,
}

pub fn nuclear_reactor_tech_profile(plant: &PowerPlant) -> ReactorTechProfile {
    let cooling_system = plant.cooling_system.label();
    let (family, coolant, moderator, containment, eff, schematic_kind) =
        match plant.reactor_family {
            ReactorFamily::Agr => (
                "UK AGR (Advanced Gas-Cooled)",
                "Pressurized CO₂ Gas (4.2 MPa / 650°C)",
                "Graphite Core Blocks",
                "Prestressed Concrete Pressure Vessel (PCPV)",
                0.40,
                ReactorSchematicKind::Agr,
            ),
            ReactorFamily::Epr => (
                "EPR (European Pressurized Reactor)",
                "Pressurized Light Water (15.5 MPa / 328°C)",
                "Light Water (H₂O)",
                "Double-Wall Concrete + Core Catcher",
                0.36,
                ReactorSchematicKind::Epr,
            ),
            ReactorFamily::Bwr => (
                "BWR / ABWR (Boiling Water Reactor)",
                "Direct-Cycle Light Water (7.1 MPa / 285°C)",
                "Light Water (H₂O)",
                "Reinforced Concrete Monolith + Wetwell Torus",
                0.33,
                ReactorSchematicKind::Bwr,
            ),
            ReactorFamily::Candu => (
                "CANDU (PHWR)",
                "Pressurized Heavy Water (D₂O)",
                "Heavy Water (D₂O) Calandria",
                "Multi-Unit Vaults + Negative-Pressure Vacuum Bldg",
                0.31,
                ReactorSchematicKind::Candu,
            ),
            ReactorFamily::Vver => (
                "VVER (Pressurized Water Reactor)",
                "Pressurized Light Water (16.2 MPa / 322°C)",
                "Light Water (H₂O)",
                "Double-Wall Prestressed Concrete + Core Catcher",
                0.35,
                ReactorSchematicKind::Vver,
            ),
            ReactorFamily::FastBreeder => (
                "BN Sodium-Cooled Fast Breeder",
                "Liquid Metallic Sodium (Na, 550°C)",
                "None (Fast Neutron Spectrum)",
                "Stainless Vessel + Intermediate Na-Na HX",
                0.42,
                ReactorSchematicKind::FastBreeder,
            ),
            ReactorFamily::FloatingKlt40s => (
                "KLT-40S Marine PWR",
                "Pressurized Light Water (12.7 MPa)",
                "Light Water (H₂O)",
                "Steel Marine Compartment (144m Barge)",
                0.24,
                ReactorSchematicKind::FloatingBarge,
            ),
            ReactorFamily::Pwr | ReactorFamily::NonNuclear => (
                "PWR (Pressurized Water Reactor)",
                "Pressurized Light Water (15.5 MPa / 325°C)",
                "Light Water (H₂O)",
                "Prestressed Concrete Drum + Hemispherical Dome",
                0.35,
                ReactorSchematicKind::Pwr,
            ),
        };

    let thermal_mwt = if plant.thermal_mwt > 0 {
        plant.thermal_mwt
    } else {
        (plant.capacity_mw as f32 / eff).round() as u32
    };

    ReactorTechProfile {
        family,
        design_label: if plant.reactor_model.is_empty() {
            family.to_string()
        } else {
            plant.reactor_model.clone()
        },
        coolant,
        moderator,
        containment,
        cooling_system,
        operator: if plant.operator.is_empty() {
            "National Operator".to_string()
        } else {
            plant.operator.clone()
        },
        cooling_body: plant.cooling_body.clone(),
        thermal_mwt,
        commissioned_year: plant.commissioned_year,
        thermal_efficiency: eff,
        schematic_kind,
        cooling_enum: plant.cooling_system,
    }
}

/// Resolves the best cached high-fidelity 3D CAD wireframe for any selected target.
pub fn resolve_target_wireframe(
    sel: &SelectedTarget,
    telemetry: &TelemetryState,
) -> Option<Arc<WireframeModel>> {
    match sel {
        SelectedTarget::Aircraft(icao) => {
            let ac = telemetry.aircraft.iter().find(|a| &a.icao24 == icao)?;
            let enrich = telemetry.aircraft_enrichment.get(icao);
            let type_code = enrich
                .filter(|e| !e.icao_type.is_empty())
                .map(|e| e.icao_type.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(ac.aircraft_type.as_str());
            Some(get_wireframe(classify_aircraft_wireframe(
                type_code,
                &ac.emitter_category,
                ac.is_military,
            )))
        }
        SelectedTarget::PowerPlant(id) => {
            let p = telemetry.power_plants.iter().find(|p| &p.id == id)?;
            Some(get_power_plant_wireframe(p))
        }
        SelectedTarget::Ship(mmsi) => {
            let s = telemetry.ships.get(mmsi)?;
            Some(get_ship_wireframe_for_vessel(s))
        }
        SelectedTarget::Datacenter(id) => {
            if let Some(d) = telemetry.datacenters.iter().find(|d| &d.id == id) {
                Some(get_wireframe(classify_datacenter_wireframe(
                    &d.name,
                    &d.operator,
                    &d.city,
                )))
            } else {
                Some(get_wireframe(WireframeKind::DatacenterCampus))
            }
        }
        SelectedTarget::Station(_) => Some(get_wireframe(WireframeKind::CableLandingStation)),
        SelectedTarget::WeatherStation(_) | SelectedTarget::WeatherPoint => {
            Some(get_wireframe(WireframeKind::WeatherStationAwos))
        }
        SelectedTarget::Satellite(id) => {
            if let Some(sat) = telemetry.satellites.iter().find(|s| s.norad_id == *id) {
                Some(get_wireframe(classify_satellite_wireframe(
                    sat.norad_id,
                    &sat.name,
                    sat.category,
                )))
            } else {
                Some(get_wireframe(WireframeKind::SpaceSatellite))
            }
        }
        SelectedTarget::OrbitalLaunch(_) => Some(get_wireframe(WireframeKind::SpaceLaunchRocket)),
        SelectedTarget::DsnDish(_) => Some(get_wireframe(WireframeKind::DsnRadioDish)),
        SelectedTarget::Buoy(_) => Some(get_wireframe(WireframeKind::OceanWeatherBuoy)),
        SelectedTarget::ArgoFloat(_) => Some(get_wireframe(WireframeKind::OceanArgoFloat)),
        SelectedTarget::Glider(_) => Some(get_wireframe(WireframeKind::OceanGlider)),
        SelectedTarget::NearEarthObject(id) => {
            let hash: u8 = id.bytes().fold(0u8, |acc, b| acc.wrapping_add(b));
            Some(get_wireframe(WireframeKind::AsteroidNeo(hash % 3)))
        }
        SelectedTarget::Train(id) => {
            let tr = telemetry.trains.iter().find(|t| &t.id == id)?;
            let kind = match tr.category.code() {
                0 => WireframeKind::TrainHighSpeed,
                3 | 4 => WireframeKind::TrainCommuter,
                _ => WireframeKind::TrainLocomotive,
            };
            Some(get_wireframe(kind))
        }
        SelectedTarget::RadiationSensor(_) => Some(get_wireframe(WireframeKind::RadiationSensor)),
        SelectedTarget::FinancialHub(id) => {
            if let Some(h) = telemetry.financial_hubs.iter().find(|h| &h.id == id) {
                Some(get_wireframe(classify_financial_hub_wireframe(&h.name, &h.city)))
            } else {
                Some(get_wireframe(WireframeKind::FinancialHub))
            }
        }
        SelectedTarget::NewsItem(_) => None,
        _ => None,
    }
}

/// Great-circle Haversine distance in km.
pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 6371.0_f64;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat * 0.5).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon * 0.5).sin().powi(2);
    2.0 * r * a.sqrt().asin()
}

/// Finds the nearest independent live Safecast radiation monitor to `(lat, lon)`.
pub fn nearest_safecast_sensor<'a>(
    lat: f64,
    lon: f64,
    sensors: &'a [RadiationSensor],
) -> Option<(&'a RadiationSensor, f64)> {
    sensors
        .iter()
        .map(|s| (s, haversine_km(lat, lon, s.lat_deg, s.lon_deg)))
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
}

/// Finds nearest METAR weather station by exact ICAO code first, else nearest within `max_km`.
fn find_airport_metar<'a>(
    icao: &str,
    lat_lon: Option<(f64, f64)>,
    stations: &'a [WeatherStation],
    max_km: f64,
) -> Option<&'a WeatherStation> {
    if !icao.is_empty() {
        if let Some(s) = stations.iter().find(|s| s.icao_id.eq_ignore_ascii_case(icao)) {
            return Some(s);
        }
    }
    let (lat, lon) = lat_lon?;
    stations
        .iter()
        .map(|s| (s, haversine_km(lat, lon, s.lat_deg, s.lon_deg)))
        .filter(|(_, d)| *d <= max_km)
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(s, _)| s)
}

/// Event-driven cached corroborating news finder (avoids recomputing/allocating keyword vectors every frame).
pub fn find_corroborating_news<'a>(item: &NewsItem, all: &'a [NewsItem]) -> Vec<&'a NewsItem> {
    struct NewsCorrobCache {
        key: (String, usize, String),
        ids: Vec<String>,
    }
    static CACHE: OnceLock<Mutex<HashMap<String, NewsCorrobCache>>> = OnceLock::new();
    let newest_id = all.first().map(|n| n.id.as_str()).unwrap_or("");
    let cache_key = (item.id.clone(), all.len(), newest_id.to_string());

    let map = CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(32)));
    if let Ok(g) = map.lock() {
        if let Some(hit) = g.get(&item.id) {
            if hit.key == cache_key {
                return hit
                    .ids
                    .iter()
                    .filter_map(|id| all.iter().find(|n| &n.id == id))
                    .collect();
            }
        }
    }

    const STOP: &[&str] = &[
        "about", "after", "against", "among", "before", "being", "between", "could", "during",
        "first", "found", "from", "have", "into", "more", "most", "over", "said", "says",
        "since", "some", "state", "still", "than", "that", "their", "them", "there", "these",
        "they", "this", "under", "until", "what", "when", "where", "which", "while", "will",
        "with", "world", "would", "years",
    ];
    let extract_kw = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .map(|w| w.to_ascii_lowercase())
            .filter(|w| w.len() >= 5 && !STOP.contains(&w.as_str()))
            .collect()
    };
    let kws = extract_kw(&item.title);
    let mut matches: Vec<(usize, &'a NewsItem)> = all
        .iter()
        .filter(|other| other.id != item.id)
        .filter_map(|other| {
            let okws = extract_kw(&other.title);
            let shared = kws.iter().filter(|k| okws.contains(k)).count();
            let same_region = other.region_label.eq_ignore_ascii_case(&item.region_label);
            let score = shared * 2 + if same_region { 1 } else { 0 };
            if shared >= 2 || (same_region && shared >= 1) {
                Some((score, other))
            } else {
                None
            }
        })
        .collect();
    matches.sort_by(|a, b| b.0.cmp(&a.0));
    let out: Vec<&'a NewsItem> = matches.into_iter().take(5).map(|(_, n)| n).collect();

    if let Ok(mut g) = map.lock() {
        if g.len() > 64 {
            g.clear();
        }
        g.insert(
            item.id.clone(),
            NewsCorrobCache {
                key: cache_key,
                ids: out.iter().map(|n| n.id.clone()).collect(),
            },
        );
    }
    out
}

/// Finds nearby news items within `radius_km` of a site/target coordinate (for the `Live & News` tab).
fn find_nearby_news<'a>(lat: f64, lon: f64, all: &'a [NewsItem], radius_km: f64) -> Vec<(&'a NewsItem, f64)> {
    let mut out: Vec<(&'a NewsItem, f64)> = all
        .iter()
        .map(|n| (n, haversine_km(lat, lon, n.lat_deg, n.lon_deg)))
        .filter(|(_, d)| *d <= radius_km)
        .collect();
    out.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(6);
    out
}

/// Crisp 3-column big primary metric strip for the expanded 344 pt right-hand inspector.
pub fn draw_primary_metric_strip(
    ui: &mut Ui,
    metrics: &[(&str, String, Color32); 3],
    pal: &HudPalette,
) {
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(6, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.columns(3, |cols| {
                for (i, (label, value, col)) in metrics.iter().enumerate() {
                    cols[i].vertical_centered(|ui| {
                        ui.label(
                            RichText::new(value)
                                .font(FontId::monospace(13.5_f32))
                                .color(*col)
                                .strong(),
                        );
                        ui.label(
                            RichText::new(*label)
                                .font(FontId::monospace(7.5_f32))
                                .color(pal.text_dim),
                        );
                    });
                }
            });
        });
}

// ============================================================================
// RICH VECTOR ENGINEERING SCHEMATICS (PER REACTOR FAMILY & INFRASTRUCTURE)
// ============================================================================

/// Helper: draws a clean engineering schematic block with title, spec line, and optional subline.
fn draw_schem_box(
    p: &egui::Painter,
    rect: Rect,
    title: &str,
    sub: &str,
    border: Color32,
    pal: &HudPalette,
) {
    p.rect_filled(rect, CornerRadius::same(2), pal.bg);
    p.rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.2_f32, border), StrokeKind::Inside);
    p.text(
        Pos2::new(rect.center().x, rect.center().y - 8.0),
        Align2::CENTER_CENTER,
        title,
        FontId::monospace(8.3_f32),
        border,
    );
    p.text(
        Pos2::new(rect.center().x, rect.center().y + 7.5),
        Align2::CENTER_CENTER,
        sub,
        FontId::monospace(7.0_f32),
        pal.text_dim,
    );
}

/// Helper: draws a directed piping segment with an arrowhead pointing toward `b`.
fn draw_pipe_arrow(p: &egui::Painter, a: Pos2, b: Pos2, col: Color32, width: f32) {
    p.line_segment([a, b], Stroke::new(width, col));
    let dir = (b - a).normalized();
    let perp = Vec2::new(-dir.y, dir.x);
    let mid = a + (b - a) * 0.56;
    let tip = mid + dir * 4.5;
    let l = mid - dir * 2.5 + perp * 3.0;
    let r = mid - dir * 2.5 - perp * 3.0;
    p.add(egui::Shape::convex_polygon(vec![tip, l, r], col, Stroke::NONE));
}

/// Draws a hyperboloid cooling tower mini-icon inside the schematic box.
fn draw_mini_tower(p: &egui::Painter, r: Rect, col: Color32) {
    let cx = r.center().x;
    let top_y = r.top() + 8.0;
    let bot_y = r.bottom() - 8.0;
    let pts = [
        Pos2::new(cx - 10.0, top_y),
        Pos2::new(cx + 10.0, top_y),
        Pos2::new(cx + 7.5, r.center().y - 2.0),
        Pos2::new(cx + 15.0, bot_y),
        Pos2::new(cx - 15.0, bot_y),
        Pos2::new(cx - 7.5, r.center().y - 2.0),
    ];
    for i in 0..pts.len() {
        p.line_segment([pts[i], pts[(i + 1) % pts.len()]], Stroke::new(1.0_f32, col));
    }
}

/// Draws a rich, legible per-family vector engineering schematic for nuclear reactors & mega infrastructure.
fn draw_detailed_system_schematic(
    ui: &mut Ui,
    sel: &SelectedTarget,
    telemetry: &TelemetryState,
    pal: &HudPalette,
) {
    let (title, footer, nodes, cooling_icon) = match sel {
        SelectedTarget::PowerPlant(id) => {
            let Some(plant) = telemetry.power_plants.iter().find(|p| &p.id == id) else {
                return;
            };
            match plant.kind {
                PowerPlantKind::Nuclear => {
                    let prof = nuclear_reactor_tech_profile(plant);
                    let sink_box = match prof.cooling_enum {
                        CoolingSystem::OnceThroughCoastal => (
                            "SEA CONDENSER",
                            format!("{} · NO TOWERS", plant.cooling_body.to_ascii_uppercase()),
                            false,
                        ),
                        CoolingSystem::OnceThroughRiver => (
                            "RIVER CONDENSER",
                            plant.cooling_body.to_ascii_uppercase(),
                            false,
                        ),
                        CoolingSystem::NaturalDraftTowers(n) => (
                            "COOLING TOWERS",
                            format!("{n}× HYPERBOLOID"),
                            true,
                        ),
                        CoolingSystem::MechanicalDraft(n) => (
                            "FAN BANKS",
                            format!("{n}× MECH-DRAFT"),
                            false,
                        ),
                        CoolingSystem::CoolingPond => (
                            "COOLING POND",
                            plant.cooling_body.to_ascii_uppercase(),
                            false,
                        ),
                        CoolingSystem::Unknown => ("CONDENSER", "HEAT SINK".to_string(), false),
                    };
                    let hdr = format!(
                        "ENGINEERING PROCESS SCHEMATIC // {} · {}",
                        prof.family,
                        prof.design_label.to_ascii_uppercase()
                    );
                    let nodes: [(&str, String, Color32); 4] = match prof.schematic_kind {
                        ReactorSchematicKind::Agr => [
                            ("GRAPHITE CORE", "CO₂ · 4.2 MPa / 650°C".into(), pal.warn),
                            ("PCPV BOILERS", "INTEGRATED HX".into(), pal.accent_bright),
                            ("HP/LP TURBINE", "GRID GENERATOR".into(), pal.ok),
                            (sink_box.0, sink_box.1, pal.info),
                        ],
                        ReactorSchematicKind::Epr => [
                            ("EPR CORE", "DOUBLE WALL + CATCHER".into(), pal.warn),
                            ("4× STEAM GEN", "15.5 → 7.8 MPa".into(), pal.accent_bright),
                            ("ARABELLE TURB", "1,650 MWe CLASS".into(), pal.ok),
                            (sink_box.0, sink_box.1, pal.info),
                        ],
                        ReactorSchematicKind::Bwr => [
                            ("BWR CORE", "BOILING · 7.1 MPa / 285°C".into(), pal.warn),
                            ("STEAM DRYER", "WETWELL TORUS".into(), pal.accent_bright),
                            ("DIRECT TURBINE", "SINGLE LOOP".into(), pal.ok),
                            (sink_box.0, sink_box.1, pal.info),
                        ],
                        ReactorSchematicKind::Candu => [
                            ("CALANDRIA", "D₂O PRESS. TUBES".into(), pal.warn),
                            ("STEAM GEN", "ON-POWER FUEL".into(), pal.accent_bright),
                            ("TURBO-GEN", "VACUUM BLDG LINK".into(), pal.ok),
                            (sink_box.0, sink_box.1, pal.info),
                        ],
                        ReactorSchematicKind::Vver => [
                            ("VVER CORE", "CORE CATCHER · 16.2 MPa".into(), pal.warn),
                            ("HORIZ SG ×4", "DOUBLE CONTAINMENT".into(), pal.accent_bright),
                            ("TURBO-GEN", "MSR + LP STAGE".into(), pal.ok),
                            (sink_box.0, sink_box.1, pal.info),
                        ],
                        ReactorSchematicKind::FastBreeder => [
                            ("FAST CORE", "LIQUID Na · 550°C".into(), pal.warn),
                            ("INTERM. Na HX", "ISOLATION LOOP".into(), pal.accent_bright),
                            ("STEAM TURBINE", "SUPERHEATED H₂O".into(), pal.ok),
                            (sink_box.0, sink_box.1, pal.info),
                        ],
                        ReactorSchematicKind::FloatingBarge => [
                            ("KLT-40S ×2", "12.7 MPa MARINE PWR".into(), pal.warn),
                            ("COMPACT SG", "STEAM SEPARATOR".into(), pal.accent_bright),
                            ("TURBO-GEN", "70 MWe + HEAT".into(), pal.ok),
                            (sink_box.0, sink_box.1, pal.info),
                        ],
                        ReactorSchematicKind::Pwr => [
                            ("PWR CORE", "15.5 MPa / 325°C · RCP".into(), pal.warn),
                            ("STEAM GEN", "6.9 MPa SECONDARY".into(), pal.accent_bright),
                            ("HP/LP TURBINE", "MSR + GENERATOR".into(), pal.ok),
                            (sink_box.0, sink_box.1, pal.info),
                        ],
                    };
                    (
                        hdr,
                        format!(
                            "HOT LEG / LIVE STEAM →   |   ← FEEDWATER / RETURN   |   THERMAL: ~{} MWt",
                            prof.thermal_mwt
                        ),
                        nodes,
                        sink_box.2,
                    )
                }
                PowerPlantKind::Hydro => (
                    format!("HYDROELECTRIC FLOW SCHEMATIC // {}", plant.name.to_ascii_uppercase()),
                    format!("HEADPOND → PENSTOCK → TURBINE → TAILRACE   |   {}", plant.cooling_body),
                    [
                        ("RESERVOIR", "HEADPOND ELEV.".into(), pal.info),
                        ("PENSTOCK", "INTAKE GATE".into(), pal.accent_bright),
                        ("FRANCIS TURB", format!("{} UNITS", plant.reactors_or_units), pal.ok),
                        ("SWITCHYARD", format!("{} MW HV", plant.capacity_mw), pal.warn),
                    ],
                    false,
                ),
                PowerPlantKind::Wind => (
                    format!("WIND & HVDC EXPORT SCHEMATIC // {}", plant.name.to_ascii_uppercase()),
                    format!("ARRAY AC → CONVERTER PLATFORM → SUBSEA DC   |   {}", plant.cooling_body),
                    [
                        ("WTG ARRAY", "11-15 MW TURBINES".into(), pal.ok),
                        ("66kV COLLECTOR", "ARRAY CABLES".into(), pal.accent_bright),
                        ("HVDC PLATFORM", "±320/525 kV DC".into(), pal.warn),
                        ("ONSHORE GRID", format!("{} MW CAP", plant.capacity_mw), pal.info),
                    ],
                    false,
                ),
                PowerPlantKind::Solar => {
                    let is_csp = plant.site_slug == "pwr_ma_noor_ouarzazate";
                    if is_csp {
                        (
                            "CONCENTRATED SOLAR MOLTEN-SALT SCHEMATIC // NOOR CSP".to_string(),
                            "HELIOSTAT FIELD → RECEIVER TOWER → 565°C SALT STORAGE → STEAM TURBINE".to_string(),
                            [
                                ("HELIOSTATS", "MIRROR RINGS".into(), pal.warn),
                                ("TOWER RCVR", "MOLTEN SALT".into(), pal.err),
                                ("SALT TANKS", "THERMAL STORE".into(), pal.accent_bright),
                                ("STEAM GEN", format!("{} MW GRID", plant.capacity_mw), pal.ok),
                            ],
                            false,
                        )
                    } else {
                        (
                            format!("SOLAR PV ARCHITECTURE // {}", plant.name.to_ascii_uppercase()),
                            "SINGLE-AXIS TRACKERS → STRING INVERTERS → HV STEP-UP TRANSFORMER".to_string(),
                            [
                                ("PV TRACKERS", "BIFACIAL DC".into(), pal.warn),
                                ("INVERTERS", "DC → AC SKID".into(), pal.accent_bright),
                                ("STEP-UP TX", "33kV → 400kV".into(), pal.info),
                                ("GRID EXPORT", format!("{} MW PEAK", plant.capacity_mw), pal.ok),
                            ],
                            false,
                        )
                    }
                }
                PowerPlantKind::LngOilGas => (
                    format!("LNG / THERMAL PROCESS SCHEMATIC // {}", plant.name.to_ascii_uppercase()),
                    format!("FEED GAS → CRYOGENIC TRAINS → STORAGE → JETTY / CCGT   |   {}", plant.cooling_body),
                    [
                        ("FEED PIPELINE", "GAS TREATMENT".into(), pal.warn),
                        ("LIQUEFACTION", "−162°C TRAINS".into(), pal.info),
                        ("CRYO TANKS", "MEMBRANE / FULL".into(), pal.accent_bright),
                        ("EXPORT / GRID", format!("{} MW EQ", plant.capacity_mw), pal.ok),
                    ],
                    false,
                ),
            }
        }
        SelectedTarget::Datacenter(_) => (
            "DATACENTER POWER & INTERCONNECT SCHEMATIC // TIER-1".to_string(),
            "DUAL HV UTILITY → UPS / GENSET N+1 → HALL FABRIC → HEAT REJECTION".to_string(),
            [
                ("HV UTILITY", "DUAL FEED + GEN".into(), pal.warn),
                ("UPS / PDU", "N+1 REDUNDANCY".into(), pal.accent_bright),
                ("IXP / HALL", "SPINE-LEAF FIBER".into(), pal.ok),
                ("COOLING", "CRAH / CHILLERS".into(), pal.info),
            ],
            false,
        ),
        SelectedTarget::Station(_) => (
            "SUBSEA FIBER CABLE LANDING SCHEMATIC // CLS".to_string(),
            "OCEAN WET-PLANT → BEACH MANHOLE → PFE HIGH-VOLTAGE → SLTE → TERRESTRIAL IXP".to_string(),
            [
                ("SUBSEA CABLE", "REPEATED DWDM".into(), pal.info),
                ("BEACH VAULT", "ARMOR TERMINATION".into(), pal.accent_bright),
                ("PFE FEED", "HV DC REPEATER".into(), pal.warn),
                ("SLTE / IXP", "TERRESTRIAL RING".into(), pal.ok),
            ],
            false,
        ),
        SelectedTarget::Satellite(id) if *id == ISS_NORAD_ID => (
            "ISS ORBITAL STATION ARCHITECTURE // USOS + ROS + TDRS".to_string(),
            "240 kW SOLAR (8× SAW + 6× iROSA) → 16 PRESSURIZED MODULES → VISIT PORTS → Ku/S-BAND TDRS & ARISS".to_string(),
            [
                ("POWER TRUSS", "8× SAW + 6× iROSA".into(), pal.warn),
                ("USOS LABS", "DESTINY·COLUMBUS·KIBO".into(), pal.accent_bright),
                ("ROS CORE", "ZARYA·ZVEZDA·NAUKA".into(), pal.ok),
                ("RF / TDRS", "Ku/S-BAND · 145.8 MHz".into(), pal.info),
            ],
            false,
        ),
        SelectedTarget::Satellite(_) => (
            "ORBITAL SPACECRAFT SUBSYSTEMS // SGP4 TRACKED".to_string(),
            "SOLAR ARRAYS / EPS → ADCS / OBC → PAYLOAD BUS → RF TELEMETRY & TRACKING".to_string(),
            [
                ("EPS / SOLAR", "POWER REGULATOR".into(), pal.warn),
                ("ADCS / OBC", "STAR TRACKER + IMU".into(), pal.accent_bright),
                ("PAYLOAD", "SENSORS / COMMS".into(), pal.ok),
                ("GROUND LINK", "S/X/Ka-BAND PASS".into(), pal.info),
            ],
            false,
        ),
        _ => return,
    };

    let size = Vec2::new(ui.available_width().max(260.0), 148.0_f32);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(2), pal.bg_deep);
    p.rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.0_f32, pal.border_dim), StrokeKind::Inside);

    // Subtle engineering drafting grid lines
    let grid_col = Color32::from_rgba_unmultiplied(pal.border_dim.r(), pal.border_dim.g(), pal.border_dim.b(), 18);
    let mut gx = rect.left() + 24.0;
    while gx < rect.right() {
        p.line_segment([Pos2::new(gx, rect.top() + 22.0), Pos2::new(gx, rect.bottom() - 20.0)], Stroke::new(0.5_f32, grid_col));
        gx += 24.0;
    }

    p.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 7.0),
        Align2::LEFT_TOP,
        title,
        FontId::monospace(8.4_f32),
        pal.accent_bright,
    );

    let y_mid = rect.center().y + 2.0;
    let w = rect.width();
    let box_w = (w * 0.20).clamp(72.0, 148.0);
    let box_h = 58.0_f32;
    let xs = [
        rect.left() + w * 0.135,
        rect.left() + w * 0.378,
        rect.left() + w * 0.622,
        rect.left() + w * 0.865,
    ];

    // Primary containment boundary bracket for nuclear plants
    if matches!(sel, SelectedTarget::PowerPlant(id) if telemetry.power_plants.iter().any(|pl| &pl.id == id && pl.kind == PowerPlantKind::Nuclear)) {
        let cont_rect = Rect::from_min_max(
            Pos2::new(xs[0] - box_w * 0.56, y_mid - box_h * 0.68),
            Pos2::new(xs[1] + box_w * 0.56, y_mid + box_h * 0.68),
        );
        p.rect_stroke(
            cont_rect,
            CornerRadius::same(3),
            Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(pal.warn.r(), pal.warn.g(), pal.warn.b(), 120)),
            StrokeKind::Inside,
        );
        p.text(
            Pos2::new(cont_rect.left() + 4.0, cont_rect.top() - 9.0),
            Align2::LEFT_TOP,
            "PRIMARY CONTAINMENT BOUNDARY",
            FontId::monospace(6.8_f32),
            pal.warn,
        );
    }

    for i in 0..4 {
        let br = Rect::from_center_size(Pos2::new(xs[i], y_mid), Vec2::new(box_w, box_h));
        if i == 3 && cooling_icon {
            p.rect_filled(br, CornerRadius::same(2), pal.bg);
            p.rect_stroke(br, CornerRadius::same(2), Stroke::new(1.2_f32, nodes[i].2), StrokeKind::Inside);
            draw_mini_tower(&p, br, Color32::from_rgba_unmultiplied(nodes[i].2.r(), nodes[i].2.g(), nodes[i].2.b(), 90));
            p.text(Pos2::new(br.center().x, br.center().y - 8.0), Align2::CENTER_CENTER, nodes[i].0, FontId::monospace(8.2_f32), nodes[i].2);
            p.text(Pos2::new(br.center().x, br.center().y + 8.0), Align2::CENTER_CENTER, &nodes[i].1, FontId::monospace(7.0_f32), pal.text_dim);
        } else {
            draw_schem_box(&p, br, nodes[i].0, &nodes[i].1, nodes[i].2, pal);
        }
        if i < 3 {
            let a_hot = Pos2::new(xs[i] + box_w * 0.5, y_mid - 10.0);
            let b_hot = Pos2::new(xs[i + 1] - box_w * 0.5, y_mid - 10.0);
            draw_pipe_arrow(&p, a_hot, b_hot, pal.warn, 1.5_f32);
            let a_ret = Pos2::new(xs[i + 1] - box_w * 0.5, y_mid + 12.0);
            let b_ret = Pos2::new(xs[i] + box_w * 0.5, y_mid + 12.0);
            draw_pipe_arrow(&p, a_ret, b_ret, pal.info, 1.2_f32);
        }
    }

    p.text(
        Pos2::new(rect.left() + 10.0, rect.bottom() - 6.0),
        Align2::LEFT_BOTTOM,
        footer,
        FontId::monospace(7.4_f32),
        pal.text_dim,
    );
}

// ============================================================================
// FLIGHTAWARE-STYLE LIVE AVIATION CARD
// ============================================================================

fn compute_flight_phase(ac: &Aircraft) -> (&'static str, &'static str) {
    if ac.on_ground {
        ("ON GROUND", "TAXI / GATE")
    } else if ac.alt_m < 1100.0 && ac.vertical_rate_mps < -1.2 {
        ("APPROACH", "FINAL / LANDING")
    } else if ac.vertical_rate_mps > 1.8 {
        ("CLIMB", "ASCENDING")
    } else if ac.vertical_rate_mps < -1.8 {
        ("DESCENT", "DESCENDING")
    } else {
        ("CRUISE", "EN ROUTE")
    }
}

fn draw_flightaware_card(
    ui: &mut Ui,
    ac: &Aircraft,
    telemetry: &TelemetryState,
    pal: &HudPalette,
    now: DateTime<Utc>,
) {
    let enrich = telemetry.aircraft_enrichment.get(&ac.icao24);
    let (lat, lon, alt_m) = ac.current_position(now);
    let (phase_lbl, _phase_sub) = compute_flight_phase(ac);
    let phase_col = match phase_lbl {
        "ON GROUND" => pal.text_dim,
        "APPROACH" => pal.warn,
        "CLIMB" => pal.info,
        "DESCENT" => pal.accent_bright,
        _ => pal.ok,
    };

    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.0_f32;

            // Header + Flight Phase badge
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("FLIGHT TRACKER // LIVE PROGRESS")
                        .font(FontId::monospace(9.8_f32))
                        .color(pal.accent_bright)
                        .strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(phase_col.r(), phase_col.g(), phase_col.b(), 32))
                        .stroke(Stroke::new(1.0_f32, phase_col))
                        .corner_radius(CornerRadius::same(2))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(phase_lbl)
                                    .font(FontId::monospace(8.5_f32))
                                    .color(phase_col)
                                    .strong(),
                            );
                        });
                });
            });

            // Visual ORIGIN [ICAO] ━━━━✈━━━━━━ DEST [ICAO] progress bar
            let orig_icao = enrich.map(|e| e.origin_icao.as_str()).filter(|s| !s.is_empty()).unwrap_or("ORIG");
            let dest_icao = enrich.map(|e| e.dest_icao.as_str()).filter(|s| !s.is_empty()).unwrap_or("DEST");
            let orig_ll = enrich.and_then(|e| e.origin_lat_lon);
            let dest_ll = enrich.and_then(|e| e.dest_lat_lon);

            let (frac, elapsed_km, rem_km, eta_str) = match (orig_ll, dest_ll) {
                (Some((olat, olon)), Some((dlat, dlon))) => {
                    let total = haversine_km(olat, olon, dlat, dlon).max(1.0);
                    let elapsed = haversine_km(olat, olon, lat, lon);
                    let rem = haversine_km(lat, lon, dlat, dlon);
                    let f = (elapsed / total).clamp(0.0, 1.0);
                    let eta = if ac.velocity_mps > 30.0 && !ac.on_ground {
                        let secs = (rem * 1000.0 / ac.velocity_mps).clamp(0.0, 86400.0) as i64;
                        (now + Duration::seconds(secs)).format("%H:%M UTC").to_string()
                    } else {
                        "--:-- UTC".to_string()
                    };
                    (f, Some(elapsed), Some(rem), eta)
                }
                _ => (0.5, None, None, "--:-- UTC".to_string()),
            };

            let bar_sz = Vec2::new(ui.available_width().max(240.0), 34.0);
            let (brect, _) = ui.allocate_exact_size(bar_sz, Sense::hover());
            let bp = ui.painter_at(brect);
            bp.text(Pos2::new(brect.left(), brect.center().y - 6.0), Align2::LEFT_CENTER, orig_icao, FontId::monospace(12.0_f32), pal.text);
            bp.text(Pos2::new(brect.right(), brect.center().y - 6.0), Align2::RIGHT_CENTER, dest_icao, FontId::monospace(12.0_f32), pal.accent_bright);
            let lx0 = brect.left() + 56.0;
            let lx1 = brect.right() - 56.0;
            let ly = brect.center().y - 6.0;
            bp.line_segment([Pos2::new(lx0, ly), Pos2::new(lx1, ly)], Stroke::new(2.0_f32, pal.border_dim));
            let px = lx0 + (lx1 - lx0) * frac as f32;
            bp.line_segment([Pos2::new(lx0, ly), Pos2::new(px, ly)], Stroke::new(2.4_f32, pal.ok));
            bp.text(Pos2::new(px, ly - 1.0), Align2::CENTER_CENTER, "✈", FontId::proportional(13.0_f32), pal.accent_bright);

            let sub_line = match (elapsed_km, rem_km) {
                (Some(ek), Some(rk)) => format!(
                    "{:.0}% COMPLETE  ·  {:.0} NM ({:.0} km) FLOWN  ·  {:.0} NM ({:.0} km) REM  ·  ETA {}",
                    frac * 100.0,
                    ek * 0.539_957,
                    ek,
                    rk * 0.539_957,
                    rk,
                    eta_str
                ),
                _ => "ROUTE TELEMETRY PENDING — DISPLAYING LIVE ADS-B KINEMATICS".to_string(),
            };
            bp.text(Pos2::new(brect.center().x, brect.bottom() - 4.0), Align2::CENTER_BOTTOM, sub_line, FontId::monospace(8.0_f32), pal.text_dim);

            // Live Altitude Sparkline from `ac.trail`
            if ac.trail.len() >= 2 {
                let sp_sz = Vec2::new(ui.available_width().max(240.0), 54.0);
                let (srect, _) = ui.allocate_exact_size(sp_sz, Sense::hover());
                let sp = ui.painter_at(srect);
                sp.rect_filled(srect, CornerRadius::same(2), pal.bg);
                sp.rect_stroke(srect, CornerRadius::same(2), Stroke::new(0.8_f32, pal.border_dim), StrokeKind::Inside);

                let mut mn_ft = f32::INFINITY;
                let mut mx_ft = f32::NEG_INFINITY;
                for &(_, _, a_m) in &ac.trail {
                    let ft = (a_m * 3.280_84) as f32;
                    mn_ft = mn_ft.min(ft);
                    mx_ft = mx_ft.max(ft);
                }
                let span = (mx_ft - mn_ft).max(400.0);
                let pad_x = 8.0_f32;
                let pad_y = 11.0_f32;
                let inner_w = (srect.width() - pad_x * 2.0).max(10.0);
                let inner_h = (srect.height() - pad_y * 2.0).max(10.0);
                let n = ac.trail.len();
                let pts: Vec<Pos2> = ac
                    .trail
                    .iter()
                    .enumerate()
                    .map(|(i, &(_, _, a_m))| {
                        let ft = (a_m * 3.280_84) as f32;
                        let tx = i as f32 / (n - 1) as f32;
                        let ty = ((ft - mn_ft) / span).clamp(0.0, 1.0);
                        Pos2::new(
                            srect.left() + pad_x + tx * inner_w,
                            srect.bottom() - pad_y - ty * inner_h,
                        )
                    })
                    .collect();
                for w in pts.windows(2) {
                    sp.line_segment([w[0], w[1]], Stroke::new(1.5_f32, pal.info));
                }
                sp.text(
                    Pos2::new(srect.left() + 6.0, srect.top() + 3.0),
                    Align2::LEFT_TOP,
                    format!("ALTITUDE PROFILE ({} PTS)  MAX {:.0} ft", n, mx_ft),
                    FontId::monospace(7.2_f32),
                    pal.info,
                );
                sp.text(
                    Pos2::new(srect.right() - 6.0, srect.bottom() - 3.0),
                    Align2::RIGHT_BOTTOM,
                    format!("MIN {:.0} ft  ·  NOW {:.0} ft", mn_ft, alt_m * 3.280_84),
                    FontId::monospace(7.2_f32),
                    pal.text_dim,
                );
            }

            // Full ADS-B Telemetry Grid (full-width columns to prevent awkward value wraps)
            let col_w = ((ui.available_width() - 48.0) / 4.0).max(120.0);
            Grid::new("flightaware_adsb_grid")
                .num_columns(4)
                .min_col_width(col_w)
                .spacing(Vec2::new(14.0, 5.0))
                .striped(true)
                .show(ui, |ui| {
                    let hdg_txt = ac.true_heading_deg.map(|h| format!("{h:03.0}°")).unwrap_or_else(|| "--".into());
                    let mcp_alt = ac.nav_altitude_m.map(|m| format!("{:.0} ft", m * 3.280_84)).unwrap_or_else(|| "--".into());
                    let mcp_hdg = ac.nav_heading_deg.map(|h| format!("{h:03.0}°")).unwrap_or_else(|| "--".into());
                    let ias_txt = ac.ias_kt.map(|v| format!("{v:.0} kt")).unwrap_or_else(|| "--".into());
                    let tas_mach = match (ac.tas_kt, ac.mach) {
                        (Some(t), Some(m)) => format!("{t:.0} kt · M{m:.2}"),
                        (Some(t), None) => format!("{t:.0} kt"),
                        (None, Some(m)) => format!("M{m:.2}"),
                        _ => "--".into(),
                    };
                    let wind_txt = match (ac.wind_dir_deg, ac.wind_spd_kt) {
                        (Some(wd), Some(ws)) => {
                            if let Some(hw) = ac.headwind_kt() {
                                let tag = if hw >= 0.0 { format!("HW {:.0}kt", hw) } else { format!("TW {:.0}kt", -hw) };
                                format!("{wd:03.0}°/{ws:.0}kt ({tag})")
                            } else {
                                format!("{wd:03.0}°/{ws:.0} kt")
                            }
                        }
                        _ => "--".into(),
                    };
                    let oat_qnh = match (ac.oat_c, ac.nav_qnh_hpa) {
                        (Some(o), Some(q)) => format!("{o:.0}°C · {q:.0} hPa"),
                        (Some(o), None) => format!("{o:.0} °C"),
                        (None, Some(q)) => format!("{q:.1} hPa"),
                        _ => "--".into(),
                    };
                    let ap_txt = if ac.nav_modes.is_empty() {
                        "--".to_string()
                    } else {
                        ac.nav_modes.join(" · ").to_ascii_uppercase()
                    };
                    let tier_lbl = match ac.source_tier {
                        4 => "T4 ADS-B",
                        3 => "T3 ADS-R",
                        2 => "T2 MLAT",
                        _ => "T1 OTHER",
                    };
                    let cells = [
                        ("ALT (BARO)", if ac.on_ground { "GND".into() } else { format!("{:.0} ft", alt_m * 3.280_84) }),
                        ("GROUND SPD", format!("{:.0} kt", ac.velocity_mps / 0.514_444)),
                        ("VERT RATE", format!("{:+.0} fpm", ac.vertical_rate_mps * 196.85)),
                        ("TRACK / HDG", format!("{:03.0}° / {}", ac.heading_deg, hdg_txt)),
                        ("IAS (EHS)", ias_txt),
                        ("TAS / MACH", tas_mach),
                        ("FL WIND", wind_txt),
                        ("OAT / QNH", oat_qnh),
                        ("MCP ALT", mcp_alt),
                        ("MCP HDG", mcp_hdg),
                        ("AUTOPILOT", ap_txt),
                        ("ROLL / TURN", format!("{:+.1}° · {:+.2}°/s", ac.roll_deg, ac.track_rate_dps)),
                        ("NACp / RSSI", match ac.rssi_db {
                            Some(r) => format!("NACp {} · {r:.1} dBFS", ac.nac_p),
                            None => format!("NACp {}", ac.nac_p),
                        }),
                        ("SOURCE", format!("{} ({})", tier_lbl, ac.source)),
                        ("SQUAWK", if ac.squawk.is_empty() { "----".into() } else { ac.squawk.clone() }),
                        ("AIRLINE", enrich.map(|e| e.airline_name.as_str()).filter(|s| !s.is_empty()).unwrap_or("--").to_string()),
                    ];
                    for chunk in cells.chunks(4) {
                        for (k, v) in chunk {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(*k).font(FontId::monospace(7.2_f32)).color(pal.text_dim));
                                ui.label(RichText::new(v).font(FontId::monospace(9.4_f32)).color(pal.text).strong());
                            });
                        }
                        ui.end_row();
                    }
                });

            if let Some(e) = enrich {
                if !e.photo_link.is_empty() || !e.photo_credit.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        let credit = if e.photo_credit.is_empty() {
                            "Planespotters.net".to_string()
                        } else {
                            format!("© {} (Planespotters.net)", e.photo_credit)
                        };
                        ui.label(RichText::new(format!("AIRFRAME PHOTO: {credit}")).font(FontId::monospace(8.2_f32)).color(pal.text_dim));
                        if e.photo_link.starts_with("https://") {
                            ui.hyperlink_to(RichText::new("VIEW PHOTO ↗").font(FontId::monospace(8.4_f32)).color(pal.info), &e.photo_link);
                        }
                    });
                }
            }

            // Origin & Destination METAR lookup
            let orig_wx = find_airport_metar(orig_icao, orig_ll, &telemetry.weather_stations, 120.0);
            let dest_wx = find_airport_metar(dest_icao, dest_ll, &telemetry.weather_stations, 120.0);
            if orig_wx.is_some() || dest_wx.is_some() {
                ui.separator();
                if let Some(m) = orig_wx {
                    dossier_kv(ui, &format!("ORIG METAR ({})", m.icao_id), &m.raw_metar, pal.ok, pal);
                }
                if let Some(m) = dest_wx {
                    dossier_kv(ui, &format!("DEST METAR ({})", m.icao_id), &m.raw_metar, pal.info, pal);
                }
            }
        });
}

// ============================================================================
// NATIVE STYLED POP-UP MODAL (FULL ARTICLE READER & TABBED ENGINEERING DOSSIER)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DossierTab {
    Overview,
    Blueprint3D,
    ViewBelow,
    SystemsSchematic,
    LiveAndNews,
}

impl DossierTab {
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "OVERVIEW",
            Self::Blueprint3D => "3D BLUEPRINT",
            Self::ViewBelow => "VIEW BELOW",
            Self::SystemsSchematic => "SYSTEMS & SCHEMATIC",
            Self::LiveAndNews => "LIVE & NEWS",
        }
    }
}

/// Renders the full native themed Dossier or Article Reader modal when `telemetry.dossier_open` is true.
#[allow(clippy::too_many_arguments)]
pub fn draw_dossier_modal(
    ctx: &Context,
    telemetry: &mut TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    theme: StyleTheme,
    now: DateTime<Utc>,
    hud_w: f32,
    hud_h: f32,
    action: &mut HudAction,
) -> bool {
    if !telemetry.dossier_open {
        return false;
    }
    let Some(sel) = telemetry.selected.clone() else {
        telemetry.dossier_open = false;
        return false;
    };

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        telemetry.dossier_open = false;
        return false;
    }

    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(hud_w, hud_h));
    // Transparent click-outside-to-dismiss catcher: never dims the globe/HUD behind the reader,
    // and modal is explicitly raised above it via `ctx.move_to_top(...)` below.
    Area::new(Id::new("terra_dossier_backdrop"))
        .fixed_pos(Pos2::ZERO)
        .order(Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            if resp.clicked() {
                telemetry.dossier_open = false;
            }
        });

    let is_article = matches!(sel, SelectedTarget::NewsItem(_));
    let modal_w = if is_article {
        (hud_w * 0.88).clamp(480.0, 880.0)
    } else {
        (hud_w * 0.90).clamp(500.0, 1080.0)
    };
    let modal_h = if is_article {
        (hud_h * 0.88).clamp(420.0, 760.0)
    } else {
        (hud_h * 0.88).clamp(440.0, 790.0)
    };

    let mut close_now = false;
    let mut switch_news_id: Option<String> = None;

    let modal_resp = Area::new(Id::new("terra_dossier_modal"))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .order(Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            let opaque_bg = Color32::from_rgba_unmultiplied(pal.bg.r(), pal.bg.g(), pal.bg.b(), 252);
            Frame::new()
                .fill(opaque_bg)
                .stroke(Stroke::new(1.5_f32, pal.accent))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 2,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
                })
                .corner_radius(CornerRadius::same(2))
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_width(modal_w);
                    ui.set_min_height(modal_h);
                    ui.set_max_height(modal_h);

                    if let SelectedTarget::NewsItem(ref news_id) = sel {
                        draw_article_reader_body(
                            ui,
                            news_id,
                            telemetry,
                            pal,
                            modal_h,
                            &mut close_now,
                            &mut switch_news_id,
                            action,
                        );
                    } else {
                        draw_engineering_dossier_body(
                            ui,
                            &sel,
                            telemetry,
                            geo,
                            pal,
                            theme,
                            now,
                            modal_w,
                            modal_h,
                            &mut close_now,
                            action,
                        );
                    }
                });
        });
    ctx.move_to_top(modal_resp.response.layer_id);

    if let Some(next_id) = switch_news_id {
        telemetry.selected = Some(SelectedTarget::NewsItem(next_id.clone()));
        action.fetch_news_detail = Some(next_id);
    }
    if close_now {
        telemetry.dossier_open = false;
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn draw_article_reader_body(
    ui: &mut Ui,
    news_id: &str,
    telemetry: &TelemetryState,
    pal: &HudPalette,
    modal_h: f32,
    close_now: &mut bool,
    switch_news_id: &mut Option<String>,
    action: &mut HudAction,
) {
    let Some(item) = telemetry.news_items.iter().find(|n| n.id == news_id) else {
        ui.label("Article no longer in live buffer.");
        return;
    };

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("INTELLIGENCE // FULL ARTICLE READER")
                .font(FontId::monospace(11.5_f32))
                .color(pal.accent_bright)
                .strong(),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    Button::new(RichText::new("[×] CLOSE").font(FontId::monospace(9.5_f32)).color(pal.text))
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim)),
                )
                .clicked()
            {
                *close_now = true;
            }
        });
    });
    ui.separator();

    let scroll_h = (modal_h - 92.0_f32).max(200.0_f32);
    let corroborating = find_corroborating_news(item, &telemetry.news_items);

    ScrollArea::vertical()
        .id_salt("terra_article_reader_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            let col_w = avail_w.min(680.0_f32);
            let side_pad = ((avail_w - col_w) * 0.5).max(4.0);
            ui.horizontal(|ui| {
                ui.add_space(side_pad);
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing.y = 8.0_f32;

                    ui.horizontal_wrapped(|ui| {
                        let cat_txt = if item.is_military_related { "MILITARY & DEFENSE" } else { "WORLD INTELLIGENCE" };
                        let cat_col = if item.is_military_related { pal.err } else { pal.warn };
                        ui.label(RichText::new(cat_txt).font(FontId::monospace(9.5_f32)).color(cat_col).strong());
                        ui.label(RichText::new("·").color(pal.text_dim));
                        ui.label(RichText::new(&item.source).font(FontId::monospace(10.0_f32)).color(pal.info).strong());
                        ui.label(RichText::new("·").color(pal.text_dim));
                        ui.label(RichText::new(item.time_utc.format("%Y-%m-%d %H:%M UTC").to_string()).font(FontId::monospace(9.5_f32)).color(pal.text_dim));
                        ui.label(RichText::new("·").color(pal.text_dim));
                        let prec_col = match item.location_precision {
                            LocationPrecision::Street | LocationPrecision::Landmark => pal.ok,
                            LocationPrecision::City => pal.info,
                            _ => pal.text_dim,
                        };
                        ui.label(RichText::new(item.location_precision.label()).font(FontId::monospace(9.0_f32)).color(prec_col).strong());
                    });

                    ui.label(RichText::new(&item.title).font(FontId::proportional(22.0_f32)).color(pal.accent_bright).strong());

                    let loc_line = match &item.street_address {
                        Some(addr) => format!("PINNED LOCATION: {}  ({:.5}°, {:.5}°)", addr, item.lat_deg, item.lon_deg),
                        None => format!("REGION: {}  ({:.4}°, {:.4}°)", item.region_label, item.lat_deg, item.lon_deg),
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&loc_line).font(FontId::monospace(9.5_f32)).color(pal.text));
                        if ui.small_button("COPY").on_hover_text("Copy coordinates").clicked() {
                            ui.ctx().copy_text(format!("{:.5}, {:.5}", item.lat_deg, item.lon_deg));
                        }
                    });

                    if !corroborating.is_empty() {
                        Frame::new()
                            .fill(pal.bg_deep)
                            .stroke(Stroke::new(1.0_f32, pal.border_dim))
                            .corner_radius(CornerRadius::same(2))
                            .inner_margin(Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(format!("CORROBORATING COVERAGE ({} SOURCES):", corroborating.len() + 1)).font(FontId::monospace(8.8_f32)).color(pal.accent_bright).strong());
                                    for other in &corroborating {
                                        let chip = Button::new(RichText::new(format!("{} · {}", other.source, other.time_utc.format("%H:%M"))).font(FontId::monospace(8.5_f32)).color(pal.info))
                                            .fill(pal.bg)
                                            .stroke(Stroke::new(1.0_f32, pal.border_dim));
                                        if ui.add(chip).on_hover_text(&other.title).clicked() {
                                            *switch_news_id = Some(other.id.clone());
                                        }
                                    }
                                });
                            });
                    }

                    ui.separator();

                    if let Some(body) = &item.article_body {
                        ui.label(RichText::new("FULL PARSED EDITORIAL TEXT (NATIVE READER)").font(FontId::monospace(8.5_f32)).color(pal.ok).strong());
                        for para in body.split("\n\n") {
                            ui.label(RichText::new(para).font(FontId::proportional(15.5_f32)).color(pal.text));
                            ui.add_space(4.0_f32);
                        }
                    } else {
                        let status_hdr = if item.article_fetching {
                            "SYNCING FULL ARTICLE BODY..."
                        } else {
                            "WIRE DISPATCH SUMMARY (FULL EDITORIAL TEXT NOT EMBEDDED)"
                        };
                        ui.label(RichText::new(status_hdr).font(FontId::monospace(8.8_f32)).color(pal.info).strong());
                        if !item.summary.is_empty() {
                            ui.label(RichText::new(&item.summary).font(FontId::proportional(16.0_f32)).color(pal.text));
                        }
                    }
                });
            });
        });

    ui.separator();
    ui.horizontal(|ui| {
        let pin_lbl = match item.location_precision {
            LocationPrecision::Street | LocationPrecision::Landmark => "FLY TO EVENT LOCATION (1.8 km)",
            LocationPrecision::City => "FLY TO CITY & LOAD STREET MAP",
            _ => "FLY TO EVENT REGION",
        };
        if ui
            .add(
                Button::new(RichText::new(pin_lbl).font(FontId::monospace(9.5_f32)).color(pal.accent_bright).strong())
                    .fill(pal.bg_active)
                    .stroke(Stroke::new(1.0_f32, pal.accent))
                    .min_size(Vec2::new(0.0, 26.0)),
            )
            .clicked()
        {
            action.fly_to = Some(SelectedTarget::NewsItem(item.id.clone()));
            action.fetch_news_detail = Some(item.id.clone());
            *close_now = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !item.url.is_empty() && (item.url.starts_with("https://") || item.url.starts_with("http://")) {
                ui.hyperlink_to(RichText::new("OPEN ORIGINAL SOURCE ↗").font(FontId::monospace(9.5_f32)).color(pal.info), &item.url);
            }
        });
    });
}

fn target_coords(sel: &SelectedTarget, telemetry: &TelemetryState, now: DateTime<Utc>) -> Option<(f64, f64)> {
    match sel {
        SelectedTarget::PowerPlant(id) => telemetry.power_plants.iter().find(|p| &p.id == id).map(|p| (p.lat_deg, p.lon_deg)),
        SelectedTarget::Aircraft(icao) => telemetry.aircraft.iter().find(|a| &a.icao24 == icao).map(|a| {
            let (lat, lon, _) = a.current_position(now);
            (lat, lon)
        }),
        SelectedTarget::Ship(mmsi) => telemetry.ships.get(mmsi).map(|s| (s.lat_deg, s.lon_deg)),
        SelectedTarget::Datacenter(id) => telemetry.datacenters.iter().find(|d| &d.id == id).map(|d| (d.lat_deg, d.lon_deg)),
        SelectedTarget::WeatherStation(id) => telemetry.weather_stations.iter().find(|s| &s.icao_id == id).map(|s| (s.lat_deg, s.lon_deg)),
        SelectedTarget::FinancialHub(id) => telemetry.financial_hubs.iter().find(|h| &h.id == id).map(|h| (h.lat_deg, h.lon_deg)),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_engineering_dossier_body(
    ui: &mut Ui,
    sel: &SelectedTarget,
    telemetry: &mut TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    theme: StyleTheme,
    now: DateTime<Utc>,
    modal_w: f32,
    modal_h: f32,
    close_now: &mut bool,
    action: &mut HudAction,
) {
    let (category, title, status_txt, status_col) = dossier_header_info(sel, telemetry, now, pal);
    let coords = target_coords(sel, telemetry, now);

    // Sticky Header
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("ENGINEERING DOSSIER // {category}"))
                .font(FontId::monospace(11.5_f32))
                .color(pal.accent_bright)
                .strong(),
        );
        ui.add_space(10.0_f32);
        ui.label(
            RichText::new(format!("● {status_txt}"))
                .font(FontId::monospace(9.5_f32))
                .color(status_col)
                .strong(),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    Button::new(RichText::new("[×] CLOSE").font(FontId::monospace(9.5_f32)).color(pal.text))
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim)),
                )
                .clicked()
            {
                *close_now = true;
            }
            if ui
                .add(
                    Button::new(RichText::new("[FLY TO SITE]").font(FontId::monospace(9.5_f32)).color(pal.accent_bright).strong())
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.accent)),
                )
                .clicked()
            {
                action.fly_to = Some(sel.clone());
                *close_now = true;
            }
            if let Some((lat, lon)) = coords {
                let coord_txt = format!("{lat:.4}, {lon:.4}");
                if ui
                    .add(
                        Button::new(RichText::new("COPY COORDS").font(FontId::monospace(8.5_f32)).color(pal.info))
                            .fill(pal.bg_deep)
                            .stroke(Stroke::new(1.0_f32, pal.border_dim)),
                    )
                    .on_hover_text(format!("Copy {coord_txt}"))
                    .clicked()
                {
                    ui.ctx().copy_text(coord_txt);
                }
            }
        });
    });

    ui.label(RichText::new(title).font(FontId::proportional(19.0_f32)).color(pal.text).strong());

    // Tab Selector Bar
    let tab_id = Id::new("terra_dossier_active_tab");
    let mut tab = ui.ctx().data_mut(|d| d.get_temp::<DossierTab>(tab_id).unwrap_or(DossierTab::Overview));
    ui.add_space(4.0_f32);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0_f32;
        for t in [
            DossierTab::Overview,
            DossierTab::Blueprint3D,
            DossierTab::ViewBelow,
            DossierTab::SystemsSchematic,
            DossierTab::LiveAndNews,
        ] {
            let active = tab == t;
            let btn = Button::new(
                RichText::new(t.label())
                    .font(FontId::monospace(9.0_f32))
                    .color(if active { pal.accent_bright } else { pal.text_dim })
                    .strong(),
            )
            .fill(if active { pal.bg_active } else { pal.bg_deep })
            .stroke(Stroke::new(if active { 1.3_f32 } else { 0.8_f32 }, if active { pal.accent } else { pal.border_dim }))
            .corner_radius(CornerRadius::same(2));
            if ui.add(btn).clicked() {
                tab = t;
            }
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(tab_id, tab));
    ui.separator();

    let scroll_h = (modal_h - 134.0_f32).max(200.0_f32);
    let wf_model = resolve_target_wireframe(sel, telemetry);
    let single_col = modal_w < 760.0;

    ScrollArea::vertical()
        .id_salt("terra_eng_dossier_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0_f32;

            match tab {
                DossierTab::Overview => {
                    if single_col {
                        if let Some(model) = &wf_model {
                            draw_wireframe_viewport(
                                ui, &format!("modal_{sel:?}"), model, pal, theme,
                                telemetry.elapsed_sec, Vec2::new(modal_w - 28.0, 290.0), true,
                            );
                        }
                        draw_dossier_specs_column(ui, sel, telemetry, geo, pal, now);
                    } else {
                        let left_w = (modal_w * 0.56).clamp(340.0, 620.0);
                        let right_w = (modal_w - left_w - 28.0).max(220.0);
                        ui.horizontal_top(|ui| {
                            if let Some(model) = &wf_model {
                                ui.vertical(|ui| {
                                    ui.set_width(left_w);
                                    draw_wireframe_viewport(
                                        ui, &format!("modal_{sel:?}"), model, pal, theme,
                                        telemetry.elapsed_sec, Vec2::new(left_w, 350.0), true,
                                    );
                                });
                                ui.add_space(10.0_f32);
                            }
                            ui.vertical(|ui| {
                                ui.set_width(if wf_model.is_some() { right_w } else { modal_w - 16.0 });
                                draw_dossier_specs_column(ui, sel, telemetry, geo, pal, now);
                            });
                        });
                    }
                    if let SelectedTarget::Aircraft(icao) = sel {
                        if let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == icao) {
                            draw_flightaware_card(ui, ac, telemetry, pal, now);
                        }
                    } else {
                        draw_dossier_lower_panels(ui, sel, telemetry, geo, pal, now);
                    }
                }
                DossierTab::Blueprint3D => {
                    if let Some(model) = &wf_model {
                        let vp_w = (modal_w - 24.0).max(320.0);
                        let vp_h = (scroll_h - 86.0).clamp(260.0, 520.0);
                        draw_wireframe_viewport(
                            ui, &format!("modal_full_{sel:?}"), model, pal, theme,
                            telemetry.elapsed_sec, Vec2::new(vp_w, vp_h), true,
                        );
                        Frame::new()
                            .fill(pal.bg_deep)
                            .stroke(Stroke::new(1.0_f32, pal.border_dim))
                            .corner_radius(CornerRadius::same(2))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(format!("PROVENANCE: {}", model.provenance_label)).font(FontId::monospace(9.0_f32)).color(pal.accent_bright).strong());
                                    ui.label(RichText::new("·").color(pal.text_dim));
                                    ui.label(RichText::new(&model.subtitle).font(FontId::monospace(9.0_f32)).color(pal.text));
                                    if let Some(geo_m) = &model.surface_geo {
                                        ui.label(RichText::new("·").color(pal.text_dim));
                                        ui.label(RichText::new(format!("{} TRIS · {} EDGES · {:.0}m SPAN", geo_m.triangles.len(), geo_m.edges.len(), geo_m.scale_meters)).font(FontId::monospace(8.8_f32)).color(pal.info));
                                        ui.label(RichText::new("·").color(pal.text_dim));
                                        ui.label(RichText::new(geo_m.provenance.reference_note()).font(FontId::monospace(8.4_f32)).color(pal.text_dim));
                                    }
                                });
                            });
                    } else {
                        ui.label(RichText::new("No 3D blueprint available for this target class.").font(FontId::monospace(10.0)).color(pal.text_dim));
                    }
                }
                DossierTab::ViewBelow => {
                    if let Some(nt) = crate::nadir_view::resolve_nadir_target(sel, telemetry, geo, now) {
                        let vp_w = (modal_w - 24.0).max(320.0);
                        let vp_h = (scroll_h - 46.0).clamp(280.0, 520.0);
                        let req = crate::nadir_view::draw_nadir_viewport(
                            ui,
                            &format!("modal_nadir_{sel:?}"),
                            nt,
                            telemetry,
                            pal,
                            now,
                            Vec2::new(vp_w, vp_h),
                            None,
                            false,
                            None,
                        );
                        action.nadir_fetch = Some(req);
                    } else {
                        ui.label(RichText::new("Nadir optical view unavailable for this target.").font(FontId::monospace(10.0)).color(pal.text_dim));
                    }
                }
                DossierTab::SystemsSchematic => {
                    draw_detailed_system_schematic(ui, sel, telemetry, pal);
                    draw_dossier_lower_panels(ui, sel, telemetry, geo, pal, now);
                    if let SelectedTarget::Aircraft(icao) = sel {
                        if let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == icao) {
                            draw_flightaware_card(ui, ac, telemetry, pal, now);
                        }
                    }
                }
                DossierTab::LiveAndNews => {
                    if let SelectedTarget::Satellite(id) = sel {
                        if *id == ISS_NORAD_ID {
                            draw_iss_live_video_card(ui, pal);
                            draw_iss_updates_panel(ui, telemetry, pal);
                            draw_iss_crew_and_docking_panels(ui, telemetry, pal);
                        }
                    }
                    if let SelectedTarget::Aircraft(icao) = sel {
                        if let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == icao) {
                            draw_flightaware_card(ui, ac, telemetry, pal, now);
                        }
                    }
                    if let Some((lat, lon)) = coords {
                        Frame::new()
                            .fill(pal.bg_deep)
                            .stroke(Stroke::new(1.0_f32, pal.border_dim))
                            .corner_radius(CornerRadius::same(2))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("NEARBY LIVE INTELLIGENCE & NEWS (< 800 km)").font(FontId::monospace(9.6_f32)).color(pal.accent_bright).strong());
                                let nearby = find_nearby_news(lat, lon, &telemetry.news_items, 800.0);
                                if nearby.is_empty() {
                                    ui.label(RichText::new("No live wire dispatches within 800 km of this site.").font(FontId::monospace(9.2_f32)).color(pal.text_dim));
                                } else {
                                    for (item, dist) in nearby {
                                        ui.separator();
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(format!("{:.0} km · {}", dist, item.source)).font(FontId::monospace(8.5_f32)).color(pal.info).strong());
                                            ui.label(RichText::new(item.time_utc.format("%Y-%m-%d %H:%M UTC").to_string()).font(FontId::monospace(8.2_f32)).color(pal.text_dim));
                                        });
                                        ui.label(RichText::new(&item.title).font(FontId::proportional(13.0_f32)).color(pal.text));
                                    }
                                }
                            });
                    }
                    if let SelectedTarget::PowerPlant(id) = sel {
                        if let Some(p) = telemetry.power_plants.iter().find(|p| &p.id == id) {
                            if let Some(ref summary) = p.wiki_summary {
                                Frame::new()
                                    .fill(pal.bg_deep)
                                    .stroke(Stroke::new(1.0_f32, pal.border_dim))
                                    .corner_radius(CornerRadius::same(2))
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(RichText::new("FACILITY BRIEF // WIKIMEDIA").font(FontId::monospace(9.4_f32)).color(pal.accent_bright).strong());
                                        ui.add_space(3.0_f32);
                                        ui.label(RichText::new(summary).font(FontId::proportional(12.5_f32)).color(pal.text));
                                    });
                            }
                            if let Some((sen, dist_km)) = nearest_safecast_sensor(p.lat_deg, p.lon_deg, &telemetry.radiation_sensors) {
                                Frame::new()
                                    .fill(pal.bg_deep)
                                    .stroke(Stroke::new(1.0_f32, pal.border_dim))
                                    .corner_radius(CornerRadius::same(2))
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        dossier_kv(ui, "NEAREST SAFECAST MONITOR", &format!("{:.3} µSv/h ({:.0} km · {})", sen.usv_h, dist_km, sen.location_name), if sen.usv_h >= 0.35 { pal.warn } else { pal.ok }, pal);
                                    });
                            }
                        }
                    }
                }
            }
        });
}

fn dossier_header_info(
    sel: &SelectedTarget,
    telemetry: &TelemetryState,
    now: DateTime<Utc>,
    pal: &HudPalette,
) -> (&'static str, String, String, Color32) {
    match sel {
        SelectedTarget::PowerPlant(id) => {
            if let Some(p) = telemetry.power_plants.iter().find(|p| &p.id == id) {
                let col = if p.status.eq_ignore_ascii_case("Operating") { pal.ok } else { pal.warn };
                (
                    if p.kind == PowerPlantKind::Nuclear { "NUCLEAR POWER STATION" } else { "MEGA POWER FACILITY" },
                    format!("{} — {} ({} MW)", p.name, p.country, p.capacity_mw),
                    p.status.to_ascii_uppercase(),
                    col,
                )
            } else {
                ("POWER FACILITY", "Unknown".into(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::Aircraft(icao) => {
            if let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == icao) {
                let cs = if ac.callsign.is_empty() { ac.icao24.clone() } else { ac.callsign.clone() };
                (
                    if ac.is_military { "MILITARY AIRFRAME" } else { "COMMERCIAL AIRCRAFT" },
                    format!("{} ({})", cs, ac.icao24.to_ascii_uppercase()),
                    if ac.on_ground { "ON GROUND".into() } else { "AIRBORNE".into() },
                    if ac.is_military { pal.err } else { pal.ok },
                )
            } else {
                ("AIRCRAFT", icao.clone(), "LOST".into(), pal.text_dim)
            }
        }
        SelectedTarget::Datacenter(id) => {
            if let Some(d) = telemetry.datacenters.iter().find(|d| &d.id == id) {
                ("TIER-1 DATACENTER", format!("{} — {}, {}", d.name, d.city, d.country), "PEERINGDB LIVE".into(), pal.net_col)
            } else {
                ("DATACENTER", id.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::WeatherStation(id) => {
            if let Some(s) = telemetry.weather_stations.iter().find(|s| &s.icao_id == id) {
                ("METAR WEATHER STATION", format!("{} ({})", s.name, s.icao_id), s.flight_cat.clone(), pal.info)
            } else {
                ("WEATHER STATION", id.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::Ship(mmsi) => {
            if let Some(s) = telemetry.ships.get(mmsi) {
                ("MARITIME VESSEL", format!("{} (MMSI {})", s.name, s.mmsi), "AIS LIVE".into(), pal.ship_col)
            } else {
                ("VESSEL", mmsi.to_string(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::Satellite(id) => {
            if let Some(s) = telemetry.find_satellite(*id) {
                ("ORBITAL SPACECRAFT", format!("{} (NORAD {})", s.name, s.norad_id), "SGP4 LIVE".into(), pal.accent_bright)
            } else {
                ("SPACECRAFT", format!("NORAD {id}"), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::FinancialHub(id) => {
            if let Some(h) = telemetry.financial_hubs.iter().find(|h| &h.id == id) {
                let st = if h.is_central_bank { "CENTRAL BANK" } else if h.is_market_open(now) { "MARKET OPEN" } else { "MARKET CLOSED" };
                ("FINANCIAL HUB", format!("{} ({})", h.name, h.mic), st.into(), if h.is_market_open(now) { pal.ok } else { pal.warn })
            } else {
                ("FINANCIAL HUB", id.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::NearEarthObject(id) => {
            if let Some(n) = telemetry.near_earth_objects.iter().find(|n| &n.id == id) {
                ("NEAR-EARTH ASTEROID", n.name.clone(), if n.hazardous { "HAZARDOUS PHA".into() } else { "MONITORED NEO".into() }, if n.hazardous { pal.err } else { pal.warn })
            } else {
                ("NEO", id.clone(), "TRACKED".into(), pal.warn)
            }
        }
        SelectedTarget::Train(id) => {
            if let Some(tr) = telemetry.trains.iter().find(|t| &t.id == id) {
                let st = if tr.delay_secs.unwrap_or(0) >= 300 {
                    format!("DELAY +{}m", tr.delay_secs.unwrap_or(0) / 60)
                } else {
                    "ON SCHEDULE".into()
                };
                let col = if tr.delay_secs.unwrap_or(0) >= 300 { pal.warn } else { pal.ok };
                (
                    "LIVE RAIL SERVICE",
                    format!("{} · {} ({})", tr.number, tr.route_name, tr.country),
                    st,
                    col,
                )
            } else {
                ("LIVE RAIL", id.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::RailStatus(id) => {
            if let Some(rs) = telemetry.rail_statuses.iter().find(|r| &r.id == id) {
                let col = if rs.severity <= 6 { pal.err } else if rs.severity < 10 { pal.warn } else { pal.ok };
                ("RAIL LINE STATUS", rs.line_name.clone(), rs.status_desc.to_ascii_uppercase(), col)
            } else {
                ("RAIL LINE STATUS", id.clone(), "UNKNOWN".into(), pal.text_dim)
            }
        }
        SelectedTarget::WeatherBalloon(id) => {
            if let Some(b) = telemetry.weather_balloons.iter().find(|b| &b.id == id) {
                let st = if b.burst_detected || b.vel_v_mps < -1.5 { "DESCENDING" } else { "ASCENDING" };
                ("STRATOSPHERIC RADIOSONDE", format!("{} ({})", b.serial, b.sonde_type), st.into(), pal.info)
            } else {
                ("WEATHER BALLOON", id.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::AirportDelay(iata) => {
            if let Some(d) = telemetry.airport_delays.iter().find(|d| &d.iata == iata) {
                let col = if d.is_ground_stop { pal.err } else { pal.warn };
                ("FAA NAS STATUS", format!("{} — {}", d.iata, d.airport_name), d.program_type.clone(), col)
            } else {
                ("FAA NAS STATUS", iata.clone(), "CLEAR".into(), pal.ok)
            }
        }
        SelectedTarget::TideGauge(code) => {
            if let Some(tg) = telemetry.tide_gauges.iter().find(|t| &t.code == code) {
                ("IOC SEA-LEVEL GAUGE", format!("{} ({})", tg.location, tg.country), tg.status.to_ascii_uppercase(), pal.info)
            } else {
                ("TIDE GAUGE", code.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::Chokepoint(id) => {
            if let Some(cp) = telemetry.chokepoints.iter().find(|c| &c.id == id) {
                let col = if cp.stress_norm > 0.65 { pal.err } else if cp.stress_norm > 0.35 { pal.warn } else { pal.ok };
                ("MARITIME CHOKEPOINT", cp.name.clone(), format!("OBS {}", cp.obs_date), col)
            } else {
                ("CHOKEPOINT", id.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::RiverFlood(id) => {
            if let Some(rf) = telemetry.river_floods.iter().find(|f| &f.id == id) {
                let col = if rf.severity_norm > 0.65 { pal.err } else if rf.severity_norm > 0.35 { pal.warn } else { pal.info };
                ("RIVER HYDROLOGY", format!("{} ({})", rf.river_name, rf.basin), format!("{:.2}× BASELINE", rf.ratio), col)
            } else {
                ("RIVER GAUGE", id.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::GridNode(id) => {
            if let Some(gn) = telemetry.grid_nodes.iter().find(|n| &n.id == id) {
                let col = if gn.severity_norm > 0.65 { pal.err } else if gn.severity_norm > 0.35 { pal.warn } else { pal.ok };
                (gn.kind.label(), gn.title.clone(), gn.region.clone(), col)
            } else {
                ("GRID / NET NODE", id.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::DeepSpaceEvent(id) => {
            if let Some(ds) = telemetry.deep_space_events.iter().find(|e| &e.id == id) {
                let col = if ds.status_badge == "RETRACTED" { pal.text_dim } else { pal.accent_bright };
                (ds.kind.label(), ds.name.clone(), ds.status_badge.clone(), col)
            } else {
                ("DEEP SPACE EVENT", id.clone(), "CATALOG".into(), pal.text_dim)
            }
        }
        SelectedTarget::Humanitarian(id) => {
            if let Some(hu) = telemetry.humanitarian_alerts.iter().find(|h| &h.id == id) {
                ("HUMANITARIAN / HEALTH", hu.title.clone(), hu.source_kind.clone(), pal.warn)
            } else {
                ("HUMANITARIAN", id.clone(), "ACTIVE".into(), pal.text_dim)
            }
        }
        SelectedTarget::GroundActivity(id) => {
            if let Some(ga) = telemetry.ground_activities.iter().find(|a| &a.id == id) {
                (ga.kind.label(), ga.title.clone(), if ga.is_delayed { "DELAYED".into() } else { "REPORTED".into() }, pal.info)
            } else {
                ("GROUND ACTIVITY", id.clone(), "OFFLINE".into(), pal.text_dim)
            }
        }
        SelectedTarget::BioSighting(id) => {
            if let Some(bs) = telemetry.bio_sightings.iter().find(|b| &b.id == id) {
                ("BIOSPHERE OBSERVATION", format!("{} ({})", bs.common_name, bs.species_name), bs.source.clone(), pal.ok)
            } else {
                ("BIOSPHERE", id.clone(), "RECORDED".into(), pal.text_dim)
            }
        }
        _ => ("TARGET DOSSIER", format!("{sel:?}"), "ACTIVE".into(), pal.accent),
    }
}

fn dossier_kv(ui: &mut Ui, k: &str, v: &str, col: Color32, pal: &HudPalette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(k).font(FontId::monospace(9.4_f32)).color(pal.text_dim));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let resp = ui.label(RichText::new(v).font(FontId::monospace(9.8_f32)).color(col).strong());
            if resp.on_hover_text("Click to copy value").interact(Sense::click()).clicked() {
                ui.ctx().copy_text(v.to_string());
            }
        });
    });
}

fn draw_dossier_specs_column(
    ui: &mut Ui,
    sel: &SelectedTarget,
    telemetry: &TelemetryState,
    _geo: &GeoDataset,
    pal: &HudPalette,
    now: DateTime<Utc>,
) {
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0_f32;
            ui.label(RichText::new("TECHNICAL SPECIFICATIONS").font(FontId::monospace(10.0_f32)).color(pal.accent_bright).strong());
            ui.separator();
            match sel {
                SelectedTarget::PowerPlant(id) => {
                    if let Some(p) = telemetry.power_plants.iter().find(|p| &p.id == id) {
                        dossier_kv(ui, "NAMEPLATE CAPACITY", &format!("{} MWe ({:.2} GW)", p.capacity_mw, p.capacity_mw as f32 / 1000.0), pal.ok, pal);
                        dossier_kv(ui, "SITE SLUG / ID", p.site_slug, pal.text_dim, pal);
                        dossier_kv(ui, "REACTORS / UNITS", &format!("{}", p.reactors_or_units), pal.accent_bright, pal);
                        dossier_kv(ui, "OPERATOR", if p.operator.is_empty() { "--" } else { &p.operator }, pal.info, pal);
                        if p.commissioned_year > 0 {
                            dossier_kv(ui, "COMMISSIONED", &format!("{}", p.commissioned_year), pal.text, pal);
                        }
                        if p.kind == PowerPlantKind::Nuclear {
                            let prof = nuclear_reactor_tech_profile(p);
                            dossier_kv(ui, "REACTOR MODEL", &prof.design_label, pal.accent_bright, pal);
                            dossier_kv(ui, "THERMAL OUTPUT", &format!("{} MWt", prof.thermal_mwt), pal.warn, pal);
                            dossier_kv(ui, "COOLING SYSTEM", &prof.cooling_system, pal.info, pal);
                            dossier_kv(ui, "COOLING WATER BODY", &prof.cooling_body, pal.text, pal);
                            dossier_kv(ui, "PRIMARY COOLANT", prof.coolant, pal.text, pal);
                            dossier_kv(ui, "CONTAINMENT", prof.containment, pal.text_dim, pal);
                        } else {
                            dossier_kv(ui, "TECHNOLOGY", &p.reactor_model, pal.info, pal);
                            dossier_kv(ui, "WATER / SITE CONTEXT", &p.cooling_body, pal.text, pal);
                        }
                        if let Some(pct) = p.live_power_pct {
                            let src = p.live_source_tag.as_deref().unwrap_or("LIVE");
                            let mw_txt = p
                                .live_output_mw
                                .map(|mw| format!("{pct:.0}% ({mw:.0} MW · {src})"))
                                .unwrap_or_else(|| format!("{pct:.0}% ({src})"));
                            let col = if pct >= 80.0 { pal.ok } else if pct > 0.0 { pal.warn } else { pal.err };
                            dossier_kv(ui, "LIVE REACTOR POWER", &mw_txt, col, pal);
                        } else if let Some(mw) = p.live_output_mw {
                            let src = p.live_source_tag.as_deref().unwrap_or("LIVE");
                            dossier_kv(ui, "LIVE GRID OUTPUT", &format!("{mw:.0} MW ({src})"), pal.ok, pal);
                        }
                        if let Some(gco2) = p.live_grid_carbon_gco2 {
                            let col = if gco2 < 120.0 { pal.ok } else if gco2 < 260.0 { pal.warn } else { pal.err };
                            dossier_kv(ui, "GRID CARBON INTENSITY", &format!("{gco2:.0} gCO₂/kWh"), col, pal);
                        }
                        if let Some(ren) = p.live_renewable_pct {
                            let src = p.live_source_tag.as_deref().unwrap_or("Energy-Charts");
                            dossier_kv(ui, "REGIONAL GRID RENEW %", &format!("{ren:.1}% ({src})"), pal.ok, pal);
                        }
                        if let Some(ws) = p.live_site_wind_mps {
                            dossier_kv(ui, "SITE WIND SPEED", &format!("{ws:.1} m/s ({:.0} kt)", ws * 1.943_84), pal.info, pal);
                        }
                        if let Some(irr) = p.live_site_irradiance_wm2 {
                            dossier_kv(ui, "SOLAR IRRADIANCE", &format!("{irr:.0} W/m²"), pal.warn, pal);
                        }
                        dossier_kv(ui, "COORDINATES", &format!("{:.4}°, {:.4}°", p.lat_deg, p.lon_deg), pal.text_dim, pal);
                    }
                }
                SelectedTarget::Aircraft(icao) => {
                    if let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == icao) {
                        let (lat, lon, alt_m) = ac.current_position(now);
                        let enrich = telemetry.aircraft_enrichment.get(icao);
                        let spec = lookup_aircraft_spec(&ac.aircraft_type);
                        dossier_kv(ui, "AIRFRAME", spec.map(|s| s.model).or_else(|| enrich.map(|e| e.model.as_str()).filter(|s| !s.is_empty())).unwrap_or(&ac.aircraft_type), pal.accent_bright, pal);
                        dossier_kv(ui, "OPERATOR", enrich.map(|e| e.owner_operator.as_str()).filter(|s| !s.is_empty()).unwrap_or(&ac.origin_country), pal.info, pal);
                        dossier_kv(ui, "REGISTRATION", if !ac.registration.is_empty() { &ac.registration } else { enrich.map(|e| e.registration.as_str()).unwrap_or("--") }, pal.text, pal);
                        dossier_kv(ui, "ICAO TYPE", &ac.aircraft_type, pal.text, pal);
                        let alt_label = if ac.on_ground { "ON GROUND".to_string() } else { format!("{:.0} ft ({:.0} m)", alt_m * 3.280_84, alt_m) };
                        dossier_kv(ui, "ALTITUDE", &alt_label, pal.ok, pal);
                        dossier_kv(ui, "GROUND SPEED", &format!("{:.0} kt ({:.0} km/h)", ac.velocity_mps / 0.514_444, ac.velocity_mps * 3.6), pal.text, pal);
                        if let Some(s) = spec {
                            dossier_kv(ui, "CLASS / CAPACITY", &format!("{} · {}", s.role, s.pax_estimate), pal.text_dim, pal);
                        }
                        if let Some(e) = enrich.filter(|e| !e.route_str.is_empty()) {
                            dossier_kv(ui, "ROUTE", &e.route_str, pal.warn, pal);
                        }
                        dossier_kv(ui, "POSITION", &format!("{:.4}°, {:.4}°", lat, lon), pal.text_dim, pal);
                    }
                }
                SelectedTarget::Datacenter(id) => {
                    if let Some(d) = telemetry.datacenters.iter().find(|d| &d.id == id) {
                        dossier_kv(ui, "OPERATOR", if d.operator.is_empty() { "PeeringDB Facility" } else { &d.operator }, pal.accent_bright, pal);
                        dossier_kv(ui, "LOCALITY", &format!("{}, {}", d.city, d.country), pal.text, pal);
                        dossier_kv(ui, "CONNECTED ASNs", &format!("{}", d.net_count), pal.ok, pal);
                        dossier_kv(ui, "INTERNET EXCHANGES", &format!("{}", d.ix_count), pal.info, pal);
                        dossier_kv(ui, "CARRIERS", &format!("{}", d.carrier_count), pal.warn, pal);
                        dossier_kv(ui, "COORDINATES", &format!("{:.4}°, {:.4}°", d.lat_deg, d.lon_deg), pal.text_dim, pal);
                    }
                }
                SelectedTarget::WeatherStation(id) => {
                    if let Some(s) = telemetry.weather_stations.iter().find(|s| &s.icao_id == id) {
                        dossier_kv(ui, "ICAO / STATION", &format!("{} — {}", s.icao_id, s.name), pal.accent_bright, pal);
                        dossier_kv(ui, "FLIGHT CATEGORY", &s.flight_cat, pal.ok, pal);
                        dossier_kv(ui, "TEMPERATURE", &s.temp_c.map(|t| format!("{t:.1} °C")).unwrap_or_else(|| "--".into()), pal.warn, pal);
                        dossier_kv(ui, "DEWPOINT", &s.dewpoint_c.map(|t| format!("{t:.1} °C")).unwrap_or_else(|| "--".into()), pal.info, pal);
                        dossier_kv(ui, "WIND", &format!("{}° @ {} kt", s.wind_dir_deg.map(|d| format!("{d:03.0}")).unwrap_or_else(|| "VRB".into()), s.wind_speed_kt.map(|w| format!("{w:.0}")).unwrap_or_else(|| "--".into())), pal.text, pal);
                        dossier_kv(ui, "PRESSURE (QNH)", &s.pressure_hpa.map(|p| format!("{p:.1} hPa")).unwrap_or_else(|| "--".into()), pal.text, pal);
                        dossier_kv(ui, "VISIBILITY", &s.visibility_km.map(|v| format!("{v:.1} km")).unwrap_or_else(|| "--".into()), pal.text, pal);
                    }
                }
                SelectedTarget::Ship(mmsi) => {
                    if let Some(s) = telemetry.ships.get(mmsi) {
                        dossier_kv(ui, "VESSEL NAME", &s.name, pal.accent_bright, pal);
                        dossier_kv(ui, "MMSI / CALLSIGN", &format!("{} / {}", s.mmsi, s.callsign), pal.text, pal);
                        dossier_kv(ui, "TYPE / CLASS", &format!("AIS Code {} ({:?})", s.ship_type, s.category), pal.info, pal);
                        if let (Some(l), Some(b)) = (s.length_m, s.beam_m) {
                            dossier_kv(ui, "DIMENSIONS (AIS)", &format!("{}m × {}m", l, b), pal.ok, pal);
                        }
                        dossier_kv(ui, "SOG / COG", &format!("{:.1} kt  |  {:03.0}°", s.sog_knots, s.cog_deg), pal.ok, pal);
                        if !s.destination.is_empty() {
                            dossier_kv(ui, "DESTINATION", &s.destination, pal.warn, pal);
                        }
                        dossier_kv(ui, "POSITION", &format!("{:.4}°, {:.4}°", s.lat_deg, s.lon_deg), pal.text_dim, pal);
                    }
                }
                SelectedTarget::Satellite(id) => {
                    if let Some(s) = telemetry.find_satellite(*id) {
                        let is_iss = *id == ISS_NORAD_ID;
                        let orbits_per_day = if s.period_min > 1.0 { 1440.0 / s.period_min } else { 0.0 };
                        let r_earth_km = 6371.0_f64;
                        let horizon_rad = (r_earth_km / (r_earth_km + s.alt_km.max(1.0))).clamp(-1.0, 1.0).acos();
                        let footprint_km = r_earth_km * horizon_rad;
                        let sunlit = is_satellite_sunlit(s.lat_deg, s.lon_deg, s.alt_km, now);

                        dossier_kv(ui, "NORAD / COSPAR", &format!("{} / {}", s.norad_id, if s.intl_designator.is_empty() { "--" } else { &s.intl_designator }), pal.accent_bright, pal);
                        dossier_kv(ui, "CATEGORY", s.category.label(), pal.info, pal);
                        dossier_kv(ui, "ALTITUDE", &format!("{:.1} km ({:.1} mi)", s.alt_km, s.alt_km * 0.621_371), pal.ok, pal);
                        dossier_kv(ui, "ORBITAL VELOCITY", &format!("{:.2} km/s ({:.0} km/h)", s.speed_kms, s.speed_kms * 3600.0), pal.text, pal);
                        dossier_kv(ui, "INCLINATION / PERIOD", &format!("{:.2}° · {:.1} min ({:.2} rev/d)", s.inclination_deg, s.period_min, orbits_per_day), pal.text, pal);
                        dossier_kv(ui, "SUB-SATELLITE PT", &format!("{:.3}°, {:.3}°", s.lat_deg, s.lon_deg), pal.text_dim, pal);
                        dossier_kv(ui, "HORIZON FOOTPRINT", &format!("±{:.0} km radius", footprint_km), pal.info, pal);
                        dossier_kv(
                            ui,
                            "ILLUMINATION",
                            if sunlit { "ORBITAL DAYLIGHT" } else { "EARTH ECLIPSE" },
                            if sunlit { pal.warn } else { pal.info },
                            pal,
                        );
                        if let Some(dec) = telemetry.wave2.lookup_decay(*id) {
                            let dcol = if dec.risk_level == "IMMINENT" { pal.err } else { pal.warn };
                            let days_txt = dec.est_days_remaining.map(|d| format!(" (~{d:.0}d)")).unwrap_or_default();
                            dossier_kv(ui, "DECAY WATCH", &format!("{} · Perigee {:.0} km{days_txt}", dec.risk_level, dec.perigee_km), dcol, pal);
                        }
                        if is_iss {
                            ui.separator();
                            // Continuous human presence since Expedition 1 docking (2 Nov 2000 09:21 UTC)
                            let exp1_unix = 973_156_860_i64;
                            let crewed_days = ((now.timestamp() - exp1_unix) / 86_400).max(0);
                            let iss_crew_n = telemetry.wave2.astronauts.iter().filter(|a| !a.is_tiangong).count();
                            let docked_n = telemetry.wave2.dockings.iter().filter(|d| !d.departed && d.station.to_ascii_lowercase().contains("international")).count();
                            dossier_kv(ui, "CREWED CONTINUOUSLY", &format!("{crewed_days} days (since 2 Nov 2000)"), pal.ok, pal);
                            dossier_kv(
                                ui,
                                "CREW / DOCKED",
                                &format!(
                                    "{} ISS crew ({} total in orbit) · {} docked",
                                    if iss_crew_n > 0 { iss_crew_n.to_string() } else { "Syncing".into() },
                                    telemetry.wave2.astronauts.len(),
                                    docked_n
                                ),
                                pal.accent_bright,
                                pal,
                            );
                            dossier_kv(ui, "DIMENSIONS / MASS", "109 m × 73 m × 20 m · ~420,000 kg", pal.text, pal);
                            dossier_kv(ui, "PRESSURIZED VOL", "916 m³ (16 pressurized modules)", pal.text, pal);
                            dossier_kv(ui, "ELECTRICAL POWER", "240 kW peak (8× SAW + 6× iROSA)", pal.warn, pal);
                            dossier_kv(ui, "PARTNER AGENCIES", "NASA · Roscosmos · ESA · JAXA · CSA", pal.info, pal);
                            dossier_kv(ui, "ARISS / RF LINKS", "145.800 Voice · 145.825 APRS · 437.800 Rptr", pal.text_dim, pal);
                            let sw = &telemetry.space_weather;
                            let sp = &telemetry.wave2.swpc_particles;
                            let wind_txt = sw.solar_wind_kms.map(|w| format!("{w:.0} km/s")).unwrap_or_else(|| "--".into());
                            let f107_txt = if sp.f107_sfu > 0.0 { format!("{:.0} sfu", sp.f107_sfu) } else { "--".into() };
                            let xray_txt = if sw.xray_class.is_empty() { "--" } else { &sw.xray_class };
                            dossier_kv(
                                ui,
                                "LEO SPACE WEATHER",
                                &format!("Kp {:.1} · Wind {wind_txt} · F10.7 {f107_txt} · X-Ray {xray_txt}", telemetry.aurora.kp_index),
                                if telemetry.aurora.kp_index >= 5.0 { pal.warn } else { pal.ok },
                                pal,
                            );
                        }
                    }
                }
                SelectedTarget::Train(id) => {
                    if let Some(tr) = telemetry.trains.iter().find(|t| &t.id == id) {
                        let (lat, lon) = tr.current_position(now);
                        dossier_kv(ui, "TRAIN / ROUTE", &format!("{} · {}", tr.number, tr.route_name), pal.accent_bright, pal);
                        dossier_kv(ui, "OPERATOR", &format!("{} ({})", tr.operator, tr.country), pal.info, pal);
                        dossier_kv(ui, "CATEGORY", tr.category.label(), pal.text, pal);
                        dossier_kv(ui, "SPEED", &format!("{:.0} km/h", tr.speed_kmh), pal.ok, pal);
                        dossier_kv(ui, "HEADING", &format!("{:03.0}°", tr.heading_deg), pal.text, pal);
                        if let Some(d) = tr.delay_secs {
                            let d_col = if d >= 300 { pal.warn } else { pal.ok };
                            dossier_kv(ui, "SCHEDULE DELTA", &format!("{:+} min", d / 60), d_col, pal);
                        }
                        if let Some(ref dest) = tr.destination {
                            dossier_kv(ui, "DESTINATION", dest, pal.text, pal);
                        }
                        if let Some(ref nxt) = tr.next_stop {
                            dossier_kv(ui, "NEXT STOP", nxt, pal.info, pal);
                        }
                        dossier_kv(ui, "POSITION", &format!("{:.4}°, {:.4}°", lat, lon), pal.text_dim, pal);
                        dossier_kv(ui, "ATTRIBUTION", &tr.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::RailStatus(id) => {
                    if let Some(rs) = telemetry.rail_statuses.iter().find(|r| &r.id == id) {
                        dossier_kv(ui, "LINE", &rs.line_name, pal.accent_bright, pal);
                        dossier_kv(ui, "MODE", &rs.mode_name.to_ascii_uppercase(), pal.info, pal);
                        dossier_kv(ui, "STATUS", &rs.status_desc, if rs.severity < 10 { pal.warn } else { pal.ok }, pal);
                        if let Some(ref reason) = rs.reason {
                            dossier_kv(ui, "REASON", reason, pal.text, pal);
                        }
                        dossier_kv(ui, "ATTRIBUTION", &rs.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::WeatherBalloon(id) => {
                    if let Some(b) = telemetry.weather_balloons.iter().find(|b| &b.id == id) {
                        dossier_kv(ui, "SERIAL / TYPE", &format!("{} · {}", b.serial, b.sonde_type), pal.accent_bright, pal);
                        dossier_kv(ui, "ALTITUDE", &format!("{:.0} m ({:.1} km)", b.alt_m, b.alt_m / 1000.0), pal.ok, pal);
                        dossier_kv(ui, "VERTICAL RATE", &format!("{:+.1} m/s", b.vel_v_mps), pal.info, pal);
                        dossier_kv(ui, "WIND SPEED", &format!("{:.1} m/s · {:03.0}°", b.vel_h_mps, b.heading_deg), pal.text, pal);
                        if let Some(t) = b.temp_c {
                            dossier_kv(ui, "TEMPERATURE", &format!("{t:.1} °C"), pal.info, pal);
                        }
                        if let Some(h) = b.humidity_pct {
                            dossier_kv(ui, "HUMIDITY", &format!("{h:.0}%"), pal.text, pal);
                        }
                        if let Some(p) = b.pressure_hpa {
                            dossier_kv(ui, "PRESSURE", &format!("{p:.1} hPa"), pal.text, pal);
                        }
                        dossier_kv(ui, "ATTRIBUTION", &b.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::AirportDelay(iata) => {
                    if let Some(d) = telemetry.airport_delays.iter().find(|d| &d.iata == iata) {
                        dossier_kv(ui, "AIRPORT", &format!("{} — {}", d.iata, d.airport_name), pal.accent_bright, pal);
                        dossier_kv(ui, "PROGRAM", &d.program_type, if d.is_ground_stop { pal.err } else { pal.warn }, pal);
                        dossier_kv(ui, "REASON", &d.reason, pal.text, pal);
                        if let Some(m) = d.avg_delay_mins {
                            dossier_kv(ui, "AVG DELAY", &format!("{m} min"), pal.warn, pal);
                        }
                        dossier_kv(ui, "ATTRIBUTION", &d.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::TideGauge(code) => {
                    if let Some(tg) = telemetry.tide_gauges.iter().find(|t| &t.code == code) {
                        dossier_kv(ui, "STATION", &format!("{} ({})", tg.location, tg.code), pal.accent_bright, pal);
                        dossier_kv(ui, "COUNTRY", &tg.country, pal.info, pal);
                        dossier_kv(ui, "SENSOR", &tg.sensor_type, pal.text, pal);
                        if let Some(lvl) = tg.last_level_m {
                            dossier_kv(ui, "SEA LEVEL", &format!("{lvl:.2} m"), pal.ok, pal);
                        }
                        dossier_kv(ui, "ATTRIBUTION", &tg.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::Chokepoint(id) => {
                    if let Some(cp) = telemetry.chokepoints.iter().find(|c| &c.id == id) {
                        dossier_kv(ui, "CHOKEPOINT", &cp.name, pal.accent_bright, pal);
                        dossier_kv(ui, "DAILY TRANSITS", &format!("{} total ({} tanker · {} cargo)", cp.transits_total, cp.transits_tanker, cp.transits_cargo), pal.ok, pal);
                        dossier_kv(ui, "CAPACITY", &format!("{:.1}M MT", cp.capacity_mt / 1_000_000.0), pal.info, pal);
                        dossier_kv(ui, "OBSERVATION DATE", &format!("{} (lagged daily AIS)", cp.obs_date), pal.warn, pal);
                        dossier_kv(ui, "ATTRIBUTION", &cp.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::RiverFlood(id) => {
                    if let Some(rf) = telemetry.river_floods.iter().find(|f| &f.id == id) {
                        dossier_kv(ui, "RIVER / BASIN", &format!("{} · {}", rf.river_name, rf.basin), pal.accent_bright, pal);
                        dossier_kv(ui, "DISCHARGE", &format!("{:.0} m³/s (baseline {:.0})", rf.discharge_m3s, rf.baseline_m3s), pal.info, pal);
                        dossier_kv(ui, "FLOW RATIO", &format!("{:.2}× normal", rf.ratio), if rf.ratio >= 1.5 { pal.warn } else { pal.ok }, pal);
                        dossier_kv(ui, "DATE", &rf.obs_date, pal.text_dim, pal);
                        dossier_kv(ui, "ATTRIBUTION", &rf.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::GridNode(id) => {
                    if let Some(gn) = telemetry.grid_nodes.iter().find(|n| &n.id == id) {
                        dossier_kv(ui, "TYPE", gn.kind.label(), pal.accent_bright, pal);
                        dossier_kv(ui, "REGION", &gn.region, pal.info, pal);
                        dossier_kv(ui, "PRIMARY METRIC", &gn.metric_primary, pal.ok, pal);
                        if !gn.metric_secondary.is_empty() {
                            dossier_kv(ui, "DETAIL", &gn.metric_secondary, pal.text, pal);
                        }
                        dossier_kv(ui, "SCOPE / CAVEAT", &gn.caveat, pal.warn, pal);
                        dossier_kv(ui, "UPDATED", &gn.observed_at.format("%Y-%m-%d %H:%M UTC").to_string(), pal.text_dim, pal);
                        dossier_kv(ui, "ATTRIBUTION", &gn.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::DeepSpaceEvent(id) => {
                    if let Some(ds) = telemetry.deep_space_events.iter().find(|e| &e.id == id) {
                        dossier_kv(ui, "CLASS", ds.kind.label(), pal.accent_bright, pal);
                        dossier_kv(ui, "STATUS", &ds.status_badge, pal.warn, pal);
                        dossier_kv(ui, "METRIC", &ds.energy_or_metric, pal.ok, pal);
                        dossier_kv(ui, "SUMMARY", &ds.summary, pal.text, pal);
                        if !ds.detail.is_empty() {
                            dossier_kv(ui, "DETAIL", &ds.detail, pal.info, pal);
                        }
                        dossier_kv(ui, "CATALOGUE DATE", &ds.catalogue_date, pal.text_dim, pal);
                        dossier_kv(ui, "ATTRIBUTION", &ds.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::Humanitarian(id) => {
                    if let Some(hu) = telemetry.humanitarian_alerts.iter().find(|h| &h.id == id) {
                        dossier_kv(ui, "SOURCE", &hu.source_kind, pal.accent_bright, pal);
                        dossier_kv(ui, "COUNTRY", &hu.country, pal.info, pal);
                        dossier_kv(
                            ui,
                            "COORDINATE BASIS",
                            if hu.is_country_centroid { "Country-level summary centroid" } else { "Reported event location" },
                            pal.warn,
                            pal,
                        );
                        dossier_kv(ui, "PUBLISHED", &hu.published_date, pal.text_dim, pal);
                        if !hu.summary.is_empty() {
                            dossier_kv(ui, "SUMMARY", &hu.summary, pal.text, pal);
                        }
                        if let Some(cref) = telemetry.country_refs.iter().find(|c| {
                            !hu.country.is_empty() && (c.name.eq_ignore_ascii_case(&hu.country) || c.iso3.eq_ignore_ascii_case(&hu.country))
                        }) {
                            if let Some(disp) = cref.refugees_displaced {
                                dossier_kv(ui, "UNHCR DISPLACED", &format!("{disp} ({})", cref.unhcr_year.unwrap_or(2024)), pal.warn, pal);
                            }
                            if let Some(gdp) = cref.gdp_usd_bn {
                                dossier_kv(ui, "WORLD BANK GDP", &format!("${gdp:.1}B ({})", cref.wb_year.unwrap_or(2024)), pal.info, pal);
                            }
                        }
                        dossier_kv(ui, "ATTRIBUTION", &hu.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::GroundActivity(id) => {
                    if let Some(ga) = telemetry.ground_activities.iter().find(|a| &a.id == id) {
                        dossier_kv(ui, "TYPE", ga.kind.label(), pal.accent_bright, pal);
                        dossier_kv(ui, "LOCATION", &ga.subtitle, pal.info, pal);
                        dossier_kv(ui, "READING", &ga.metric, pal.ok, pal);
                        dossier_kv(ui, "TIMESTAMP", &ga.observed_at, if ga.is_delayed { pal.warn } else { pal.text_dim }, pal);
                        dossier_kv(ui, "ATTRIBUTION", &ga.attribution, pal.text_dim, pal);
                    }
                }
                SelectedTarget::BioSighting(id) => {
                    if let Some(bs) = telemetry.bio_sightings.iter().find(|b| &b.id == id) {
                        dossier_kv(ui, "COMMON NAME", &bs.common_name, pal.accent_bright, pal);
                        dossier_kv(ui, "SCIENTIFIC NAME", &bs.species_name, pal.info, pal);
                        dossier_kv(ui, "OBSERVED", &bs.observed_on, pal.text, pal);
                        dossier_kv(
                            ui,
                            "LOCATION PRECISION",
                            if bs.obscured { "OBSCURED (sensitive species protection)" } else { "Reported coordinate" },
                            if bs.obscured { pal.warn } else { pal.ok },
                            pal,
                        );
                        dossier_kv(ui, "LICENCE", &bs.licence, pal.text_dim, pal);
                        dossier_kv(ui, "ATTRIBUTION", &bs.attribution, pal.text_dim, pal);
                    }
                }
                _ => {
                    dossier_kv(ui, "STATUS", "LIVE TELEMETRY", pal.ok, pal);
                }
            }
        });
}

fn draw_dossier_lower_panels(
    ui: &mut Ui,
    sel: &SelectedTarget,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    _now: DateTime<Utc>,
) {
    match sel {
        SelectedTarget::PowerPlant(id) => {
            let Some(p) = telemetry.power_plants.iter().find(|p| &p.id == id) else {
                return;
            };
            if p.kind == PowerPlantKind::Nuclear {
                let prof = nuclear_reactor_tech_profile(p);
                let units = p.reactors_or_units.max(1);
                let per_unit_mwe = p.capacity_mw / units as u32;
                let per_unit_mwt = prof.thermal_mwt / units as u32;

                Frame::new()
                    .fill(pal.bg_deep)
                    .stroke(Stroke::new(1.0_f32, pal.border_dim))
                    .corner_radius(CornerRadius::same(2))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(format!("REACTOR UNIT BREAKDOWN ({units} UNITS · IAEA PRIS MODEL)"))
                                .font(FontId::monospace(9.8_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        );
                        ui.add_space(4.0);
                        Grid::new("dossier_npp_units")
                            .num_columns(5)
                            .spacing(Vec2::new(18.0, 4.0))
                            .striped(true)
                            .show(ui, |ui| {
                                for h in ["UNIT", "REACTOR MODEL", "NET MWe", "THERMAL MWt", "STATUS"] {
                                    ui.label(RichText::new(h).font(FontId::monospace(8.8_f32)).color(pal.text_dim).strong());
                                }
                                ui.end_row();
                                for u in 1..=units.min(8) {
                                    ui.label(RichText::new(format!("{} #{}", p.name.split_whitespace().next().unwrap_or("UNIT"), u)).font(FontId::monospace(9.5_f32)).color(pal.text));
                                    ui.label(RichText::new(&prof.design_label).font(FontId::monospace(9.0_f32)).color(pal.info));
                                    ui.label(RichText::new(format!("~{} MWe", per_unit_mwe)).font(FontId::monospace(9.5_f32)).color(pal.ok));
                                    ui.label(RichText::new(format!("~{} MWt", per_unit_mwt)).font(FontId::monospace(9.5_f32)).color(pal.warn));
                                    ui.label(RichText::new(&p.status).font(FontId::monospace(9.2_f32)).color(pal.accent_bright));
                                    ui.end_row();
                                }
                            });
                    });

                draw_detailed_system_schematic(ui, sel, telemetry, pal);
            } else {
                draw_detailed_system_schematic(ui, sel, telemetry, pal);
            }
        }
        SelectedTarget::WeatherStation(id) => {
            if let Some(s) = telemetry.weather_stations.iter().find(|s| &s.icao_id == id) {
                Frame::new()
                    .fill(pal.bg_deep)
                    .stroke(Stroke::new(1.0_f32, pal.border_dim))
                    .corner_radius(CornerRadius::same(2))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("RAW AVIATION METAR DISPATCH").font(FontId::monospace(9.5_f32)).color(pal.accent_bright).strong());
                        ui.label(RichText::new(&s.raw_metar).font(FontId::monospace(10.5_f32)).color(pal.ok));
                    });
            }
        }
        SelectedTarget::Datacenter(id) => {
            draw_detailed_system_schematic(ui, sel, telemetry, pal);
            if let Some(d) = telemetry.datacenters.iter().find(|d| &d.id == id) {
                let mut nearby: Vec<(&str, f64)> = geo
                    .landing_stations
                    .iter()
                    .map(|st| (st.name.as_str(), haversine_km(d.lat_deg, d.lon_deg, st.lat, st.lon)))
                    .filter(|(_, dist)| *dist < 450.0)
                    .collect();
                nearby.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
                Frame::new()
                    .fill(pal.bg_deep)
                    .stroke(Stroke::new(1.0_f32, pal.border_dim))
                    .corner_radius(CornerRadius::same(2))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("NEARBY SUBSEA FIBER LANDING CORRIDORS (< 450 km)").font(FontId::monospace(9.5_f32)).color(pal.accent_bright).strong());
                        if nearby.is_empty() {
                            ui.label(RichText::new("Inland peering hub — terrestrial long-haul fiber backhaul.").font(FontId::monospace(9.5_f32)).color(pal.text_dim));
                        } else {
                            for (name, dist) in nearby.into_iter().take(5) {
                                dossier_kv(ui, name, &format!("{dist:.0} km"), pal.net_col, pal);
                            }
                        }
                    });
            }
        }
        SelectedTarget::Station(_) => {
            draw_detailed_system_schematic(ui, sel, telemetry, pal);
        }
        SelectedTarget::Satellite(id) if *id == ISS_NORAD_ID => {
            draw_iss_live_video_card(ui, pal);
            draw_iss_crew_and_docking_panels(ui, telemetry, pal);
            draw_iss_updates_panel(ui, telemetry, pal);
            draw_detailed_system_schematic(ui, sel, telemetry, pal);
            draw_iss_modules_table(ui, pal);
        }
        SelectedTarget::Satellite(_) => {
            draw_detailed_system_schematic(ui, sel, telemetry, pal);
        }
        _ => {}
    }
}

/// Approximate orbital illumination check (true = sunlit, false = inside Earth's cylindrical umbra).
fn is_satellite_sunlit(lat_deg: f64, lon_deg: f64, alt_km: f64, now: DateTime<Utc>) -> bool {
    let day_of_year = now.ordinal() as f64;
    let decl = (-23.44_f64 * ((360.0 / 365.0) * (day_of_year + 10.0)).to_radians().cos()).to_radians();
    let utc_hours = now.num_seconds_from_midnight() as f64 / 3600.0;
    let subsolar_lon = ((12.0 - utc_hours) * 15.0).to_radians();
    let sun = glam::DVec3::new(
        decl.cos() * subsolar_lon.cos(),
        decl.cos() * subsolar_lon.sin(),
        decl.sin(),
    );
    let r = 6371.0 + alt_km.max(0.0);
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians();
    let sat = glam::DVec3::new(
        r * lat.cos() * lon.cos(),
        r * lat.cos() * lon.sin(),
        r * lat.sin(),
    );
    let proj = sat.dot(sun);
    if proj >= 0.0 {
        return true;
    }
    let perp_sq = sat.length_squared() - proj * proj;
    perp_sq > 6371.0 * 6371.0
}

fn draw_iss_live_video_card(ui: &mut Ui, pal: &HudPalette) {
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("ISS LIVE VIDEO FEEDS // EMBEDDED IN-APP")
                        .font(FontId::monospace(9.8_f32))
                        .color(pal.accent_bright)
                        .strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("NASA OFFICIAL + SEN 4K UHD")
                            .font(FontId::monospace(8.5_f32))
                            .color(pal.info),
                    );
                });
            });
            ui.add_space(4.0);
            crate::cam_video::show_iss_live_feeds(ui, false, pal, "iss_dossier");
        });
}

fn draw_iss_crew_and_docking_panels(ui: &mut Ui, telemetry: &TelemetryState, pal: &HudPalette) {
    // 1. Active Crew On Board
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let iss_crew: Vec<_> = telemetry
                .wave2
                .astronauts
                .iter()
                .filter(|a| !a.is_tiangong)
                .collect();
            let tiangong_crew: Vec<_> = telemetry
                .wave2
                .astronauts
                .iter()
                .filter(|a| a.is_tiangong)
                .collect();

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "ACTIVE CREW ON BOARD // ISS ({}) · LAUNCH LIBRARY 2 LIVE",
                        iss_crew.len()
                    ))
                    .font(FontId::monospace(9.8_f32))
                    .color(pal.accent_bright)
                    .strong(),
                );
                if !tiangong_crew.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("+ {} aboard Tiangong CSS", tiangong_crew.len()))
                                .font(FontId::monospace(8.5_f32))
                                .color(pal.text_dim),
                        );
                    });
                }
            });
            ui.add_space(4.0);
            if iss_crew.is_empty() {
                ui.label(
                    RichText::new("Syncing live orbital crew manifest from The Space Devs Launch Library 2…")
                        .font(FontId::monospace(9.2_f32))
                        .color(pal.text_dim),
                );
            } else {
                Grid::new("dossier_iss_crew_grid")
                    .num_columns(6)
                    .spacing(Vec2::new(14.0, 5.0))
                    .striped(true)
                    .show(ui, |ui| {
                        for h in ["CREW MEMBER", "AGENCY", "NATIONALITY", "FLIGHTS", "TIME IN SPACE", "EVA / BIO"] {
                            ui.label(
                                RichText::new(h)
                                    .font(FontId::monospace(8.5_f32))
                                    .color(pal.text_dim)
                                    .strong(),
                            );
                        }
                        ui.end_row();
                        for a in &iss_crew {
                            let name_resp = if !a.wiki_url.is_empty() {
                                ui.hyperlink_to(
                                    RichText::new(format!("{} ↗", a.name))
                                        .font(FontId::monospace(9.4_f32))
                                        .color(pal.accent_bright)
                                        .strong(),
                                    &a.wiki_url,
                                )
                            } else {
                                ui.label(
                                    RichText::new(&a.name)
                                        .font(FontId::monospace(9.4_f32))
                                        .color(pal.text)
                                        .strong(),
                                )
                            };
                            if !a.bio.is_empty() {
                                name_resp.on_hover_text(&a.bio);
                            }
                            ui.label(
                                RichText::new(if a.agency.is_empty() { "--" } else { &a.agency })
                                    .font(FontId::monospace(9.0_f32))
                                    .color(pal.info),
                            );
                            ui.label(
                                RichText::new(if a.nationality.is_empty() { "--" } else { &a.nationality })
                                    .font(FontId::monospace(9.0_f32))
                                    .color(pal.text),
                            );
                            ui.label(
                                RichText::new(if a.flights_count > 0 {
                                    format!("{}", a.flights_count)
                                } else {
                                    "--".into()
                                })
                                .font(FontId::monospace(9.0_f32))
                                .color(pal.ok),
                            );
                            ui.label(
                                RichText::new(if a.time_in_space.is_empty() { "--" } else { &a.time_in_space })
                                    .font(FontId::monospace(9.0_f32))
                                    .color(pal.warn),
                            );
                            let eva_lbl = if !a.eva_time.is_empty() && a.eva_time != "--" {
                                format!("EVA {}", a.eva_time)
                            } else {
                                a.role.clone()
                            };
                            let r = ui.label(
                                RichText::new(eva_lbl)
                                    .font(FontId::monospace(8.8_f32))
                                    .color(pal.text_dim),
                            );
                            if !a.bio.is_empty() {
                                r.on_hover_text(&a.bio);
                            }
                            ui.end_row();
                        }
                    });
            }
        });

    // 2. Visiting & Docked Spacecraft Manifest
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("VISITING & DOCKED SPACECRAFT MANIFEST // PORTS & ARRIVALS")
                    .font(FontId::monospace(9.8_f32))
                    .color(pal.accent_bright)
                    .strong(),
            );
            ui.add_space(4.0);
            if telemetry.wave2.dockings.is_empty() {
                ui.label(
                    RichText::new("Syncing live station docking events…")
                        .font(FontId::monospace(9.2_f32))
                        .color(pal.text_dim),
                );
            } else {
                Grid::new("dossier_iss_dockings_grid")
                    .num_columns(5)
                    .spacing(Vec2::new(14.0, 4.0))
                    .striped(true)
                    .show(ui, |ui| {
                        for h in ["SPACECRAFT", "PORT", "STATION", "DOCKED UTC", "STATUS"] {
                            ui.label(
                                RichText::new(h)
                                    .font(FontId::monospace(8.5_f32))
                                    .color(pal.text_dim)
                                    .strong(),
                            );
                        }
                        ui.end_row();
                        for d in telemetry.wave2.dockings.iter().take(12) {
                            let st_short = if d.station.to_ascii_lowercase().contains("international") {
                                "ISS"
                            } else if d.station.to_ascii_lowercase().contains("tiangong") {
                                "Tiangong"
                            } else if d.station.is_empty() {
                                "--"
                            } else {
                                &d.station
                            };
                            let dock_date = d.docking_utc.get(..16).unwrap_or(&d.docking_utc).replace('T', " ");
                            ui.label(RichText::new(&d.spacecraft).font(FontId::monospace(9.2_f32)).color(pal.text).strong());
                            ui.label(RichText::new(if d.port.is_empty() { "--" } else { &d.port }).font(FontId::monospace(9.0_f32)).color(pal.info));
                            ui.label(RichText::new(st_short).font(FontId::monospace(9.0_f32)).color(pal.text_dim));
                            ui.label(RichText::new(if dock_date.is_empty() { "--" } else { &dock_date }).font(FontId::monospace(8.8_f32)).color(pal.text_dim));
                            ui.label(
                                RichText::new(if d.departed { "DEPARTED" } else { "DOCKED" })
                                    .font(FontId::monospace(8.8_f32))
                                    .color(if d.departed { pal.text_dim } else { pal.ok })
                                    .strong(),
                            );
                            ui.end_row();
                        }
                    });
            }
        });
}

fn draw_iss_updates_panel(ui: &mut Ui, telemetry: &TelemetryState, pal: &HudPalette) {
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("LATEST NASA ISS MISSION LOG & TECHNICAL UPDATES")
                    .font(FontId::monospace(9.8_f32))
                    .color(pal.accent_bright)
                    .strong(),
            );
            ui.add_space(4.0);
            if !telemetry.wave2.iss_updates.is_empty() {
                for upd in telemetry.wave2.iss_updates.iter().take(10) {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let badge_col = if upd.is_nasa_blog { pal.ok } else { pal.info };
                        ui.label(
                            RichText::new(format!("[{}]", upd.source))
                                .font(FontId::monospace(8.4_f32))
                                .color(badge_col)
                                .strong(),
                        );
                        if !upd.published_utc.is_empty() {
                            ui.label(
                                RichText::new(&upd.published_utc)
                                    .font(FontId::monospace(8.2_f32))
                                    .color(pal.text_dim),
                            );
                        }
                        ui.hyperlink_to(
                            RichText::new("READ ↗")
                                .font(FontId::monospace(8.4_f32))
                                .color(pal.accent_bright),
                            &upd.url,
                        );
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new(&upd.title)
                                .font(FontId::proportional(13.0_f32))
                                .color(pal.text)
                                .strong(),
                        )
                        .wrap(),
                    );
                    if !upd.summary.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&upd.summary)
                                    .font(FontId::proportional(11.5_f32))
                                    .color(pal.text_dim),
                            )
                            .wrap(),
                        );
                    }
                }
            } else {
                // Fallback while initial NASA ISS blog & Spaceflight News sync completes
                let space_news: Vec<_> = telemetry
                    .news_items
                    .iter()
                    .filter(|n| {
                        let t = n.title.to_ascii_lowercase();
                        t.contains("iss")
                            || t.contains("space station")
                            || t.contains("nasa")
                            || t.contains("astronaut")
                            || t.contains("crew dragon")
                            || t.contains("soyuz")
                    })
                    .take(6)
                    .collect();
                if space_news.is_empty() {
                    ui.label(
                        RichText::new("Syncing NASA ISS Mission Blog & Spaceflight News technical dispatches…")
                            .font(FontId::monospace(9.2_f32))
                            .color(pal.text_dim),
                    );
                } else {
                    for n in space_news {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&n.source).font(FontId::monospace(8.4_f32)).color(pal.info).strong());
                            ui.label(RichText::new(n.time_utc.format("%Y-%m-%d %H:%M UTC").to_string()).font(FontId::monospace(8.2_f32)).color(pal.text_dim));
                        });
                        ui.add(egui::Label::new(RichText::new(&n.title).font(FontId::proportional(12.5_f32)).color(pal.text)).wrap());
                    }
                }
            }
        });
}

fn draw_iss_modules_table(ui: &mut Ui, pal: &HudPalette) {
    const MODULES: &[(&str, &str, &str, &str)] = &[
        ("Zarya (FGB)", "ROS", "1998", "Propulsion, propellant storage & power bus"),
        ("Unity (Node 1)", "USOS", "1998", "Primary US/Russian connecting node"),
        ("Zvezda (SM)", "ROS", "2000", "Life support, orbital reboost & crew quarters"),
        ("Destiny", "USOS", "2001", "Primary US microgravity science laboratory"),
        ("Quest Airlock", "USOS", "2001", "Primary USOS EVA / spacewalk airlock"),
        ("Harmony (Node 2)", "USOS", "2007", "Utility hub & Crew Dragon/Starliner IDA ports"),
        ("Columbus", "USOS · ESA", "2008", "European Space Agency research laboratory"),
        ("Kibo (JEM)", "USOS · JAXA", "2008", "Largest lab + exposed facility & robotic arm"),
        ("Tranquility + Cupola", "USOS · ESA", "2010", "ECLSS life support & 7-window Earth observatory"),
        ("Leonardo (PMM)", "USOS", "2011", "Permanent multipurpose pressurized cargo bay"),
        ("BEAM", "USOS · Bigelow", "2016", "Expandable habitat technology & stowage"),
        ("Bishop Airlock", "USOS · Nanoracks", "2020", "Commercial payload deployment airlock"),
        ("Nauka (MLM)", "ROS", "2021", "Russian multipurpose lab + European Robotic Arm"),
        ("Prichal", "ROS", "2021", "6-port spherical docking node on Nauka nadir"),
    ];
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("PRESSURIZED MODULES & STATION CONFIGURATION (USOS + ROS)")
                    .font(FontId::monospace(9.8_f32))
                    .color(pal.accent_bright)
                    .strong(),
            );
            ui.add_space(4.0);
            Grid::new("dossier_iss_modules_grid")
                .num_columns(4)
                .spacing(Vec2::new(14.0, 4.0))
                .striped(true)
                .show(ui, |ui| {
                    for h in ["MODULE", "SEGMENT", "LAUNCH", "PRIMARY FUNCTION"] {
                        ui.label(RichText::new(h).font(FontId::monospace(8.5_f32)).color(pal.text_dim).strong());
                    }
                    ui.end_row();
                    for &(name, seg, yr, role) in MODULES {
                        ui.label(RichText::new(name).font(FontId::monospace(9.2_f32)).color(pal.text).strong());
                        ui.label(RichText::new(seg).font(FontId::monospace(8.8_f32)).color(pal.info));
                        ui.label(RichText::new(yr).font(FontId::monospace(8.8_f32)).color(pal.ok));
                        ui.label(RichText::new(role).font(FontId::monospace(8.8_f32)).color(pal.text_dim));
                        ui.end_row();
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feeds::global_intel::load_global_power_plants;

    #[test]
    fn sizewell_b_dossier_profile_matches_real_world_pris_metadata() {
        let plants = load_global_power_plants();
        let sz = plants.iter().find(|p| p.id == "npp_uk_sizewell_b").expect("Sizewell B present");
        let prof = nuclear_reactor_tech_profile(sz);
        assert_eq!(prof.design_label, "Westinghouse 4-Loop PWR (SNUPPS)");
        assert!(prof.cooling_system.contains("No Cooling Towers"));
        assert_eq!(prof.operator, "EDF Energy");
        assert_eq!(prof.thermal_mwt, 3425);
        assert_eq!(prof.commissioned_year, 1995);
        assert_eq!(prof.cooling_body, "North Sea");
    }
}
