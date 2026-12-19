//! TERRA-MCTL Phase 2 Mission Control HUD (GPT 6.3 Astra UX Specification).
//!
//! Renders dynamic 6-theme palettes, HiDPI-aware projected 3D/2D screen-space callouts,
//! a razor-sharp top telemetry header bar, a 252pt collapsible categorized layer browser
//! with quick presets and live feed provenance, an auto-hiding 280pt contextual target
//! inspector for all 12 telemetry entity types, a 26pt live alert ticker, and an authentic
//! bottom function-key bar while keeping the planetary view unobstructed.

use chrono::{DateTime, Utc};
use egui::{
    Align, Align2, Area, Button, CollapsingHeader, Color32, Context, CornerRadius, FontId, Frame,
    Grid, Hyperlink, Id, LayerId, Layout, Margin, Order, Painter, Pos2, Rect, RichText, ScrollArea,
    Sense, Slider, Stroke, StrokeKind, TextEdit, TopBottomPanel, Ui, Vec2, Visuals,
};

use crate::camera::PlanetCamera;
use crate::config::{AppConfig, LayerPreset, ProjectionMode, StyleTheme};
use crate::feeds::events::DisasterKind;
use crate::feeds::satellites::{HUBBLE_NORAD_ID, ISS_NORAD_ID, TIANGONG_NORAD_ID};
use crate::feeds::{FeedMeta, FeedStatus, SelectedTarget, TelemetryState};
use crate::geo_data::GeoDataset;
use crate::geodesy::{
    geodetic_to_flat_vec2, geodetic_to_world_vec3, julian_date, subsolar_point,
};

#[derive(Default, Debug, Clone)]
pub struct HudAction {
    pub focus_iss: bool,
    pub fly_to: Option<SelectedTarget>,
    pub reset_view: bool,
    pub theme_changed: Option<StyleTheme>,
    pub projection_changed: Option<ProjectionMode>,
    pub preset_applied: Option<LayerPreset>,
    pub reconnect_feeds: bool,
}

#[derive(Clone, Copy)]
struct HudPalette {
    bg: Color32,
    bg_deep: Color32,
    bg_hover: Color32,
    bg_active: Color32,
    accent: Color32,
    accent_bright: Color32,
    border: Color32,
    border_dim: Color32,
    text: Color32,
    text_dim: Color32,
    ok: Color32,
    warn: Color32,
    err: Color32,
    info: Color32,
    iss_col: Color32,
    air_col: Color32,
    ship_col: Color32,
    ocean_col: Color32,
    quake_col: Color32,
    net_col: Color32,
    dsn_col: Color32,
}

impl HudPalette {
    fn for_theme(theme: StyleTheme) -> Self {
        let [ar, ag, ab] = theme.accent_rgb();
        let [br, bg, bb, ba] = theme.hud_bg_rgba();
        let accent = Color32::from_rgb(ar, ag, ab);
        let bg_col = Color32::from_rgba_unmultiplied(br, bg, bb, ba.saturating_add(14).min(242));
        let bg_deep = Color32::from_rgba_unmultiplied(
            br.saturating_sub(2),
            bg.saturating_sub(2),
            bb.saturating_sub(2),
            ba.saturating_add(28).min(248),
        );
        let bg_hover = Color32::from_rgba_unmultiplied(
            br.saturating_add(ar / 7),
            bg.saturating_add(ag / 7),
            bb.saturating_add(ab / 7),
            230,
        );
        let bg_active = Color32::from_rgba_unmultiplied(
            br.saturating_add(ar / 4),
            bg.saturating_add(ag / 4),
            bb.saturating_add(ab / 4),
            240,
        );

        match theme {
            StyleTheme::MctlGreen => Self {
                bg: bg_col,
                bg_deep,
                bg_hover,
                bg_active,
                accent,
                accent_bright: Color32::from_rgb(150, 255, 195),
                border: Color32::from_rgba_unmultiplied(ar, ag, ab, 145),
                border_dim: Color32::from_rgba_unmultiplied(ar, ag, ab, 55),
                text: Color32::from_rgb(208, 255, 224),
                text_dim: Color32::from_rgb(126, 202, 152),
                ok: Color32::from_rgb(76, 255, 146),
                warn: Color32::from_rgb(255, 206, 68),
                err: Color32::from_rgb(255, 92, 92),
                info: Color32::from_rgb(86, 232, 212),
                iss_col: Color32::from_rgb(255, 224, 96),
                air_col: Color32::from_rgb(112, 255, 218),
                ship_col: Color32::from_rgb(96, 214, 152),
                ocean_col: Color32::from_rgb(72, 236, 228),
                quake_col: Color32::from_rgb(255, 128, 86),
                net_col: Color32::from_rgb(64, 236, 178),
                dsn_col: Color32::from_rgb(168, 238, 255),
            },
            StyleTheme::MctlAmber => Self {
                bg: bg_col,
                bg_deep,
                bg_hover,
                bg_active,
                accent,
                accent_bright: Color32::from_rgb(255, 224, 136),
                border: Color32::from_rgba_unmultiplied(ar, ag, ab, 145),
                border_dim: Color32::from_rgba_unmultiplied(ar, ag, ab, 58),
                text: Color32::from_rgb(255, 232, 186),
                text_dim: Color32::from_rgb(212, 158, 86),
                ok: Color32::from_rgb(182, 236, 94),
                warn: Color32::from_rgb(255, 192, 56),
                err: Color32::from_rgb(255, 98, 72),
                info: Color32::from_rgb(255, 214, 120),
                iss_col: Color32::from_rgb(255, 242, 168),
                air_col: Color32::from_rgb(255, 196, 84),
                ship_col: Color32::from_rgb(232, 148, 56),
                ocean_col: Color32::from_rgb(245, 212, 118),
                quake_col: Color32::from_rgb(255, 114, 72),
                net_col: Color32::from_rgb(255, 164, 62),
                dsn_col: Color32::from_rgb(255, 232, 156),
            },
            StyleTheme::Matrix => Self {
                bg: bg_col,
                bg_deep,
                bg_hover,
                bg_active,
                accent,
                accent_bright: Color32::from_rgb(142, 255, 176),
                border: Color32::from_rgba_unmultiplied(ar, ag, ab, 140),
                border_dim: Color32::from_rgba_unmultiplied(ar, ag, ab, 52),
                text: Color32::from_rgb(190, 255, 208),
                text_dim: Color32::from_rgb(104, 198, 132),
                ok: Color32::from_rgb(32, 255, 112),
                warn: Color32::from_rgb(218, 255, 76),
                err: Color32::from_rgb(255, 84, 84),
                info: Color32::from_rgb(64, 242, 168),
                iss_col: Color32::from_rgb(210, 255, 128),
                air_col: Color32::from_rgb(72, 255, 168),
                ship_col: Color32::from_rgb(44, 214, 112),
                ocean_col: Color32::from_rgb(56, 244, 186),
                quake_col: Color32::from_rgb(255, 118, 82),
                net_col: Color32::from_rgb(24, 232, 124),
                dsn_col: Color32::from_rgb(156, 255, 206),
            },
            StyleTheme::CrispModern => Self {
                bg: bg_col,
                bg_deep,
                bg_hover,
                bg_active,
                accent,
                accent_bright: Color32::from_rgb(172, 226, 255),
                border: Color32::from_rgba_unmultiplied(ar, ag, ab, 125),
                border_dim: Color32::from_rgba_unmultiplied(150, 175, 205, 48),
                text: Color32::from_rgb(236, 242, 250),
                text_dim: Color32::from_rgb(160, 178, 200),
                ok: Color32::from_rgb(72, 224, 152),
                warn: Color32::from_rgb(255, 196, 76),
                err: Color32::from_rgb(255, 98, 106),
                info: Color32::from_rgb(108, 204, 255),
                iss_col: Color32::from_rgb(255, 210, 92),
                air_col: Color32::from_rgb(108, 212, 255),
                ship_col: Color32::from_rgb(92, 226, 182),
                ocean_col: Color32::from_rgb(88, 222, 248),
                quake_col: Color32::from_rgb(255, 122, 92),
                net_col: Color32::from_rgb(122, 186, 255),
                dsn_col: Color32::from_rgb(184, 168, 255),
            },
            StyleTheme::UltraOrbital => Self {
                bg: bg_col,
                bg_deep,
                bg_hover,
                bg_active,
                accent,
                accent_bright: Color32::from_rgb(190, 232, 255),
                border: Color32::from_rgba_unmultiplied(ar, ag, ab, 120),
                border_dim: Color32::from_rgba_unmultiplied(140, 178, 214, 46),
                text: Color32::from_rgb(238, 244, 252),
                text_dim: Color32::from_rgb(158, 180, 206),
                ok: Color32::from_rgb(88, 236, 166),
                warn: Color32::from_rgb(255, 204, 86),
                err: Color32::from_rgb(255, 96, 102),
                info: Color32::from_rgb(128, 208, 255),
                iss_col: Color32::from_rgb(255, 214, 104),
                air_col: Color32::from_rgb(132, 216, 255),
                ship_col: Color32::from_rgb(102, 228, 196),
                ocean_col: Color32::from_rgb(96, 224, 250),
                quake_col: Color32::from_rgb(255, 126, 94),
                net_col: Color32::from_rgb(138, 194, 255),
                dsn_col: Color32::from_rgb(192, 178, 255),
            },
            StyleTheme::NostromoBlueprint => Self {
                bg: bg_col,
                bg_deep,
                bg_hover,
                bg_active,
                accent,
                accent_bright: Color32::from_rgb(174, 252, 252),
                border: Color32::from_rgba_unmultiplied(ar, ag, ab, 145),
                border_dim: Color32::from_rgba_unmultiplied(ar, ag, ab, 58),
                text: Color32::from_rgb(214, 250, 254),
                text_dim: Color32::from_rgb(128, 202, 212),
                ok: Color32::from_rgb(82, 248, 194),
                warn: Color32::from_rgb(255, 202, 82),
                err: Color32::from_rgb(255, 102, 98),
                info: Color32::from_rgb(84, 238, 244),
                iss_col: Color32::from_rgb(255, 216, 98),
                air_col: Color32::from_rgb(112, 246, 255),
                ship_col: Color32::from_rgb(76, 228, 204),
                ocean_col: Color32::from_rgb(78, 246, 236),
                quake_col: Color32::from_rgb(255, 132, 96),
                net_col: Color32::from_rgb(92, 232, 255),
                dsn_col: Color32::from_rgb(168, 238, 255),
            },
        }
    }

    fn status_color(&self, status: FeedStatus) -> Color32 {
        match status {
            FeedStatus::Live | FeedStatus::Propagated => self.ok,
            FeedStatus::Cached | FeedStatus::Connecting => self.info,
            FeedStatus::RateLimited => self.warn,
            FeedStatus::Offline => self.err,
        }
    }

    fn severity_color(&self, rank: u8) -> Color32 {
        if rank >= 88 {
            self.err
        } else if rank >= 68 {
            self.warn
        } else {
            self.info
        }
    }
}

#[derive(Clone, Copy, Default)]
struct TickerState {
    index: usize,
    accum_sec: f32,
    last_elapsed: f32,
    paused: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_hud(
    ctx: &egui::Context,
    config: &mut AppConfig,
    camera: &PlanetCamera,
    telemetry: &mut TelemetryState,
    geo: &GeoDataset,
    fps: f32,
    viewport_w: f32,
    viewport_h: f32,
) -> HudAction {
    let mut action = HudAction::default();
    let pal = HudPalette::for_theme(config.theme);
    let now = Utc::now();

    // Only rebuild egui Visuals when the active visual theme changes (saves per-frame allocations)
    let visuals_theme_id = Id::new("terra_hud_visuals_theme");
    let prev_theme = ctx.data_mut(|d| d.get_temp::<Option<StyleTheme>>(visuals_theme_id).flatten());
    if prev_theme != Some(config.theme) {
        apply_hud_visuals(ctx, &pal);
        ctx.data_mut(|d| d.insert_temp(visuals_theme_id, Some(config.theme)));
    }

    let screen = ctx.screen_rect();
    let ppp = ctx.pixels_per_point().max(0.5_f32);
    let (hud_w, hud_h) = if screen.width() > 1.0_f32 && screen.height() > 1.0_f32 {
        (screen.width(), screen.height())
    } else {
        (
            (viewport_w / ppp).max(1.0_f32),
            (viewport_h / ppp).max(1.0_f32),
        )
    };

    // 1. Hidden HUD: hide ALL panels AND ALL projected callouts immediately.
    if !config.show_hud {
        if !config.wallpaper_mode {
            draw_hidden_hud_badge(ctx, &pal, hud_h);
        }
        return action;
    }

    // 2. Projected Screen-Space Callouts (background layer, HiDPI converted pts = px / ppp)
    draw_screen_callouts(
        ctx,
        config,
        camera,
        telemetry,
        geo,
        &pal,
        now,
        viewport_w,
        viewport_h,
        ppp,
        hud_w,
        hud_h,
    );

    // 3. Top Mission-Control Header Bar
    draw_top_bar(ctx, config, camera, telemetry, &pal, now, fps, hud_w, &mut action);

    // 4. Bottom Function-Key Bar (outermost bottom edge)
    draw_bottom_fkey_bar(ctx, config, telemetry, &pal, &mut action);

    // 5. Bottom Live Alert Ticker (26pt strip right above the F-key bar, suppressed in wallpaper_mode)
    if !config.wallpaper_mode {
        draw_bottom_alert_ticker(ctx, telemetry, &pal, now, &mut action);
    }

    // 6. Left 280pt Collapsible Categorized Layer Browser & Settings/API Keys
    draw_left_layer_browser(ctx, config, telemetry, geo, &pal, now, hud_h, &mut action);

    // 7. Right 300pt Contextual Target Inspector (auto-hidden when telemetry.selected is None)
    if telemetry.selected.is_some() {
        draw_right_target_inspector(ctx, telemetry, geo, &pal, now, hud_h, &mut action);
    }

    action
}

fn apply_hud_visuals(ctx: &Context, pal: &HudPalette) {
    let mut visuals = Visuals::dark();
    visuals.override_text_color = Some(pal.text);
    visuals.panel_fill = pal.bg;
    visuals.window_fill = pal.bg;
    visuals.window_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.window_corner_radius = CornerRadius::same(1);
    visuals.menu_corner_radius = CornerRadius::same(1);
    visuals.faint_bg_color = pal.bg_deep;
    visuals.extreme_bg_color = pal.bg_deep;

    visuals.selection.bg_fill = pal.bg_active;
    visuals.selection.stroke = Stroke::new(1.0_f32, pal.accent_bright);

    visuals.widgets.noninteractive.bg_fill = pal.bg_deep;
    visuals.widgets.noninteractive.weak_bg_fill = pal.bg_deep;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border_dim);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(1);

