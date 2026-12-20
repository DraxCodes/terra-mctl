//! Unified Single-List Cartographic Label Engine & News Desk Filter Ribbon for TERRA-MCTL.
//!
//! Fixes the dual collision-list bug (`placed_labels` vs `label_rects`) by routing every
//! projected reticle callout, merged city+weather label, vector place, aerodrome, highway
//! shield, street name, specialty badge, and Priority 4e news headline pill through ONE
//! unified `LabelPlacer` occupancy list pre-seeded with `HudLayout` sidebar rectangles.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use egui::{
    Align2, Area, Button, Color32, Context, CornerRadius, FontId, Id, LayerId, Margin, Order,
    Painter, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2,
};

use crate::camera::PlanetCamera;
use crate::config::{AppConfig, LayerPreset, StyleTheme, WeatherBadgeMetric};
use crate::feeds::events::NewsItem;
use crate::feeds::satellites::{HUBBLE_NORAD_ID, ISS_NORAD_ID, TIANGONG_NORAD_ID};
use crate::feeds::ships::ShipCategory;
use crate::feeds::vector_tiles::VectorLabelKind;
use crate::feeds::weather::RegionalWeatherPoint;
use crate::feeds::{SelectedTarget, TelemetryState};
use crate::geo_data::GeoDataset;
use crate::geodesy::{geodetic_to_flat_vec2, geodetic_to_world_vec3, haversine_km};
use crate::renderer::resolve_selected_pos;

use super::{
    draw_corner_brackets, draw_provenance_badge, draw_vsep, dsn_complex_upper, format_commas_i64,
    format_countdown, panel_frame_margin, select_callout_rect_with_hysteresis, truncate_label,
    HudLayout, HudPalette,
};

/// Altitude-tiered cartographic label density budgets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LabelBudget {
    pub max_carto_labels: usize,
    pub max_highway_shields: usize,
    pub max_street_names: usize,
    pub allow_minor_places: bool,
    pub shield_repeat_px: f32,
    pub street_repeat_px: f32,
}

impl LabelBudget {
    pub(crate) fn for_altitude(alt_km: f64) -> Self {
        if alt_km > 12_000.0 {
            Self {
                max_carto_labels: 28,
                max_highway_shields: 0,
                max_street_names: 0,
                allow_minor_places: false,
                shield_repeat_px: 200.0,
                street_repeat_px: 300.0,
            }
        } else if alt_km > 4_000.0 {
            Self {
                max_carto_labels: 40,
                max_highway_shields: 0,
                max_street_names: 0,
                allow_minor_places: false,
                shield_repeat_px: 200.0,
                street_repeat_px: 300.0,
            }
        } else if alt_km > 1_000.0 {
            Self {
                max_carto_labels: 48,
                max_highway_shields: 0,
                max_street_names: 0,
                allow_minor_places: false,
                shield_repeat_px: 200.0,
                street_repeat_px: 300.0,
            }
        } else if alt_km > 18.0 {
            // Suppress minor village/hamlet spam at regional altitudes (e.g. 650 km):
            // only reveal priority >= 2 towns once zoomed well below 80 km.
            Self {
                max_carto_labels: 44,
                max_highway_shields: 10,
                max_street_names: 0,
                allow_minor_places: alt_km < 80.0,
                shield_repeat_px: 200.0,
                street_repeat_px: 300.0,
            }
        } else {
            Self {
                max_carto_labels: 38,
                max_highway_shields: 10,
                max_street_names: 14,
                allow_minor_places: true,
                shield_repeat_px: 200.0,
                street_repeat_px: 300.0,
            }
        }
    }
}

/// Single unified screen-space occupancy registry shared by ALL callouts, labels, shields,
/// weather merges, and news headline pills. Pre-seeded with active HUD panel rectangles.
pub(crate) struct LabelPlacer {
    bounds: Rect,
    occupied: Vec<Rect>,
    /// Tracks placed positions for repeat-spaced labels (highway shields, street names) by normalized key.
    repeat_positions: HashMap<String, Vec<Pos2>>,
    /// Deduplicates identical normalized place/city names across Natural Earth & MVT vector layers.
    placed_names: HashSet<String>,
}

impl LabelPlacer {
    pub(crate) fn new(layout: &HudLayout, top_banner_rect: Option<Rect>) -> Self {
        let mut occupied = Vec::with_capacity(96);
        if let Some(left) = layout.left_panel_rect {
            occupied.push(left.expand(6.0_f32));
        }
        if let Some(right) = layout.right_panel_rect {
            occupied.push(right.expand(6.0_f32));
        }
        if let Some(banner) = top_banner_rect {
            occupied.push(banner.expand(6.0_f32));
        }
        Self {
            bounds: layout.safe_map_bounds,
            occupied,
            repeat_positions: HashMap::new(),
            placed_names: HashSet::new(),
        }
    }

    pub(crate) fn has_placed_name(&self, name: &str) -> bool {
        self.placed_names.contains(&name.trim().to_ascii_uppercase())
    }

    pub(crate) fn record_placed_name(&mut self, name: &str) {
        self.placed_names.insert(name.trim().to_ascii_uppercase());
    }

    pub(crate) fn bounds(&self) -> Rect {
        self.bounds
    }

    pub(crate) fn occupied(&self) -> &[Rect] {
        &self.occupied
    }

    pub(crate) fn push_occupied(&mut self, rect: Rect) {
        self.occupied.push(rect);
    }

    pub(crate) fn collides(&self, rect: Rect, pad: f32) -> bool {
        self.occupied
            .iter()
            .any(|existing| existing.expand(pad).intersects(rect))
    }

    /// Try placing a rect at one of the candidate center points without colliding or clipping.
    pub(crate) fn try_place_centered(
        &mut self,
        candidates: &[Pos2],
        size: Vec2,
        pad: f32,
    ) -> Option<Rect> {
        for &cand in candidates {
            let rect = Rect::from_center_size(cand, size);
            if self.bounds.contains_rect(rect) && !self.collides(rect, pad) {
                self.occupied.push(rect);
                return Some(rect);
            }
        }
        None
    }

    /// Try placing an exact rect (returns `false` if outside safe bounds or overlapping anything).
    pub(crate) fn try_place_rect(&mut self, rect: Rect, pad: f32) -> bool {
        if !self.bounds.contains_rect(rect) || self.collides(rect, pad) {
            return false;
        }
        self.occupied.push(rect);
        true
    }

    /// Check repeat-distance spacing for identical highway shields or street names.
    pub(crate) fn passes_repeat_spacing(&self, key: &str, pos: Pos2, min_dist_px: f32) -> bool {
        let norm = key.trim().to_ascii_uppercase();
        if let Some(pts) = self.repeat_positions.get(&norm) {
            let min_d2 = min_dist_px * min_dist_px;
            if pts.iter().any(|p| p.distance_sq(pos) < min_d2) {
                return false;
            }
        }
        true
    }

    pub(crate) fn record_repeat_pos(&mut self, key: &str, pos: Pos2) {
        let norm = key.trim().to_ascii_uppercase();
        self.repeat_positions.entry(norm).or_default().push(pos);
    }
}

/// 8-direction dark text casing / halo directly behind map typography (replaces heavy black boxes).
pub(crate) fn paint_haloed_text(
    painter: &Painter,
    pos: Pos2,
    text: &str,
    font: FontId,
    fg: Color32,
    halo_alpha: u8,
) {
    let halo_col = Color32::from_rgba_unmultiplied(4, 10, 8, halo_alpha);
    const OFFSETS: [Vec2; 8] = [
        Vec2::new(-1.0, 0.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(0.0, -1.0),
        Vec2::new(0.0, 1.0),
        Vec2::new(-1.0, -1.0),
        Vec2::new(1.0, -1.0),
        Vec2::new(-1.0, 1.0),
        Vec2::new(1.0, 1.0),
    ];
    for off in OFFSETS {
        let g = painter.layout_no_wrap(text.to_string(), font.clone(), halo_col);
        painter.galley(pos + off, g, halo_col);
    }
    let main_g = painter.layout_no_wrap(text.to_string(), font, fg);
    painter.galley(pos, main_g, fg);
}

/// Paint a two-segment haloed merged label (e.g. `LONDON` in crisp text + ` · 7°C` in metric tint).
fn paint_haloed_merged_label(
    painter: &Painter,
    pos: Pos2,
    city_text: &str,
    metric_suffix: &str,
    font: FontId,
    city_fg: Color32,
    metric_fg: Color32,
    halo_alpha: u8,
) {
    let city_w = painter
        .layout_no_wrap(city_text.to_string(), font.clone(), city_fg)
        .size()
        .x;
    paint_haloed_text(painter, pos, city_text, font.clone(), city_fg, halo_alpha);
    paint_haloed_text(
        painter,
        Pos2::new(pos.x + city_w, pos.y),
        metric_suffix,
        font,
        metric_fg,
        halo_alpha,
    );
}

/// Active filter chips for the Top-Center News Desk Ribbon.
pub(crate) const NEWS_FILTER_CHIPS: [&str; 8] = [
    "ALL", "MIL", "AMERICAS", "EUROPE", "MENA", "AFRICA", "ASIA-PAC", "OCEANIA",
];

/// Determines whether a `NewsItem` matches the active News Desk filter chip.
pub(crate) fn news_item_matches_filter(item: &NewsItem, filter: &str) -> bool {
    match filter {
        "ALL" | "" => true,
        "MIL" => item.is_military_related,
        region => classify_news_theater(item) == region,
    }
}

/// Classifies a `NewsItem` into one of the 6 global news desk theaters using `region_label`
/// keywords with exact geodetic lat/lon fallback.
pub(crate) fn classify_news_theater(item: &NewsItem) -> &'static str {
    let r = item.region_label.to_ascii_lowercase();
    if r.contains("australia")
        || r.contains("zealand")
        || r.contains("oceania")
        || r.contains("papua")
        || r.contains("fiji")
        || r.contains("tasman")
        || r.contains("coral sea")
    {
        return "OCEANIA";
    }
    if r.contains("middle east")
        || r.contains("gaza")
        || r.contains("israel")
        || r.contains("iran")
        || r.contains("iraq")
        || r.contains("syria")
        || r.contains("yemen")
        || r.contains("red sea")
        || r.contains("hormuz")
        || r.contains("suez")
        || r.contains("saudi")
        || r.contains("lebanon")
        || r.contains("egypt")
        || r.contains("morocco")
        || r.contains("libya")
        || r.contains("tunisia")
        || r.contains("algeria")
        || r.contains("uae")
        || r.contains("qatar")
        || r.contains("jordan")
    {
        return "MENA";
    }
    if r.contains("africa")
        || r.contains("sudan")
        || r.contains("nigeria")
        || r.contains("kenya")
        || r.contains("ethiopia")
        || r.contains("congo")
        || r.contains("somalia")
        || r.contains("sahel")
        || r.contains("cape")
        || r.contains("gulf of guinea")
    {
        return "AFRICA";
    }
    if r.contains("europe")
        || r.contains("uk")
        || r.contains("britain")
        || r.contains("london")
        || r.contains("france")
        || r.contains("germany")
        || r.contains("ukraine")
        || r.contains("russia")
        || r.contains("baltic")
        || r.contains("black sea")
        || r.contains("north sea")
        || r.contains("poland")
        || r.contains("italy")
        || r.contains("spain")
        || r.contains("nordic")
        || r.contains("sweden")
        || r.contains("norway")
        || r.contains("finland")
        || r.contains("mediterranean")
        || r.contains("turkey")
    {
        return "EUROPE";
    }
    if r.contains("america")
        || r.contains("united states")
        || r.contains("u.s.")
        || r.contains("usa")
        || r.contains("canada")
        || r.contains("mexico")
        || r.contains("brazil")
        || r.contains("argentina")
        || r.contains("colombia")
        || r.contains("chile")
        || r.contains("peru")
        || r.contains("caribbean")
        || r.contains("panama")
        || r.contains("washington")
        || r.contains("new york")
        || r.contains("texas")
        || r.contains("california")
    {
        return "AMERICAS";
    }
    if r.contains("asia")
        || r.contains("china")
        || r.contains("japan")
        || r.contains("tokyo")
        || r.contains("korea")
        || r.contains("taiwan")
        || r.contains("india")
        || r.contains("pakistan")
        || r.contains("vietnam")
        || r.contains("philippines")
        || r.contains("indonesia")
        || r.contains("singapore")
        || r.contains("south china")
        || r.contains("malacca")
        || r.contains("pacific")
    {
        return "ASIA-PAC";
    }

    // Geodetic fallback from item coordinates
    let lat = item.lat_deg;
    let lon = item.lon_deg;
    if lon < -25.0 {
        "AMERICAS"
    } else if lon >= 110.0 && lat < -8.0 {
        "OCEANIA"
    } else if lon >= 60.0 {
        "ASIA-PAC"
    } else if lat >= 35.5 && lon >= -25.0 && lon < 60.0 {
        "EUROPE"
    } else if lat >= 12.0 && lon >= -18.0 && lon < 60.0 {
        "MENA"
    } else {
        "AFRICA"
    }
}

