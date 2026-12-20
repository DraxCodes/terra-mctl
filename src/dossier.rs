//! Native Styled Technical Dossier & Full-Article Reader Modals + Expanded Inspector Helpers.
//! Follows Astra 6.3's progressive disclosure design:
//! - Inspector answers what/where/status immediately with 3D wireframe + 3-metric strip + fixed CTA.
//! - Dossier Modal (1060x780) & Article Reader Modal (880x760) allow deep investigation without
//!   leaving TERRA-MCTL or embedding raw 3rd-party webpages, harmonized cleanly to active `HudPalette`.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use egui::{
    Align, Align2, Area, Button, Color32, Context, CornerRadius, FontId, Frame, Grid, Id, Key,
    Layout, Margin, Order, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::config::StyleTheme;
use crate::feeds::aircraft::lookup_aircraft_spec;
use crate::feeds::events::{LocationPrecision, NewsItem};
use crate::feeds::global_intel::{PowerPlant, PowerPlantKind, RadiationSensor};
use crate::feeds::{SelectedTarget, TelemetryState};
use crate::geo_data::GeoDataset;
use crate::hud::{HudAction, HudPalette};
use crate::wireframe::{
    classify_aircraft_wireframe, classify_financial_hub_wireframe, classify_power_plant_wireframe,
    classify_satellite_wireframe, classify_ship_wireframe_detailed, draw_wireframe_viewport,
    get_wireframe, WireframeKind, WireframeModel,
};

/// Real-world nuclear architecture metadata used for both the expanded inspector and the Technical Dossier.
#[derive(Debug, Clone)]
pub struct ReactorTechProfile {
    pub family: &'static str,
    pub design_label: &'static str,
    pub coolant: &'static str,
    pub moderator: &'static str,
    pub containment: &'static str,
    pub cooling_system: &'static str,
    pub thermal_efficiency: f32,
    pub schematic_kind: ReactorSchematicKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactorSchematicKind {
    Pwr,
    Bwr,
    Candu,
    Vver,
    FloatingBarge,
}

pub fn nuclear_reactor_tech_profile(plant: &PowerPlant) -> ReactorTechProfile {
    match classify_power_plant_wireframe(plant) {
        WireframeKind::NuclearBwr => ReactorTechProfile {
            family: "BWR (Boiling Water Reactor)",
            design_label: "Direct-Cycle Mark I/II / ABWR",
            coolant: "Light Water (H2O, Direct Steam)",
            moderator: "Light Water (H2O)",
            containment: "Reinforced Concrete Box + Drywell/Wetwell Torus",
            cooling_system: "Seawater / Once-Through Condenser + 120m Stack",
            thermal_efficiency: 0.33,
            schematic_kind: ReactorSchematicKind::Bwr,
        },
        WireframeKind::NuclearCandu => ReactorTechProfile {
            family: "CANDU (PHWR)",
            design_label: "Pressurized Heavy-Water Calandria",
            coolant: "Pressurized Heavy Water (D2O)",
            moderator: "Heavy Water (D2O)",
            containment: "Multi-Unit Vaults + Negative-Pressure Vacuum Building",
            cooling_system: "Lake / Once-Through Condenser + Relief Duct",
            thermal_efficiency: 0.31,
            schematic_kind: ReactorSchematicKind::Candu,
        },
        WireframeKind::NuclearVver => ReactorTechProfile {
            family: "VVER-1000 / VVER-1200 (PWR)",
            design_label: "Horizontal Steam-Generator Double-Wall PWR",
            coolant: "Pressurized Light Water (16.2 MPa)",
            moderator: "Light Water (H2O)",
            containment: "Double-Wall Prestressed Concrete + Core Catcher",
            cooling_system: "Natural-Draft Hyperboloid Cooling Towers / Reservoir",
            thermal_efficiency: 0.35,
            schematic_kind: ReactorSchematicKind::Vver,
        },
        WireframeKind::NuclearFloatingBarge => ReactorTechProfile {
            family: "KLT-40S Marine PWR",
            design_label: "Twin Naval-Derived Icebreaker Reactors",
            coolant: "Pressurized Light Water (12.7 MPa)",
            moderator: "Light Water (H2O)",
            containment: "Steel Marine Reactor Compartment (144m Barge)",
            cooling_system: "Arctic Seawater Heat Exchanger + District Heat",
            thermal_efficiency: 0.24,
            schematic_kind: ReactorSchematicKind::FloatingBarge,
        },
        _ => ReactorTechProfile {
            family: "PWR / EPR (Pressurized Water Reactor)",
            design_label: "3/4-Loop Pressurized Primary + Steam Generators",
            coolant: "Pressurized Light Water (15.5 MPa)",
            moderator: "Light Water (H2O)",
            containment: "Prestressed Concrete Cylinder + Hemispherical Dome",
            cooling_system: "Hyperboloid Natural-Draft Towers / Coastal Seawater",
            thermal_efficiency: 0.34,
            schematic_kind: ReactorSchematicKind::Pwr,
        },
    }
}

/// Resolves the best cached high-fidelity 3D CAD wireframe for any selected target (News returns None so editorial leads).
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
            Some(get_wireframe(classify_power_plant_wireframe(p)))
        }
        SelectedTarget::Ship(mmsi) => {
            let s = telemetry.ships.get(mmsi)?;
            let type_hint = match s.ship_type {
                80..=89 => "tanker",
                70..=79 => "cargo container",
                60..=69 => "passenger cruise",
                52 | 31 | 32 => "tug",
                36 | 37 => "yacht",
                30 => "fishing trawler",
                35 => "navy military",
                _ => "vessel",
            };
            Some(get_wireframe(classify_ship_wireframe_detailed(
                s.category,
                s.ship_type,
                type_hint,
                &s.name,
            )))
        }
        SelectedTarget::Datacenter(_) => Some(get_wireframe(WireframeKind::DatacenterCampus)),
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
        SelectedTarget::ArgoFloat(_) | SelectedTarget::Glider(_) => {
            Some(get_wireframe(WireframeKind::OceanArgoFloat))
        }
        SelectedTarget::NearEarthObject(id) => {
            let hash: u8 = id.bytes().fold(0u8, |acc, b| acc.wrapping_add(b));
            Some(get_wireframe(WireframeKind::AsteroidNeo(hash % 3)))
        }
        SelectedTarget::RadiationSensor(_) => Some(get_wireframe(WireframeKind::RadiationSensor)),
        SelectedTarget::FinancialHub(id) => {
            if let Some(h) = telemetry.financial_hubs.iter().find(|h| &h.id == id) {
                Some(get_wireframe(classify_financial_hub_wireframe(&h.name, &h.city)))
            } else {
                Some(get_wireframe(WireframeKind::FinancialHub))
            }
        }
        // Editorial news leads with full headline + summary instead of a generic wireframe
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