    visuals.widgets.inactive.bg_fill = pal.bg_deep;
    visuals.widgets.inactive.weak_bg_fill = pal.bg_deep;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border_dim);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(1);

    visuals.widgets.hovered.bg_fill = pal.bg_hover;
    visuals.widgets.hovered.weak_bg_fill = pal.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.accent_bright);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(1);

    visuals.widgets.active.bg_fill = pal.bg_active;
    visuals.widgets.active.weak_bg_fill = pal.bg_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.accent_bright);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.accent_bright);
    visuals.widgets.active.corner_radius = CornerRadius::same(1);

    ctx.set_visuals(visuals);
}

fn draw_hidden_hud_badge(ctx: &Context, pal: &HudPalette, hud_h: f32) {
    let painter = ctx.layer_painter(LayerId::background());
    let font = FontId::monospace(9.5_f32);
    let galley = painter.layout_no_wrap("[H] HUD".to_string(), font, pal.text_dim);
    let pad = Vec2::new(6.0_f32, 3.0_f32);
    let size = galley.size() + pad * 2.0_f32;
    let rect = Rect::from_min_size(
        Pos2::new(10.0_f32, (hud_h - size.y - 10.0_f32).max(4.0_f32)),
        size,
    );
    painter.rect_filled(
        rect,
        CornerRadius::same(1),
        Color32::from_rgba_unmultiplied(pal.bg.r(), pal.bg.g(), pal.bg.b(), 150),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(1),
        Stroke::new(1.0_f32, pal.border_dim),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, pal.text_dim);
}