/// Whether a news item represents subsea cable / maritime shipping news (cyan pill tint).
fn is_maritime_or_cable_news(item: &NewsItem) -> bool {
    if item.source.eq_ignore_ascii_case("SUBTEL-CABLE") {
        return true;
    }
    let combined = format!("{} {}", item.region_label, item.title).to_ascii_lowercase();
    [
        "cable",
        "subsea",
        "maritime",
        "shipping",
        "strait",
        "canal",
        "baltic sea",
        "red sea",
        "north sea",
        "south china sea",
        "tanker",
        "vessel",
        "port ",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
}

/// Interactive Top-Center News Desk Filter Ribbon (`ALL · MIL · AMERICAS · EUROPE · MENA · AFRICA · ASIA-PAC · OCEANIA`).
/// Stores active filter in egui temp state `Id::new("terra_news_filter")`.
pub(crate) fn draw_news_desk_ribbon(
    ctx: &Context,
    theme: StyleTheme,
    telemetry: &TelemetryState,
    pal: &HudPalette,
    x_offset: f32,
    y_offset: f32,
) {
    let filter_id = Id::new("terra_news_filter");
    let mut active_filter = ctx
        .data_mut(|d| d.get_temp::<String>(filter_id))
        .unwrap_or_else(|| "ALL".to_string());

    let total = telemetry.news_items.len();
    let matching = telemetry
        .news_items
        .iter()
        .filter(|n| news_item_matches_filter(n, &active_filter))
        .count();

    Area::new(Id::new("terra_news_desk_banner"))
        .anchor(Align2::CENTER_TOP, Vec2::new(x_offset, y_offset))
        .order(Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            let mut frame = panel_frame_margin(theme, pal, Margin::symmetric(10, 4));
            frame.stroke = Stroke::new(1.0_f32, pal.warn);
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0_f32;
                    draw_provenance_badge(ui, "NEWS DESK", pal.warn);
                    let count_txt = if active_filter == "ALL" {
                        format!("{total} LIVE")
                    } else {
                        format!("{matching}/{total} LIVE")
                    };
                    ui.label(
                        RichText::new(count_txt)
                            .font(FontId::monospace(9.0_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );
                    draw_vsep(ui, pal);
                    for chip in NEWS_FILTER_CHIPS {
                        let is_active = active_filter == chip;
                        let col = if chip == "MIL" {
                            pal.err
                        } else if is_active {
                            pal.accent_bright
                        } else {
                            pal.text_dim
                        };
                        let btn = Button::new(
                            RichText::new(chip)
                                .font(FontId::monospace(8.4_f32))
                                .color(col)
                                .strong(),
                        )
                        .fill(if is_active { pal.bg_active } else { pal.bg_deep })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if is_active {
                                if chip == "MIL" {
                                    pal.err
                                } else {
                                    pal.warn
                                }
                            } else {
                                pal.border_dim
                            },
                        ))
                        .min_size(Vec2::new(0.0_f32, 16.0_f32));
                        if ui.add(btn).clicked() {
                            active_filter = chip.to_string();
                        }
                    }
                });
            });
        });

    ctx.data_mut(|d| d.insert_temp(filter_id, active_filter));
}

/// Format active weather metric value + readable tint color for merged city+weather labels.
fn format_merged_weather_metric(
    pt: &RegionalWeatherPoint,
    metric: WeatherBadgeMetric,
) -> Option<(String, Color32)> {
    match metric {
        WeatherBadgeMetric::Temp => {
            let t = pt.temp_c?;
            let col = if t <= -10.0 {
                Color32::from_rgb(156, 186, 255)
            } else if t <= 0.0 {
                Color32::from_rgb(108, 224, 255)
            } else if t <= 10.0 {
                Color32::from_rgb(104, 240, 232)
            } else if t <= 20.0 {
                Color32::from_rgb(112, 248, 178)
            } else if t <= 30.0 {
                Color32::from_rgb(255, 214, 102)
            } else {
                Color32::from_rgb(255, 128, 114)
            };
            Some((format!("{:.0}°C", t.round()), col))
        }
        WeatherBadgeMetric::Wind => {
            let ws = pt.wind_speed_mps?;
            let kt = ws / 0.514_444;
            let col = if kt < 8.0 {
                Color32::from_rgb(116, 234, 224)
            } else if kt < 18.0 {
                Color32::from_rgb(122, 210, 255)
            } else if kt < 30.0 {
                Color32::from_rgb(255, 184, 102)
            } else {
                Color32::from_rgb(255, 118, 192)
            };
            Some((format!("{:.0}kt", kt.round()), col))
        }
        WeatherBadgeMetric::Aqi => {
            let aqi = pt.us_aqi?;
            let col = if aqi <= 50 {
                Color32::from_rgb(102, 244, 162)
            } else if aqi <= 100 {
                Color32::from_rgb(252, 228, 104)
            } else if aqi <= 150 {
                Color32::from_rgb(255, 166, 88)
            } else {
                Color32::from_rgb(255, 108, 122)
            };
            Some((format!("AQ{aqi}"), col))
        }
        WeatherBadgeMetric::Precip => {
            let pr = pt.precip_mm?;
            let col = if pr < 0.1 {
                Color32::from_rgb(142, 204, 232)
            } else if pr < 1.5 {
                Color32::from_rgb(104, 192, 255)
            } else if pr < 5.0 {
                Color32::from_rgb(190, 138, 255)
            } else {
                Color32::from_rgb(255, 118, 146)
            };
            Some((format!("{pr:.1}mm"), col))
        }
        WeatherBadgeMetric::FogVis => {
            let v = pt.visibility_km?;
            let col = if v < 1.5 {
                Color32::from_rgb(255, 174, 108)
            } else if v < 6.0 {
                Color32::from_rgb(246, 224, 148)
            } else {
                Color32::from_rgb(128, 240, 206)
            };
            Some((format!("{v:.0}km"), col))
        }
        WeatherBadgeMetric::Humidity => {
            let h = pt.humidity_pct?;
            let col = if h >= 85.0 {
                Color32::from_rgb(112, 206, 255)
            } else if h >= 55.0 {
                Color32::from_rgb(112, 242, 202)
            } else {
                Color32::from_rgb(252, 222, 132)
            };
            Some((format!("{h:.0}%"), col))
        }
    }
}