/// Finds corroborating news stories across all live RSS feeds sharing >= 2 significant keywords or same city/region.
pub fn find_corroborating_news<'a>(item: &NewsItem, all: &'a [NewsItem]) -> Vec<&'a NewsItem> {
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
    matches.into_iter().take(5).map(|(_, n)| n).collect()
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

/// Draws the vector Primary & Cooling Loop Engineering Schematic for Nuclear Reactors in the Dossier modal.
fn draw_nuclear_schematic(ui: &mut Ui, profile: &ReactorTechProfile, pal: &HudPalette) {
    let size = Vec2::new(ui.available_width().max(240.0), 124.0_f32);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(2), pal.bg_deep);
    p.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, pal.border_dim),
        StrokeKind::Inside,
    );

    p.text(
        Pos2::new(rect.left() + 8.0, rect.top() + 6.0),
        Align2::LEFT_TOP,
        format!("THERMAL CIRCUIT SCHEMATIC // {}", profile.family),
        FontId::monospace(8.5_f32),
        pal.accent_bright,
    );

    let y_mid = rect.center().y + 6.0;
    let w = rect.width();
    let x0 = rect.left() + w * 0.14;
    let x1 = rect.left() + w * 0.40;
    let x2 = rect.left() + w * 0.66;
    let x3 = rect.left() + w * 0.88;

    let box_sz = Vec2::new((w * 0.19).clamp(62.0, 96.0), 48.0);
    let labels = match profile.schematic_kind {
        ReactorSchematicKind::Bwr => [
            ("BWR CORE", "DIRECT STEAM"),
            ("DRYWELL", "STEAM LINE"),
            ("TURBINE", "GENERATOR"),
            ("CONDENSER", "SEAWATER"),
        ],
        ReactorSchematicKind::Candu => [
            ("CALANDRIA", "D2O CORE"),
            ("STEAM GEN", "D2O -> H2O"),
            ("TURBINE", "GENERATOR"),
            ("VACUUM BLDG", "LAKE SINK"),
        ],
        ReactorSchematicKind::Vver => [
            ("VVER CORE", "16.2 MPa"),
            ("HORIZ SG", "4× LOOPS"),
            ("TURBINE", "GENERATOR"),
            ("TWIN TOWERS", "HYPERBOLOID"),
        ],
        ReactorSchematicKind::FloatingBarge => [
            ("KLT-40S ×2", "MARINE PWR"),
            ("STEAM GEN", "COMPACT"),
            ("TURBO-GEN", "70 MWe"),
            ("ARCTIC SEA", "HEAT EXCH"),
        ],
        ReactorSchematicKind::Pwr => [
            ("PWR CORE", "15.5 MPa"),
            ("STEAM GEN", "PRI -> SEC"),
            ("TURBINE", "GENERATOR"),
            ("COOL TOWER", "CONDENSER"),
        ],
    };

    let xs = [x0, x1, x2, x3];
    let cols = [pal.warn, pal.accent_bright, pal.ok, pal.info];
    for i in 0..4 {
        let r = Rect::from_center_size(Pos2::new(xs[i], y_mid), box_sz);
        p.rect_filled(r, CornerRadius::same(2), pal.bg);
        p.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.1_f32, cols[i]), StrokeKind::Inside);
        p.text(
            Pos2::new(r.center().x, r.center().y - 7.0),
            Align2::CENTER_CENTER,
            labels[i].0,
            FontId::monospace(8.2_f32),
            cols[i],
        );
        p.text(
            Pos2::new(r.center().x, r.center().y + 8.0),
            Align2::CENTER_CENTER,
            labels[i].1,
            FontId::monospace(7.2_f32),
            pal.text_dim,
        );
        if i < 3 {
            let a = Pos2::new(xs[i] + box_sz.x * 0.5, y_mid - 6.0);
            let b = Pos2::new(xs[i + 1] - box_sz.x * 0.5, y_mid - 6.0);
            p.line_segment([a, b], Stroke::new(1.4_f32, pal.warn));
            let c = Pos2::new(xs[i + 1] - box_sz.x * 0.5, y_mid + 8.0);
            let d = Pos2::new(xs[i] + box_sz.x * 0.5, y_mid + 8.0);
            p.line_segment([c, d], Stroke::new(1.1_f32, pal.info));
        }
    }
    p.text(
        Pos2::new(rect.left() + 8.0, rect.bottom() - 6.0),
        Align2::LEFT_BOTTOM,
        "HOT LEG / STEAM ->   |   <- RETURN CONDENSATE / FEEDWATER",
        FontId::monospace(7.4_f32),
        pal.text_dim,
    );
}