// ============================================================================
// 2. PROJECTED SCREEN-SPACE CALLOUTS (LayerId::background(), HiDPI-aware)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_screen_callouts(
    ctx: &Context,
    config: &AppConfig,
    camera: &PlanetCamera,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    now: DateTime<Utc>,
    viewport_w: f32,
    viewport_h: f32,
    ppp: f32,
    hud_w: f32,
    hud_h: f32,
) {
    let painter = ctx.layer_painter(LayerId::background());
    let bottom_pad = if config.wallpaper_mode {
        32.0_f32
    } else {
        58.0_f32
    };
    let bounds = Rect::from_min_max(
        Pos2::new(14.0_f32, 34.0_f32),
        Pos2::new((hud_w - 14.0_f32).max(24.0_f32), (hud_h - bottom_pad).max(44.0_f32)),
    );
    let mut placed_labels: Vec<Rect> = Vec::with_capacity(14);
    let cam = camera.frame(viewport_w, viewport_h);

    let project_pt = |pos_globe: glam::Vec3, pos_flat: glam::Vec2| -> Option<Pos2> {
        let (px, _) = cam.project_to_screen(pos_globe, pos_flat)?;
        let pt = Pos2::new(px.x / ppp, px.y / ppp);
        bounds.contains(pt).then_some(pt)
    };

    // Priority 1: Always label ISS (ZARYA) (altitude km + velocity km/s)
    let selected_is_iss = telemetry.selected == Some(SelectedTarget::Satellite(ISS_NORAD_ID));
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
                    pal,
                    bounds,
                    &mut placed_labels,
                );
            }
        }
    }

    // Priority 2: Always label telemetry.selected (if any, and not ISS already drawn)
    if let Some(ref sel) = telemetry.selected {
        if !selected_is_iss {
            draw_selected_target_callout(
                &painter,
                sel,
                telemetry,
                geo,
                now,
                pal,
                bounds,
                &project_pt,
                &mut placed_labels,
            );
        }
    }

    // Routine callout cap so the globe remains clean & unobstructed
    const MAX_ROUTINE_CALLOUTS: usize = 7;
    let mut routine_count: usize = 0;

    // Priority 3: Active NASA DSN ground stations (GOLDSTONE, MADRID, CANBERRA + top spacecraft)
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
            let pos_globe = geodetic_to_world_vec3(lat, lon, 1_500.0_f64);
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
                    pal,
                    bounds,
                    &mut placed_labels,
                ) {
                    routine_count += 1;
                }
            }
        }
    }

    // Priority 4: Up to 4 major M5.0+ earthquakes when config.layers.earthquakes is on
    if config.layers.earthquakes && routine_count < MAX_ROUTINE_CALLOUTS {
        let selected_eq_id = match telemetry.selected {
            Some(SelectedTarget::Earthquake(ref id)) => Some(id.as_str()),
            _ => None,
        };
        let mut eq_labeled: usize = 0;
        for q in telemetry
            .earthquakes
            .iter()
            .filter(|q| q.magnitude >= 5.0_f32)
        {
            if eq_labeled >= 4 || routine_count >= MAX_ROUTINE_CALLOUTS {
                break;
            }
            if selected_eq_id == Some(q.id.as_str()) {
                continue;
            }
            let pos_globe = geodetic_to_world_vec3(q.lat_deg, q.lon_deg, 1_200.0_f64);
            let pos_flat = geodetic_to_flat_vec2(q.lat_deg, q.lon_deg);
            if let Some(pt) = project_pt(pos_globe, pos_flat) {
                let title = format!("M{:.1} {}", q.magnitude, truncate_label(&q.place, 18));
                let sub = format!("DEPTH {:.0} km{}", q.depth_km, if q.tsunami { " · TSUNAMI" } else { "" });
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
                    pal,
                    bounds,
                    &mut placed_labels,
                ) {
                    eq_labeled += 1;
                    routine_count += 1;
                }
            }
        }
    }

    // Priority 5: Next upcoming Orbital Rocket Launch pad when config.layers.launches is on
    if config.layers.launches && routine_count < MAX_ROUTINE_CALLOUTS {
        let selected_launch_id = match telemetry.selected {
            Some(SelectedTarget::OrbitalLaunch(ref id)) => Some(id.as_str()),
            _ => None,
        };
        if let Some(l) = telemetry.launches.first() {
            if selected_launch_id != Some(l.id.as_str()) {
                let pos_globe = geodetic_to_world_vec3(l.lat_deg, l.lon_deg, 1_500.0_f64);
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
                        pal,
                        bounds,
                        &mut placed_labels,
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_selected_target_callout<F>(
    painter: &Painter,
    target: &SelectedTarget,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    now: DateTime<Utc>,
    pal: &HudPalette,
    bounds: Rect,
    project_pt: &F,
    placed_labels: &mut Vec<Rect>,
) where
    F: Fn(glam::Vec3, glam::Vec2) -> Option<Pos2>,
{
    match target {
        SelectedTarget::Satellite(id) => {
            if let Some(sat) = telemetry.find_satellite(*id) {
                if sat.valid {
                    let pos_globe = sat.world_pos.as_vec3();
                    let pos_flat = geodetic_to_flat_vec2(sat.lat_deg, sat.lon_deg);
                    if let Some(pt) = project_pt(pos_globe, pos_flat) {
                        let sub = format!(
                            "NORAD {}  {:.0} km  {:.2} km/s",
                            sat.norad_id, sat.alt_km, sat.speed_kms
                        );
                        draw_tactical_callout(
                            painter,
                            pt,
                            8.5_f32,
                            pal.accent_bright,
                            &truncate_label(&sat.name, 22),
                            Some(&sub),
                            true,
                            true,
                            pal,
                            bounds,
                            placed_labels,
                        );
                    }
                }
            }
        }
        SelectedTarget::Aircraft(icao) => {
            if let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == icao) {
                let (lat, lon, alt_m) = ac.current_position(now);
                let pos_globe = geodetic_to_world_vec3(lat, lon, alt_m);
                let pos_flat = geodetic_to_flat_vec2(lat, lon);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let title = if ac.callsign.is_empty() {
                        ac.icao24.as_str()
                    } else {
                        ac.callsign.as_str()
                    };
                    let alt_ft = (alt_m * 3.280_84_f64).round() as i64;
                    let spd_kt = (ac.velocity_mps / 0.514_444_f64).round() as i64;
                    let sub = format!("{} ft  {} kt  HDG {:03.0}°", alt_ft, spd_kt, ac.heading_deg);
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.0_f32,
                        pal.air_col,
                        title,
                        Some(&sub),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::Ship(mmsi) => {
            if let Some(ship) = telemetry.ships.get(mmsi) {
                let (lat, lon) = ship.current_position(now);
                let pos_globe = geodetic_to_world_vec3(lat, lon, 600.0_f64);
                let pos_flat = geodetic_to_flat_vec2(lat, lon);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let sub = format!("{:.1} kt  COG {:03.0}°", ship.sog_knots, ship.cog_deg);
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.0_f32,
                        pal.ship_col,
                        &truncate_label(&ship.name, 20),
                        Some(&sub),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::Station(idx) => {
            if let Some(st) = geo.landing_stations.get(*idx) {
                let pos_globe = geodetic_to_world_vec3(st.lat, st.lon, 900.0_f64);
                let pos_flat = geodetic_to_flat_vec2(st.lat, st.lon);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let kind = if st.is_ixp {
                        "TIER-1 IXP"
                    } else {
                        "SUBSEA LANDING"
                    };
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.0_f32,
                        pal.net_col,
                        &truncate_label(&st.name, 22),
                        Some(kind),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::Buoy(id) => {
            if let Some(b) = telemetry.buoys.iter().find(|b| &b.id == id) {
                let pos_globe = geodetic_to_world_vec3(b.lat_deg, b.lon_deg, 600.0_f64);
                let pos_flat = geodetic_to_flat_vec2(b.lat_deg, b.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let title = format!(
                        "{} {}",
                        if b.is_dart { "DART" } else { "BUOY" },
                        b.id
                    );
                    let sub = match (b.wave_height_m, b.water_temp_c) {
                        (Some(w), Some(t)) => format!("WV {:.1}m  WT {:.1}°C", w, t),
                        (Some(w), None) => format!("WV {:.1}m", w),
                        (None, Some(t)) => format!("WT {:.1}°C", t),
                        (None, None) => truncate_label(&b.name, 20),
                    };
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.0_f32,
                        if b.is_dart { pal.warn } else { pal.ocean_col },
                        &title,
                        Some(&sub),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::ArgoFloat(id) => {
            if let Some(f) = telemetry
                .argo_floats
                .iter()
                .find(|f| &f.id == id || &f.wmo_id == id)
            {
                let pos_globe = geodetic_to_world_vec3(f.lat_deg, f.lon_deg, 600.0_f64);
                let pos_flat = geodetic_to_flat_vec2(f.lat_deg, f.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let title = format!("ARGO {}", f.wmo_id);
                    let sub = match f.cycle_number {
                        Some(c) => format!("CYCLE #{}", c),
                        None => "AUTONOMOUS FLOAT".to_string(),
                    };
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.0_f32,
                        pal.ocean_col,
                        &title,
                        Some(&sub),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::Glider(id) => {
            if let Some(g) = telemetry.gliders.iter().find(|g| &g.id == id) {
                let pos_globe = geodetic_to_world_vec3(g.lat_deg, g.lon_deg, 600.0_f64);
                let pos_flat = geodetic_to_flat_vec2(g.lat_deg, g.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.0_f32,
                        pal.ocean_col,
                        &truncate_label(&g.id, 18),
                        Some("IOOS GLIDER"),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::Earthquake(id) => {
            if let Some(q) = telemetry.earthquakes.iter().find(|q| &q.id == id) {
                let pos_globe = geodetic_to_world_vec3(q.lat_deg, q.lon_deg, 1_200.0_f64);
                let pos_flat = geodetic_to_flat_vec2(q.lat_deg, q.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let title = format!("M{:.1} {}", q.magnitude, truncate_label(&q.place, 18));
                    let sub = format!("DEPTH {:.1} km", q.depth_km);
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.5_f32,
                        if q.magnitude >= 6.0_f32 {
                            pal.err
                        } else {
                            pal.quake_col
                        },
                        &title,
                        Some(&sub),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::GlobalEvent(id) => {
            if let Some(ev) = telemetry.global_events.iter().find(|e| &e.id == id) {
                let pos_globe = geodetic_to_world_vec3(ev.lat_deg, ev.lon_deg, 1_200.0_f64);
                let pos_flat = geodetic_to_flat_vec2(ev.lat_deg, ev.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let sub = format!("{} · {}", ev.category.label(), ev.source);
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.5_f32,
                        pal.warn,
                        &truncate_label(&ev.title, 22),
                        Some(&sub),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::WeatherWarning(id) => {
            if let Some(w) = telemetry.weather_warnings.iter().find(|w| &w.id == id) {
                let pos_globe = geodetic_to_world_vec3(w.lat_deg, w.lon_deg, 1_500.0_f64);
                let pos_flat = geodetic_to_flat_vec2(w.lat_deg, w.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let col = if w.event.to_ascii_lowercase().contains("tornado")
                        || w.severity.eq_ignore_ascii_case("Extreme")
                    {
                        pal.err
                    } else {
                        pal.warn
                    };
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.5_f32,
                        col,
                        &truncate_label(&w.event, 22),
                        Some(&truncate_label(&w.area_desc, 22)),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::InternetOutage(id) => {
            if let Some(out) = telemetry.internet_outages.iter().find(|o| &o.id == id) {
                let pos_globe = geodetic_to_world_vec3(out.lat_deg, out.lon_deg, 1_200.0_f64);
                let pos_flat = geodetic_to_flat_vec2(out.lat_deg, out.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let title = format!("IODA // {}", truncate_label(&out.entity_name, 16));
                    let sub = format!("{} {}", out.datasource.to_uppercase(), out.level.to_uppercase());
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.5_f32,
                        pal.err,
                        &title,
                        Some(&sub),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::DsnDish(dish_name) => {
            if let Some(d) = telemetry.dsn_links.iter().find(|d| &d.dish_name == dish_name) {
                let pos_globe = geodetic_to_world_vec3(d.station_lat, d.station_lon, 1_500.0_f64);
                let pos_flat = geodetic_to_flat_vec2(d.station_lat, d.station_lon);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let title = format!("{} {}", dsn_complex_upper(&d.station_name), d.dish_name);
                    let sub = format!("LINK ↔ {}", d.spacecraft);
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.5_f32,
                        pal.dsn_col,
                        &title,
                        Some(&sub),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
        SelectedTarget::OrbitalLaunch(id) => {
            if let Some(l) = telemetry.launches.iter().find(|l| &l.id == id) {
                let pos_globe = geodetic_to_world_vec3(l.lat_deg, l.lon_deg, 1_500.0_f64);
                let pos_flat = geodetic_to_flat_vec2(l.lat_deg, l.lon_deg);
                if let Some(pt) = project_pt(pos_globe, pos_flat) {
                    let sub = format!("{} · {}", format_countdown(l.net_utc, now), l.pad_name);
                    draw_tactical_callout(
                        painter,
                        pt,
                        8.5_f32,
                        pal.ok,
                        &truncate_label(&l.name, 24),
                        Some(&truncate_label(&sub, 28)),
                        true,
                        true,
                        pal,
                        bounds,
                        placed_labels,
                    );
                }
            }
        }
    }
}

fn dsn_complex_upper(name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if low.contains("goldstone") || low.contains("gdscc") {
        "GOLDSTONE"
    } else if low.contains("madrid") || low.contains("mdscc") {
        "MADRID"
    } else if low.contains("canberra") || low.contains("cdscc") {
        "CANBERRA"
    } else {
        "NASA DSN"
    }
}

/// Draw a tactical reticle + leader line + monospace label box.
/// If `force_place` is `false`, skips drawing cleanly when every candidate overlaps an existing label.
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
    pal: &HudPalette,
    bounds: Rect,
    placed_labels: &mut Vec<Rect>,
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

    let candidates = [
        Pos2::new(
            center.x + radius + 11.0_f32,
            center.y - box_size.y * 0.5_f32 - 4.0_f32,
        ),
        Pos2::new(center.x + radius + 11.0_f32, center.y + radius + 4.0_f32),
        Pos2::new(
            center.x - radius - 11.0_f32 - box_size.x,
            center.y - box_size.y * 0.5_f32 - 4.0_f32,
        ),
        Pos2::new(
            center.x - radius - 11.0_f32 - box_size.x,
            center.y + radius + 4.0_f32,
        ),
    ];

    let mut chosen: Option<Rect> = None;
    for cand in candidates {
        let r = Rect::from_min_size(
            Pos2::new(
                cand.x.clamp(
                    bounds.left(),
                    (bounds.right() - box_size.x).max(bounds.left()),
                ),
                cand.y.clamp(
                    bounds.top(),
                    (bounds.bottom() - box_size.y).max(bounds.top()),
                ),
            ),
            box_size,
        );
        if !placed_labels
            .iter()
            .any(|existing| existing.expand(3.0_f32).intersects(r))
        {
            chosen = Some(r);
            break;
        }
    }

    let chosen = match chosen {
        Some(r) => r,
        None if force_place => Rect::from_min_size(
            Pos2::new(
                candidates[0].x.clamp(
                    bounds.left(),
                    (bounds.right() - box_size.x).max(bounds.left()),
                ),
                candidates[0].y.clamp(
                    bounds.top(),
                    (bounds.bottom() - box_size.y).max(bounds.top()),
                ),
            ),
            box_size,
        ),
        None => return false,
    };
    placed_labels.push(chosen);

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
        205,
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

fn draw_corner_brackets(painter: &Painter, rect: Rect, len: f32, stroke: Stroke) {
    let l = rect.left();
    let r = rect.right();
    let t = rect.top();
    let b = rect.bottom();
    painter.line_segment([Pos2::new(l, t + len), Pos2::new(l, t)], stroke);
    painter.line_segment([Pos2::new(l, t), Pos2::new(l + len, t)], stroke);
    painter.line_segment([Pos2::new(r - len, t), Pos2::new(r, t)], stroke);
    painter.line_segment([Pos2::new(r, t), Pos2::new(r, t + len)], stroke);
    painter.line_segment([Pos2::new(l, b - len), Pos2::new(l, b)], stroke);
    painter.line_segment([Pos2::new(l, b), Pos2::new(l + len, b)], stroke);
    painter.line_segment([Pos2::new(r - len, b), Pos2::new(r, b)], stroke);
    painter.line_segment([Pos2::new(r, b), Pos2::new(r, b - len)], stroke);
}

// ============================================================================
// 3. TOP MISSION-CONTROL HEADER BAR
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_top_bar(
    ctx: &Context,
    config: &mut AppConfig,
    camera: &PlanetCamera,
    telemetry: &TelemetryState,
    pal: &HudPalette,
    now: DateTime<Utc>,
    fps: f32,
    hud_w: f32,
    action: &mut HudAction,
) {
    let frame = Frame::new()
        .fill(pal.bg)
        .inner_margin(Margin::symmetric(10, 5))
        .stroke(Stroke::NONE);

    let resp = TopBottomPanel::top("terra_top_bar")
        .frame(frame)
        .show_separator_line(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0_f32;

                // Status beacon + Mission Title (compact on narrower viewports)
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(7.0_f32), Sense::hover());
                ui.painter()
                    .rect_filled(dot_rect, CornerRadius::ZERO, pal.accent);
                let title_str = if hud_w >= 1220.0_f32 {
                    "TERRA-MCTL // 1:1 WGS-84 PLANETARY OBSERVATORY"
                } else {
                    "TERRA-MCTL // WGS-84"
                };
                ui.label(
                    RichText::new(title_str)
                        .font(FontId::monospace(11.5_f32))
                        .color(pal.accent_bright)
                        .strong(),
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0_f32;

                    // Clickable Active Theme Pill
                    let theme_pill = Button::new(
                        RichText::new(config.theme.label())
                            .font(FontId::monospace(10.0_f32))
                            .color(pal.accent_bright),
                    )
                    .fill(pal.bg_active)
                    .stroke(Stroke::new(1.0_f32, pal.accent))
                    .corner_radius(CornerRadius::same(1))
                    .min_size(Vec2::new(0.0_f32, 18.0_f32));
                    if ui
                        .add(theme_pill)
                        .on_hover_text("Click to cycle visual style [1-6]")
                        .clicked()
                    {
                        let next_idx = (config.theme as usize + 1) % StyleTheme::ALL.len();
                        let next_theme = StyleTheme::from_index(next_idx);
                        config.theme = next_theme;
                        action.theme_changed = Some(next_theme);
                    }

                    // Clickable 3D WGS-84 / 2D MCTL Projection Pill
                    let proj_label = match config.projection {
                        ProjectionMode::Globe3D => "3D WGS-84",
                        ProjectionMode::FlatMctl => "2D MCTL",
                    };
                    let proj_pill = Button::new(
                        RichText::new(proj_label)
                            .font(FontId::monospace(10.0_f32))
                            .color(pal.text),
                    )
                    .fill(pal.bg_deep)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(1))
                    .min_size(Vec2::new(0.0_f32, 18.0_f32));
                    if ui
                        .add(proj_pill)
                        .on_hover_text("Toggle 3D WGS-84 Globe / 2D MCTL Flat Map [Tab]")
                        .clicked()
                    {
                        let next = match config.projection {
                            ProjectionMode::Globe3D => ProjectionMode::FlatMctl,
                            ProjectionMode::FlatMctl => ProjectionMode::Globe3D,
                        };
                        config.projection = next;
                        action.projection_changed = Some(next);
                    }

                    draw_vsep(ui, pal);

                    // FPS
                    let fps_col = if fps >= 50.0_f32 {
                        pal.ok
                    } else if fps >= 28.0_f32 {
                        pal.warn
                    } else {
                        pal.err
                    };
                    ui.label(
                        RichText::new(format!("{:.0} FPS", fps.clamp(0.0_f32, 999.0_f32)))
                            .font(FontId::monospace(10.5_f32))
                            .color(fps_col),
                    );

                    draw_vsep(ui, pal);

                    // Camera Altitude
                    let alt_km = camera.altitude_km().round() as u64;
                    ui.label(
                        RichText::new(format!("ALT {} km", format_commas_u64(alt_km)))
                            .font(FontId::monospace(10.5_f32))
                            .color(pal.text),
                    );

                    draw_vsep(ui, pal);

                    // Live NOAA SWPC Solar Wind & GOES X-Ray (shown when wide enough)
                    if hud_w >= 1120.0_f32 {
                        let sw = &telemetry.space_weather;
                        if !sw.xray_class.is_empty() {
                            let xr_col = if sw.xray_class.starts_with('X') {
                                pal.err
                            } else if sw.xray_class.starts_with('M') {
                                pal.warn
                            } else {
                                pal.info
                            };
                            ui.label(
                                RichText::new(format!("XRAY {}", sw.xray_class))
                                    .font(FontId::monospace(10.0_f32))
                                    .color(xr_col),
                            );
                            draw_vsep(ui, pal);
                        }
                        if let Some(spd) = sw.solar_wind_kms {
                            let sw_col = if spd >= 650.0_f32 {
                                pal.err
                            } else if spd >= 500.0_f32 {
                                pal.warn
                            } else {
                                pal.text
                            };
                            ui.label(
                                RichText::new(format!("SW {:.0}km/s", spd))
                                    .font(FontId::monospace(10.0_f32))
                                    .color(sw_col),
                            );
                            draw_vsep(ui, pal);
                        }
                    }

                    // Planetary Kp Index + R/S/G storm scale alert when elevated
                    let kp = telemetry.aurora.kp_index;
                    let kp_col = if kp >= 5.0_f32 {
                        pal.err
                    } else if kp >= 4.0_f32 {
                        pal.warn
                    } else {
                        pal.ok
                    };
                    let sw = &telemetry.space_weather;
                    let kp_text = if sw.g_scale > 0 || sw.r_scale > 0 || sw.s_scale > 0 {
                        format!("Kp {:.1} R{}S{}G{}", kp, sw.r_scale, sw.s_scale, sw.g_scale)
                    } else {
                        format!("Kp {:.1}", kp)
                    };
                    ui.label(
                        RichText::new(kp_text)
                            .font(FontId::monospace(10.5_f32))
                            .color(kp_col),
                    );

                    if hud_w >= 1340.0_f32 {
                        draw_vsep(ui, pal);

                        // Subsolar Point
                        let (sun_lat, sun_lon, _) = subsolar_point(now);
                        ui.label(
                            RichText::new(format!(
                                "SUN {} {}",
                                format_lat_short(sun_lat),
                                format_lon_short(sun_lon)
                            ))
                            .font(FontId::monospace(10.0_f32))
                            .color(pal.text_dim),
                        );

                        draw_vsep(ui, pal);

                        // Julian Date
                        let jd = julian_date(now);
                        ui.label(
                            RichText::new(format!("JD {:.3}", jd))
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.text_dim),
                        );
                    }

                    draw_vsep(ui, pal);

                    // Live HH:MM:SS UTC
                    ui.label(
                        RichText::new(format!("{} UTC", now.format("%H:%M:%S")))
                            .font(FontId::monospace(11.0_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );
                });
            });
        });

    // Thin 1px accented bottom border
    let rect = resp.response.rect;
    let painter = ctx.layer_painter(resp.response.layer_id);
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0_f32, pal.border),
    );
}

// ============================================================================
// 4. LEFT 252pt COLLAPSIBLE CATEGORIZED LAYER BROWSER
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_left_layer_browser(
    ctx: &Context,
    config: &mut AppConfig,
    telemetry: &mut TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    now: DateTime<Utc>,
    hud_h: f32,
    action: &mut HudAction,
) {
    let collapse_id = Id::new("terra_left_browser_collapsed");
    let mut collapsed = ctx.data_mut(|d| d.get_temp::<bool>(collapse_id).unwrap_or(false));
    let preset_id = Id::new("terra_active_preset");
    let mut active_preset =
        ctx.data_mut(|d| d.get_temp::<Option<LayerPreset>>(preset_id).unwrap_or(Some(LayerPreset::AllLive)));

    let bottom_reserve = if config.wallpaper_mode {
        78.0_f32
    } else {
        108.0_f32
    };
    let max_body_h = (hud_h - bottom_reserve).max(120.0_f32);

    let area_resp = Area::new(Id::new("terra_left_layer_browser"))
        .anchor(Align2::LEFT_TOP, Vec2::new(8.0_f32, 36.0_f32))
        .order(Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            let panel_frame = Frame::new()
                .fill(pal.bg)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(1))
                .inner_margin(Margin::symmetric(8, 6));

            panel_frame.show(ui, |ui| {
                // 264pt inner + 16pt horizontal margin = clean 280pt outer panel width
                ui.set_width(264.0_f32);
                ui.spacing_mut().item_spacing.y = 5.0_f32;

                // Header + [−] Collapse Toggle
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SYS // LAYER BROWSER")
                            .font(FontId::monospace(11.0_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let toggle_txt = if collapsed { "[+]" } else { "[−]" };
                        let btn = Button::new(
                            RichText::new(toggle_txt)
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.text_dim),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE);
                        if ui.add(btn).clicked() {
                            collapsed = !collapsed;
                        }
                    });
                });

                if collapsed {
                    return;
                }

                draw_hsep(ui, pal);

                // Quick Preset Bar (3x2 grid using LayerPreset::ALL)
                Grid::new("terra_preset_grid")
                    .num_columns(3)
                    .spacing(Vec2::new(4.0_f32, 3.0_f32))
                    .show(ui, |ui| {
                        let btn_w = 85.0_f32;
                        for (i, &preset) in LayerPreset::ALL.iter().enumerate() {
                            let is_active = active_preset == Some(preset);
                            let btn = Button::new(
                                RichText::new(preset.label())
                                    .font(FontId::monospace(9.5_f32))
                                    .color(if is_active {
                                        pal.accent_bright
                                    } else {
                                        pal.text
                                    })
                                    .strong(),
                            )
                            .fill(if is_active { pal.bg_active } else { pal.bg_deep })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if is_active { pal.accent } else { pal.border_dim },
                            ))
                            .corner_radius(CornerRadius::same(1))
                            .min_size(Vec2::new(btn_w, 19.0_f32));

                            if ui.add(btn).clicked() {
                                config.layers.apply_preset(preset);
                                active_preset = Some(preset);
                                action.preset_applied = Some(preset);
                            }
                            if i % 3 == 2 {
                                ui.end_row();
                            }
                        }
                    });

                draw_hsep(ui, pal);

                // 8 Collapsible Layer & Settings Groups
                ScrollArea::vertical()
                    .id_salt("terra_left_layers_scroll")
                    .max_height((max_body_h - 70.0_f32).max(100.0_f32))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0_f32;

                        // ---- 1. SPACE ----
                        let space_hdr = format!(
                            "SPACE  [{} SAT · {} DSN · {} LCH]",
                            telemetry.satellites.len(),
                            telemetry.dsn_links.len(),
                            telemetry.launches.len()
                        );
                        CollapsingHeader::new(
                            RichText::new(space_hdr)
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_space")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            layer_feed_row_meta(
                                ui,
                                "Satellites",
                                &mut config.layers.satellites,
                                &format_commas_u64(telemetry.satellites.len() as u64),
                                &telemetry.sat_meta,
                                now,
                                pal,
                            );

                            // Quick ISS / Tiangong / Hubble select
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0_f32;
                                let quick_sats = [
                                    ("ISS", ISS_NORAD_ID),
                                    ("TIANGONG", TIANGONG_NORAD_ID),
                                    ("HUBBLE", HUBBLE_NORAD_ID),
                                ];
                                for (label, norad_id) in quick_sats {
                                    let exists = telemetry.find_satellite(norad_id).is_some();
                                    let is_sel = telemetry.selected
                                        == Some(SelectedTarget::Satellite(norad_id));
                                    let btn = Button::new(
                                        RichText::new(label)
                                            .font(FontId::monospace(9.0_f32))
                                            .color(if is_sel {
                                                pal.iss_col
                                            } else if exists {
                                                pal.text
                                            } else {
                                                pal.text_dim
                                            })
                                            .strong(),
                                    )
                                    .fill(if is_sel { pal.bg_active } else { pal.bg_deep })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if is_sel { pal.iss_col } else { pal.border_dim },
                                    ))
                                    .corner_radius(CornerRadius::same(1))
                                    .min_size(Vec2::new(78.0_f32, 18.0_f32));

                                    if ui.add_enabled(exists, btn).clicked() {
                                        let sel = SelectedTarget::Satellite(norad_id);
                                        telemetry.selected = Some(sel.clone());
                                        action.fly_to = Some(sel);
                                        if norad_id == ISS_NORAD_ID {
                                            action.focus_iss = true;
                                        } else {
                                            telemetry.track_iss = false;
                                        }
                                    }
                                }
                            });

                            layer_simple_row(ui, "Orbits", &mut config.layers.orbits, None, pal);
                            layer_feed_row_meta(
                                ui,
                                "OVATION Aurora",
                                &mut config.layers.aurora,
                                &format!("{}% Kp{:.1}", telemetry.aurora.max_prob, telemetry.aurora.kp_index),
                                &telemetry.aurora_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "NASA DSN Beams",
                                &mut config.layers.dsn_beams,
                                &format!("{} DISH", telemetry.dsn_links.len()),
                                &telemetry.dsn_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "Orbital Launches",
                                &mut config.layers.launches,
                                &format_commas_u64(telemetry.launches.len() as u64),
                                &telemetry.launch_meta,
                                now,
                                pal,
                            );

                            // Compact Live Space Weather Strip (Solar Wind / IMF Bz / GOES X-Ray / R-S-G)
                            let sw = &telemetry.space_weather;
                            if sw.solar_wind_kms.is_some() || !sw.xray_class.is_empty() {
                                Frame::new()
                                    .fill(pal.bg_deep)
                                    .stroke(Stroke::new(1.0_f32, pal.border_dim))
                                    .corner_radius(CornerRadius::same(1))
                                    .inner_margin(Margin::symmetric(5, 3))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        let spd = sw
                                            .solar_wind_kms
                                            .map(|v| format!("{:.0}km/s", v))
                                            .unwrap_or_else(|| "--".to_string());
                                        let bz = sw
                                            .imf_bz_nt
                                            .map(|v| format!("Bz {:+.0}nT", v))
                                            .unwrap_or_else(|| "Bz --".to_string());
                                        let xr = if sw.xray_class.is_empty() {
                                            "--".to_string()
                                        } else {
                                            sw.xray_class.clone()
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "SW {spd} · {bz} · X {xr} · R{}S{}G{}",
                                                sw.r_scale, sw.s_scale, sw.g_scale
                                            ))
                                            .font(FontId::monospace(8.5_f32))
                                            .color(pal.info),
                                        );
                                    });
                            }
                        });

                        // ---- 2. AVIATION & SEA ----
                        let air_sea_hdr = format!(
                            "AVIATION & SEA  [{} AIR · {} AIS]",
                            telemetry.aircraft.len(),
                            telemetry.ships.len()
                        );
                        CollapsingHeader::new(
                            RichText::new(air_sea_hdr)
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_aviation_sea")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            layer_feed_row_meta(
                                ui,
                                "ADS-B Aircraft",
                                &mut config.layers.aircraft,
                                &format_commas_u64(telemetry.aircraft.len() as u64),
                                &telemetry.air_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "AIS Ships",
                                &mut config.layers.ships,
                                &format_commas_u64(telemetry.ships.len() as u64),
                                &telemetry.ship_meta,
                                now,
                                pal,
                            );
                            layer_simple_row(
                                ui,
                                "Shipping Lanes",
                                &mut config.layers.shipping_lanes,
                                Some("TRUNK"),
                                pal,
                            );
                        });

                        // ---- 3. OCEAN SCIENCE ----
                        let dart_cnt = telemetry.dart_count();
                        let ndbc_cnt = telemetry.buoys.len().saturating_sub(dart_cnt);
                        let ocean_hdr = format!(
                            "OCEAN SCIENCE  [{} BUOY · {} ARGO]",
                            telemetry.buoys.len(),
                            telemetry.argo_floats.len()
                        );
                        CollapsingHeader::new(
                            RichText::new(ocean_hdr)
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_ocean")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            layer_feed_row_meta(
                                ui,
                                "NDBC Buoys",
                                &mut config.layers.ocean_buoys,
                                &format_commas_u64(ndbc_cnt as u64),
                                &telemetry.buoy_meta,
                                now,
                                pal,
                            );
                            layer_feed_row(
                                ui,
                                "DART Tsunami",
                                &mut config.layers.dart_tsunami,
                                &format_commas_u64(dart_cnt as u64),
                                "NOAA-DART",
                                pal.warn,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "Argo Floats",
                                &mut config.layers.argo_floats,
                                &format_commas_u64(telemetry.argo_floats.len() as u64),
                                &telemetry.argo_meta,
                                now,
                                pal,
                            );
                            layer_feed_row(
                                ui,
                                "IOOS Gliders",
                                &mut config.layers.ocean_gliders,
                                &format_commas_u64(telemetry.gliders.len() as u64),
                                "IOOS",
                                pal.ocean_col,
                                pal,
                            );
                        });

                        // ---- 4. WEATHER & SEISMIC ----
                        let wx_hdr = format!(
                            "WEATHER & SEISMIC  [{} EQ · {} NWS]",
                            telemetry.earthquakes.len(),
                            telemetry.weather_warnings.len()
                        );
                        CollapsingHeader::new(
                            RichText::new(wx_hdr)
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_weather_seismic")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            layer_feed_row_meta(
                                ui,
                                "USGS Quakes",
                                &mut config.layers.earthquakes,
                                &format_commas_u64(telemetry.earthquakes.len() as u64),
                                &telemetry.quake_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "Lightning",
                                &mut config.layers.lightning,
                                &format_commas_u64(telemetry.lightning.len() as u64),
                                &telemetry.lightning_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "NWS Severe",
                                &mut config.layers.severe_weather,
                                &format_commas_u64(telemetry.weather_warnings.len() as u64),
                                &telemetry.weather_meta,
                                now,
                                pal,
                            );
                        });

                        // ---- 5. DISASTERS & OSINT ----
                        let firms_cnt = telemetry
                            .global_events
                            .iter()
                            .filter(|e| e.category == DisasterKind::ThermalHotspot)
                            .count();
                        let conflict_cnt = telemetry
                            .global_events
                            .iter()
                            .filter(|e| {
                                matches!(
                                    e.category,
                                    DisasterKind::Conflict | DisasterKind::Explosion
                                )
                            })
                            .count();
                        let disaster_cnt = telemetry
                            .global_events
                            .len()
                            .saturating_sub(firms_cnt + conflict_cnt);

                        let dis_hdr = format!(
                            "DISASTERS & OSINT  [{} EVT]",
                            telemetry.global_events.len()
                        );
                        CollapsingHeader::new(
                            RichText::new(dis_hdr)
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_disasters")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            layer_feed_row_meta(
                                ui,
                                "Hazards & Tsunami",
                                &mut config.layers.disasters,
                                &format_commas_u64(disaster_cnt as u64),
                                &telemetry.events_meta,
                                now,
                                pal,
                            );
                            let firms_badge = if firms_cnt > 0 {
                                "FIRMS"
                            } else if config.nasa_firms_key.is_some() {
                                "SYNC"
                            } else {
                                "OPT-KEY"
                            };
                            layer_feed_row(
                                ui,
                                "FIRMS Thermal",
                                &mut config.layers.thermal_firms,
                                &format_commas_u64(firms_cnt as u64),
                                firms_badge,
                                if firms_cnt > 0 { pal.warn } else { pal.text_dim },
                                pal,
                            );
                            let acled_badge = if conflict_cnt > 0 {
                                "ACLED"
                            } else if config.acled_api_key.is_some() {
                                "SYNC"
                            } else {
                                "OPT-KEY"
                            };
                            layer_feed_row(
                                ui,
                                "ACLED Conflicts",
                                &mut config.layers.conflicts,
                                &format_commas_u64(conflict_cnt as u64),
                                acled_badge,
                                if conflict_cnt > 0 { pal.err } else { pal.text_dim },
                                pal,
                            );
                        });

                        // ---- 6. INTERNET & EW ----
                        let net_hdr = format!(
                            "INTERNET & EW  [{} IODA · {} EW]",
                            telemetry.internet_outages.len(),
                            telemetry.gps_jam_zones.len()
                        );
                        CollapsingHeader::new(
                            RichText::new(net_hdr)
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_internet_ew")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            layer_feed_row(
                                ui,
                                "Subsea Cables",
                                &mut config.layers.submarine_cables,
                                &format_commas_u64(geo.cables.len() as u64),
                                "TELEGEO",
                                pal.net_col,
                                pal,
                            );
                            layer_feed_row(
                                ui,
                                "Landings & IXPs",
                                &mut config.layers.landing_points,
                                &format_commas_u64(geo.landing_stations.len() as u64),
                                "IXP+CLS",
                                pal.net_col,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "IODA Outages",
                                &mut config.layers.internet_outages,
                                &format_commas_u64(telemetry.internet_outages.len() as u64),
                                &telemetry.outage_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "GPSJam EW Zones",
                                &mut config.layers.gps_jamming,
                                &format_commas_u64(telemetry.gps_jam_zones.len() as u64),
                                &telemetry.gpsjam_meta,
                                now,
                                pal,
                            );
                        });

                        // ---- 7. GEOGRAPHY & STYLE ----
                        CollapsingHeader::new(
                            RichText::new("GEOGRAPHY & STYLE")
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_geo_style")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0_f32;

                            // Geography toggles
                            Grid::new("terra_geo_grid")
                                .num_columns(2)
                                .spacing(Vec2::new(4.0_f32, 3.0_f32))
                                .show(ui, |ui| {
                                    let w = 118.0_f32;
                                    layer_chip(ui, "Continents", &mut config.layers.continents, w, pal);
                                    layer_chip(ui, "Coastlines", &mut config.layers.coastlines, w, pal);
                                    ui.end_row();
                                    layer_chip(ui, "Borders", &mut config.layers.borders, w, pal);
                                    layer_chip(ui, "Graticule", &mut config.layers.graticule, w, pal);
                                    ui.end_row();
                                    layer_chip(ui, "Day/Night", &mut config.layers.day_night, w, pal);
                                    layer_chip(ui, "CRT Post-FX", &mut config.layers.crt_fx, w, pal);
                                    ui.end_row();
                                });

                            // 2x3 Theme Switcher [1-6]
                            ui.label(
                                RichText::new("VISUAL STYLE [1-6]")
                                    .font(FontId::monospace(9.0_f32))
                                    .color(pal.text_dim),
                            );
                            let style_short: [(StyleTheme, &str); 6] = [
                                (StyleTheme::MctlGreen, "1 PHOSPHOR"),
                                (StyleTheme::MctlAmber, "2 AMBER"),
                                (StyleTheme::Matrix, "3 MATRIX"),
                                (StyleTheme::CrispModern, "4 MODERN"),
                                (StyleTheme::UltraOrbital, "5 ORBITAL"),
                                (StyleTheme::NostromoBlueprint, "6 NOSTROMO"),
                            ];
                            Grid::new("terra_style_grid_p2")
                                .num_columns(2)
                                .spacing(Vec2::new(4.0_f32, 3.0_f32))
                                .show(ui, |ui| {
                                    let btn_w = 118.0_f32;
                                    for (i, &(theme, label)) in style_short.iter().enumerate() {
                                        let active = config.theme == theme;
                                        let [tr, tg, tb] = theme.accent_rgb();
                                        let swatch = Color32::from_rgb(tr, tg, tb);
                                        let btn = Button::new(
                                            RichText::new(label)
                                                .font(FontId::monospace(9.5_f32))
                                                .color(if active {
                                                    pal.accent_bright
                                                } else {
                                                    pal.text
                                                }),
                                        )
                                        .fill(if active { pal.bg_active } else { pal.bg_deep })
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            if active { swatch } else { pal.border_dim },
                                        ))
                                        .corner_radius(CornerRadius::same(1))
                                        .min_size(Vec2::new(btn_w, 20.0_f32));

                                        let resp = ui.add(btn);
                                        let bar = Rect::from_min_max(
                                            Pos2::new(resp.rect.left() + 1.0_f32, resp.rect.top() + 2.0_f32),
                                            Pos2::new(resp.rect.left() + 3.5_f32, resp.rect.bottom() - 2.0_f32),
                                        );
                                        ui.painter().rect_filled(bar, CornerRadius::ZERO, swatch);

                                        if resp.clicked() && !active {
                                            config.theme = theme;
                                            action.theme_changed = Some(theme);
                                        }
                                        if i % 2 == 1 {
                                            ui.end_row();
                                        }
                                    }
                                });

                            // Post-FX, Rotation & Pulse Sliders
                            Frame::new()
                                .fill(pal.bg_deep)
                                .stroke(Stroke::new(1.0_f32, pal.border_dim))
                                .corner_radius(CornerRadius::same(1))
                                .inner_margin(Margin::symmetric(6, 5))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.spacing_mut().item_spacing.y = 4.0_f32;
                                    if config.layers.crt_fx {
                                        draw_compact_slider(
                                            ui,
                                            "CRT  ",
                                            &mut config.crt_intensity,
                                            0.0_f32..=1.0_f32,
                                            pal,
                                        );
                                    }
                                    draw_compact_slider(
                                        ui,
                                        "BLOOM",
                                        &mut config.bloom_strength,
                                        0.0_f32..=1.2_f32,
                                        pal,
                                    );
                                    draw_compact_slider(
                                        ui,
                                        "PULSE",
                                        &mut config.cable_pulse_speed,
                                        0.0_f32..=2.5_f32,
                                        pal,
                                    );
                                    draw_compact_slider(
                                        ui,
                                        "SPIN ",
                                        &mut config.auto_rotate_speed,
                                        0.0_f32..=0.20_f32,
                                        pal,
                                    );
                                });

                            // Camera quick actions
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0_f32;
                                if compact_toggle_btn(ui, "AUTO-ROT", config.auto_rotate, 118.0_f32, pal) {
                                    config.auto_rotate = !config.auto_rotate;
                                }
                                if compact_toggle_btn(ui, "RESET VIEW", false, 118.0_f32, pal) {
                                    telemetry.track_iss = false;
                                    action.reset_view = true;
                                }
                            });
                        });

                        // ---- 8. API KEYS & RELAY (In-App Live Configuration) ----
                        let configured_keys = [
                            config.openwaters_api_key.is_some(),
                            config.aisstream_api_key.is_some(),
                            config.nasa_firms_key.is_some(),
                            config.acled_api_key.is_some() && config.acled_email.is_some(),
                            config.argovis_api_key.is_some(),
                        ]
                        .iter()
                        .filter(|&&b| b)
                        .count();
                        CollapsingHeader::new(
                            RichText::new(format!("API KEYS & RELAY  [{configured_keys}/5]"))
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_api_keys")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0_f32;
                            ui.label(
                                RichText::new("Optional free keys unlock extra global feeds:")
                                    .font(FontId::monospace(8.5_f32))
                                    .color(pal.text_dim),
                            );
                            draw_opt_key_input(ui, "OpenWaters AIS", &mut config.openwaters_api_key, true, pal);
                            draw_opt_key_input(ui, "AISStream.io", &mut config.aisstream_api_key, true, pal);
                            draw_opt_key_input(ui, "NASA FIRMS Key", &mut config.nasa_firms_key, true, pal);
                            draw_opt_key_input(ui, "ACLED API Key", &mut config.acled_api_key, true, pal);
                            draw_opt_key_input(ui, "ACLED Email", &mut config.acled_email, false, pal);
                            draw_opt_key_input(ui, "Argovis Key", &mut config.argovis_api_key, true, pal);
                            draw_opt_key_input(ui, "Local Relay URL", &mut config.relay_url, false, pal);

                            if compact_toggle_btn(ui, "APPLY & RECONNECT FEEDS", true, 244.0_f32, pal) {
                                action.reconnect_feeds = true;
                            }
                        });
                    });
            });
        });

    ctx.data_mut(|d| {
        d.insert_temp(collapse_id, collapsed);
        d.insert_temp(preset_id, active_preset);
    });

    let painter = ctx.layer_painter(area_resp.response.layer_id);
    draw_corner_brackets(
        &painter,
        area_resp.response.rect,
        6.0_f32,
        Stroke::new(1.5_f32, pal.accent),
    );
}