/// Main unified projected screen-space callout & cartographic label engine.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_screen_callouts(
    ctx: &Context,
    config: &AppConfig,
    camera: &PlanetCamera,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    layout: &HudLayout,
    now: DateTime<Utc>,
    viewport_w: f32,
    viewport_h: f32,
    ppp: f32,
    hud_w: f32,
    hud_h: f32,
) {
    let painter = ctx.layer_painter(LayerId::background());
    let in_flight_view = camera.view_mode.is_flight_view();
    let alt_km = camera.altitude_km();
    let budget = LabelBudget::for_altitude(alt_km);

    // Radar contrast protection: deepen dark halo opacity from 220 -> 245 when bright dBZ radar is ON
    let halo_alpha: u8 = if config.layers.weather_radar { 245 } else { 220 };

    // Reserve top-center banner area when a banner is active so labels never spawn underneath it
    let top_banner_reserved = if !in_flight_view
        && ((config.layers.weather_badges
            && alt_km < 320.0
            && telemetry.pinpoint_weather.is_some())
            || (config.active_preset == Some(LayerPreset::News) && config.layers.news_events)
            || (config.layers.financial_hubs
                && (config.active_preset == Some(LayerPreset::Finance)
                    || matches!(telemetry.selected, Some(SelectedTarget::FinancialHub(_))))))
    {
        let cx = hud_w * 0.5_f32 + layout.top_center_x_offset(hud_w);
        Some(Rect::from_center_size(
            Pos2::new(cx, layout.top_bar_h + 20.0_f32),
            Vec2::new(520.0_f32, 32.0_f32),
        ))
    } else if in_flight_view {
        Some(Rect::from_center_size(
            Pos2::new(hud_w * 0.5_f32, 62.0_f32),
            Vec2::new(340.0_f32, 64.0_f32),
        ))
    } else {
        None
    };

    let mut placer = LabelPlacer::new(layout, top_banner_reserved);
    let bounds = placer.bounds();
    let cam = camera.frame(viewport_w, viewport_h);

    let anchor_mem_id = Id::new("terra_callout_anchor_mem");
    let mut anchor_mem: HashMap<String, usize> =
        ctx.data_mut(|d| d.get_temp::<HashMap<String, usize>>(anchor_mem_id).unwrap_or_default());

    let active_news_filter = ctx
        .data_mut(|d| d.get_temp::<String>(Id::new("terra_news_filter")))
        .unwrap_or_else(|| "ALL".to_string());

    let project_pt = |pos_globe: glam::Vec3, pos_flat: glam::Vec2| -> Option<Pos2> {
        let (px, _) = cam.project_to_screen(pos_globe, pos_flat)?;
        let pt = Pos2::new(px.x / ppp, px.y / ppp);
        bounds.contains(pt).then_some(pt)
    };

    // Priority 1: Always place SelectedTarget FIRST so every lower-priority label yields to it!
    let selected_is_iss = telemetry.selected == Some(SelectedTarget::Satellite(ISS_NORAD_ID));
    if let Some(ref sel) = telemetry.selected {
        if !selected_is_iss {
            draw_selected_target_callout(
                &painter,
                sel,
                telemetry,
                geo,
                now,
                alt_km,
                pal,
                &project_pt,
                &mut placer,
                &mut anchor_mem,
            );
        }
    }

    // Priority 2: ISS (ZARYA), Tiangong & Hubble (suppressed here in flight view where sky pass block caps overhead sats to 3)
    if config.layers.satellites && !in_flight_view {
        if let Some(iss) = telemetry.find_satellite(ISS_NORAD_ID) {
            if iss.valid {
                let pos_globe = iss.world_pos.as_vec3();
                let pos_flat = geodetic_to_flat_vec2(iss.lat_deg, iss.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let title = if telemetry.track_iss {
                        "ISS (ZARYA) [LOCK]"
                    } else {
                        "ISS (ZARYA)"
                    };
                    let sub = format!("ALT {:.0} km  {:.2} km/s", iss.alt_km, iss.speed_kms);
                    draw_tactical_callout(
                        &painter,
                        pt,
                        if selected_is_iss { 9.0_f32 } else { 7.5_f32 },
                        pal.iss_col,
                        title,
                        Some(&sub),
                        selected_is_iss,
                        true,
                        "ISS_ZARYA",
                        pal,
                        &mut placer,
                        &mut anchor_mem,
                    );
                }
            }
        }
        for &(norad_id, label_tag, key_tag) in &[
            (TIANGONG_NORAD_ID, "CSS (TIANGONG)", "CSS_TIANGONG"),
            (HUBBLE_NORAD_ID, "HUBBLE (HST)", "HUBBLE_HST"),
        ] {
            if telemetry.selected == Some(SelectedTarget::Satellite(norad_id)) {
                continue;
            }
            if let Some(sat) = telemetry.find_satellite(norad_id) {
                if sat.valid && sat.category.is_enabled(&config.layers) {
                    let pos_globe = sat.world_pos.as_vec3();
                    let pos_flat = geodetic_to_flat_vec2(sat.lat_deg, sat.lon_deg);
                    if let Some(pt) = project_pt(pos_globe, pos_flat) {
                        let sub = format!("ALT {:.0} km  {:.1} km/s", sat.alt_km, sat.speed_kms);
                        draw_tactical_callout(
                            &painter,
                            pt,
                            6.0_f32,
                            pal.info,
                            label_tag,
                            Some(&sub),
                            false,
                            false,
                            key_tag,
                            pal,
                            &mut placer,
                            &mut anchor_mem,
                        );
                    }
                }
            }
        }
    }

    // Priority 2b (Flight View Cleanliness): ONLY nearby airspace traffic (max 6), overhead ISS/stations (max 3),
    // and nearby major cities (<= 250 km) — completely suppressing weather badges, finance/power/NEO pills, shields & streets!
    if let Some(fp) = camera.flight_pose {
        let followed_icao = camera.view_mode.followed_aircraft();
        let draw_flight_tag = |placer: &mut LabelPlacer,
                               pt: Pos2,
                               accent: Color32,
                               line1: &str,
                               line2: &str| {
            let g1 = painter.layout_no_wrap(line1.to_string(), FontId::monospace(9.0_f32), accent);
            let g2 = painter.layout_no_wrap(
                line2.to_string(),
                FontId::monospace(8.0_f32),
                Color32::from_rgb(218, 236, 245),
            );
            let w = g1.size().x.max(g2.size().x);
            let h = g1.size().y + g2.size().y + 1.0_f32;
            let pad = Vec2::new(5.0_f32, 2.5_f32);
            let box_sz = Vec2::new(w, h) + pad * 2.0_f32;
            let rect = Rect::from_min_size(
                Pos2::new(pt.x + 10.0_f32, pt.y - box_sz.y * 0.5_f32),
                box_sz,
            );
            if !placer.try_place_rect(rect, 4.0_f32) {
                return false;
            }
            painter.circle_filled(pt, 3.2_f32, Color32::from_rgba_unmultiplied(4, 9, 14, 220));
            painter.circle_filled(pt, 2.0_f32, accent);
            painter.line_segment(
                [Pos2::new(pt.x + 3.0, pt.y), Pos2::new(rect.left(), pt.y)],
                Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 175),
                ),
            );
            painter.rect_filled(
                rect,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(6, 12, 18, 214),
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(
                    0.9_f32,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 155),
                ),
                StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_min_max(rect.min, Pos2::new(rect.left() + 2.0, rect.bottom())),
                CornerRadius::ZERO,
                accent,
            );
            let tx = rect.left() + pad.x + 1.0;
            let ty = rect.top() + pad.y;
            painter.galley(Pos2::new(tx, ty), g1, accent);
            painter.galley(
                Pos2::new(tx, ty + 10.0),
                g2,
                Color32::from_rgb(218, 236, 245),
            );
            true
        };

        // Nearby airspace traffic (max 6)
        if config.layers.aircraft || config.layers.military_aircraft {
            let mut nearby_air: Vec<(f64, Pos2, String, String, Color32)> = Vec::new();
            for ac in &telemetry.aircraft {
                if followed_icao == Some(ac.icao24.as_str()) {
                    continue;
                }
                if ac.is_military && !config.layers.military_aircraft {
                    continue;
                }
                if !ac.is_military && !config.layers.aircraft {
                    continue;
                }
                let kin = ac.current_kinematics(now);
                let dist_km = haversine_km(fp.lat_deg, fp.lon_deg, kin.lat_deg, kin.lon_deg);
                if dist_km > 240.0 {
                    continue;
                }
                let vis_alt_m = if ac.on_ground {
                    PlanetCamera::FLIGHT_GROUND_DATUM_M
                } else {
                    PlanetCamera::FLIGHT_GROUND_DATUM_M + kin.alt_m.max(25.0)
                };
                let g = geodetic_to_world_vec3(kin.lat_deg, kin.lon_deg, vis_alt_m);
                let f = geodetic_to_flat_vec2(kin.lat_deg, kin.lon_deg);
                let Some(pt) = project_pt(g, f) else { continue };
                let cs = if ac.callsign.is_empty() {
                    ac.icao24.to_uppercase()
                } else {
                    ac.callsign.clone()
                };
                let fl_str = if ac.on_ground {
                    "GND".to_string()
                } else {
                    let ft = (kin.alt_m * 3.280_84).round() as i64;
                    if ft >= 18_000 {
                        format!("FL{:03}", ft / 100)
                    } else {
                        format!("{} FT", format_commas_i64(ft))
                    }
                };
                let col = if ac.is_military { pal.warn } else { pal.air_col };
                nearby_air.push((dist_km, pt, cs, format!("{fl_str} · {:.0} KM", dist_km), col));
            }
            nearby_air.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut placed_air = 0usize;
            for (_, pt, l1, l2, col) in nearby_air {
                if placed_air >= 6 {
                    break;
                }
                if draw_flight_tag(&mut placer, pt, col, &l1, &l2) {
                    placed_air += 1;
                }
            }
        }

        // Overhead ISS / space stations / satellites (max 3)
        if config.layers.satellites {
            let mut overhead_sats: Vec<(u8, f64, Pos2, String, String, Color32)> = Vec::new();
            for sat in &telemetry.satellites {
                if !sat.valid || !sat.category.is_enabled(&config.layers) {
                    continue;
                }
                let g = sat.world_pos.as_vec3();
                let f = geodetic_to_flat_vec2(sat.lat_deg, sat.lon_deg);
                let Some(pt) = project_pt(g, f) else { continue };
                if pt.y > hud_h * 0.68 {
                    continue;
                }
                let dist_km = haversine_km(fp.lat_deg, fp.lon_deg, sat.lat_deg, sat.lon_deg);
                let prio = if sat.norad_id == ISS_NORAD_ID {
                    0
                } else if sat.norad_id == TIANGONG_NORAD_ID || sat.norad_id == HUBBLE_NORAD_ID {
                    1
                } else {
                    2
                };
                let col = if prio == 0 {
                    pal.iss_col
                } else if prio == 1 {
                    pal.accent_bright
                } else {
                    pal.info
                };
                let name = truncate_label(&sat.name, 16);
                let sub = format!("ALT {:.0} KM · {:.0} KM", sat.alt_km, dist_km);
                overhead_sats.push((prio, dist_km, pt, format!("SAT {name}"), sub, col));
            }
            overhead_sats.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
            let mut placed_sats = 0usize;
            for (_, _, pt, l1, l2, col) in overhead_sats {
                if placed_sats >= 3 {
                    break;
                }
                if draw_flight_tag(&mut placer, pt, col, &l1, &l2) {
                    placed_sats += 1;
                }
            }
        }

        // Nearby cities only (<= 250 km from aircraft), crisp haloed text, max 8
        if config.layers.map_labels {
            let mut nearby_cities = 0usize;
            for lbl in geo.map_labels.iter().filter(|l| matches!(l.tier, 1 | 2)) {
                if nearby_cities >= 8 {
                    break;
                }
                if haversine_km(fp.lat_deg, fp.lon_deg, lbl.lat, lbl.lon) > 250.0 {
                    continue;
                }
                let Some(pt) = project_pt(
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                ) else {
                    continue;
                };
                let font = FontId::monospace(9.5_f32);
                let sz = painter
                    .layout_no_wrap(lbl.name.to_string(), font.clone(), pal.text)
                    .size();
                if let Some(rect) = placer.try_place_centered(&[Pos2::new(pt.x, pt.y - 8.0)], sz, 4.0) {
                    painter.circle_filled(pt, 2.2_f32, Color32::from_rgba_unmultiplied(4, 10, 8, halo_alpha));
                    painter.circle_filled(pt, 1.3_f32, pal.text);
                    paint_haloed_text(&painter, rect.min, lbl.name, font, pal.text, halo_alpha);
                    nearby_cities += 1;
                }
            }
        }

        if anchor_mem.len() > 96 {
            anchor_mem.clear();
        }
        ctx.data_mut(|d| d.insert_temp(anchor_mem_id, anchor_mem));
        return;
    }

    // Build weather point index for Merged City + Weather Labels (LONDON · 7°C)
    let (focus_lat, focus_lon) = camera.focus_lat_lon();
    let fallback_wx_pts;
    let wx_points: &[RegionalWeatherPoint] = if config.layers.weather_badges {
        if alt_km > 7_500.0 {
            if !telemetry.global_weather.zone_badges.is_empty() {
                &telemetry.global_weather.zone_badges
            } else {
                fallback_wx_pts = crate::feeds::weather::synthesize_regional_badges_fallback(
                    focus_lat,
                    focus_lon,
                    alt_km,
                    &telemetry.weather_stations,
                    &telemetry.global_weather,
                );
                &fallback_wx_pts
            }
        } else if !telemetry.regional_weather.is_empty() {
            &telemetry.regional_weather
        } else {
            fallback_wx_pts = crate::feeds::weather::synthesize_regional_badges_fallback(
                focus_lat,
                focus_lon,
                alt_km,
                &telemetry.weather_stations,
                &telemetry.global_weather,
            );
            if !fallback_wx_pts.is_empty() {
                &fallback_wx_pts
            } else {
                &telemetry.global_weather.zone_badges
            }
        }
    } else {
        &[]
    };

    let mut wx_by_name: HashMap<String, usize> = HashMap::with_capacity(wx_points.len());
    for (idx, pt) in wx_points.iter().enumerate() {
        wx_by_name
            .entry(pt.name.trim().to_ascii_uppercase())
            .or_insert(idx);
    }
    let mut consumed_wx: HashSet<usize> = HashSet::new();

    // Priority 3: Unified Single-List Cartographic Labels (Haloed Text + Merged City+Weather + Aerodrome/Shield Pills)
    let mut carto_count: usize = 0;

    if config.layers.map_labels {
        let country_col = Color32::from_rgba_unmultiplied(
            pal.accent_bright.r(),
            pal.accent_bright.g(),
            pal.accent_bright.b(),
            228,
        );
        let ocean_col = Color32::from_rgba_unmultiplied(
            pal.info.r(),
            pal.info.g(),
            pal.info.b(),
            175,
        );
        let capital_col = Color32::from_rgb(240, 248, 252);
        let city_col = Color32::from_rgba_unmultiplied(
            pal.text.r(),
            pal.text.g(),
            pal.text.b(),
            232,
        );
        let street_col = Color32::from_rgba_unmultiplied(
            pal.accent_bright.r(),
            pal.accent_bright.g(),
            pal.accent_bright.b(),
            226,
        );

        let draw_halo_map_label = |placer: &mut LabelPlacer,
                                   consumed_wx: &mut HashSet<usize>,
                                   carto_count: &mut usize,
                                   pos_globe: glam::Vec3,
                                   pos_flat: glam::Vec2,
                                   text: &str,
                                   font_sz: f32,
                                   col: Color32,
                                   draw_dot: bool,
                                   allow_wx_merge: bool|
         -> bool {
            if *carto_count >= budget.max_carto_labels {
                return false;
            }
            if placer.has_placed_name(text) {
                return false;
            }
            let Some(pt) = project_pt(pos_globe, pos_flat) else {
                return false;
            };
            let font = FontId::monospace(font_sz);

            // Check if a live regional weather point matches this city -> merge into ONE crisp haloed label `CITY · 7°C`!
            let merged_wx = if allow_wx_merge && config.layers.weather_badges {
                let norm = text.trim().to_ascii_uppercase();
                wx_by_name.get(&norm).and_then(|&wx_idx| {
                    let wx_pt = &wx_points[wx_idx];
                    format_merged_weather_metric(wx_pt, config.weather_metric)
                        .map(|(val_s, val_col)| (wx_idx, format!(" · {val_s}"), val_col))
                })
            } else {
                None
            };

            let total_sz = if let Some((_, ref suffix, _)) = merged_wx {
                let combined = format!("{text}{suffix}");
                painter
                    .layout_no_wrap(combined, font.clone(), col)
                    .size()
            } else {
                painter
                    .layout_no_wrap(text.to_string(), font.clone(), col)
                    .size()
            };

            let base_y = pt.y - if draw_dot { 9.5_f32 } else { 0.0_f32 };
            let candidates = if draw_dot {
                [
                    Pos2::new(pt.x, base_y),
                    Pos2::new(pt.x, pt.y + 10.5_f32),
                    Pos2::new(pt.x + total_sz.x * 0.5_f32 + 6.0_f32, pt.y),
                    Pos2::new(pt.x - total_sz.x * 0.5_f32 - 6.0_f32, pt.y),
                ]
            } else {
                [
                    Pos2::new(pt.x, pt.y),
                    Pos2::new(pt.x, pt.y - 13.0_f32),
                    Pos2::new(pt.x, pt.y + 13.0_f32),
                    Pos2::new(pt.x + 18.0_f32, pt.y),
                ]
            };

            let Some(rect) = placer.try_place_centered(&candidates, total_sz, 3.5_f32) else {
                return false;
            };
            placer.record_placed_name(text);
            *carto_count += 1;

            if draw_dot {
                painter.circle_filled(
                    pt,
                    2.5_f32,
                    Color32::from_rgba_unmultiplied(4, 10, 8, halo_alpha),
                );
                painter.circle_filled(pt, 1.5_f32, col);
            }

            if let Some((wx_idx, suffix, val_col)) = merged_wx {
                consumed_wx.insert(wx_idx);
                paint_haloed_merged_label(
                    &painter,
                    rect.min,
                    text,
                    &suffix,
                    font,
                    col,
                    val_col,
                    halo_alpha,
                );
            } else {
                paint_haloed_text(&painter, rect.min, text, font, col, halo_alpha);
            }
            true
        };

        // Priority 3a (High-Zoom Vector Aerodromes & Priority 0-1 Cities FIRST when zoomed < 1,150 km)
        if config.layers.street_detail && alt_km < 1_150.0 && telemetry.vector_scene.valid {
            // Sort vector labels by priority so major cities/airports claim prime space first
            let mut vec_indices: Vec<usize> = (0..telemetry.vector_scene.labels.len()).collect();
            vec_indices.sort_by_key(|&i| telemetry.vector_scene.labels[i].priority);

            // Pass 1: Aerodromes (filled tactical pill) & Priority 0-1 Major Cities/Towns (haloed text + merged weather)
            for &idx in &vec_indices {
                if carto_count >= budget.max_carto_labels {
                    break;
                }
                let lbl = &telemetry.vector_scene.labels[idx];
                match lbl.kind {
                    VectorLabelKind::Aerodrome => {
                        let g = geodetic_to_world_vec3(lbl.lat_deg, lbl.lon_deg, 3_600.0);
                        let f = geodetic_to_flat_vec2(lbl.lat_deg, lbl.lon_deg);
                        let Some(center) = project_pt(g, f) else { continue };
                        let txt = format!("✈ {}", lbl.text.to_ascii_uppercase());
                        let gal = painter.layout_no_wrap(txt, FontId::monospace(9.2_f32), pal.info);
                        let pad = Vec2::new(5.5_f32, 2.0_f32);
                        let rect = Rect::from_center_size(center, gal.size() + pad * 2.0_f32);
                        if placer.try_place_rect(rect, 4.5_f32) {
                            carto_count += 1;
                            painter.rect_filled(
                                rect,
                                CornerRadius::same(2),
                                Color32::from_rgba_unmultiplied(
                                    pal.bg_deep.r(),
                                    pal.bg_deep.g(),
                                    pal.bg_deep.b(),
                                    232,
                                ),
                            );
                            painter.rect_stroke(
                                rect,
                                CornerRadius::same(2),
                                Stroke::new(1.0_f32, pal.info),
                                StrokeKind::Outside,
                            );
                            painter.galley(rect.min + pad, gal, pal.info);
                        }
                    }
                    VectorLabelKind::Place => {
                        if lbl.priority >= 2 && !budget.allow_minor_places {
                            continue;
                        }
                        let g = geodetic_to_world_vec3(lbl.lat_deg, lbl.lon_deg, 3_600.0);
                        let f = geodetic_to_flat_vec2(lbl.lat_deg, lbl.lon_deg);
                        let (sz, col) = if lbl.priority == 0 {
                            (11.4_f32, Color32::from_rgb(246, 253, 250))
                        } else if lbl.priority == 1 {
                            (10.0_f32, Color32::from_rgb(232, 246, 240))
                        } else {
                            (9.0_f32, street_col)
                        };
                        draw_halo_map_label(
                            &mut placer,
                            &mut consumed_wx,
                            &mut carto_count,
                            g,
                            f,
                            &lbl.text.to_ascii_uppercase(),
                            sz,
                            col,
                            lbl.priority <= 1,
                            lbl.priority <= 1,
                        );
                    }
                    _ => {}
                }
            }
        }

        // Tier 0: Sovereign Countries (> 900 km)
        if alt_km > 900.0 {
            let country_sz = if alt_km > 10_000.0 {
                9.8_f32
            } else if alt_km > 4_000.0 {
                10.8_f32
            } else {
                11.4_f32
            };
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 0) {
                draw_halo_map_label(
                    &mut placer,
                    &mut consumed_wx,
                    &mut carto_count,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    country_sz,
                    country_col,
                    false,
                    false,
                );
            }
        }

        // Tier 4: Major Oceans & Seas (> 1,300 km)
        if alt_km > 1_300.0 {
            let sea_sz = if alt_km > 8_000.0 { 9.0_f32 } else { 9.8_f32 };
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 4) {
                draw_halo_map_label(
                    &mut placer,
                    &mut consumed_wx,
                    &mut carto_count,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    sea_sz,
                    ocean_col,
                    false,
                    false,
                );
            }
        }

        // Tier 1: Global Capitals & Megacities (< 12,500 km) — merged with live weather metric when enabled!
        if alt_km < 12_500.0 {
            let cap_sz = if alt_km > 5_000.0 { 9.5_f32 } else { 10.4_f32 };
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 1) {
                draw_halo_map_label(
                    &mut placer,
                    &mut consumed_wx,
                    &mut carto_count,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    cap_sz,
                    capital_col,
                    true,
                    true,
                );
            }
        }

        // Tier 2: Major Regional Cities (< 6,200 km)
        if alt_km < 6_200.0 {
            let reg_sz = if alt_km > 3_500.0 { 9.0_f32 } else { 9.6_f32 };
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 2) {
                draw_halo_map_label(
                    &mut placer,
                    &mut consumed_wx,
                    &mut carto_count,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    reg_sz,
                    city_col,
                    true,
                    true,
                );
            }
        }

        // Tier 3: Secondary Regional Cities (< 3,900 km)
        if alt_km < 3_900.0 {
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 3) {
                draw_halo_map_label(
                    &mut placer,
                    &mut consumed_wx,
                    &mut carto_count,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    8.8_f32,
                    city_col,
                    true,
                    true,
                );
            }
        }

        // Pass 2 of Vector Typography: Highway Shields (filled pill, max 10, >=200px repeat spacing)
        // and Street Names (haloed text, <=18 km, max 14, >=300px same-name spacing, major roads first)
        if config.layers.street_detail && alt_km < 1_150.0 && telemetry.vector_scene.valid {
            let mut vec_indices: Vec<usize> = (0..telemetry.vector_scene.labels.len()).collect();
            vec_indices.sort_by_key(|&i| telemetry.vector_scene.labels[i].priority);

            let mut shield_count = 0usize;
            let mut street_count = 0usize;

            for &idx in &vec_indices {
                if carto_count >= budget.max_carto_labels {
                    break;
                }
                let lbl = &telemetry.vector_scene.labels[idx];
                match lbl.kind {
                    VectorLabelKind::HighwayShield => {
                        if shield_count >= budget.max_highway_shields {
                            continue;
                        }
                        if alt_km > 320.0 && lbl.priority > 1 {
                            continue;
                        }
                        let g = geodetic_to_world_vec3(lbl.lat_deg, lbl.lon_deg, 3_600.0);
                        let f = geodetic_to_flat_vec2(lbl.lat_deg, lbl.lon_deg);
                        let Some(center) = project_pt(g, f) else { continue };
                        let shield_key = format!("SHD:{}", lbl.text);
                        if !placer.passes_repeat_spacing(&shield_key, center, budget.shield_repeat_px) {
                            continue;
                        }
                        let gal = painter.layout_no_wrap(
                            lbl.text.clone(),
                            FontId::monospace(8.5_f32),
                            pal.accent_bright,
                        );
                        let pad = Vec2::new(4.5_f32, 1.5_f32);
                        let rect = Rect::from_center_size(center, gal.size() + pad * 2.0_f32);
                        if !placer.try_place_rect(rect, 5.0_f32) {
                            continue;
                        }
                        placer.record_repeat_pos(&shield_key, center);
                        shield_count += 1;
                        carto_count += 1;
                        let border_col = if lbl.text.starts_with('M') || lbl.text.starts_with("I-") {
                            pal.warn
                        } else {
                            pal.accent
                        };
                        painter.rect_filled(
                            rect,
                            CornerRadius::same(2),
                            Color32::from_rgba_unmultiplied(
                                pal.bg_deep.r(),
                                pal.bg_deep.g(),
                                pal.bg_deep.b(),
                                235,
                            ),
                        );
                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(2),
                            Stroke::new(1.0_f32, border_col),
                            StrokeKind::Inside,
                        );
                        painter.galley(rect.min + pad, gal, pal.accent_bright);
                    }
                    VectorLabelKind::StreetName if alt_km <= 18.0 => {
                        if street_count >= budget.max_street_names {
                            continue;
                        }
                        let g = geodetic_to_world_vec3(lbl.lat_deg, lbl.lon_deg, 3_600.0);
                        let f = geodetic_to_flat_vec2(lbl.lat_deg, lbl.lon_deg);
                        let Some(center) = project_pt(g, f) else { continue };
                        let st_key = format!("STR:{}", lbl.text);
                        if !placer.passes_repeat_spacing(&st_key, center, budget.street_repeat_px) {
                            continue;
                        }
                        let font = FontId::monospace(8.8_f32);
                        let sz = painter
                            .layout_no_wrap(lbl.text.clone(), font.clone(), pal.text)
                            .size();
                        if let Some(rect) = placer.try_place_centered(&[center], sz, 4.0_f32) {
                            placer.record_repeat_pos(&st_key, center);
                            street_count += 1;
                            carto_count += 1;
                            paint_haloed_text(
                                &painter,
                                rect.min,
                                &lbl.text,
                                font,
                                pal.text,
                                halo_alpha,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }

        // Fallback Photon Street Labels if vector scene has not loaded yet (haloed text, budget-capped)
        if config.layers.street_detail && alt_km < 250.0 && !telemetry.vector_scene.valid {
            for st in &telemetry.street_labels {
                let g = geodetic_to_world_vec3(st.lat_deg, st.lon_deg, 1_000.0);
                let f = geodetic_to_flat_vec2(st.lat_deg, st.lon_deg);
                draw_halo_map_label(
                    &mut placer,
                    &mut consumed_wx,
                    &mut carto_count,
                    g,
                    f,
                    &st.name,
                    9.0_f32,
                    street_col,
                    true,
                    false,
                );
            }
        }
    }

    // Priority 3b: Unmerged Regional / Climatic-Zone Weather Points as single crisp haloed `PLACE · 7°C` labels!
    if config.layers.weather_badges && !wx_points.is_empty() {
        let mut sorted_indices: Vec<usize> = (0..wx_points.len())
            .filter(|i| !consumed_wx.contains(i))
            .collect();
        sorted_indices.sort_by(|&a, &b| {
            let pa = &wx_points[a];
            let pb = &wx_points[b];
            pa.tier.cmp(&pb.tier).then_with(|| pa.name.cmp(&pb.name))
        });

        for idx in sorted_indices {
            if carto_count >= budget.max_carto_labels + 14 {
                break;
            }
            let pt = &wx_points[idx];
            let g = geodetic_to_world_vec3(pt.lat_deg, pt.lon_deg, 4_700.0);
            let f = geodetic_to_flat_vec2(pt.lat_deg, pt.lon_deg);
            let Some(center) = project_pt(g, f) else {
                continue;
            };
            let Some((val_str, val_col)) = format_merged_weather_metric(pt, config.weather_metric) else {
                continue;
            };

            let font_sz = if alt_km > 7_500.0 { 8.8_f32 } else { 9.5_f32 };
            let font = FontId::monospace(font_sz);
            let name_txt = truncate_label(&pt.name.to_ascii_uppercase(), 15);
            let suffix = format!(" · {val_str}");
            let combined = format!("{name_txt}{suffix}");
            let sz = painter
                .layout_no_wrap(combined, font.clone(), Color32::from_rgb(238, 246, 252))
                .size();
            let cands = [
                Pos2::new(center.x, center.y - 8.5_f32),
                Pos2::new(center.x, center.y + 9.5_f32),
            ];
            let Some(rect) = placer.try_place_centered(&cands, sz, 4.5_f32) else {
                continue;
            };
            carto_count += 1;
            painter.circle_filled(
                center,
                2.2_f32,
                Color32::from_rgba_unmultiplied(4, 10, 8, halo_alpha),
            );
            painter.circle_filled(center, 1.4_f32, val_col);
            paint_haloed_merged_label(
                &painter,
                rect.min,
                &name_txt,
                &suffix,
                font,
                Color32::from_rgb(238, 246, 252),
                val_col,
                halo_alpha,
            );
        }
    }

    // Routine callout cap so the globe remains clean & unobstructed
    const MAX_ROUTINE_CALLOUTS: usize = 7;
    let mut routine_count: usize = 0;

    // Priority 4b: Crisp non-overlapping Finance Exchange & Central Bank badges (when Finance preset or zoomed in)
    if config.layers.financial_hubs
        && (config.active_preset == Some(LayerPreset::Finance) || alt_km < 4_800.0)
    {
        let global_view = alt_km > 6_500.0;
        for hub in &telemetry.financial_hubs {
            if global_view && hub.is_central_bank {
                continue;
            }
            let g = geodetic_to_world_vec3(hub.lat_deg, hub.lon_deg, 4_900.0);
            let f = geodetic_to_flat_vec2(hub.lat_deg, hub.lon_deg);
            let Some(center) = project_pt(g, f) else { continue };
            let open = hub.is_market_open(now);
            let (tag_str, pill_col) = if hub.is_central_bank {
                let fx = hub
                    .fx_per_usd
                    .filter(|&r| hub.currency != "USD" && r > 0.0)
                    .map(|r| format!("{} · {:.2}", hub.mic, r))
                    .unwrap_or_else(|| hub.mic.clone());
                (fx, Color32::from_rgb(245, 204, 78))
            } else {
                let st = if open { "OPEN" } else { "CLSD" };
                let fx = hub
                    .fx_per_usd
                    .filter(|&r| hub.currency != "USD" && r > 0.0)
                    .map(|r| format!("{} {st} · {:.2}", hub.mic, r))
                    .unwrap_or_else(|| format!("{} {st}", hub.mic));
                let col = if open {
                    Color32::from_rgb(72, 240, 146)
                } else {
                    Color32::from_rgb(138, 178, 202)
                };
                (fx, col)
            };
            let g_val = painter.layout_no_wrap(
                tag_str,
                FontId::monospace(8.5_f32),
                Color32::from_rgb(8, 14, 18),
            );
            let pad = Vec2::new(4.5_f32, 1.5_f32);
            let sz = g_val.size() + pad * 2.0_f32;
            let rect = Rect::from_center_size(Pos2::new(center.x, center.y + 13.0_f32), sz);
            let clearance = if global_view { 10.0_f32 } else { 5.0_f32 };
            if !placer.try_place_rect(rect, clearance) {
                continue;
            }
            painter.rect_filled(rect, CornerRadius::same(2), pill_col);
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(4, 10, 14, 195)),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + pad, g_val, Color32::from_rgb(8, 14, 18));
        }
    }

    // Priority 4c: Crisp Nuclear & Mega-Power Reactor badges (when Energy preset or zoomed < 3,800 km)
    if (config.layers.nuclear_reactors || config.layers.power_plants)
        && (config.active_preset == Some(LayerPreset::Energy) || alt_km < 3_800.0)
    {
        for plant in &telemetry.power_plants {
            let is_nuc = plant.kind == crate::feeds::global_intel::PowerPlantKind::Nuclear;
            if (is_nuc && !config.layers.nuclear_reactors)
                || (!is_nuc && !config.layers.power_plants)
            {
                continue;
            }
            if alt_km > 4_500.0 && plant.capacity_mw < 3_200 {
                continue;
            }
            let g = geodetic_to_world_vec3(plant.lat_deg, plant.lon_deg, 4_750.0);
            let f = geodetic_to_flat_vec2(plant.lat_deg, plant.lon_deg);
            let Some(center) = project_pt(g, f) else { continue };
            let gw = plant.capacity_mw as f32 / 1000.0;
            let lbl = format!("{} · {:.1}GW", truncate_label(&plant.name, 13), gw);
            let pill_col = match plant.kind {
                crate::feeds::global_intel::PowerPlantKind::Nuclear => {
                    Color32::from_rgb(186, 245, 72)
                }
                crate::feeds::global_intel::PowerPlantKind::Hydro => {
                    Color32::from_rgb(76, 224, 250)
                }
                crate::feeds::global_intel::PowerPlantKind::Solar => {
                    Color32::from_rgb(252, 214, 78)
                }
                crate::feeds::global_intel::PowerPlantKind::Wind => Color32::from_rgb(92, 245, 162),
                crate::feeds::global_intel::PowerPlantKind::LngOilGas => {
                    Color32::from_rgb(252, 152, 74)
                }
            };
            let g_val = painter.layout_no_wrap(
                lbl,
                FontId::monospace(8.0_f32),
                Color32::from_rgb(8, 14, 18),
            );
            let pad = Vec2::new(4.0_f32, 1.0_f32);
            let sz = g_val.size() + pad * 2.0_f32;
            let rect = Rect::from_center_size(Pos2::new(center.x, center.y + 12.0_f32), sz);
            if !placer.try_place_rect(rect, 4.0_f32) {
                continue;
            }
            painter.rect_filled(rect, CornerRadius::same(2), pill_col);
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(4, 10, 14, 195)),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + pad, g_val, Color32::from_rgb(8, 14, 18));
        }
    }

    // Priority 4d: Crisp Near-Earth Asteroid badges (Orbital preset or wide view)
    if config.layers.near_earth_objects
        && (config.active_preset == Some(LayerPreset::Orbital) || alt_km > 8_500.0)
    {
        for neo in &telemetry.near_earth_objects {
            let g = geodetic_to_world_vec3(neo.lat_deg, neo.lon_deg, 1_650_000.0);
            let f = geodetic_to_flat_vec2(neo.lat_deg, neo.lon_deg);
            let Some(center) = project_pt(g, f) else { continue };
            let prefix = if neo.hazardous { "PHA" } else { "NEO" };
            let clean_name = neo.name.trim_matches(|c| c == '(' || c == ')');
            let lbl = format!(
                "{prefix} {} · {:.1} LD",
                truncate_label(clean_name, 11),
                neo.miss_distance_lunar
            );
            let pill_col = if neo.hazardous {
                Color32::from_rgb(252, 88, 92)
            } else {
                Color32::from_rgb(245, 194, 86)
            };
            let g_val = painter.layout_no_wrap(
                lbl,
                FontId::monospace(8.0_f32),
                Color32::from_rgb(8, 14, 18),
            );
            let pad = Vec2::new(4.0_f32, 1.0_f32);
            let sz = g_val.size() + pad * 2.0_f32;
            let rect = Rect::from_center_size(Pos2::new(center.x, center.y + 13.0_f32), sz);
            if !placer.try_place_rect(rect, 6.0_f32) {
                continue;
            }
            painter.rect_filled(rect, CornerRadius::same(2), pill_col);
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(4, 10, 14, 210)),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + pad, g_val, Color32::from_rgb(8, 14, 18));
        }
    }

    // Priority 4e: Non-Overlapping News Headline Pills (`[REGION] Short Headline`, truncated <= 42 chars)
    // Amber = World News, Crimson = Military, Cyan = Cable / Maritime
    if config.layers.news_events
        && (config.active_preset == Some(LayerPreset::News) || alt_km < 3_200.0)
    {
        let selected_news_id = match telemetry.selected {
            Some(SelectedTarget::NewsItem(ref id)) => Some(id.as_str()),
            _ => None,
        };
        let max_pills = if config.active_preset == Some(LayerPreset::News) {
            16
        } else {
            8
        };
        let mut news_placed = 0usize;

        for item in &telemetry.news_items {
            if news_placed >= max_pills {
                break;
            }
            if selected_news_id == Some(item.id.as_str()) {
                continue;
            }
            if !news_item_matches_filter(item, &active_news_filter) {
                continue;
            }
            let g = geodetic_to_world_vec3(item.lat_deg, item.lon_deg, 4_850.0);
            let f = geodetic_to_flat_vec2(item.lat_deg, item.lon_deg);
            let Some(center) = project_pt(g, f) else {
                continue;
            };

            let accent = if item.is_military_related {
                Color32::from_rgb(255, 86, 98) // Crimson
            } else if is_maritime_or_cable_news(item) {
                Color32::from_rgb(76, 232, 245) // Cyan
            } else {
                Color32::from_rgb(255, 198, 68) // Amber
            };

            let pill_text = format_news_pill_text(item);
            let g_val = painter.layout_no_wrap(
                pill_text,
                FontId::monospace(8.5_f32),
                Color32::from_rgb(238, 246, 250),
            );
            let pad = Vec2::new(6.0_f32, 2.2_f32);
            let sz = g_val.size() + pad * 2.0_f32 + Vec2::new(3.0_f32, 0.0_f32);
            let cands = [
                Pos2::new(center.x, center.y - 14.0_f32),
                Pos2::new(center.x, center.y + 15.0_f32),
                Pos2::new(center.x + sz.x * 0.5_f32 + 8.0_f32, center.y),
                Pos2::new(center.x - sz.x * 0.5_f32 - 8.0_f32, center.y),
            ];
            let Some(rect) = placer.try_place_centered(&cands, sz, 5.0_f32) else {
                continue;
            };
            news_placed += 1;

            // Pin dot + hairline connector to headline pill
            painter.circle_filled(center, 3.0_f32, Color32::from_rgba_unmultiplied(4, 10, 8, 235));
            painter.circle_filled(center, 1.9_f32, accent);
            let attach = Pos2::new(
                center.x.clamp(rect.left() + 4.0, rect.right() - 4.0),
                if rect.center().y < center.y {
                    rect.bottom()
                } else {
                    rect.top()
                },
            );
            painter.line_segment(
                [center, attach],
                Stroke::new(
                    0.9_f32,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 175),
                ),
            );

            painter.rect_filled(
                rect,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(8, 13, 18, 232),
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 185),
                ),
                StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_min_max(rect.min, Pos2::new(rect.left() + 3.0_f32, rect.bottom())),
                CornerRadius::ZERO,
                accent,
            );
            painter.galley(
                Pos2::new(rect.left() + pad.x + 2.0_f32, rect.top() + pad.y),
                g_val,
                Color32::from_rgb(238, 246, 250),
            );
        }
    }

    // Priority 5: Active NASA DSN ground stations (GOLDSTONE, MADRID, CANBERRA + top spacecraft)
    if config.layers.dsn_beams && routine_count < MAX_ROUTINE_CALLOUTS {
        let mut complexes: Vec<(&'static str, f64, f64, String, usize)> = Vec::with_capacity(3);
        for link in &telemetry.dsn_links {
            let key = dsn_complex_upper(&link.station_name);
            if let Some(entry) = complexes.iter_mut().find(|e| e.0 == key) {
                entry.4 += 1;
            } else {
                complexes.push((
                    key,
                    link.station_lat,
                    link.station_lon,
                    link.spacecraft.clone(),
                    1,
                ));
            }
        }
        let selected_dsn_station = match telemetry.selected {
            Some(SelectedTarget::DsnDish(ref dish)) => telemetry
                .dsn_links
                .iter()
                .find(|d| &d.dish_name == dish)
                .map(|d| dsn_complex_upper(&d.station_name)),
            _ => None,
        };

        for (complex, lat, lon, sc, count) in complexes {
            if routine_count >= MAX_ROUTINE_CALLOUTS {
                break;
            }
            if selected_dsn_station == Some(complex) {
                continue;
            }
            let pos_globe = geodetic_to_world_vec3(lat, lon, 5_000.0_f64);
            let pos_flat = geodetic_to_flat_vec2(lat, lon);
            if let Some(pt) = project_pt(pos_globe, pos_flat) {
                let sub = if count > 1 {
                    format!("DSN ↔ {} (+{})", truncate_label(&sc, 10), count - 1)
                } else {
                    format!("DSN ↔ {}", truncate_label(&sc, 12))
                };
                if draw_tactical_callout(
                    &painter,
                    pt,
                    5.5_f32,
                    pal.dsn_col,
                    complex,
                    Some(&sub),
                    false,
                    false,
                    &format!("DSN:{complex}"),
                    pal,
                    &mut placer,
                    &mut anchor_mem,
                ) {
                    routine_count += 1;
                }
            }
        }
    }

    // Priority 6: Major earthquakes (respecting explicit `config.layers.quake_min_mag` threshold!)
    if config.layers.earthquakes && routine_count < MAX_ROUTINE_CALLOUTS {
        let selected_eq_id = match telemetry.selected {
            Some(SelectedTarget::Earthquake(ref id)) => Some(id.as_str()),
            _ => None,
        };
        let min_callout_mag = if config.layers.quake_min_mag > 0.0 {
            config.layers.quake_min_mag
        } else {
            5.0_f32
        };
        let mut eq_labeled: usize = 0;
        for q in telemetry
            .earthquakes
            .iter()
            .filter(|q| q.magnitude >= min_callout_mag)
        {
            if eq_labeled >= 4 || routine_count >= MAX_ROUTINE_CALLOUTS {
                break;
            }
            if selected_eq_id == Some(q.id.as_str()) {
                continue;
            }
            let pos_globe = geodetic_to_world_vec3(q.lat_deg, q.lon_deg, 4_600.0_f64);
            let pos_flat = geodetic_to_flat_vec2(q.lat_deg, q.lon_deg);
            if let Some(pt) = project_pt(pos_globe, pos_flat) {
                let title = format!("M{:.1} {}", q.magnitude, truncate_label(&q.place, 18));
                let sub = format!(
                    "DEPTH {:.0} km{}",
                    q.depth_km,
                    if q.tsunami { " · TSUNAMI" } else { "" }
                );
                let col = if q.magnitude >= 6.0_f32 {
                    pal.err
                } else {
                    pal.quake_col
                };
                if draw_tactical_callout(
                    &painter,
                    pt,
                    5.5_f32,
                    col,
                    &title,
                    Some(&sub),
                    false,
                    false,
                    &format!("EQ:{}", q.id),
                    pal,
                    &mut placer,
                    &mut anchor_mem,
                ) {
                    eq_labeled += 1;
                    routine_count += 1;
                }
            }
        }
    }

    // Priority 7: Next upcoming Orbital Rocket Launch pad when config.layers.launches is on
    if config.layers.launches && routine_count < MAX_ROUTINE_CALLOUTS {
        let selected_launch_id = match telemetry.selected {
            Some(SelectedTarget::OrbitalLaunch(ref id)) => Some(id.as_str()),
            _ => None,
        };
        if let Some(l) = telemetry.launches.first() {
            if selected_launch_id != Some(l.id.as_str()) {
                let pos_globe = geodetic_to_world_vec3(l.lat_deg, l.lon_deg, 5_000.0_f64);
                let pos_flat = geodetic_to_flat_vec2(l.lat_deg, l.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let sub = format!("{} · {}", format_countdown(l.net_utc, now), l.status_abbrev);
                    let _ = draw_tactical_callout(
                        &painter,
                        pt,
                        6.0_f32,
                        pal.ok,
                        &format!("LAUNCH // {}", truncate_label(&l.name, 20)),
                        Some(&sub),
                        false,
                        false,
                        &format!("LCH:{}", l.id),
                        pal,
                        &mut placer,
                        &mut anchor_mem,
                    );
                }
            }
        }
    }

    if anchor_mem.len() > 96 {
        anchor_mem.clear();
    }
    ctx.data_mut(|d| d.insert_temp(anchor_mem_id, anchor_mem));
}