// ============================================================================
// NATIVE STYLED POP-UP MODAL (FULL ARTICLE READER & ENGINEERING DOSSIER)
// ============================================================================

/// Renders the full native themed Dossier or Article Reader modal when `telemetry.dossier_open` is true.
/// Returns `true` if the modal is open (so caller can suppress background globe pan/zoom).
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

    // Full-screen translucent tactical backdrop that intercepts clicks outside the modal
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(hud_w, hud_h));
    Area::new(Id::new("terra_dossier_backdrop"))
        .fixed_pos(Pos2::ZERO)
        .order(Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(2, 6, 10, 185),
            );
            if resp.clicked() {
                telemetry.dossier_open = false;
            }
        });

    let is_article = matches!(sel, SelectedTarget::NewsItem(_));
    let modal_w = if is_article {
        (hud_w * 0.88).clamp(480.0, 880.0)
    } else {
        (hud_w * 0.90).clamp(540.0, 1060.0)
    };
    let modal_h = if is_article {
        (hud_h * 0.88).clamp(420.0, 760.0)
    } else {
        (hud_h * 0.88).clamp(440.0, 780.0)
    };

    let mut close_now = false;
    let mut switch_news_id: Option<String> = None;

    Area::new(Id::new("terra_dossier_modal"))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .order(Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            let opaque_bg = Color32::from_rgba_unmultiplied(pal.bg.r(), pal.bg.g(), pal.bg.b(), 250);
            Frame::new()
                .fill(opaque_bg)
                .stroke(Stroke::new(1.5_f32, pal.accent))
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

    // Modal header bar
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
            // Centered 640pt readable editorial column (per Astra 6.3 spec)
            let avail_w = ui.available_width();
            let col_w = avail_w.min(680.0_f32);
            let side_pad = ((avail_w - col_w) * 0.5).max(4.0);
            ui.horizontal(|ui| {
                ui.add_space(side_pad);
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing.y = 8.0_f32;

                    // Category · Source · UTC Timestamp · Location Precision strip
                    ui.horizontal_wrapped(|ui| {
                        let cat_txt = if item.is_military_related {
                            "MILITARY & DEFENSE"
                        } else {
                            "WORLD INTELLIGENCE"
                        };
                        let cat_col = if item.is_military_related { pal.err } else { pal.warn };
                        ui.label(
                            RichText::new(cat_txt)
                                .font(FontId::monospace(9.5_f32))
                                .color(cat_col)
                                .strong(),
                        );
                        ui.label(RichText::new("·").color(pal.text_dim));
                        ui.label(
                            RichText::new(&item.source)
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.info)
                                .strong(),
                        );
                        ui.label(RichText::new("·").color(pal.text_dim));
                        ui.label(
                            RichText::new(item.time_utc.format("%Y-%m-%d %H:%M UTC").to_string())
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.text_dim),
                        );
                        ui.label(RichText::new("·").color(pal.text_dim));
                        let prec_col = match item.location_precision {
                            LocationPrecision::Street | LocationPrecision::Landmark => pal.ok,
                            LocationPrecision::City => pal.info,
                            _ => pal.text_dim,
                        };
                        ui.label(
                            RichText::new(item.location_precision.label())
                                .font(FontId::monospace(9.0_f32))
                                .color(prec_col)
                                .strong(),
                        );
                    });

                    // Full unwrapped 22pt proportional headline
                    ui.label(
                        RichText::new(&item.title)
                            .font(FontId::proportional(22.0_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );

                    // Resolved location / exact street address bar
                    let loc_line = match &item.street_address {
                        Some(addr) => format!(
                            "PINNED LOCATION: {}  ({:.5}°, {:.5}°)",
                            addr, item.lat_deg, item.lon_deg
                        ),
                        None => format!(
                            "REGION: {}  ({:.4}°, {:.4}°)",
                            item.region_label, item.lat_deg, item.lon_deg
                        ),
                    };
                    ui.label(
                        RichText::new(loc_line)
                            .font(FontId::monospace(9.5_f32))
                            .color(pal.text),
                    );

                    // Multi-source corroboration bar (switch between sources natively inside modal!)
                    if !corroborating.is_empty() {
                        Frame::new()
                            .fill(pal.bg_deep)
                            .stroke(Stroke::new(1.0_f32, pal.border_dim))
                            .corner_radius(CornerRadius::same(2))
                            .inner_margin(Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "CORROBORATING COVERAGE ({} SOURCES):",
                                            corroborating.len() + 1
                                        ))
                                        .font(FontId::monospace(8.8_f32))
                                        .color(pal.accent_bright)
                                        .strong(),
                                    );
                                    for other in &corroborating {
                                        let chip = Button::new(
                                            RichText::new(format!(
                                                "{} · {}",
                                                other.source,
                                                other.time_utc.format("%H:%M")
                                            ))
                                            .font(FontId::monospace(8.5_f32))
                                            .color(pal.info),
                                        )
                                        .fill(pal.bg)
                                        .stroke(Stroke::new(1.0_f32, pal.border_dim));
                                        if ui
                                            .add(chip)
                                            .on_hover_text(&other.title)
                                            .clicked()
                                        {
                                            *switch_news_id = Some(other.id.clone());
                                        }
                                    }
                                });
                            });
                    }

                    ui.separator();

                    // Native formatted article content (Full Parsed Article vs labeled Source Summary)
                    if let Some(body) = &item.article_body {
                        ui.label(
                            RichText::new("FULL PARSED EDITORIAL TEXT (NATIVE READER)")
                                .font(FontId::monospace(8.5_f32))
                                .color(pal.ok)
                                .strong(),
                        );
                        for para in body.split("\n\n") {
                            ui.label(
                                RichText::new(para)
                                    .font(FontId::proportional(15.5_f32))
                                    .color(pal.text),
                            );
                            ui.add_space(4.0_f32);
                        }
                    } else {
                        let status_hdr = if item.article_fetching {
                            "SYNCING FULL ARTICLE BODY..."
                        } else {
                            "WIRE DISPATCH SUMMARY (FULL EDITORIAL TEXT NOT EMBEDDED)"
                        };
                        ui.label(
                            RichText::new(status_hdr)
                                .font(FontId::monospace(8.8_f32))
                                .color(pal.info)
                                .strong(),
                        );
                        if !item.summary.is_empty() {
                            ui.label(
                                RichText::new(&item.summary)
                                    .font(FontId::proportional(16.0_f32))
                                    .color(pal.text),
                            );
                        }
                    }
                });
            });
        });

    ui.separator();
    // Footer actions: PIN EXACT STREET + OPEN ORIGINAL
    ui.horizontal(|ui| {
        let pin_lbl = match item.location_precision {
            LocationPrecision::Street | LocationPrecision::Landmark => {
                "FLY TO EVENT LOCATION (1.8 km)"
            }
            LocationPrecision::City => "FLY TO CITY & LOAD STREET MAP",
            _ => "FLY TO EVENT REGION",
        };
        if ui
            .add(
                Button::new(
                    RichText::new(pin_lbl)
                        .font(FontId::monospace(9.5_f32))
                        .color(pal.accent_bright)
                        .strong(),
                )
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
                ui.hyperlink_to(
                    RichText::new("OPEN ORIGINAL SOURCE ↗")
                        .font(FontId::monospace(9.5_f32))
                        .color(pal.info),
                    &item.url,
                );
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_engineering_dossier_body(
    ui: &mut Ui,
    sel: &SelectedTarget,
    telemetry: &TelemetryState,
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

    // Header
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
                    Button::new(
                        RichText::new("[FLY TO SITE]")
                            .font(FontId::monospace(9.5_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    )
                    .fill(pal.bg_active)
                    .stroke(Stroke::new(1.0_f32, pal.accent)),
                )
                .clicked()
            {
                action.fly_to = Some(sel.clone());
                *close_now = true;
            }
        });
    });

    ui.label(
        RichText::new(title)
            .font(FontId::proportional(19.0_f32))
            .color(pal.text)
            .strong(),
    );
    ui.separator();

    let scroll_h = (modal_h - 95.0_f32).max(220.0_f32);
    let wf_model = resolve_target_wireframe(sel, telemetry);

    ScrollArea::vertical()
        .id_salt("terra_eng_dossier_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0_f32;

            // Upper 56/44 Two-Column Technical Split: Large Interactive 3D CAD Wireframe + Key Specifications
            let left_w = (modal_w * 0.56).clamp(340.0, 610.0);
            let right_w = (modal_w - left_w - 22.0).max(220.0);
            ui.horizontal_top(|ui| {
                if let Some(model) = &wf_model {
                    ui.vertical(|ui| {
                        ui.set_width(left_w);
                        draw_wireframe_viewport(
                            ui,
                            &format!("modal_{sel:?}"),
                            model,
                            pal,
                            theme,
                            telemetry.elapsed_sec,
                            Vec2::new(left_w, 365.0_f32),
                            true,
                        );
                    });
                    ui.add_space(10.0_f32);
                }

                ui.vertical(|ui| {
                    ui.set_width(if wf_model.is_some() { right_w } else { modal_w - 8.0 });
                    draw_dossier_specs_column(ui, sel, telemetry, geo, pal, now);
                });
            });

            // Lower target-specific deep engineering breakdown (Nuclear Units + Schematic + Radiation, etc.)
            draw_dossier_lower_panels(ui, sel, telemetry, geo, pal, now);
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
        _ => ("TARGET DOSSIER", format!("{sel:?}"), "ACTIVE".into(), pal.accent),
    }
}