fn layer_feed_row_meta(
    ui: &mut Ui,
    label: &str,
    enabled: &mut bool,
    count_str: &str,
    meta: &FeedMeta,
    now: DateTime<Utc>,
    pal: &HudPalette,
) {
    let badge_col = pal.status_color(meta.status);
    let age_str = meta.last_updated.map_or_else(
        || "never".to_string(),
        |t| {
            let secs = (now - t).num_seconds().max(0);
            if secs < 60 {
                format!("{secs}s ago")
            } else {
                format!("{}m ago", secs / 60)
            }
        },
    );
    let hover = match &meta.last_error {
        Some(err) => format!("Source: {}\nUpdated: {}\nNote: {}", meta.source, age_str, err),
        None => format!("Source: {}\nUpdated: {}", meta.source, age_str),
    };
    let resp = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0_f32;
        let prefix = if *enabled { "■" } else { "□" };
        let btn = Button::new(
            RichText::new(format!("{prefix} {label}"))
                .font(FontId::monospace(9.5_f32))
                .color(if *enabled { pal.text } else { pal.text_dim }),
        )
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE);
        if ui.add(btn).clicked() {
            *enabled = !*enabled;
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0_f32;
            draw_provenance_badge(ui, meta.status.tag(), badge_col);
            ui.label(
                RichText::new(count_str)
                    .font(FontId::monospace(9.0_f32))
                    .color(if *enabled { pal.accent_bright } else { pal.text_dim }),
            );
        });
    });
    resp.response.on_hover_text(hover);
}