/// Formats a Priority 4e News Headline Pill `[REGION] Short Headline` guaranteed <= 42 chars.
pub(crate) fn format_news_pill_text(item: &NewsItem) -> String {
    let raw_region = item
        .region_label
        .split(',')
        .next()
        .unwrap_or(&item.region_label)
        .trim();
    let region_short = if raw_region.is_empty() {
        classify_news_theater(item).to_string()
    } else {
        truncate_label(&raw_region.to_ascii_uppercase(), 10)
    };
    let prefix = format!("[{region_short}] ");
    let rem = 42usize.saturating_sub(prefix.chars().count()).max(8);
    let headline = truncate_label(item.title.trim(), rem);
    let combined = format!("{prefix}{headline}");
    truncate_label(&combined, 42)
}

#[allow(clippy::too_many_arguments)]
fn draw_selected_target_callout<F>(
    painter: &Painter,
    target: &SelectedTarget,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    now: DateTime<Utc>,
    camera_alt_km: f64,
    pal: &HudPalette,
    project_pt: &F,
    placer: &mut LabelPlacer,
    anchor_mem: &mut HashMap<String, usize>,
) where
    F: Fn(glam::Vec3, glam::Vec2) -> Option<Pos2>,
{
    let Some((pos_globe, pos_flat)) =
        resolve_selected_pos(target, telemetry, geo, now, camera_alt_km)
    else {
        return;
    };
    let Some(pt) = project_pt(pos_globe, pos_flat) else {
        return;
    };
    let target_key = format!("SEL:{target:?}");

    let (radius, color, title, sub): (f32, Color32, String, Option<String>) = match target {
        SelectedTarget::Satellite(id) => {
            let Some(sat) = telemetry.find_satellite(*id).filter(|s| s.valid) else {
                return;
            };
            (
                8.5_f32,
                pal.accent_bright,
                truncate_label(&sat.name, 22),
                Some(format!(
                    "NORAD {}  {:.0} km  {:.2} km/s",
                    sat.norad_id, sat.alt_km, sat.speed_kms
                )),
            )
        }
        SelectedTarget::Aircraft(icao) => {
            let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == icao) else {
                return;
            };
            let (_, _, alt_m) = ac.current_position(now);
            let title = if ac.callsign.is_empty() {
                ac.icao24.clone()
            } else {
                ac.callsign.clone()
            };
            let alt_str = if ac.on_ground {
                "GND".to_string()
            } else {
                let alt_ft = (alt_m * 3.280_84_f64).round() as i64;
                format!("{alt_ft} ft")
            };
            let spd_kt = (ac.velocity_mps / 0.514_444_f64).round() as i64;
            (
                8.0_f32,
                if ac.is_military { pal.err } else { pal.air_col },
                title,
                Some(format!("{alt_str}  {spd_kt} kt  HDG {:03.0}°", ac.heading_deg)),
            )
        }
        SelectedTarget::Ship(mmsi) => {
            let Some(ship) = telemetry.ships.get(mmsi) else {
                return;
            };
            (
                8.0_f32,
                match ship.category {
                    ShipCategory::Military => pal.err,
                    ShipCategory::Fishing => pal.ok,
                    _ => pal.ship_col,
                },
                truncate_label(&ship.name, 20),
                Some(format!("{:.1} kt  COG {:03.0}°", ship.sog_knots, ship.cog_deg)),
            )
        }
        SelectedTarget::Station(idx) => {
            let Some(st) = geo.landing_stations.get(*idx) else {
                return;
            };
            let kind = if st.is_ixp {
                "TIER-1 IXP"
            } else {
                "SUBSEA LANDING"
            };
            (8.0_f32, pal.net_col, truncate_label(&st.name, 22), Some(kind.to_string()))
        }
        SelectedTarget::Buoy(id) => {
            let Some(b) = telemetry.buoys.iter().find(|b| &b.id == id) else {
                return;
            };
            let title = format!("{} {}", if b.is_dart { "DART" } else { "BUOY" }, b.id);
            let sub = match (b.wave_height_m, b.water_temp_c) {
                (Some(w), Some(t)) => format!("WV {:.1}m  WT {:.1}°C", w, t),
                (Some(w), None) => format!("WV {:.1}m", w),
                (None, Some(t)) => format!("WT {:.1}°C", t),
                (None, None) => truncate_label(&b.name, 20),
            };
            (
                8.0_f32,
                if b.is_dart { pal.warn } else { pal.ocean_col },
                title,
                Some(sub),
            )
        }
        SelectedTarget::ArgoFloat(id) => {
            let Some(f) = telemetry
                .argo_floats
                .iter()
                .find(|f| &f.id == id || &f.wmo_id == id)
            else {
                return;
            };
            let sub = match f.cycle_number {
                Some(c) => format!("CYCLE #{}", c),
                None => "AUTONOMOUS FLOAT".to_string(),
            };
            (8.0_f32, pal.ocean_col, format!("ARGO {}", f.wmo_id), Some(sub))
        }
        SelectedTarget::Glider(id) => {
            let Some(g) = telemetry.gliders.iter().find(|g| &g.id == id) else {
                return;
            };
            (
                8.0_f32,
                pal.ocean_col,
                truncate_label(&g.id, 18),
                Some("IOOS GLIDER".to_string()),
            )
        }
        SelectedTarget::Earthquake(id) => {
            let Some(q) = telemetry.earthquakes.iter().find(|q| &q.id == id) else {
                return;
            };
            (
                8.5_f32,
                if q.magnitude >= 6.0_f32 {
                    pal.err
                } else {
                    pal.quake_col
                },
                format!("M{:.1} {}", q.magnitude, truncate_label(&q.place, 18)),
                Some(format!("DEPTH {:.1} km", q.depth_km)),
            )
        }
        SelectedTarget::GlobalEvent(id) => {
            let Some(ev) = telemetry.global_events.iter().find(|e| &e.id == id) else {
                return;
            };
            (
                8.5_f32,
                pal.warn,
                truncate_label(&ev.title, 22),
                Some(format!("{} · {}", ev.category.label(), ev.source)),
            )
        }
        SelectedTarget::WeatherWarning(id) => {
            let Some(w) = telemetry.weather_warnings.iter().find(|w| &w.id == id) else {
                return;
            };
            let col = if w.event.to_ascii_lowercase().contains("tornado")
                || w.severity.eq_ignore_ascii_case("Extreme")
            {
                pal.err
            } else {
                pal.warn
            };
            (
                8.5_f32,
                col,
                truncate_label(&w.event, 22),
                Some(truncate_label(&w.area_desc, 22)),
            )
        }
        SelectedTarget::WeatherStation(id) => {
            let Some(s) = telemetry.weather_stations.iter().find(|s| &s.icao_id == id) else {
                return;
            };
            let temp = s
                .temp_c
                .map(|t| format!("{t:.1}°C"))
                .unwrap_or_else(|| "--".into());
            (
                8.0_f32,
                pal.info,
                format!("WX // {}", s.icao_id),
                Some(format!("{temp} · {} · METAR", s.flight_cat)),
            )
        }
        SelectedTarget::WeatherPoint => {
            let Some(w) = telemetry.selected_weather.as_ref() else {
                return;
            };
            let temp = w
                .temp_c
                .map(|t| format!("{t:.1}°C"))
                .unwrap_or_else(|| "...".into());
            (
                8.5_f32,
                pal.info,
                format!("WX // {}", truncate_label(&w.label, 18)),
                Some(format!("{temp} · {} SRC · {}%", w.providers.len(), w.confidence_pct)),
            )
        }
        SelectedTarget::InternetOutage(id) => {
            let Some(out) = telemetry.internet_outages.iter().find(|o| &o.id == id) else {
                return;
            };
            (
                8.5_f32,
                pal.err,
                format!("IODA // {}", truncate_label(&out.entity_name, 16)),
                Some(format!(
                    "{} {}",
                    out.datasource.to_uppercase(),
                    out.level.to_uppercase()
                )),
            )
        }
        SelectedTarget::GpsJam(hex) => {
            let Some(z) = telemetry.gps_jam_zones.iter().find(|z| &z.hex_id == hex) else {
                return;
            };
            (
                8.5_f32,
                pal.err,
                format!("GNSS EW // {:.0}% JAM", z.bad_ratio * 100.0),
                Some(format!(
                    "H3 {} · {} BAD / {} OK",
                    truncate_label(&z.hex_id, 10),
                    z.bad_count,
                    z.good_count
                )),
            )
        }
        SelectedTarget::DsnDish(dish_name) => {
            let Some(d) = telemetry.dsn_links.iter().find(|d| &d.dish_name == dish_name) else {
                return;
            };
            (
                8.5_f32,
                pal.dsn_col,
                format!("{} {}", dsn_complex_upper(&d.station_name), d.dish_name),
                Some(format!("LINK ↔ {}", d.spacecraft)),
            )
        }
        SelectedTarget::OrbitalLaunch(id) => {
            let Some(l) = telemetry.launches.iter().find(|l| &l.id == id) else {
                return;
            };
            let sub = format!("{} · {}", format_countdown(l.net_utc, now), l.pad_name);
            (
                8.5_f32,
                pal.ok,
                truncate_label(&l.name, 24),
                Some(truncate_label(&sub, 28)),
            )
        }
        SelectedTarget::SubmarineCable(idx) => {
            let Some(c) = geo.cables.get(*idx) else {
                return;
            };
            (
                8.0_f32,
                pal.net_col,
                format!("CABLE // {}", truncate_label(&c.name, 20)),
                Some(format!(
                    "{:.0} Tbps · {:.0} km · {} peers",
                    c.capacity_tbps, c.length_km, c.redundancy_peers
                )),
            )
        }
        SelectedTarget::NewsItem(id) => {
            let Some(n) = telemetry.news_items.iter().find(|n| &n.id == id) else {
                return;
            };
            let col = if n.is_military_related {
                pal.err
            } else {
                pal.warn
            };
            let tag = if n.is_military_related {
                "MIL NEWS"
            } else {
                "WORLD"
            };
            (
                8.5_f32,
                col,
                format!("{tag} // {}", truncate_label(&n.title, 22)),
                Some(format!("{} · {}", n.region_label, n.source)),
            )
        }
        SelectedTarget::PowerPlant(id) => {
            let Some(p) = telemetry.power_plants.iter().find(|p| &p.id == id) else {
                return;
            };
            let col = if p.kind == crate::feeds::global_intel::PowerPlantKind::Nuclear {
                Color32::from_rgb(190, 255, 64)
            } else {
                pal.info
            };
            (
                9.0_f32,
                col,
                format!("{} // {}", p.kind.label(), truncate_label(&p.name, 18)),
                Some(format!("{} MW · {} · {}", p.capacity_mw, p.country, p.status)),
            )
        }
        SelectedTarget::RadiationSensor(id) => {
            let Some(r) = telemetry.radiation_sensors.iter().find(|r| &r.id == id) else {
                return;
            };
            let col = if r.usv_h >= 0.4 {
                pal.err
            } else if r.usv_h >= 0.25 {
                pal.warn
            } else {
                pal.ok
            };
            (
                8.0_f32,
                col,
                format!("RAD // {:.3} uSv/h", r.usv_h),
                Some(format!("{:.0} CPM · {}", r.cpm, truncate_label(&r.location_name, 22))),
            )
        }
        SelectedTarget::FinancialHub(id) => {
            let Some(h) = telemetry.financial_hubs.iter().find(|h| &h.id == id) else {
                return;
            };
            let open = h.is_market_open(now);
            let col = if h.is_central_bank {
                pal.warn
            } else if open {
                pal.ok
            } else {
                pal.info
            };
            let st = if h.is_central_bank {
                "CENTRAL BANK"
            } else if open {
                "MARKET OPEN"
            } else {
                "MARKET CLOSED"
            };
            (
                9.0_f32,
                col,
                format!("{} // {}", h.mic, truncate_label(&h.name, 18)),
                Some(format!("{st} · {}", h.currency)),
            )
        }
        SelectedTarget::Datacenter(id) => {
            let Some(d) = telemetry.datacenters.iter().find(|d| &d.id == id) else {
                return;
            };
            (
                8.0_f32,
                pal.net_col,
                format!("DC // {}", truncate_label(&d.name, 20)),
                Some(format!(
                    "{} networks · {} IXPs · {}",
                    d.net_count, d.ix_count, d.city
                )),
            )
        }
        SelectedTarget::NearEarthObject(id) => {
            let Some(n) = telemetry.near_earth_objects.iter().find(|n| &n.id == id) else {
                return;
            };
            let col = if n.hazardous { pal.err } else { pal.warn };
            (
                9.0_f32,
                col,
                format!("NEO // {}", truncate_label(&n.name, 18)),
                Some(format!(
                    "{:.1} LD · {:.0}m · {:.1} km/s",
                    n.miss_distance_lunar, n.diameter_m_max, n.velocity_kms
                )),
            )
        }
        SelectedTarget::Train(id) => {
            let Some(tr) = telemetry.trains.iter().find(|t| &t.id == id) else {
                return;
            };
            (
                9.0_f32,
                pal.warn,
                format!("RAIL // {} ({})", truncate_label(&tr.number, 12), tr.country),
                Some(format!(
                    "{} · {:.0} km/h · {}",
                    truncate_label(&tr.route_name, 18),
                    tr.speed_kmh,
                    tr.operator
                )),
            )
        }
        SelectedTarget::RailStatus(id) => {
            let Some(rs) = telemetry.rail_statuses.iter().find(|r| &r.id == id) else {
                return;
            };
            let col = if rs.severity <= 6 { pal.err } else { pal.warn };
            (
                9.0_f32,
                col,
                format!("TFL // {}", truncate_label(&rs.line_name, 18)),
                Some(rs.status_desc.clone()),
            )
        }
        SelectedTarget::WeatherBalloon(id) => {
            let Some(b) = telemetry.weather_balloons.iter().find(|b| &b.id == id) else {
                return;
            };
            (
                9.0_f32,
                pal.info,
                format!("SONDE // {}", truncate_label(&b.serial, 14)),
                Some(format!("{:.1} km · {:+.1} m/s", b.alt_m / 1000.0, b.vel_v_mps)),
            )
        }
        SelectedTarget::AirportDelay(iata) => {
            let Some(d) = telemetry.airport_delays.iter().find(|d| &d.iata == iata) else {
                return;
            };
            (
                10.0_f32,
                if d.is_ground_stop { pal.err } else { pal.warn },
                format!("FAA // {} {}", d.iata, d.program_type),
                Some(truncate_label(&d.reason, 28)),
            )
        }
        SelectedTarget::TideGauge(code) => {
            let Some(tg) = telemetry.tide_gauges.iter().find(|t| &t.code == code) else {
                return;
            };
            (
                8.0_f32,
                pal.info,
                format!("IOC // {}", truncate_label(&tg.location, 18)),
                Some(tg.country.clone()),
            )
        }
        SelectedTarget::Chokepoint(id) => {
            let Some(cp) = telemetry.chokepoints.iter().find(|c| &c.id == id) else {
                return;
            };
            (
                10.0_f32,
                pal.ok,
                format!("STRAIT // {}", truncate_label(&cp.name, 18)),
                Some(format!("{} transits/d ({})", cp.transits_total, cp.obs_date)),
            )
        }
        SelectedTarget::RiverFlood(id) => {
            let Some(rf) = telemetry.river_floods.iter().find(|f| &f.id == id) else {
                return;
            };
            (
                9.0_f32,
                if rf.ratio >= 1.5 { pal.warn } else { pal.info },
                format!("RIVER // {}", truncate_label(&rf.river_name, 16)),
                Some(format!("{:.0} m³/s ({:.2}×)", rf.discharge_m3s, rf.ratio)),
            )
        }
        SelectedTarget::GridNode(id) => {
            let Some(gn) = telemetry.grid_nodes.iter().find(|n| &n.id == id) else {
                return;
            };
            (
                9.0_f32,
                if gn.severity_norm > 0.65 { pal.err } else { pal.accent_bright },
                format!("{} // {}", gn.kind.label(), truncate_label(&gn.title, 18)),
                Some(truncate_label(&gn.metric_primary, 28)),
            )
        }
        SelectedTarget::DeepSpaceEvent(id) => {
            let Some(ds) = telemetry.deep_space_events.iter().find(|e| &e.id == id) else {
                return;
            };
            (
                9.0_f32,
                pal.accent_bright,
                format!("{} // {}", ds.kind.label(), truncate_label(&ds.name, 16)),
                Some(format!("{} · {}", ds.status_badge, truncate_label(&ds.energy_or_metric, 20))),
            )
        }
        SelectedTarget::Humanitarian(id) => {
            let Some(hu) = telemetry.humanitarian_alerts.iter().find(|h| &h.id == id) else {
                return;
            };
            (
                9.0_f32,
                pal.warn,
                format!("{} // {}", hu.source_kind, truncate_label(&hu.country, 16)),
                Some(truncate_label(&hu.title, 28)),
            )
        }
        SelectedTarget::GroundActivity(id) => {
            let Some(ga) = telemetry.ground_activities.iter().find(|a| &a.id == id) else {
                return;
            };
            (
                8.5_f32,
                pal.info,
                format!("{} // {}", ga.kind.label(), truncate_label(&ga.title, 18)),
                Some(truncate_label(&ga.metric, 26)),
            )
        }
        SelectedTarget::BioSighting(id) => {
            let Some(bs) = telemetry.bio_sightings.iter().find(|b| &b.id == id) else {
                return;
            };
            (
                8.0_f32,
                pal.ok,
                format!("BIO // {}", truncate_label(&bs.common_name, 18)),
                Some(format!("{} · {}", bs.source, bs.observed_on)),
            )
        }
    };

    draw_tactical_callout(
        painter,
        pt,
        radius,
        color,
        &title,
        sub.as_deref(),
        true,
        true,
        &target_key,
        pal,
        placer,
        anchor_mem,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_tactical_callout(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    color: Color32,
    title: &str,
    subtitle: Option<&str>,
    selected: bool,
    force_place: bool,
    anchor_key: &str,
    pal: &HudPalette,
    placer: &mut LabelPlacer,
    anchor_mem: &mut HashMap<String, usize>,
) -> bool {
    let title_font = FontId::monospace(10.5_f32);
    let sub_font = FontId::monospace(9.0_f32);
    let title_galley = painter.layout_no_wrap(title.to_string(), title_font, color);
    let sub_galley = subtitle.map(|s| painter.layout_no_wrap(s.to_string(), sub_font, pal.text));

    let content_w = title_galley
        .size()
        .x
        .max(sub_galley.as_ref().map_or(0.0_f32, |g| g.size().x));
    let content_h = title_galley.size().y
        + sub_galley
            .as_ref()
            .map_or(0.0_f32, |g| g.size().y + 1.5_f32);
    let pad = Vec2::new(5.0_f32, 3.0_f32);
    let box_size = Vec2::new(content_w, content_h) + pad * 2.0_f32;

    let prev_quad = anchor_mem.get(anchor_key).copied();
    let Some((chosen, chosen_quad)) = select_callout_rect_with_hysteresis(
        center,
        radius,
        box_size,
        placer.bounds(),
        placer.occupied(),
        prev_quad,
        force_place,
    ) else {
        return false;
    };
    anchor_mem.insert(anchor_key.to_string(), chosen_quad);
    placer.push_occupied(chosen);

    // Reticle corner brackets
    let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0_f32));
    let stroke = Stroke::new(if selected { 1.4_f32 } else { 1.1_f32 }, color);
    let corner_len = (radius * 0.55_f32).clamp(3.0_f32, 5.5_f32);
    draw_corner_brackets(painter, rect, corner_len, stroke);
    painter.circle_filled(center, 1.5_f32, color);

    if selected {
        let outer = rect.expand(3.5_f32);
        let dim_stroke = Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 120),
        );
        draw_corner_brackets(painter, outer, 3.5_f32, dim_stroke);
    }

    // Leader line
    let is_right = chosen.center().x >= center.x;
    let attach = if is_right {
        Pos2::new(chosen.left(), chosen.center().y)
    } else {
        Pos2::new(chosen.right(), chosen.center().y)
    };
    let start = if is_right {
        Pos2::new(rect.right(), center.y)
    } else {
        Pos2::new(rect.left(), center.y)
    };
    let elbow = Pos2::new((start.x + attach.x) * 0.5_f32, attach.y);
    let leader_stroke = Stroke::new(
        1.0_f32,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 155),
    );
    painter.line_segment([start, elbow], leader_stroke);
    painter.line_segment([elbow, attach], leader_stroke);

    // Terminal tag box
    let bg_fill = Color32::from_rgba_unmultiplied(
        pal.bg_deep.r(),
        pal.bg_deep.g(),
        pal.bg_deep.b(),
        214,
    );
    let box_stroke = Stroke::new(
        1.0_f32,
        Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            if selected { 215 } else { 130 },
        ),
    );
    painter.rect_filled(chosen, CornerRadius::same(1), bg_fill);
    painter.rect_stroke(chosen, CornerRadius::same(1), box_stroke, StrokeKind::Inside);

    let bar = Rect::from_min_max(
        Pos2::new(chosen.left(), chosen.top()),
        Pos2::new(chosen.left() + 2.0_f32, chosen.bottom()),
    );
    painter.rect_filled(bar, CornerRadius::ZERO, color);

    let text_origin = Pos2::new(chosen.left() + pad.x + 1.5_f32, chosen.top() + pad.y);
    let title_h = title_galley.size().y;
    painter.galley(text_origin, title_galley, color);
    if let Some(sub_g) = sub_galley {
        painter.galley(
            Pos2::new(text_origin.x, text_origin.y + title_h + 1.5_f32),
            sub_g,
            pal.text,
        );
    }

    true
}