fn dossier_kv(ui: &mut Ui, k: &str, v: &str, col: Color32, pal: &HudPalette) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(k)
                .font(FontId::monospace(9.8_f32))
                .color(pal.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(v)
                    .font(FontId::monospace(10.2_f32))
                    .color(col)
                    .strong(),
            );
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
            ui.label(
                RichText::new("TECHNICAL SPECIFICATIONS")
                    .font(FontId::monospace(10.0_f32))
                    .color(pal.accent_bright)
                    .strong(),
            );
            ui.separator();
            match sel {
                SelectedTarget::PowerPlant(id) => {
                    if let Some(p) = telemetry.power_plants.iter().find(|p| &p.id == id) {
                        dossier_kv(ui, "NAMEPLATE CAPACITY", &format!("{} MWe ({:.2} GW)", p.capacity_mw, p.capacity_mw as f32 / 1000.0), pal.ok, pal);
                        dossier_kv(ui, "REACTORS / UNITS", &format!("{}", p.reactors_or_units), pal.accent_bright, pal);
                        dossier_kv(ui, "COUNTRY", &p.country, pal.text, pal);
                        dossier_kv(ui, "STATUS", &p.status, pal.warn, pal);
                        if p.kind == PowerPlantKind::Nuclear {
                            let prof = nuclear_reactor_tech_profile(p);
                            let thermal_mw = (p.capacity_mw as f32 / prof.thermal_efficiency).round() as u32;
                            dossier_kv(ui, "TECHNOLOGY", prof.family, pal.info, pal);
                            dossier_kv(ui, "EST. THERMAL OUTPUT", &format!("~{} MWt", thermal_mw), pal.warn, pal);
                            dossier_kv(ui, "PRIMARY COOLANT", prof.coolant, pal.text, pal);
                            dossier_kv(ui, "CONTAINMENT", prof.containment, pal.text_dim, pal);
                        }
                        if let Some(ren) = p.live_renewable_pct {
                            dossier_kv(ui, "REGIONAL GRID RENEW %", &format!("{ren:.1}% (Energy-Charts)"), pal.ok, pal);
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
                        let alt_label = if ac.on_ground {
                            "ON GROUND".to_string()
                        } else {
                            format!("{:.0} ft ({:.0} m)", alt_m * 3.280_84, alt_m)
                        };
                        dossier_kv(ui, "ALTITUDE", &alt_label, pal.ok, pal);
                        dossier_kv(ui, "GROUND SPEED", &format!("{:.0} kt ({:.0} km/h)", ac.velocity_mps / 0.514_444, ac.velocity_mps * 3.6), pal.text, pal);
                        dossier_kv(ui, "TRACK / V-RATE", &format!("{:03.0}°  |  {:+.0} fpm", ac.heading_deg, ac.vertical_rate_mps * 196.85), pal.text, pal);
                        if let Some(s) = spec {
                            dossier_kv(ui, "CLASS / CAPACITY", &format!("{} · {}", s.role, s.pax_estimate), pal.text_dim, pal);
                        }
                        if let Some(e) = enrich.filter(|e| !e.route_str.is_empty()) {
                            dossier_kv(ui, "ROUTE", &e.route_str, pal.warn, pal);
                        }
                        dossier_kv(ui, "SQUAWK / SOURCE", &format!("{} · {}", if ac.squawk.is_empty() { "----" } else { &ac.squawk }, ac.source), pal.text_dim, pal);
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
                        dossier_kv(ui, "PROVENANCE", "PeeringDB Open API v2", pal.text_dim, pal);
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
                        dossier_kv(ui, "OBSERVED", &s.obs_utc.format("%Y-%m-%d %H:%M UTC").to_string(), pal.text_dim, pal);
                    }
                }
                SelectedTarget::Ship(mmsi) => {
                    if let Some(s) = telemetry.ships.get(mmsi) {
                        dossier_kv(ui, "VESSEL NAME", &s.name, pal.accent_bright, pal);
                        dossier_kv(ui, "MMSI / CALLSIGN", &format!("{} / {}", s.mmsi, s.callsign), pal.text, pal);
                        dossier_kv(ui, "TYPE / CLASS", &format!("AIS Code {} ({:?})", s.ship_type, s.category), pal.info, pal);
                        dossier_kv(ui, "SOG / COG", &format!("{:.1} kt  |  {:03.0}°", s.sog_knots, s.cog_deg), pal.ok, pal);
                        if !s.destination.is_empty() {
                            dossier_kv(ui, "DESTINATION", &s.destination, pal.warn, pal);
                        }
                        dossier_kv(ui, "POSITION", &format!("{:.4}°, {:.4}°", s.lat_deg, s.lon_deg), pal.text_dim, pal);
                    }
                }
                SelectedTarget::Satellite(id) => {
                    if let Some(s) = telemetry.find_satellite(*id) {
                        dossier_kv(ui, "NORAD ID", &format!("{}", s.norad_id), pal.accent_bright, pal);
                        dossier_kv(ui, "CATEGORY", s.category.label(), pal.info, pal);
                        dossier_kv(ui, "ALTITUDE", &format!("{:.1} km", s.alt_km), pal.ok, pal);
                        dossier_kv(ui, "ORBITAL VELOCITY", &format!("{:.2} km/s", s.speed_kms), pal.text, pal);
                        dossier_kv(ui, "INCLINATION", &format!("{:.2}°", s.inclination_deg), pal.text, pal);
                        dossier_kv(ui, "PERIOD", &format!("{:.1} min", s.period_min), pal.text_dim, pal);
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
                let per_unit_mwt = (per_unit_mwe as f32 / prof.thermal_efficiency).round() as u32;

                // Unit-by-unit reactor breakdown table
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
                                for h in ["UNIT", "REACTOR DESIGN", "NET MWe", "EST. MWt", "STATUS"] {
                                    ui.label(RichText::new(h).font(FontId::monospace(8.8_f32)).color(pal.text_dim).strong());
                                }
                                ui.end_row();
                                for u in 1..=units.min(8) {
                                    ui.label(RichText::new(format!("{} #{}", p.name.split_whitespace().next().unwrap_or("UNIT"), u)).font(FontId::monospace(9.5_f32)).color(pal.text));
                                    ui.label(RichText::new(prof.family).font(FontId::monospace(9.2_f32)).color(pal.info));
                                    ui.label(RichText::new(format!("~{} MWe", per_unit_mwe)).font(FontId::monospace(9.5_f32)).color(pal.ok));
                                    ui.label(RichText::new(format!("~{} MWt", per_unit_mwt)).font(FontId::monospace(9.5_f32)).color(pal.warn));
                                    ui.label(RichText::new(&p.status).font(FontId::monospace(9.2_f32)).color(pal.accent_bright));
                                    ui.end_row();
                                }
                            });
                    });

                // Thermal circuit vector schematic + Independent Regional Safecast Radiation Context
                draw_nuclear_schematic(ui, &prof, pal);

                Frame::new()
                    .fill(pal.bg_deep)
                    .stroke(Stroke::new(1.0_f32, pal.border_dim))
                    .corner_radius(CornerRadius::same(2))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("INDEPENDENT ENVIRONMENTAL & REGIONAL GRID TELEMETRY")
                                .font(FontId::monospace(9.8_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        );
                        if let Some((sen, dist_km)) = nearest_safecast_sensor(p.lat_deg, p.lon_deg, &telemetry.radiation_sensors) {
                            let dose_col = if sen.usv_h >= 0.35 { pal.warn } else { pal.ok };
                            dossier_kv(
                                ui,
                                "NEAREST SAFECAST MONITOR (INDEPENDENT)",
                                &format!("{:.3} µSv/h ({:.0} km away · {})", sen.usv_h, dist_km, sen.location_name),
                                dose_col,
                                pal,
                            );
                        } else {
                            dossier_kv(ui, "SAFECAST REGIONAL RADIATION", "No live sensor in current window", pal.text_dim, pal);
                        }
                        if let Some(ren) = p.live_renewable_pct {
                            dossier_kv(ui, "NATIONAL GRID RENEWABLE SHARE", &format!("{ren:.1}% (Energy-Charts Live — regional grid mix, not site output)"), pal.ok, pal);
                        }
                        dossier_kv(ui, "COOLING ARCHITECTURE", prof.cooling_system, pal.text, pal);
                    });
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
                        ui.label(
                            RichText::new("RAW AVIATION METAR DISPATCH")
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        );
                        ui.label(
                            RichText::new(&s.raw_metar)
                                .font(FontId::monospace(10.5_f32))
                                .color(pal.ok),
                        );
                    });
            }
        }
        SelectedTarget::Datacenter(id) => {
            if let Some(d) = telemetry.datacenters.iter().find(|d| &d.id == id) {
                // Show nearest submarine cable landing stations within 400 km!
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
                        ui.label(
                            RichText::new("NEARBY SUBSEA FIBER LANDING CORRIDORS (< 450 km)")
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        );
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
        _ => {}
    }
}