fn draw_opt_key_input(
    ui: &mut Ui,
    label: &str,
    slot: &mut Option<String>,
    is_secret: bool,
    pal: &HudPalette,
) {
    let mut buf = slot.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .font(FontId::monospace(8.5_f32))
                .color(pal.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let te = TextEdit::singleline(&mut buf)
                .password(is_secret)
                .desired_width(136.0_f32)
                .font(FontId::monospace(9.0_f32));
            if ui.add(te).changed() {
                let trimmed = buf.trim().to_string();
                *slot = if trimmed.is_empty() { None } else { Some(trimmed) };
            }
        });
    });
}

fn layer_feed_row(
    ui: &mut Ui,
    label: &str,
    enabled: &mut bool,
    count_str: &str,
    badge: &str,
    badge_col: Color32,
    pal: &HudPalette,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0_f32;
        let prefix = if *enabled { "■" } else { "□" };
        let btn = Button::new(
            RichText::new(format!("{prefix} {label}"))
                .font(FontId::monospace(9.5_f32))
                .color(if *enabled { pal.text } else { pal.text_dim }),
        )
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE);
        if ui.add(btn).clicked() {
            *enabled = !*enabled;
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0_f32;
            draw_provenance_badge(ui, badge, badge_col);
            ui.label(
                RichText::new(count_str)
                    .font(FontId::monospace(9.0_f32))
                    .color(if *enabled { pal.accent_bright } else { pal.text_dim }),
            );
        });
    });
}

fn layer_simple_row(
    ui: &mut Ui,
    label: &str,
    enabled: &mut bool,
    tag: Option<&str>,
    pal: &HudPalette,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0_f32;
        let prefix = if *enabled { "■" } else { "□" };
        let btn = Button::new(
            RichText::new(format!("{prefix} {label}"))
                .font(FontId::monospace(9.5_f32))
                .color(if *enabled { pal.text } else { pal.text_dim }),
        )
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE);
        if ui.add(btn).clicked() {
            *enabled = !*enabled;
        }
        if let Some(t) = tag {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(t)
                        .font(FontId::monospace(8.5_f32))
                        .color(pal.text_dim),
                );
            });
        }
    });
}

fn draw_provenance_badge(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 150),
        ))
        .corner_radius(CornerRadius::same(1))
        .inner_margin(Margin::symmetric(4, 1))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .font(FontId::monospace(8.0_f32))
                    .color(color)
                    .strong(),
            );
        });
}

fn layer_chip(ui: &mut Ui, label: &str, enabled: &mut bool, width: f32, pal: &HudPalette) {
    let prefix = if *enabled { "■ " } else { "□ " };
    let text_col = if *enabled {
        pal.accent_bright
    } else {
        pal.text_dim
    };
    let btn = Button::new(
        RichText::new(format!("{prefix}{label}"))
            .font(FontId::monospace(9.0_f32))
            .color(text_col),
    )
    .fill(if *enabled { pal.bg_active } else { pal.bg_deep })
    .stroke(Stroke::new(
        1.0_f32,
        if *enabled { pal.border } else { pal.border_dim },
    ))
    .corner_radius(CornerRadius::same(1))
    .min_size(Vec2::new(width, 18.0_f32));

    if ui.add(btn).clicked() {
        *enabled = !*enabled;
    }
}

fn draw_compact_slider(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    pal: &HudPalette,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0_f32;
        ui.label(
            RichText::new(label)
                .font(FontId::monospace(8.5_f32))
                .color(pal.text_dim),
        );
        ui.spacing_mut().slider_width = 112.0_f32;
        ui.add(Slider::new(value, range).show_value(false));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{:>3.0}%", *value * 100.0_f32))
                    .font(FontId::monospace(8.5_f32))
                    .color(pal.accent_bright),
            );
        });
    });
}

// ============================================================================
// 5. RIGHT 280pt CONTEXTUAL TARGET INSPECTOR (Auto-Hidden When None)
// ============================================================================