/// WCAG 2.1 relative luminance helper for sRGB `Color32` (ignores alpha; assumes opaque composite).
#[allow(dead_code)]
pub(crate) fn wcag_relative_luminance(c: Color32) -> f64 {
    fn channel(v: u8) -> f64 {
        let s = (v as f64) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

/// WCAG 2.1 contrast ratio between two sRGB colors (`>= 4.5` required for AA normal text).
#[allow(dead_code)]
pub(crate) fn wcag_contrast_ratio(fg: Color32, bg: Color32) -> f64 {
    let l1 = wcag_relative_luminance(fg);
    let l2 = wcag_relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feeds::events::LocationPrecision;

    #[test]
    fn unified_placer_prevents_all_overlaps_and_excludes_sidebars() {
        let layout = HudLayout::compute(1920.0, 1080.0, false, false, false, true);
        let mut placer = LabelPlacer::new(&layout, None);
        let left_panel = layout.left_panel_rect.unwrap();
        let right_panel = layout.right_panel_rect.unwrap();

        // Attempting to place labels inside the left 280pt sidebar or right 344pt inspector must fail!
        assert!(placer
            .try_place_centered(&[left_panel.center()], Vec2::new(90.0, 14.0), 3.0)
            .is_none());
        assert!(placer
            .try_place_centered(&[right_panel.center()], Vec2::new(90.0, 14.0), 3.0)
            .is_none());

        // Place 24 labels in a dense cluster in the open map corridor; accepted rects must never intersect each other or panels!
        let mut accepted: Vec<Rect> = Vec::new();
        for i in 0..24 {
            let cx = 600.0 + ((i % 4) as f32) * 35.0;
            let cy = 300.0 + ((i / 4) as f32) * 18.0;
            let cands = [
                Pos2::new(cx, cy),
                Pos2::new(cx, cy + 20.0),
                Pos2::new(cx + 80.0, cy),
                Pos2::new(cx - 80.0, cy),
            ];
            if let Some(r) = placer.try_place_centered(&cands, Vec2::new(78.0, 14.0), 3.0) {
                assert!(!r.intersects(left_panel));
                assert!(!r.intersects(right_panel));
                for prev in &accepted {
                    assert!(
                        !prev.intersects(r),
                        "Placed labels overlapped: {prev:?} vs {r:?}"
                    );
                }
                accepted.push(r);
            }
        }
        assert!(!accepted.is_empty());
    }

    #[test]
    fn altitude_budgets_and_repeat_spacing_rules_hold() {
        let b_orbit = LabelBudget::for_altitude(14_500.0);
        assert_eq!(b_orbit.max_carto_labels, 28);
        assert!(!b_orbit.allow_minor_places);

        let b_650 = LabelBudget::for_altitude(650.0);
        assert_eq!(b_650.max_carto_labels, 44);
        assert_eq!(b_650.max_highway_shields, 10);
        assert!(!b_650.allow_minor_places); // Suppresses village spam like Caister/Halesworth at 650 km!
        assert!(b_650.shield_repeat_px >= 200.0);

        let b_street = LabelBudget::for_altitude(12.0);
        assert_eq!(b_street.max_carto_labels, 38);
        assert_eq!(b_street.max_street_names, 14);
        assert!(b_street.street_repeat_px >= 300.0);

        let layout = HudLayout::compute(1920.0, 1080.0, false, false, false, false);
        let mut placer = LabelPlacer::new(&layout, None);
        placer.record_repeat_pos("SHD:M25", Pos2::new(700.0, 400.0));
        assert!(!placer.passes_repeat_spacing("SHD:M25", Pos2::new(820.0, 400.0), 200.0));
        assert!(placer.passes_repeat_spacing("SHD:M25", Pos2::new(920.0, 400.0), 200.0));
    }

    #[test]
    fn news_pill_truncates_to_42_chars_and_filters_by_theater() {
        let item = NewsItem {
            id: "n1".into(),
            title: "Subsea fiber cable maintenance vessel deployed across northern shipping lanes".into(),
            summary: String::new(),
            source: "SUBTEL-CABLE".into(),
            region_label: "Baltic Sea".into(),
            lat_deg: 58.0,
            lon_deg: 20.0,
            location_precision: LocationPrecision::Region,
            street_address: None,
            time_utc: Utc::now(),
            url: "https://example.com".into(),
            is_military_related: false,
            article_body: None,
            article_fetching: false,
            geocode_attempted: false,
            country_iso2: "SE".into(),
            macro_region: "EUROPE".into(),
            cluster_id: 1,
            corroboration_count: 1,
            corroborating_sources: Vec::new(),
            anchor_lat: 58.0,
            anchor_lon: 20.0,
            importance: 1.0,
            lod_rank: 0,
            date_known: true,
        };
        let txt = format_news_pill_text(&item);
        assert!(txt.chars().count() <= 42, "pill text too long: {txt}");
        assert!(txt.starts_with("[BALTIC SEA]"));
        assert!(news_item_matches_filter(&item, "ALL"));
        assert!(news_item_matches_filter(&item, "EUROPE"));
        assert!(!news_item_matches_filter(&item, "MIL"));
        assert!(!news_item_matches_filter(&item, "AMERICAS"));
    }

    #[test]
    fn all_six_themes_exceed_wcag_aa_contrast_ratio() {
        let halo_bg = Color32::from_rgb(4, 10, 8);
        for theme in StyleTheme::ALL {
            let pal = HudPalette::for_theme(theme);
            let text_vs_bg = wcag_contrast_ratio(pal.text, pal.bg);
            let accent_vs_bg = wcag_contrast_ratio(pal.accent_bright, pal.bg);
            let dim_vs_bg = wcag_contrast_ratio(pal.text_dim, pal.bg);
            let text_vs_halo = wcag_contrast_ratio(pal.text, halo_bg);
            assert!(
                text_vs_bg >= 4.5,
                "{theme:?} primary text contrast {text_vs_bg:.2} < 4.5"
            );
            assert!(
                accent_vs_bg >= 4.5,
                "{theme:?} accent_bright contrast {accent_vs_bg:.2} < 4.5"
            );
            assert!(
                dim_vs_bg >= 4.5,
                "{theme:?} text_dim contrast {dim_vs_bg:.2} < 4.5"
            );
            assert!(
                text_vs_halo >= 4.5,
                "{theme:?} haloed map text contrast {text_vs_halo:.2} < 4.5"
            );
        }
    }
}