fn draw_right_target_inspector(
    ctx: &Context,
    telemetry: &mut TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    now: DateTime<Utc>,
    hud_h: f32,
    action: &mut HudAction,
) {
    let Some(sel) = telemetry.selected.clone() else {
        return;
    };

    let max_body_h = (hud_h - 116.0_f32).max(120.0_f32);
    let mut should_close = false;

    let area_resp = Area::new(Id::new("terra_right_inspector"))
        .anchor(Align2::RIGHT_TOP, Vec2::new(-8.0_f32, 35.0_f32))
        .order(Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            let panel_frame = Frame::new()
                .fill(pal.bg)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(1))
                .inner_margin(Margin::symmetric(8, 6));

            panel_frame.show(ui, |ui| {
                // 284pt inner + 16pt horizontal margin = clean 300pt outer panel width
                ui.set_width(284.0_f32);
                ui.spacing_mut().item_spacing.y = 5.0_f32;

                // Header with [FLY TO] and [×] Close
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(target_kind_header(&sel))
                            .font(FontId::monospace(10.0_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0_f32;

                        let close_btn = Button::new(
                            RichText::new("[×]")
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.text_dim),
                        )
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim))
                        .corner_radius(CornerRadius::same(1))
                        .min_size(Vec2::new(22.0_f32, 17.0_f32));
                        if ui.add(close_btn).on_hover_text("Close inspector").clicked() {
                            should_close = true;
                        }

                        let fly_btn = Button::new(
                            RichText::new("[FLY TO]")
                                .font(FontId::monospace(9.0_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.accent))
                        .corner_radius(CornerRadius::same(1))
                        .min_size(Vec2::new(0.0_f32, 17.0_f32));
                        if ui
                            .add(fly_btn)
                            .on_hover_text("Fly camera to selected target")
                            .clicked()
                        {
                            action.fly_to = Some(sel.clone());
                        }
                    });
                });

                draw_hsep(ui, pal);

                ScrollArea::vertical()
                    .id_salt("terra_right_inspector_scroll")
                    .max_height(max_body_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 5.0_f32;
                        draw_target_details(ui, &sel, telemetry, geo, pal, now, action);
                    });
            });
        });

    if should_close {
        telemetry.selected = None;
        telemetry.track_iss = false;
    }

    let painter = ctx.layer_painter(area_resp.response.layer_id);
    draw_corner_brackets(
        &painter,
        area_resp.response.rect,
        6.0_f32,
        Stroke::new(1.5_f32, pal.accent),
    );
}

fn target_kind_header(sel: &SelectedTarget) -> &'static str {
    match sel {
        SelectedTarget::Satellite(_) => "TGT // ORBITAL SPACECRAFT",
        SelectedTarget::Aircraft(_) => "TGT // ADS-B AIRCRAFT",
        SelectedTarget::Ship(_) => "TGT // MARITIME AIS VESSEL",
        SelectedTarget::Station(_) => "TGT // NETWORK NODE",
        SelectedTarget::Buoy(_) => "TGT // OCEAN BUOY",
        SelectedTarget::ArgoFloat(_) => "TGT // ARGO ROBOTIC FLOAT",
        SelectedTarget::Glider(_) => "TGT // UNDERWATER GLIDER",
        SelectedTarget::Earthquake(_) => "TGT // SEISMIC EVENT",
        SelectedTarget::GlobalEvent(_) => "TGT // GLOBAL HAZARD",
        SelectedTarget::WeatherWarning(_) => "TGT // SEVERE WEATHER",
        SelectedTarget::InternetOutage(_) => "TGT // INTERNET OUTAGE",
        SelectedTarget::DsnDish(_) => "TGT // NASA DSN LINK",
        SelectedTarget::OrbitalLaunch(_) => "TGT // ORBITAL LAUNCH",
    }
}

fn draw_target_details(
    ui: &mut Ui,
    sel: &SelectedTarget,
    telemetry: &mut TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    now: DateTime<Utc>,
    action: &mut HudAction,
) {
    match sel {
        SelectedTarget::Satellite(norad_id) => {
            let found = {
                if let Some(sat) = telemetry.find_satellite(*norad_id) {
                    draw_inspector_title(ui, &sat.name, sat.category.label(), pal.iss_col, pal);
                    draw_kv_box(ui, pal, |ui| {
                        kv_row(ui, "NORAD ID", &sat.norad_id.to_string(), pal.accent_bright, pal);
                        if !sat.intl_designator.is_empty() {
                            kv_row(ui, "COSPAR", &sat.intl_designator, pal.text, pal);
                        }
                        kv_row(ui, "CATEGORY", sat.category.label(), pal.info, pal);
                        kv_row(ui, "LATITUDE", &format_lat_deg(sat.lat_deg), pal.text, pal);
                        kv_row(ui, "LONGITUDE", &format_lon_deg(sat.lon_deg), pal.text, pal);
                        kv_row(ui, "ALTITUDE", &format!("{:.1} km", sat.alt_km), pal.accent_bright, pal);
                        kv_row(ui, "VELOCITY", &format!("{:.2} km/s", sat.speed_kms), pal.text, pal);
                        kv_row(ui, "INCLINATION", &format!("{:.2}°", sat.inclination_deg), pal.text, pal);
                        kv_row(ui, "PERIOD", &format!("{:.1} min", sat.period_min), pal.text, pal);
                    });
                    true
                } else {
                    false
                }
            };
            if !found {
                draw_missing_target(ui, pal);
                return;
            }

            let lock_label = if telemetry.track_iss {
                "[LOCK ISS TRACK: ACTIVE]"
            } else {
                "[LOCK ISS TRACK]"
            };
            if compact_toggle_btn(ui, lock_label, telemetry.track_iss, 260.0_f32, pal) {
                telemetry.track_iss = !telemetry.track_iss;
                if telemetry.track_iss {
                    let iss_sel = SelectedTarget::Satellite(ISS_NORAD_ID);
                    telemetry.selected = Some(iss_sel.clone());
                    action.focus_iss = true;
                    action.fly_to = Some(iss_sel);
                }
            }
        }
        SelectedTarget::Aircraft(icao) => {
            let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == icao) else {
                draw_missing_target(ui, pal);
                return;
            };
            let (lat, lon, alt_m) = ac.current_position(now);
            let callsign = if ac.callsign.is_empty() {
                ac.icao24.as_str()
            } else {
                ac.callsign.as_str()
            };
            draw_inspector_title(
                ui,
                callsign,
                if ac.on_ground { "GROUND" } else { "AIRBORNE" },
                pal.air_col,
                pal,
            );
            let alt_ft = (alt_m * 3.280_84_f64).round() as i64;
            let spd_kt = ac.velocity_mps / 0.514_444_f64;
            let vs_fpm = (ac.vertical_rate_mps * 196.850_39_f64).round() as i64;
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "CALLSIGN", callsign, pal.accent_bright, pal);
                kv_row(ui, "ICAO24", &ac.icao24, pal.text, pal);
                kv_row(
                    ui,
                    "TYPE/CNTRY",
                    if ac.origin_country.is_empty() { "N/A" } else { &ac.origin_country },
                    pal.text,
                    pal,
                );
                kv_row(ui, "LATITUDE", &format_lat_deg(lat), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(lon), pal.text, pal);
                kv_row(
                    ui,
                    "ALTITUDE",
                    &format!("{} ft ({:.0} m)", format_commas_i64(alt_ft), alt_m),
                    pal.accent_bright,
                    pal,
                );
                kv_row(ui, "GND SPEED", &format!("{:.0} kt", spd_kt), pal.text, pal);
                kv_row(ui, "HEADING", &format!("{:05.1}°", ac.heading_deg), pal.text, pal);
                kv_row(
                    ui,
                    "VERT SPEED",
                    &format!("{:+} fpm ({:+.1} m/s)", vs_fpm, ac.vertical_rate_mps),
                    if vs_fpm > 150 {
                        pal.ok
                    } else if vs_fpm < -150 {
                        pal.warn
                    } else {
                        pal.text
                    },
                    pal,
                );
                kv_row(
                    ui,
                    "SQUAWK",
                    if ac.squawk.is_empty() { "----" } else { &ac.squawk },
                    if ac.squawk == "7700" || ac.squawk == "7600" || ac.squawk == "7500" {
                        pal.err
                    } else {
                        pal.text
                    },
                    pal,
                );
                kv_row(ui, "SOURCE", ac.source, pal.info, pal);
            });
        }
        SelectedTarget::Ship(mmsi) => {
            let Some(ship) = telemetry.ships.get(mmsi).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let (lat, lon) = ship.current_position(now);
            draw_inspector_title(ui, &ship.name, "AIS VESSEL", pal.ship_col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "NAME", &truncate_label(&ship.name, 22), pal.accent_bright, pal);
                kv_row(ui, "MMSI", &ship.mmsi.to_string(), pal.text, pal);
                kv_row(ui, "LATITUDE", &format_lat_deg(lat), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(lon), pal.text, pal);
                kv_row(ui, "SOG", &format!("{:.1} kt", ship.sog_knots), pal.accent_bright, pal);
                kv_row(ui, "COG", &format!("{:05.1}°", ship.cog_deg), pal.text, pal);
                kv_row(ui, "SOURCE", ship.source, pal.info, pal);
            });
        }
        SelectedTarget::Station(idx) => {
            let Some(st) = geo.landing_stations.get(*idx) else {
                draw_missing_target(ui, pal);
                return;
            };
            let kind = if st.is_ixp {
                "TIER-1 IXP"
            } else {
                "SUBSEA LANDING STATION"
            };
            draw_inspector_title(ui, &st.name, kind, pal.net_col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "NAME", &truncate_label(&st.name, 22), pal.accent_bright, pal);
                kv_row(ui, "CLASS", kind, pal.net_col, pal);
                kv_row(ui, "LATITUDE", &format_lat_deg(st.lat), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(st.lon), pal.text, pal);
                kv_row(ui, "CATALOG", "TELEGEOGRAPHY v3", pal.text_dim, pal);
            });
        }
        SelectedTarget::Buoy(id) => {
            let Some(b) = telemetry.buoys.iter().find(|b| &b.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let btype = if b.is_dart { "DART TSUNAMI" } else { "NDBC BUOY" };
            let col = if b.is_dart { pal.warn } else { pal.ocean_col };
            draw_inspector_title(ui, &b.name, btype, col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "STATION ID", &b.id, pal.accent_bright, pal);
                kv_row(ui, "TYPE", btype, col, pal);
                kv_row(ui, "LATITUDE", &format_lat_deg(b.lat_deg), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(b.lon_deg), pal.text, pal);
                kv_row(
                    ui,
                    "WAVE HT",
                    &opt_fmt(b.wave_height_m, |v| format!("{:.1} m", v)),
                    pal.text,
                    pal,
                );
                kv_row(
                    ui,
                    "WAVE PER",
                    &opt_fmt(b.wave_period_s, |v| format!("{:.1} s", v)),
                    pal.text,
                    pal,
                );
                let wind_str = match (b.wind_speed_mps, b.wind_dir_deg) {
                    (Some(spd), Some(dir)) => format!("{:.1} m/s @ {:03.0}°", spd, dir),
                    (Some(spd), None) => format!("{:.1} m/s", spd),
                    (None, Some(dir)) => format!("-- @ {:03.0}°", dir),
                    (None, None) => "N/A".to_string(),
                };
                kv_row(ui, "WIND", &wind_str, pal.text, pal);
                kv_row(
                    ui,
                    "WATER TMP",
                    &opt_fmt(b.water_temp_c, |v| format!("{:.1} °C", v)),
                    pal.info,
                    pal,
                );
                kv_row(
                    ui,
                    "AIR TMP",
                    &opt_fmt(b.air_temp_c, |v| format!("{:.1} °C", v)),
                    pal.text,
                    pal,
                );
                kv_row(
                    ui,
                    "PRESSURE",
                    &opt_fmt(b.pressure_hpa, |v| format!("{:.1} hPa", v)),
                    pal.text,
                    pal,
                );
                kv_row(
                    ui,
                    "OBS UTC",
                    &opt_utc(b.obs_utc),
                    pal.text_dim,
                    pal,
                );
            });
        }
        SelectedTarget::ArgoFloat(id) => {
            let Some(f) = telemetry
                .argo_floats
                .iter()
                .find(|f| &f.id == id || &f.wmo_id == id)
                .cloned()
            else {
                draw_missing_target(ui, pal);
                return;
            };
            draw_inspector_title(ui, &format!("WMO {}", f.wmo_id), "ARGO FLOAT", pal.ocean_col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "WMO ID", &f.wmo_id, pal.accent_bright, pal);
                kv_row(
                    ui,
                    "CYCLE #",
                    &f.cycle_number
                        .map(|c| format!("#{}", c))
                        .unwrap_or_else(|| "N/A".to_string()),
                    pal.text,
                    pal,
                );
                kv_row(ui, "LATITUDE", &format_lat_deg(f.lat_deg), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(f.lon_deg), pal.text, pal);
                kv_row(ui, "LAST FIX", &opt_utc(f.timestamp_utc), pal.text_dim, pal);
                kv_row(
                    ui,
                    "SURF TEMP",
                    &opt_fmt(f.surface_temp_c, |v| format!("{:.2} °C", v)),
                    pal.info,
                    pal,
                );
                kv_row(
                    ui,
                    "DEEP TEMP",
                    &opt_fmt(f.deep_temp_c, |v| format!("{:.2} °C", v)),
                    pal.text,
                    pal,
                );
                kv_row(
                    ui,
                    "PRESSURE",
                    &opt_fmt(f.max_pressure_dbar, |v| format!("{:.0} dbar", v)),
                    pal.text,
                    pal,
                );
                if let Some(sal) = f.surface_salinity {
                    kv_row(ui, "SALINITY", &format!("{:.2} PSU", sal), pal.text, pal);
                }
            });
        }
        SelectedTarget::Glider(id) => {
            let Some(g) = telemetry.gliders.iter().find(|g| &g.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            draw_inspector_title(ui, &g.id, "IOOS GLIDER", pal.ocean_col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "GLIDER ID", &g.id, pal.accent_bright, pal);
                kv_row(ui, "LATITUDE", &format_lat_deg(g.lat_deg), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(g.lon_deg), pal.text, pal);
                kv_row(ui, "UPDATED", &opt_utc(g.updated_utc), pal.text_dim, pal);
            });
            if !g.title.is_empty() {
                draw_summary_box(ui, "MISSION TITLE", &g.title, pal);
            }
        }
        SelectedTarget::Earthquake(id) => {
            let Some(q) = telemetry.earthquakes.iter().find(|q| &q.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let col = if q.magnitude >= 6.0_f32 {
                pal.err
            } else if q.magnitude >= 4.5_f32 {
                pal.warn
            } else {
                pal.quake_col
            };
            draw_inspector_title(
                ui,
                &format!("M{:.1} EARTHQUAKE", q.magnitude),
                if q.tsunami { "TSUNAMI FLAG" } else { "USGS SEISMIC" },
                col,
                pal,
            );
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "MAGNITUDE", &format!("M{:.1}", q.magnitude), col, pal);
                kv_row(ui, "DEPTH", &format!("{:.1} km", q.depth_km), pal.text, pal);
                kv_row(ui, "LATITUDE", &format_lat_deg(q.lat_deg), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(q.lon_deg), pal.text, pal);
                kv_row(
                    ui,
                    "ORIGIN UTC",
                    &q.time_utc.format("%Y-%m-%d %H:%M UTC").to_string(),
                    pal.text_dim,
                    pal,
                );
                kv_row(
                    ui,
                    "TSUNAMI",
                    if q.tsunami { "ALERT ACTIVE" } else { "NONE" },
                    if q.tsunami { pal.err } else { pal.ok },
                    pal,
                );
                if !q.alert_level.is_empty() {
                    kv_row(
                        ui,
                        "PAGER",
                        &q.alert_level.to_ascii_uppercase(),
                        pal.warn,
                        pal,
                    );
                }
            });
            draw_summary_box(ui, "LOCATION", &q.place, pal);
            draw_http_hyperlink(ui, "OPEN USGS REPORT ↗", &q.url, pal);
        }
        SelectedTarget::GlobalEvent(id) => {
            let Some(ev) = telemetry.global_events.iter().find(|e| &e.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let badge = if ev.verified { "VERIFIED" } else { "REPORTED" };
            let badge_col = if ev.verified { pal.ok } else { pal.warn };
            draw_inspector_title(ui, &ev.title, ev.category.label(), pal.warn, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "CATEGORY", ev.category.label(), pal.accent_bright, pal);
                kv_row(ui, "SEVERITY", &ev.severity, pal.warn, pal);
                kv_row(ui, "SOURCE", &ev.source, pal.info, pal);
                kv_row(ui, "STATUS", badge, badge_col, pal);
                kv_row(ui, "LATITUDE", &format_lat_deg(ev.lat_deg), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(ev.lon_deg), pal.text, pal);
                kv_row(
                    ui,
                    "TIME UTC",
                    &ev.time_utc.format("%Y-%m-%d %H:%M UTC").to_string(),
                    pal.text_dim,
                    pal,
                );
            });
            if !ev.summary.is_empty() {
                draw_summary_box(ui, "SUMMARY", &ev.summary, pal);
            }
            draw_http_hyperlink(ui, "OPEN EVENT REPORT ↗", &ev.url, pal);
        }
        SelectedTarget::WeatherWarning(id) => {
            let Some(w) = telemetry.weather_warnings.iter().find(|w| &w.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let col = if w.event.to_ascii_lowercase().contains("tornado")
                || w.severity.eq_ignore_ascii_case("Extreme")
            {
                pal.err
            } else {
                pal.warn
            };
            draw_inspector_title(ui, &w.event, &w.severity.to_ascii_uppercase(), col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "EVENT", &truncate_label(&w.event, 22), col, pal);
                kv_row(ui, "SEVERITY", &w.severity, col, pal);
                kv_row(ui, "LATITUDE", &format_lat_deg(w.lat_deg), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(w.lon_deg), pal.text, pal);
                kv_row(ui, "EXPIRES", &opt_utc(w.expires_utc), pal.text_dim, pal);
                kv_row(ui, "POLYGONS", &w.polygons.len().to_string(), pal.text, pal);
            });
            if !w.area_desc.is_empty() {
                draw_summary_box(ui, "AREA", &w.area_desc, pal);
            }
            if !w.headline.is_empty() {
                draw_summary_box(ui, "HEADLINE", &w.headline, pal);
            }
            draw_http_hyperlink(ui, "OPEN NOAA NWS ALERT ↗", &w.url, pal);
        }
        SelectedTarget::InternetOutage(id) => {
            let Some(out) = telemetry.internet_outages.iter().find(|o| &o.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let col = if out.level.eq_ignore_ascii_case("critical") {
                pal.err
            } else {
                pal.warn
            };
            draw_inspector_title(
                ui,
                &format!("{} ({})", out.entity_name, out.entity_code),
                &out.level.to_ascii_uppercase(),
                col,
                pal,
            );
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "ENTITY", &format!("{} ({})", out.entity_name, out.entity_code), pal.accent_bright, pal);
                kv_row(ui, "TYPE", &out.entity_type, pal.text, pal);
                kv_row(ui, "DATASOURCE", &out.datasource, pal.info, pal);
                kv_row(ui, "LEVEL", &out.level.to_ascii_uppercase(), col, pal);
                kv_row(
                    ui,
                    "TRAFFIC DROP",
                    &opt_fmt(out.drop_pct, |v| format!("-{:.1}%", v)),
                    col,
                    pal,
                );
                kv_row(ui, "LATITUDE", &format_lat_deg(out.lat_deg), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(out.lon_deg), pal.text, pal);
                kv_row(
                    ui,
                    "DETECTED",
                    &out.time_utc.format("%Y-%m-%d %H:%M UTC").to_string(),
                    pal.text_dim,
                    pal,
                );
            });
        }
        SelectedTarget::DsnDish(dish_name) => {
            let Some(d) = telemetry
                .dsn_links
                .iter()
                .find(|d| &d.dish_name == dish_name)
                .cloned()
            else {
                draw_missing_target(ui, pal);
                return;
            };
            draw_inspector_title(
                ui,
                &format!("{} ↔ {}", d.dish_name, d.spacecraft),
                dsn_complex_upper(&d.station_name),
                pal.dsn_col,
                pal,
            );
            let link_status = match (d.has_uplink, d.has_downlink) {
                (true, true) => "UP + DOWN ACTIVE",
                (true, false) => "UPLINK ONLY",
                (false, true) => "DOWNLINK ONLY",
                (false, false) => "TRACKING / CARRIER",
            };
            let az_el = match (d.azimuth_deg, d.elevation_deg) {
                (Some(az), Some(el)) => format!("AZ {:.1}° / EL {:.1}°", az, el),
                (Some(az), None) => format!("AZ {:.1}°", az),
                (None, Some(el)) => format!("EL {:.1}°", el),
                (None, None) => "N/A".to_string(),
            };
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "COMPLEX", &d.station_name, pal.accent_bright, pal);
                kv_row(ui, "DISH", &d.dish_name, pal.dsn_col, pal);
                kv_row(ui, "SPACECRAFT", &d.spacecraft, pal.iss_col, pal);
                kv_row(ui, "AZ / EL", &az_el, pal.text, pal);
                kv_row(
                    ui,
                    "RF LINK",
                    link_status,
                    if d.has_uplink || d.has_downlink { pal.ok } else { pal.info },
                    pal,
                );
                kv_row(
                    ui,
                    "BITRATE",
                    &d.down_data_rate_bps
                        .map(format_bitrate)
                        .unwrap_or_else(|| "N/A".to_string()),
                    pal.accent_bright,
                    pal,
                );
                kv_row(
                    ui,
                    "RTLT",
                    &d.rtlt_sec
                        .map(format_rtlt)
                        .unwrap_or_else(|| "N/A".to_string()),
                    pal.text,
                    pal,
                );
                kv_row(
                    ui,
                    "ACTIVITY",
                    if d.activity.is_empty() { "NOMINAL" } else { &d.activity },
                    pal.text_dim,
                    pal,
                );
            });
        }
        SelectedTarget::OrbitalLaunch(id) => {
            let Some(l) = telemetry.launches.iter().find(|l| &l.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let st_col = if l.status_abbrev.eq_ignore_ascii_case("Go")
                || l.status_abbrev.eq_ignore_ascii_case("Success")
            {
                pal.ok
            } else {
                pal.warn
            };
            draw_inspector_title(ui, &l.name, &l.status_abbrev, st_col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "PROVIDER", &truncate_label(&l.provider, 22), pal.accent_bright, pal);
                kv_row(ui, "COUNTDOWN", &format_countdown(l.net_utc, now), pal.ok, pal);
                kv_row(
                    ui,
                    "NET UTC",
                    &l.net_utc.format("%Y-%m-%d %H:%M UTC").to_string(),
                    pal.text,
                    pal,
                );
                kv_row(ui, "STATUS", &truncate_label(&l.status_name, 22), st_col, pal);
                kv_row(ui, "ORBIT", &l.orbit_abbrev, pal.info, pal);
                kv_row(ui, "PAD", &truncate_label(&l.pad_name, 22), pal.text, pal);
                if !l.location_name.is_empty() {
                    kv_row(ui, "SITE", &truncate_label(&l.location_name, 22), pal.text_dim, pal);
                }
                kv_row(ui, "LATITUDE", &format_lat_deg(l.lat_deg), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(l.lon_deg), pal.text, pal);
            });
            if !l.mission_desc.is_empty() {
                draw_summary_box(ui, "MISSION BRIEF", &l.mission_desc, pal);
            }
            draw_http_hyperlink(ui, "OPEN LAUNCH PAD INFO ↗", &l.url, pal);
        }
    }
}

fn draw_inspector_title(
    ui: &mut Ui,
    title: &str,
    badge: &str,
    badge_col: Color32,
    pal: &HudPalette,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0_f32;
        draw_provenance_badge(ui, badge, badge_col);
        ui.label(
            RichText::new(title)
                .font(FontId::monospace(10.5_f32))
                .color(pal.accent_bright)
                .strong(),
        );
    });
}

fn draw_kv_box(ui: &mut Ui, pal: &HudPalette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(1))
        .inner_margin(Margin::symmetric(6, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0_f32;
            add_contents(ui);
        });
}

fn kv_row(ui: &mut Ui, key: &str, val: &str, val_col: Color32, pal: &HudPalette) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(key)
                .font(FontId::monospace(9.0_f32))
                .color(pal.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(val)
                    .font(FontId::monospace(9.5_f32))
                    .color(val_col),
            );
        });
    });
}

fn draw_summary_box(ui: &mut Ui, heading: &str, body: &str, pal: &HudPalette) {
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(1.0_f32, pal.border_dim))
        .corner_radius(CornerRadius::same(1))
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(heading)
                    .font(FontId::monospace(8.0_f32))
                    .color(pal.text_dim),
            );
            ui.label(
                RichText::new(truncate_label(body, 220))
                    .font(FontId::monospace(9.0_f32))
                    .color(pal.text),
            );
        });
}

fn draw_http_hyperlink(ui: &mut Ui, label: &str, url: &str, pal: &HudPalette) {
    if is_valid_http_url(url) {
        ui.add(Hyperlink::from_label_and_url(
            RichText::new(label)
                .font(FontId::monospace(9.5_f32))
                .color(pal.accent_bright)
                .strong(),
            url,
        ));
    }
}

fn is_valid_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.starts_with("http://") || trimmed.starts_with("https://")
}

fn draw_missing_target(ui: &mut Ui, pal: &HudPalette) {
    ui.label(
        RichText::new("TARGET TELEMETRY EXPIRED OR OUT OF FEED WINDOW")
            .font(FontId::monospace(9.0_f32))
            .color(pal.warn),
    );
}

// ============================================================================
// 6. BOTTOM LIVE ALERT TICKER (26pt Strip Above F-Key Bar)
// ============================================================================

fn draw_bottom_alert_ticker(
    ctx: &Context,
    telemetry: &mut TelemetryState,
    pal: &HudPalette,
    now: DateTime<Utc>,
    action: &mut HudAction,
) {
    let elapsed_sec = telemetry.elapsed_sec;
    let alerts_len = telemetry.cached_ticker_alerts().len();
    let state_id = Id::new("terra_ticker_state");
    let mut state = ctx.data_mut(|d| d.get_temp::<TickerState>(state_id).unwrap_or_default());

    let dt = (elapsed_sec - state.last_elapsed).clamp(0.0_f32, 0.5_f32);
    state.last_elapsed = elapsed_sec;

    if alerts_len > 0 {
        state.index %= alerts_len;
        if !state.paused {
            state.accum_sec += dt;
            if state.accum_sec >= 6.0_f32 {
                state.accum_sec = 0.0_f32;
                state.index = (state.index + 1) % alerts_len;
            }
        }
    } else {
        state.index = 0;
        state.accum_sec = 0.0_f32;
    }

    let current_alert = telemetry.cached_ticker_alerts().get(state.index).cloned();

    let frame = Frame::new()
        .fill(pal.bg_deep)
        .inner_margin(Margin::symmetric(10, 3))
        .stroke(Stroke::NONE);

    let resp = TopBottomPanel::bottom("terra_alert_ticker")
        .exact_height(28.0_f32)
        .frame(frame)
        .show_separator_line(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0_f32;

                let Some(alert) = current_alert else {
                    ui.label(
                        RichText::new("ALERT TICKER")
                            .font(FontId::monospace(9.5_f32))
                            .color(pal.accent)
                            .strong(),
                    );
                    draw_vsep(ui, pal);
                    ui.label(
                        RichText::new(
                            "ALL NOMINAL // MONITORING USGS · NOAA-NWS · NHC · TSUNAMI · SWPC · EONET · GDACS · IODA · DSN",
                        )
                        .font(FontId::monospace(9.5_f32))
                        .color(pal.text_dim),
                    );
                    return;
                };

                // Manual step buttons [‹] [›]
                let prev_btn = Button::new(
                    RichText::new("[‹]")
                        .font(FontId::monospace(10.0_f32))
                        .color(pal.text),
                )
                .fill(pal.bg)
                .stroke(Stroke::new(1.0_f32, pal.border_dim))
                .corner_radius(CornerRadius::same(1))
                .min_size(Vec2::new(22.0_f32, 18.0_f32));
                if ui.add(prev_btn).on_hover_text("Previous alert").clicked() {
                    state.index = (state.index + alerts_len - 1) % alerts_len;
                    state.accum_sec = 0.0_f32;
                }

                let next_btn = Button::new(
                    RichText::new("[›]")
                        .font(FontId::monospace(10.0_f32))
                        .color(pal.text),
                )
                .fill(pal.bg)
                .stroke(Stroke::new(1.0_f32, pal.border_dim))
                .corner_radius(CornerRadius::same(1))
                .min_size(Vec2::new(22.0_f32, 18.0_f32));
                if ui.add(next_btn).on_hover_text("Next alert").clicked() {
                    state.index = (state.index + 1) % alerts_len;
                    state.accum_sec = 0.0_f32;
                }

                let idx_label = if state.paused {
                    format!("{}/{} HOLD", state.index + 1, alerts_len)
                } else {
                    format!("{}/{}", state.index + 1, alerts_len)
                };
                ui.label(
                    RichText::new(idx_label)
                        .font(FontId::monospace(9.0_f32))
                        .color(pal.text_dim),
                );

                let sev_col = pal.severity_color(alert.severity_rank);

                // Severity badge
                draw_provenance_badge(ui, &alert.badge, sev_col);

                // Headline + Detail
                ui.label(
                    RichText::new(truncate_label(&alert.headline, 54))
                        .font(FontId::monospace(10.0_f32))
                        .color(pal.accent_bright)
                        .strong(),
                );
                if !alert.detail.is_empty() {
                    ui.label(
                        RichText::new(format!("— {}", truncate_label(&alert.detail, 36)))
                            .font(FontId::monospace(9.5_f32))
                            .color(pal.text),
                    );
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0_f32;

                    // [FOCUS] button: selects target & sets action.fly_to
                    let focus_btn = Button::new(
                        RichText::new("[FOCUS]")
                            .font(FontId::monospace(9.5_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    )
                    .fill(pal.bg_active)
                    .stroke(Stroke::new(1.0_f32, pal.accent))
                    .corner_radius(CornerRadius::same(1))
                    .min_size(Vec2::new(0.0_f32, 18.0_f32));
                    if ui
                        .add(focus_btn)
                        .on_hover_text("Select alert target and fly camera to location")
                        .clicked()
                    {
                        telemetry.selected = Some(alert.target.clone());
                        telemetry.track_iss = false;
                        action.fly_to = Some(alert.target.clone());
                    }

                    // Source + age / countdown
                    let diff_min = (now - alert.time_utc).num_minutes();
                    let age_str = if diff_min < 0 {
                        format_countdown(alert.time_utc, now)
                    } else if diff_min < 60 {
                        format!("{}m ago", diff_min)
                    } else {
                        format!("{}h ago", diff_min / 60)
                    };
                    ui.label(
                        RichText::new(format!("{} · {}", alert.source, age_str))
                            .font(FontId::monospace(9.0_f32))
                            .color(pal.text_dim),
                    );
                });
            });
        });

    let rect = resp.response.rect;
    // Pause auto-cycling while hovered
    state.paused = ctx
        .pointer_hover_pos()
        .is_some_and(|p| rect.contains(p));
    ctx.data_mut(|d| d.insert_temp(state_id, state));

    let painter = ctx.layer_painter(resp.response.layer_id);
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.top()),
            Pos2::new(rect.right(), rect.top()),
        ],
        Stroke::new(1.0_f32, pal.border_dim),
    );
}

// ============================================================================
// 7. BOTTOM FUNCTION-KEY BAR
// ============================================================================

fn draw_bottom_fkey_bar(
    ctx: &Context,
    config: &mut AppConfig,
    telemetry: &mut TelemetryState,
    pal: &HudPalette,
    action: &mut HudAction,
) {
    let frame = Frame::new()
        .fill(pal.bg)
        .inner_margin(Margin::symmetric(10, 4))
        .stroke(Stroke::NONE);

    let resp = TopBottomPanel::bottom("terra_fkey_bar")
        .frame(frame)
        .show_separator_line(false)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0_f32;
                ui.spacing_mut().item_spacing.y = 3.0_f32;

                if fkey_pill(ui, "[1-6]", "STYLE", true, pal) {
                    let next_idx = (config.theme as usize + 1) % StyleTheme::ALL.len();
                    let next = StyleTheme::from_index(next_idx);
                    config.theme = next;
                    action.theme_changed = Some(next);
                }

                if fkey_pill(
                    ui,
                    "[TAB]",
                    "3D/2D",
                    config.projection == ProjectionMode::FlatMctl,
                    pal,
                ) {
                    let next = match config.projection {
                        ProjectionMode::Globe3D => ProjectionMode::FlatMctl,
                        ProjectionMode::FlatMctl => ProjectionMode::Globe3D,
                    };
                    config.projection = next;
                    action.projection_changed = Some(next);
                }

                if fkey_pill(ui, "[I]", "ISS LOCK", telemetry.track_iss, pal) {
                    telemetry.track_iss = !telemetry.track_iss;
                    if telemetry.track_iss {
                        let iss_sel = SelectedTarget::Satellite(ISS_NORAD_ID);
                        telemetry.selected = Some(iss_sel.clone());
                        action.focus_iss = true;
                        action.fly_to = Some(iss_sel);
                    }
                }

                if fkey_pill(ui, "[SPACE]", "ROTATE", config.auto_rotate, pal) {
                    config.auto_rotate = !config.auto_rotate;
                }

                if fkey_pill(ui, "[H]", "HUD", config.show_hud, pal) {
                    config.show_hud = !config.show_hud;
                }

                let space_on = config.layers.satellites
                    || config.layers.orbits
                    || config.layers.aurora
                    || config.layers.dsn_beams
                    || config.layers.launches;
                if fkey_pill(ui, "[F1]", "SPACE", space_on, pal) {
                    let next = !space_on;
                    config.layers.satellites = next;
                    config.layers.orbits = next;
                    config.layers.aurora = next;
                    config.layers.dsn_beams = next;
                    config.layers.launches = next;
                }

                if fkey_pill(ui, "[F2]", "AIR", config.layers.aircraft, pal) {
                    config.layers.aircraft = !config.layers.aircraft;
                }

                let ocean_on = config.layers.ships
                    || config.layers.ocean_buoys
                    || config.layers.dart_tsunami
                    || config.layers.argo_floats
                    || config.layers.ocean_gliders;
                if fkey_pill(ui, "[F3]", "OCEAN", ocean_on, pal) {
                    let next = !ocean_on;
                    config.layers.ships = next;
                    config.layers.shipping_lanes = next;
                    config.layers.ocean_buoys = next;
                    config.layers.dart_tsunami = next;
                    config.layers.argo_floats = next;
                    config.layers.ocean_gliders = next;
                }

                let net_on = config.layers.submarine_cables
                    || config.layers.landing_points
                    || config.layers.internet_outages
                    || config.layers.gps_jamming;
                if fkey_pill(ui, "[F4]", "NET", net_on, pal) {
                    let next = !net_on;
                    config.layers.submarine_cables = next;
                    config.layers.landing_points = next;
                    config.layers.internet_outages = next;
                    config.layers.gps_jamming = next;
                }

                let earth_on = config.layers.earthquakes
                    || config.layers.lightning
                    || config.layers.severe_weather
                    || config.layers.disasters
                    || config.layers.thermal_firms
                    || config.layers.conflicts;
                if fkey_pill(ui, "[F5]", "EARTH", earth_on, pal) {
                    let next = !earth_on;
                    config.layers.earthquakes = next;
                    config.layers.lightning = next;
                    config.layers.severe_weather = next;
                    config.layers.disasters = next;
                    config.layers.thermal_firms = next;
                    config.layers.conflicts = next;
                }

                if fkey_pill(ui, "[F6]", "CRT", config.layers.crt_fx, pal) {
                    config.layers.crt_fx = !config.layers.crt_fx;
                }
            });
        });

    let rect = resp.response.rect;
    let painter = ctx.layer_painter(resp.response.layer_id);
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.top()),
            Pos2::new(rect.right(), rect.top()),
        ],
        Stroke::new(1.0_f32, pal.border),
    );
}

fn fkey_pill(ui: &mut Ui, key: &str, label: &str, active: bool, pal: &HudPalette) -> bool {
    let text = format!("{key} {label}");
    let btn = Button::new(
        RichText::new(text)
            .font(FontId::monospace(9.5_f32))
            .color(if active { pal.accent_bright } else { pal.text_dim }),
    )
    .fill(if active { pal.bg_active } else { pal.bg_deep })
    .stroke(Stroke::new(
        1.0_f32,
        if active { pal.border } else { pal.border_dim },
    ))
    .corner_radius(CornerRadius::same(1))
    .min_size(Vec2::new(0.0_f32, 18.0_f32));
    ui.add(btn).clicked()
}

fn format_countdown(net_utc: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let secs = (net_utc - now).num_seconds();
    let sign = if secs >= 0 { "T-" } else { "T+" };
    let abs = secs.unsigned_abs();
    let days = abs / 86_400;
    let hours = (abs % 86_400) / 3_600;
    let mins = (abs % 3_600) / 60;
    if days > 0 {
        format!("{sign}{days}d {hours:02}h")
    } else if hours > 0 {
        format!("{sign}{hours}h {mins:02}m")
    } else {
        format!("{sign}{mins}m")
    }
}

// ============================================================================
// SHARED UI & FORMATTING HELPERS
// ============================================================================

fn compact_toggle_btn(
    ui: &mut Ui,
    label: &str,
    active: bool,
    width: f32,
    pal: &HudPalette,
) -> bool {
    let btn = Button::new(
        RichText::new(label)
            .font(FontId::monospace(9.0_f32))
            .color(if active { pal.accent_bright } else { pal.text })
            .strong(),
    )
    .fill(if active { pal.bg_active } else { pal.bg_deep })
    .stroke(Stroke::new(
        1.0_f32,
        if active { pal.accent } else { pal.border_dim },
    ))
    .corner_radius(CornerRadius::same(1))
    .min_size(Vec2::new(width, 19.0_f32));
    ui.add(btn).clicked()
}

fn draw_vsep(ui: &mut Ui, pal: &HudPalette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(2.0_f32, 12.0_f32), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.center().x, rect.top()),
            Pos2::new(rect.center().x, rect.bottom()),
        ],
        Stroke::new(1.0_f32, pal.border_dim),
    );
}

fn draw_hsep(ui: &mut Ui, pal: &HudPalette) {
    let avail = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(avail, 2.0_f32), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.center().y),
            Pos2::new(rect.right(), rect.center().y),
        ],
        Stroke::new(1.0_f32, pal.border_dim),
    );
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars > 1 {
        let mut out: String = collected.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    } else {
        collected
    }
}

fn format_commas_u64(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

fn format_commas_i64(n: i64) -> String {
    if n < 0 {
        format!("-{}", format_commas_u64(n.unsigned_abs()))
    } else {
        format_commas_u64(n as u64)
    }
}

fn format_lat_deg(lat: f64) -> String {
    let hemi = if lat >= 0.0_f64 { 'N' } else { 'S' };
    format!("{:07.3}°{}", lat.abs(), hemi)
}

fn format_lon_deg(lon: f64) -> String {
    let hemi = if lon >= 0.0_f64 { 'E' } else { 'W' };
    format!("{:08.3}°{}", lon.abs(), hemi)
}

fn format_lat_short(lat: f64) -> String {
    let hemi = if lat >= 0.0_f64 { 'N' } else { 'S' };
    format!("{:.1}°{}", lat.abs(), hemi)
}

fn format_lon_short(lon: f64) -> String {
    let hemi = if lon >= 0.0_f64 { 'E' } else { 'W' };
    format!("{:.1}°{}", lon.abs(), hemi)
}

fn opt_fmt<T>(val: Option<T>, fmt: impl FnOnce(T) -> String) -> String {
    val.map(fmt).unwrap_or_else(|| "N/A".to_string())
}

fn opt_utc(dt: Option<DateTime<Utc>>) -> String {
    dt.map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|| "N/A".to_string())
}

fn format_bitrate(bps: f64) -> String {
    if bps >= 1_000_000.0_f64 {
        format!("{:.2} Mbps", bps / 1_000_000.0_f64)
    } else if bps >= 1_000.0_f64 {
        format!("{:.1} kbps", bps / 1_000.0_f64)
    } else {
        format!("{:.0} bps", bps)
    }
}

fn format_rtlt(sec: f64) -> String {
    if sec >= 3600.0_f64 {
        let h = (sec / 3600.0_f64).floor() as u64;
        let m = ((sec % 3600.0_f64) / 60.0_f64).floor() as u64;
        format!("{:.0} s ({}h {:02}m)", sec, h, m)
    } else if sec >= 60.0_f64 {
        let m = (sec / 60.0_f64).floor() as u64;
        let s = (sec % 60.0_f64).round() as u64;
        format!("{:.1} s ({}m {:02}s)", sec, m, s)
    } else {
        format!("{:.2} s", sec)
    }
}
