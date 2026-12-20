//! TERRA-MCTL Phase 2 Mission Control HUD (GPT 6.3 Astra UX Specification).
//!
//! Renders dynamic 6-theme palettes, HiDPI-aware projected 3D/2D screen-space callouts,
//! a razor-sharp top telemetry header bar, a 252pt collapsible categorized layer browser
//! with quick presets and live feed provenance, an auto-hiding 280pt contextual target
//! inspector for all 12 telemetry entity types, a 26pt live alert ticker, and an authentic
//! bottom function-key bar while keeping the planetary view unobstructed.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use egui::{
    collapsing_header::CollapsingState, Align, Align2, Area, Button, CollapsingHeader, Color32,
    Context, CornerRadius, FontId, Frame, Grid, Hyperlink, Id, LayerId, Layout, Margin, Order,
    Painter, Pos2, Rect, RichText, ScrollArea, Sense, Shadow, Slider, Stroke, StrokeKind, TextEdit,
    TopBottomPanel, Ui, Vec2, Visuals,
};

use crate::camera::{CameraViewMode, PlanetCamera};
use crate::config::{
    ApiKeyField, AppConfig, HudMode, LayerPreset, MapStyle, ProjectionMode, StyleTheme,
    WeatherBadgeMetric, WeatherHeatmapMode, API_KEY_SPECS,
};
use crate::quality::QualityPreset;
use crate::feeds::aircraft::lookup_aircraft_spec;
use crate::feeds::events::DisasterKind;
use crate::feeds::satellites::{HUBBLE_NORAD_ID, ISS_NORAD_ID, TIANGONG_NORAD_ID};
use crate::feeds::ships::ShipCategory;
use crate::feeds::{FeedMeta, FeedStatus, SelectedTarget, TelemetryState};
use crate::geo_data::GeoDataset;
use crate::geodesy::{
    geodetic_to_flat_vec2, geodetic_to_world_vec3, haversine_km, julian_date, subsolar_point,
};
use crate::renderer::resolve_selected_pos;

#[derive(Default, Debug, Clone)]
pub struct HudAction {
    pub focus_iss: bool,
    pub fly_to: Option<SelectedTarget>,
    pub reset_view: bool,
    pub theme_changed: Option<StyleTheme>,
    pub projection_changed: Option<ProjectionMode>,
    pub map_style_changed: Option<MapStyle>,
    pub satellite_highres_toggled: bool,
    pub reset_flight_look: bool,
    pub preset_applied: Option<LayerPreset>,
    pub reconnect_feeds: bool,
    pub paste_key_field: Option<ApiKeyField>,
    pub query_weather: Option<(String, f64, f64)>,
    pub fetch_news_detail: Option<String>,
    pub set_camera_view: Option<CameraViewMode>,
}

#[derive(Clone, Copy)]
pub struct HudPalette {
    pub bg: Color32,
    pub bg_deep: Color32,
    pub bg_hover: Color32,
    pub bg_active: Color32,
    pub accent: Color32,
    pub accent_bright: Color32,
    pub border: Color32,
    pub border_dim: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    pub info: Color32,
    pub iss_col: Color32,
    pub air_col: Color32,
    pub ship_col: Color32,
    pub ocean_col: Color32,
    pub quake_col: Color32,
    pub net_col: Color32,
    pub dsn_col: Color32,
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

/// Unified per-frame HUD panel geometry used by the label engine, weather legend,
/// and top-center banner slot so chrome and cartographic callouts never collide.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HudLayout {
    pub left_panel_rect: Option<Rect>,
    pub right_panel_rect: Option<Rect>,
    pub top_bar_h: f32,
    pub bottom_reserve: f32,
    pub safe_map_bounds: Rect,
}

impl HudLayout {
    pub(crate) fn compute(
        hud_w: f32,
        hud_h: f32,
        passive_mode: bool,
        in_flight_view: bool,
        left_collapsed: bool,
        right_open: bool,
    ) -> Self {
        let top_bar_h = if passive_mode { 8.0_f32 } else { 30.0_f32 };
        let bottom_reserve = if passive_mode {
            34.0_f32
        } else if in_flight_view {
            76.0_f32
        } else {
            62.0_f32
        };

        let left_panel_rect = if !passive_mode && !in_flight_view {
            if left_collapsed {
                let rail_h = (hud_h - 108.0_f32).clamp(240.0_f32, 340.0_f32);
                Some(Rect::from_min_size(
                    Pos2::new(8.0_f32, 36.0_f32),
                    Vec2::new(44.0_f32, rail_h),
                ))
            } else {
                let panel_h = (hud_h - 108.0_f32).max(160.0_f32);
                Some(Rect::from_min_size(
                    Pos2::new(8.0_f32, 36.0_f32),
                    Vec2::new(280.0_f32, panel_h),
                ))
            }
        } else {
            None
        };

        let right_panel_rect = if !passive_mode && !in_flight_view && right_open {
            let panel_h = (hud_h - 104.0_f32).max(180.0_f32);
            Some(Rect::from_min_size(
                Pos2::new((hud_w - 352.0_f32).max(8.0_f32), 35.0_f32),
                Vec2::new(344.0_f32, panel_h),
            ))
        } else {
            None
        };

        let safe_map_bounds = Rect::from_min_max(
            Pos2::new(14.0_f32, top_bar_h + 6.0_f32),
            Pos2::new(
                (hud_w - 14.0_f32).max(24.0_f32),
                (hud_h - bottom_reserve).max(44.0_f32),
            ),
        );

        Self {
            left_panel_rect,
            right_panel_rect,
            top_bar_h,
            bottom_reserve,
            safe_map_bounds,
        }
    }

    /// Horizontal offset from viewport center to keep top-center banners centered inside
    /// the unobstructed corridor between sidebars when space allows.
    pub(crate) fn top_center_x_offset(&self, hud_w: f32) -> f32 {
        let left_edge = self
            .left_panel_rect
            .map_or(14.0_f32, |r| r.right() + 10.0_f32);
        let right_edge = self
            .right_panel_rect
            .map_or(hud_w - 14.0_f32, |r| r.left() - 10.0_f32);
        if right_edge - left_edge >= 320.0_f32 {
            let corridor_cx = (left_edge + right_edge) * 0.5_f32;
            (corridor_cx - hud_w * 0.5_f32).clamp(-160.0_f32, 160.0_f32)
        } else {
            0.0_f32
        }
    }
}

/// Strictly prioritized top-center banner slot so two banners never collide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TopCenterBannerSlot {
    None,
    FlightCompass,
    PinpointWeather,
    NewsDesk,
    MacroFinance,
}

/// Theme-differentiated panel `Frame` builder:
/// - `MctlGreen` / `MctlAmber` / `Matrix`: crisp 1px square corners + phosphor border.
/// - `CrispModern` / `UltraOrbital`: 6pt rounded corners, dark translucent glass fill + soft shadow.
/// - `NostromoBlueprint`: sharp 0px technical drafting frame (paired with `paint_panel_chrome`).
pub(crate) fn panel_frame(theme: StyleTheme, pal: &HudPalette) -> Frame {
    panel_frame_margin(theme, pal, Margin::symmetric(8, 6))
}

pub(crate) fn panel_frame_margin(theme: StyleTheme, pal: &HudPalette, margin: Margin) -> Frame {
    match theme {
        StyleTheme::MctlGreen | StyleTheme::MctlAmber | StyleTheme::Matrix => Frame::new()
            .fill(pal.bg)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(1))
            .inner_margin(margin),
        StyleTheme::CrispModern => Frame::new()
            .fill(Color32::from_rgba_unmultiplied(12, 17, 26, 214))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(148, 186, 224, 92),
            ))
            .corner_radius(CornerRadius::same(6))
            .shadow(Shadow {
                offset: [0, 6],
                blur: 18,
                spread: 0,
                color: Color32::from_black_alpha(115),
            })
            .inner_margin(margin),
        StyleTheme::UltraOrbital => Frame::new()
            .fill(Color32::from_rgba_unmultiplied(9, 14, 24, 206))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(146, 204, 255, 96),
            ))
            .corner_radius(CornerRadius::same(6))
            .shadow(Shadow {
                offset: [0, 8],
                blur: 22,
                spread: 0,
                color: Color32::from_black_alpha(125),
            })
            .inner_margin(margin),
        StyleTheme::NostromoBlueprint => Frame::new()
            .fill(Color32::from_rgba_unmultiplied(5, 16, 26, 232))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(margin),
    }
}

/// Paints subtle theme-specific foreground chrome decorations onto a panel rect.
pub(crate) fn paint_panel_chrome(
    painter: &Painter,
    rect: Rect,
    theme: StyleTheme,
    pal: &HudPalette,
) {
    match theme {
        StyleTheme::MctlGreen | StyleTheme::MctlAmber | StyleTheme::Matrix => {
            // Subtle phosphor inner border glow + classic tactical corner brackets
            let inner = rect.shrink(1.5_f32);
            if inner.width() > 6.0_f32 && inner.height() > 6.0_f32 {
                let glow = Color32::from_rgba_unmultiplied(
                    pal.accent.r(),
                    pal.accent.g(),
                    pal.accent.b(),
                    44,
                );
                painter.rect_stroke(
                    inner,
                    CornerRadius::same(1),
                    Stroke::new(1.0_f32, glow),
                    StrokeKind::Inside,
                );
            }
            draw_corner_brackets(painter, rect, 6.0_f32, Stroke::new(1.5_f32, pal.accent));
        }
        StyleTheme::CrispModern | StyleTheme::UltraOrbital => {
            // Refined top glass specular highlight line (no militaristic corner brackets)
            if rect.width() > 20.0_f32 {
                let spec = Color32::from_rgba_unmultiplied(210, 235, 255, 42);
                painter.line_segment(
                    [
                        Pos2::new(rect.left() + 8.0_f32, rect.top() + 1.0_f32),
                        Pos2::new(rect.right() - 8.0_f32, rect.top() + 1.0_f32),
                    ],
                    Stroke::new(1.0_f32, spec),
                );
            }
        }
        StyleTheme::NostromoBlueprint => {
            // Technical double-rule drafting frame + crisp corner registration ticks
            let inner = rect.shrink(3.0_f32);
            if inner.width() > 8.0_f32 && inner.height() > 8.0_f32 {
                let rule = Color32::from_rgba_unmultiplied(
                    pal.accent.r(),
                    pal.accent.g(),
                    pal.accent.b(),
                    92,
                );
                painter.rect_stroke(
                    inner,
                    CornerRadius::ZERO,
                    Stroke::new(0.8_f32, rule),
                    StrokeKind::Inside,
                );
            }
            draw_corner_brackets(painter, rect, 5.0_f32, Stroke::new(1.2_f32, pal.accent_bright));
        }
    }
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
        apply_hud_visuals(ctx, config.theme, &pal);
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

    let passive_mode = config.hud_mode == HudMode::Passive || config.wallpaper_mode;
    let in_flight_view = camera.view_mode.is_flight_view();

    // 1. Passive Wallpaper Mode: clean map callouts + subtle UTC clock badge + mandatory attribution,
    // hiding all interactive chrome & buttons instead of suppressing labels/attribution!
    if passive_mode {
        let layout = HudLayout::compute(hud_w, hud_h, true, in_flight_view, true, false);
        draw_screen_callouts(
            ctx,
            config,
            camera,
            telemetry,
            geo,
            &pal,
            &layout,
            now,
            viewport_w,
            viewport_h,
            ppp,
            hud_w,
            hud_h,
        );
        draw_passive_clock_badge(ctx, config.theme, &pal, now);
        if config.map_style.uses_satellite() || telemetry.vector_scene.valid {
            draw_satellite_attribution(ctx, config, telemetry, &pal, true);
        }
        return action;
    }

    // 1b. Interactive Hidden HUD ([H]): hide all panels & callouts, keep tiny restore pill.
    if !config.show_hud {
        draw_hidden_hud_badge(ctx, &pal, hud_h);
        return action;
    }

    // Compute unified per-frame HudLayout once so label engine, legend, and banners stay conflict-free.
    let layout = HudLayout::compute(
        hud_w,
        hud_h,
        false,
        in_flight_view,
        config.left_browser_collapsed,
        telemetry.selected.is_some(),
    );

    // 2. Projected Screen-Space Callouts (background layer, HiDPI converted pts = px / ppp)
    draw_screen_callouts(
        ctx,
        config,
        camera,
        telemetry,
        geo,
        &pal,
        &layout,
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

    // 5. Bottom Live Alert Ticker (26pt strip right above the F-key bar, suppressed in flight view)
    if !in_flight_view {
        draw_bottom_alert_ticker(ctx, telemetry, &pal, now, &mut action);
    }

    // 6. Left 280pt Layer Browser OR Collapsible 44pt Icon Rail (auto-hidden in Flight View)
    if !in_flight_view {
        draw_left_layer_browser(ctx, config, camera, telemetry, geo, &pal, now, hud_h, &mut action);
    }

    // 7. Right 344pt Contextual Target Inspector with 3D CAD Wireframe & Fixed CTA (auto-hidden in Flight View)
    if telemetry.selected.is_some() && !in_flight_view {
        draw_right_target_inspector(
            ctx,
            config.theme,
            camera,
            telemetry,
            geo,
            &pal,
            now,
            hud_h,
            &mut action,
        );
    }

    // 7b. Active Flight Camera HUD (Compass Tape, Cockpit Horizon/Speed/Alt, Bottom Control Dock)
    if in_flight_view {
        draw_flight_camera_hud(ctx, config, camera, telemetry, &pal, now, hud_w, hud_h, &mut action);
    }

    // 7c. Satellite Imagery Attribution Badge (bottom-right when Satellite / Hybrid mode active)
    if config.map_style.uses_satellite() {
        draw_satellite_attribution(ctx, config, telemetry, &pal, false);
    }

    // 8. Unified Top-Center Banner Slot (strict priority: Flight Compass > Pinpoint WX > News Desk / Macro Finance)
    let top_slot = if in_flight_view {
        TopCenterBannerSlot::FlightCompass
    } else if config.layers.weather_badges
        && camera.altitude_km() < 320.0
        && telemetry.pinpoint_weather.is_some()
    {
        TopCenterBannerSlot::PinpointWeather
    } else if config.active_preset == Some(LayerPreset::News) && config.layers.news_events {
        TopCenterBannerSlot::NewsDesk
    } else if config.layers.financial_hubs
        && (config.active_preset == Some(LayerPreset::Finance)
            || matches!(telemetry.selected, Some(SelectedTarget::FinancialHub(_))))
    {
        TopCenterBannerSlot::MacroFinance
    } else {
        TopCenterBannerSlot::None
    };

    // Anchor pinpoint/news/macro banners right below `layout.top_bar_h`
    let banner_y = layout.top_bar_h + 6.0_f32;
    let banner_x_off = layout.top_center_x_offset(hud_w);
    match top_slot {
        TopCenterBannerSlot::None | TopCenterBannerSlot::FlightCompass => {}
        TopCenterBannerSlot::PinpointWeather => {
            if let Some(pin) = telemetry.pinpoint_weather.clone() {
                if draw_pinpoint_weather_banner(ctx, config.theme, &pin, &pal, banner_x_off, banner_y) {
                    telemetry.selected_weather = Some(pin);
                    telemetry.selected = Some(SelectedTarget::WeatherPoint);
                    action.query_weather = None;
                }
            }
        }
        TopCenterBannerSlot::NewsDesk => {
            draw_news_desk_banner(ctx, config.theme, telemetry, &pal, banner_x_off, banner_y);
        }
        TopCenterBannerSlot::MacroFinance => {
            draw_macro_finance_banner(ctx, config.theme, telemetry, now, &pal, banner_x_off, banner_y);
        }
    }

    // 9. Compact Doppler Radar Playback Bar (bottom-center floating pill when radar is enabled & not in flight view)
    if config.layers.weather_radar && !in_flight_view {
        draw_radar_playback_bar(ctx, config.theme, camera, telemetry, &pal, now, layout.bottom_reserve);
    }

    // 10. Compact Dynamic Meteorological Legend (Doppler dBZ + active Temp/AQI/Wind heatmap scale)
    if (config.layers.weather_radar || config.weather_heatmap != WeatherHeatmapMode::Off)
        && !in_flight_view
    {
        draw_weather_legend(ctx, config, &layout, &pal, hud_w);
    }

    // 10b. Compact Graphics & Quality Settings Popover (toggled via [GFX] in Top Bar or 44pt Rail)
    draw_graphics_settings_popover(ctx, config, &pal);

    // 11. Native Styled Full-Article Reader & Engineering Technical Dossier Modal (when opened via CTA)
    if telemetry.dossier_open {
        crate::dossier::draw_dossier_modal(
            ctx,
            telemetry,
            geo,
            &pal,
            config.theme,
            now,
            hud_w,
            hud_h,
            &mut action,
        );
    }

    action
}

fn apply_hud_visuals(ctx: &Context, theme: StyleTheme, pal: &HudPalette) {
    let radius = match theme {
        StyleTheme::CrispModern | StyleTheme::UltraOrbital => CornerRadius::same(4),
        StyleTheme::NostromoBlueprint => CornerRadius::ZERO,
        StyleTheme::MctlGreen | StyleTheme::MctlAmber | StyleTheme::Matrix => CornerRadius::same(1),
    };
    let mut visuals = Visuals::dark();
    visuals.override_text_color = Some(pal.text);
    visuals.panel_fill = pal.bg;
    visuals.window_fill = pal.bg;
    visuals.window_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.window_corner_radius = radius;
    visuals.menu_corner_radius = radius;
    visuals.faint_bg_color = pal.bg_deep;
    visuals.extreme_bg_color = pal.bg_deep;

    visuals.selection.bg_fill = pal.bg_active;
    visuals.selection.stroke = Stroke::new(1.0_f32, pal.accent_bright);

    visuals.widgets.noninteractive.bg_fill = pal.bg_deep;
    visuals.widgets.noninteractive.weak_bg_fill = pal.bg_deep;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border_dim);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.noninteractive.corner_radius = radius;

    visuals.widgets.inactive.bg_fill = pal.bg_deep;
    visuals.widgets.inactive.weak_bg_fill = pal.bg_deep;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border_dim);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = pal.bg_hover;
    visuals.widgets.hovered.weak_bg_fill = pal.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.accent_bright);
    visuals.widgets.hovered.corner_radius = radius;

    visuals.widgets.active.bg_fill = pal.bg_active;
    visuals.widgets.active.weak_bg_fill = pal.bg_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.accent_bright);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.accent_bright);
    visuals.widgets.active.corner_radius = radius;

    ctx.set_visuals(visuals);
}

/// Subtle non-interactive UTC clock corner badge displayed in Passive / Wallpaper mode.
fn draw_passive_clock_badge(
    ctx: &Context,
    theme: StyleTheme,
    pal: &HudPalette,
    now: DateTime<Utc>,
) {
    Area::new(Id::new("terra_passive_clock_badge"))
        .anchor(Align2::RIGHT_TOP, Vec2::new(-12.0_f32, 12.0_f32))
        .order(Order::Middle)
        .interactable(false)
        .show(ctx, |ui| {
            let mut frame = panel_frame_margin(theme, pal, Margin::symmetric(9, 4));
            frame.fill = Color32::from_rgba_unmultiplied(
                pal.bg_deep.r(),
                pal.bg_deep.g(),
                pal.bg_deep.b(),
                172,
            );
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0_f32;
                    ui.label(
                        RichText::new("TERRA-MCTL")
                            .font(FontId::monospace(8.8_f32))
                            .color(pal.text_dim),
                    );
                    ui.label(
                        RichText::new(format!("{} UTC", now.format("%H:%M:%S")))
                            .font(FontId::monospace(10.0_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );
                });
            });
        });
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
    layout: &HudLayout,
    now: DateTime<Utc>,
    viewport_w: f32,
    viewport_h: f32,
    ppp: f32,
    _hud_w: f32,
    hud_h: f32,
) {
    let painter = ctx.layer_painter(LayerId::background());
    let bounds = layout.safe_map_bounds;
    let mut placed_labels: Vec<Rect> = Vec::with_capacity(48);
    if let Some(r) = layout.left_panel_rect {
        placed_labels.push(r.expand(4.0_f32));
    }
    if let Some(r) = layout.right_panel_rect {
        placed_labels.push(r.expand(4.0_f32));
    }
    let cam = camera.frame(viewport_w, viewport_h);

    let anchor_mem_id = Id::new("terra_callout_anchor_mem");
    let mut anchor_mem: HashMap<String, usize> =
        ctx.data_mut(|d| d.get_temp::<HashMap<String, usize>>(anchor_mem_id).unwrap_or_default());

    let project_pt = |pos_globe: glam::Vec3, pos_flat: glam::Vec2| -> Option<Pos2> {
        let (px, _) = cam.project_to_screen(pos_globe, pos_flat)?;
        let pt = Pos2::new(px.x / ppp, px.y / ppp);
        bounds.contains(pt).then_some(pt)
    };

    // Priority 1: Always place SelectedTarget FIRST so weather badges & routine labels yield to it!
    let selected_is_iss = telemetry.selected == Some(SelectedTarget::Satellite(ISS_NORAD_ID));
    if let Some(ref sel) = telemetry.selected {
        if !selected_is_iss {
            draw_selected_target_callout(
                &painter,
                sel,
                telemetry,
                geo,
                now,
                camera.altitude_km(),
                pal,
                bounds,
                &project_pt,
                &mut placed_labels,
                &mut anchor_mem,
            );
        }
    }

    // Priority 2: Always label ISS (ZARYA), plus passive callouts for Tiangong & Hubble when satellites are enabled!
    if config.layers.satellites {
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
                        bounds,
                        &mut placed_labels,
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
                            bounds,
                            &mut placed_labels,
                            &mut anchor_mem,
                        );
                    }
                }
            }
        }
    }

    // Priority 3: Zoom-Adaptive Regional / City / Local-Area Weather Badges (suppressed in Flight View!)
    if config.layers.weather_badges && !camera.view_mode.is_flight_view() {
        let alt_km = camera.altitude_km();
        let (focus_lat, focus_lon) = camera.focus_lat_lon();
        let fallback_pts;
        let points: &[crate::feeds::weather::RegionalWeatherPoint] = if alt_km > 7_500.0 {
            if !telemetry.global_weather.zone_badges.is_empty() {
                &telemetry.global_weather.zone_badges
            } else {
                fallback_pts = crate::feeds::weather::synthesize_regional_badges_fallback(
                    focus_lat,
                    focus_lon,
                    alt_km,
                    &telemetry.weather_stations,
                    &telemetry.global_weather,
                );
                &fallback_pts
            }
        } else if !telemetry.regional_weather.is_empty() {
            &telemetry.regional_weather
        } else {
            fallback_pts = crate::feeds::weather::synthesize_regional_badges_fallback(
                focus_lat,
                focus_lon,
                alt_km,
                &telemetry.weather_stations,
                &telemetry.global_weather,
            );
            if !fallback_pts.is_empty() {
                &fallback_pts
            } else {
                &telemetry.global_weather.zone_badges
            }
        };

        // Stable priority order (by name, not pan-sensitive distance) so badges never randomly pop in/out while panning
        let mut sorted_indices: Vec<usize> = (0..points.len()).collect();
        sorted_indices.sort_by(|&a, &b| {
            let pa = &points[a];
            let pb = &points[b];
            pa.tier
                .cmp(&pb.tier)
                .then_with(|| pa.name.cmp(&pb.name))
        });

        let loose_bounds = bounds.expand(18.0_f32);
        for idx in sorted_indices {
            let pt = &points[idx];
            let g = geodetic_to_world_vec3(pt.lat_deg, pt.lon_deg, 4_700.0);
            let f = geodetic_to_flat_vec2(pt.lat_deg, pt.lon_deg);
            let Some(center) = project_pt(g, f) else {
                continue;
            };
            let Some((val_str, pill_col)) = format_weather_badge_value(pt, config.weather_metric) else {
                continue;
            };

            let name_sz_font = if alt_km > 7_500.0 { 8.5_f32 } else { 9.5_f32 };
            let name_txt = truncate_label(&pt.name, 16);
            let name_galley = painter.layout_no_wrap(
                name_txt.clone(),
                FontId::monospace(name_sz_font),
                Color32::from_rgb(235, 245, 250),
            );
            let val_galley = painter.layout_no_wrap(
                val_str,
                FontId::monospace(9.5_f32),
                Color32::from_rgb(6, 12, 16),
            );

            let pill_pad = Vec2::new(5.5_f32, 1.5_f32);
            let pill_sz = val_galley.size() + pill_pad * 2.0_f32;
            let name_sz = name_galley.size();
            let total_w = name_sz.x.max(pill_sz.x);
            let total_h = name_sz.y + 2.5_f32 + pill_sz.y;
            let total_rect = Rect::from_center_size(center, Vec2::new(total_w, total_h));
            if !loose_bounds.contains_rect(total_rect) {
                continue;
            }
            if placed_labels
                .iter()
                .any(|r| r.expand(5.5_f32).intersects(total_rect))
            {
                continue;
            }
            placed_labels.push(total_rect);

            // Crisp place name with subtle dark pill backing for legibility over bright Doppler radar
            let name_pos = Pos2::new(center.x - name_sz.x * 0.5_f32, total_rect.top());
            let name_bg = Rect::from_min_size(name_pos, name_sz).expand2(Vec2::new(3.0_f32, 0.5_f32));
            painter.rect_filled(
                name_bg,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(4, 9, 14, 155),
            );
            painter.galley(name_pos, name_galley, Color32::from_rgb(238, 246, 252));

            // Sleek tactical color-coded metric pill right below place name
            let pill_rect = Rect::from_min_size(
                Pos2::new(center.x - pill_sz.x * 0.5_f32, name_pos.y + name_sz.y + 2.5_f32),
                pill_sz,
            );
            painter.rect_filled(pill_rect, CornerRadius::same(3), pill_col);
            painter.rect_stroke(
                pill_rect,
                CornerRadius::same(3),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(4, 10, 14, 195)),
                StrokeKind::Inside,
            );
            painter.galley(
                pill_rect.min + pill_pad,
                val_galley,
                Color32::from_rgb(6, 12, 16),
            );
        }
    }

    // Priority 4: Progressive Non-Overlapping Cartographic Labels (Countries -> Oceans -> Capitals -> Regional Cities -> Vector Streets)
    if config.layers.map_labels {
        let alt_km = camera.altitude_km();
        let mut label_rects: Vec<Rect> = placed_labels.clone();
        let country_col = Color32::from_rgba_unmultiplied(
            pal.accent_bright.r(),
            pal.accent_bright.g(),
            pal.accent_bright.b(),
            215,
        );
        let ocean_col = Color32::from_rgba_unmultiplied(
            pal.info.r(),
            pal.info.g(),
            pal.info.b(),
            135,
        );
        let capital_col = Color32::from_rgba_unmultiplied(
            pal.text.r(),
            pal.text.g(),
            pal.text.b(),
            235,
        );
        let city_col = Color32::from_rgba_unmultiplied(
            pal.text.r(),
            pal.text.g(),
            pal.text.b(),
            205,
        );
        let street_col = Color32::from_rgba_unmultiplied(
            pal.accent_bright.r(),
            pal.accent_bright.g(),
            pal.accent_bright.b(),
            215,
        );

        let draw_map_label = |label_rects: &mut Vec<Rect>,
                              pos_globe: glam::Vec3,
                              pos_flat: glam::Vec2,
                              text: &str,
                              font_sz: f32,
                              col: Color32,
                              draw_dot: bool,
                              capsule_alpha: u8,
                              border_col: Option<Color32>| {
            let Some(pt) = project_pt(pos_globe, pos_flat) else {
                return;
            };
            let galley = painter.layout_no_wrap(text.to_string(), FontId::monospace(font_sz), col);
            let sz = galley.size();
            let pad = if capsule_alpha > 0 {
                Vec2::new(4.5_f32, 1.5_f32)
            } else {
                Vec2::ZERO
            };
            let box_sz = sz + pad * 2.0_f32;
            let base_y = pt.y - if draw_dot { 9.5 } else { 0.0 };
            // Smart 4-way candidate nudging so nearby badges never needlessly wipe out country/city names
            let candidates = if draw_dot {
                [
                    Pos2::new(pt.x, base_y),
                    Pos2::new(pt.x, pt.y + 10.5),
                    Pos2::new(pt.x + box_sz.x * 0.5 + 6.0, pt.y),
                    Pos2::new(pt.x - box_sz.x * 0.5 - 6.0, pt.y),
                ]
            } else {
                [
                    Pos2::new(pt.x, pt.y),
                    Pos2::new(pt.x, pt.y - 14.0),
                    Pos2::new(pt.x, pt.y + 14.0),
                    Pos2::new(pt.x + 20.0, pt.y),
                ]
            };

            let mut chosen_rect: Option<Rect> = None;
            for cand in candidates {
                let rect = Rect::from_center_size(cand, box_sz);
                if bounds.contains_rect(rect)
                    && !label_rects.iter().any(|r| r.expand(3.0_f32).intersects(rect))
                {
                    chosen_rect = Some(rect);
                    break;
                }
            }
            let Some(rect) = chosen_rect else {
                return;
            };
            label_rects.push(rect);
            if draw_dot {
                painter.circle_filled(pt, 2.4_f32, Color32::from_rgba_unmultiplied(2, 6, 10, 225));
                painter.circle_filled(pt, 1.5_f32, col);
            }
            if capsule_alpha > 0 {
                // Boost contrast over bright daytime satellite imagery so place labels stay razor-sharp
                let eff_alpha = if config.map_style.uses_satellite() {
                    capsule_alpha.max(212)
                } else {
                    capsule_alpha
                };
                painter.rect_filled(
                    rect,
                    CornerRadius::same(2),
                    Color32::from_rgba_unmultiplied(
                        pal.bg_deep.r(),
                        pal.bg_deep.g(),
                        pal.bg_deep.b(),
                        eff_alpha,
                    ),
                );
                if let Some(bc) = border_col {
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(2),
                        Stroke::new(0.8_f32, bc),
                        StrokeKind::Inside,
                    );
                } else if config.map_style.uses_satellite() {
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(2),
                        Stroke::new(0.7_f32, pal.border_dim),
                        StrokeKind::Inside,
                    );
                }
            } else {
                // Crisp dark halo for transparent maritime/sea labels
                let shadow_col = Color32::from_rgba_unmultiplied(2, 6, 10, 215);
                for offset in [
                    Vec2::new(-1.0, 0.0),
                    Vec2::new(1.0, 0.0),
                    Vec2::new(0.0, -1.0),
                    Vec2::new(0.0, 1.0),
                ] {
                    painter.galley(
                        rect.min + pad + offset,
                        painter.layout_no_wrap(
                            text.to_string(),
                            FontId::monospace(font_sz),
                            shadow_col,
                        ),
                        shadow_col,
                    );
                }
            }
            painter.galley(rect.min + pad, galley, col);
        };

        let subtle_city_border = Some(Color32::from_rgba_unmultiplied(
            pal.border_dim.r(),
            pal.border_dim.g(),
            pal.border_dim.b(),
            175,
        ));

        // Tier 0: Sovereign Countries (visible from orbit down to regional zoom, crisp & prominent)
        if alt_km > 900.0 {
            let country_sz = if alt_km > 10_000.0 {
                9.8_f32
            } else if alt_km > 4_000.0 {
                10.8_f32
            } else {
                11.4_f32
            };
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 0) {
                draw_map_label(
                    &mut label_rects,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    country_sz,
                    country_col,
                    false,
                    168,
                    None,
                );
            }
        }
        // Tier 4: Major Oceans & Seas (maritime/continental orientation)
        if alt_km > 1_300.0 {
            let sea_sz = if alt_km > 8_000.0 { 9.0_f32 } else { 9.8_f32 };
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 4) {
                draw_map_label(
                    &mut label_rects,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    sea_sz,
                    ocean_col,
                    false,
                    0,
                    None,
                );
            }
        }
        // Skip redundant city text when a live Regional Weather Badge already labels that exact city on screen
        let has_wx_badge = |city: &str| -> bool {
            config.layers.weather_badges
                && alt_km <= 7_500.0
                && telemetry
                    .regional_weather
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(city))
        };

        // Tier 1: Global Capitals & Megacities (< 12,500 km)
        if alt_km < 12_500.0 {
            let cap_sz = if alt_km > 5_000.0 { 9.4_f32 } else { 10.2_f32 };
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 1) {
                if has_wx_badge(lbl.name) {
                    continue;
                }
                draw_map_label(
                    &mut label_rects,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    cap_sz,
                    capital_col,
                    true,
                    198,
                    subtle_city_border,
                );
            }
        }
        // Tier 2: Major Regional Cities (< 6,200 km)
        if alt_km < 6_200.0 {
            let reg_sz = if alt_km > 3_500.0 { 8.9_f32 } else { 9.5_f32 };
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 2) {
                if has_wx_badge(lbl.name) {
                    continue;
                }
                draw_map_label(
                    &mut label_rects,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    reg_sz,
                    city_col,
                    true,
                    188,
                    None,
                );
            }
        }
        // Tier 3: Secondary Regional Cities (< 3,900 km — rich regional coverage right down to vector-tile handoff!)
        if alt_km < 3_900.0 {
            for lbl in geo.map_labels.iter().filter(|l| l.tier == 3) {
                if has_wx_badge(lbl.name) {
                    continue;
                }
                draw_map_label(
                    &mut label_rects,
                    glam::Vec3::from_array(lbl.pos_globe),
                    glam::Vec2::from_array(lbl.pos_flat),
                    lbl.name,
                    8.8_f32,
                    city_col,
                    true,
                    182,
                    None,
                );
            }
        }
        // Native GPU Vector Map Typography (Ordered: Aerodromes & Cities FIRST -> Highway Shields -> Suburbs/Streets,
        // all sharing unified `label_rects` collision tracking with high-contrast dark capsules so roads NEVER cut through names!)
        // Suppress overwhelming village, street & highway-shield clutter in Cockpit / Chase flight views!
        let in_flight_callouts = camera.view_mode.is_flight_view();
        if config.layers.street_detail && alt_km < 1_150.0 && telemetry.vector_scene.valid && !in_flight_callouts {
            use crate::feeds::vector_tiles::VectorLabelKind;
            // Pass 1: Aerodromes & Major Cities/Towns (highest readability priority — never stomped by highway shields!)
            for lbl in &telemetry.vector_scene.labels {
                if !matches!(lbl.kind, VectorLabelKind::Aerodrome | VectorLabelKind::Place) {
                    continue;
                }
                if lbl.kind == VectorLabelKind::Place && lbl.priority > 2 {
                    continue;
                }
                let g = geodetic_to_world_vec3(lbl.lat_deg, lbl.lon_deg, 3_600.0);
                let f = geodetic_to_flat_vec2(lbl.lat_deg, lbl.lon_deg);
                let Some(center) = project_pt(g, f) else { continue };
                match lbl.kind {
                    VectorLabelKind::Aerodrome => {
                        let txt = format!("✈ {}", lbl.text.to_ascii_uppercase());
                        let gal = painter.layout_no_wrap(txt, FontId::monospace(9.4_f32), pal.info);
                        let pad = Vec2::new(5.5_f32, 2.0_f32);
                        let rect = Rect::from_center_size(center, gal.size() + pad * 2.0_f32);
                        if bounds.contains_rect(rect)
                            && !label_rects.iter().any(|r| r.expand(4.5_f32).intersects(rect))
                        {
                            label_rects.push(rect);
                            placed_labels.push(rect);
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
                        if has_wx_badge(&lbl.text) {
                            continue;
                        }
                        let (sz, col, bdr) = if lbl.priority == 0 {
                            (11.2_f32, Color32::from_rgb(245, 252, 248), Some(pal.accent))
                        } else {
                            (10.0_f32, Color32::from_rgb(232, 245, 238), subtle_city_border)
                        };
                        draw_map_label(
                            &mut label_rects,
                            g,
                            f,
                            &lbl.text.to_ascii_uppercase(),
                            sz,
                            col,
                            false,
                            226,
                            bdr,
                        );
                    }
                    _ => {}
                }
            }

            // Pass 2: Highway Shields, Neighborhoods/Suburbs & Street Names (placed cleanly around Cities!)
            for lbl in &telemetry.vector_scene.labels {
                match lbl.kind {
                    VectorLabelKind::HighwayShield => {
                        if alt_km > 320.0 && lbl.priority > 1 {
                            continue;
                        }
                        let g = geodetic_to_world_vec3(lbl.lat_deg, lbl.lon_deg, 3_600.0);
                        let f = geodetic_to_flat_vec2(lbl.lat_deg, lbl.lon_deg);
                        let Some(center) = project_pt(g, f) else { continue };
                        let gal = painter.layout_no_wrap(
                            lbl.text.clone(),
                            FontId::monospace(8.6_f32),
                            pal.accent_bright,
                        );
                        let pad = Vec2::new(4.5_f32, 1.5_f32);
                        let rect = Rect::from_center_size(center, gal.size() + pad * 2.0_f32);
                        if !bounds.contains_rect(rect)
                            || label_rects.iter().any(|r| r.expand(5.0_f32).intersects(rect))
                        {
                            continue;
                        }
                        label_rects.push(rect);
                        placed_labels.push(rect);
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
                    VectorLabelKind::Place if lbl.priority > 2 => {
                        let g = geodetic_to_world_vec3(lbl.lat_deg, lbl.lon_deg, 3_600.0);
                        let f = geodetic_to_flat_vec2(lbl.lat_deg, lbl.lon_deg);
                        draw_map_label(
                            &mut label_rects,
                            g,
                            f,
                            &lbl.text.to_ascii_uppercase(),
                            9.2_f32,
                            street_col,
                            false,
                            212,
                            None,
                        );
                    }
                    VectorLabelKind::StreetName if alt_km <= 18.0 => {
                        let g = geodetic_to_world_vec3(lbl.lat_deg, lbl.lon_deg, 3_600.0);
                        let f = geodetic_to_flat_vec2(lbl.lat_deg, lbl.lon_deg);
                        draw_map_label(
                            &mut label_rects,
                            g,
                            f,
                            &lbl.text,
                            8.8_f32,
                            pal.text,
                            false,
                            198,
                            None,
                        );
                    }
                    _ => {}
                }
            }
        }
        // Fallback Photon Street Labels if vector scene has not loaded yet
        if config.layers.street_detail && alt_km < 250.0 && !telemetry.vector_scene.valid {
            for st in &telemetry.street_labels {
                let g = geodetic_to_world_vec3(st.lat_deg, st.lon_deg, 1_000.0);
                let f = geodetic_to_flat_vec2(st.lat_deg, st.lon_deg);
                draw_map_label(
                    &mut label_rects,
                    g,
                    f,
                    &st.name,
                    9.0_f32,
                    street_col,
                    true,
                    200,
                    None,
                );
            }
        }
    }

    // Priority 4a (Flight View Bonus): Legible In-World Nearby Aircraft Traffic & Overhead Satellites!
    if let Some(fp) = camera.flight_pose {
        let followed_icao = camera.view_mode.followed_aircraft();
        let draw_flight_tag = |placed: &mut Vec<Rect>,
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
            if !bounds.contains_rect(rect)
                || placed.iter().any(|r| r.expand(4.0_f32).intersects(rect))
            {
                return false;
            }
            placed.push(rect);
            // Crisp dark-haloed leader tick + reticle dot
            painter.circle_filled(pt, 3.2_f32, Color32::from_rgba_unmultiplied(4, 9, 14, 220));
            painter.circle_filled(pt, 2.0_f32, accent);
            painter.line_segment(
                [Pos2::new(pt.x + 3.0, pt.y), Pos2::new(rect.left(), pt.y)],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 175)),
            );
            painter.rect_filled(
                rect,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(6, 12, 18, 214),
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 155)),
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
            painter.galley(Pos2::new(tx, ty + 10.0), g2, Color32::from_rgb(218, 236, 245));
            true
        };

        // 1) Nearest visible airborne aircraft traffic (up to 8 crisp non-overlapping callouts)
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
                if placed_air >= 8 {
                    break;
                }
                if draw_flight_tag(&mut placed_labels, pt, col, &l1, &l2) {
                    placed_air += 1;
                }
            }
        }

        // 2) Visible overhead satellites & ISS passing across the stratosphere sky dome!
        if config.layers.satellites {
            let mut overhead_sats: Vec<(u8, f64, Pos2, String, String, Color32)> = Vec::new();
            for sat in &telemetry.satellites {
                if !sat.valid || !sat.category.is_enabled(&config.layers) {
                    continue;
                }
                let g = sat.world_pos.as_vec3();
                let f = geodetic_to_flat_vec2(sat.lat_deg, sat.lon_deg);
                let Some(pt) = project_pt(g, f) else { continue };
                // Keep overhead sky passes crisp (top 65% of viewport so they stay distinct from ground cities)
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
                if placed_sats >= 6 {
                    break;
                }
                if draw_flight_tag(&mut placed_labels, pt, col, &l1, &l2) {
                    placed_sats += 1;
                }
            }
        }
    }

    // Routine callout cap so the globe remains clean & unobstructed
    const MAX_ROUTINE_CALLOUTS: usize = 7;
    let mut routine_count: usize = 0;

    // Priority 4b: Crisp non-overlapping Finance Exchange & Central Bank badges (when Finance preset or zoomed in)
    if config.layers.financial_hubs
        && (config.active_preset == Some(LayerPreset::Finance) || camera.altitude_km() < 4_800.0)
    {
        let global_view = camera.altitude_km() > 6_500.0;
        for hub in &telemetry.financial_hubs {
            // At global scale, keep Europe & East Asia crisp by labeling exchanges first and revealing central banks on zoom-in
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
            if !bounds.contains_rect(rect)
                || placed_labels
                    .iter()
                    .any(|r| r.expand(clearance).intersects(rect))
            {
                continue;
            }
            placed_labels.push(rect);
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

    // Priority 4c: Crisp Nuclear & Mega-Power Reactor badges (when Energy preset or zoomed < 4,000 km)
    if (config.layers.nuclear_reactors || config.layers.power_plants)
        && (config.active_preset == Some(LayerPreset::Energy) || camera.altitude_km() < 3_800.0)
    {
        for plant in &telemetry.power_plants {
            let is_nuc = plant.kind == crate::feeds::global_intel::PowerPlantKind::Nuclear;
            if (is_nuc && !config.layers.nuclear_reactors)
                || (!is_nuc && !config.layers.power_plants)
            {
                continue;
            }
            // At global scale in Energy preset, label flagship gigawatt facilities (>= 3,000 MW)
            if camera.altitude_km() > 4_500.0 && plant.capacity_mw < 3_200 {
                continue;
            }
            let g = geodetic_to_world_vec3(plant.lat_deg, plant.lon_deg, 4_750.0);
            let f = geodetic_to_flat_vec2(plant.lat_deg, plant.lon_deg);
            let Some(center) = project_pt(g, f) else { continue };
            let gw = plant.capacity_mw as f32 / 1000.0;
            let lbl = if is_nuc {
                format!("{} · {:.1}GW", truncate_label(&plant.name, 13), gw)
            } else {
                format!("{} · {:.1}GW", truncate_label(&plant.name, 13), gw)
            };
            let pill_col = match plant.kind {
                crate::feeds::global_intel::PowerPlantKind::Nuclear => Color32::from_rgb(186, 245, 72),
                crate::feeds::global_intel::PowerPlantKind::Hydro => Color32::from_rgb(76, 224, 250),
                crate::feeds::global_intel::PowerPlantKind::Solar => Color32::from_rgb(252, 214, 78),
                crate::feeds::global_intel::PowerPlantKind::Wind => Color32::from_rgb(92, 245, 162),
                crate::feeds::global_intel::PowerPlantKind::LngOilGas => Color32::from_rgb(252, 152, 74),
            };
            let g_val = painter.layout_no_wrap(
                lbl,
                FontId::monospace(8.0_f32),
                Color32::from_rgb(8, 14, 18),
            );
            let pad = Vec2::new(4.0_f32, 1.0_f32);
            let sz = g_val.size() + pad * 2.0_f32;
            let rect = Rect::from_center_size(Pos2::new(center.x, center.y + 12.0_f32), sz);
            if !bounds.contains_rect(rect)
                || placed_labels.iter().any(|r| r.expand(4.0_f32).intersects(rect))
            {
                continue;
            }
            placed_labels.push(rect);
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
        && (config.active_preset == Some(LayerPreset::Orbital) || camera.altitude_km() > 8_500.0)
    {
        for neo in &telemetry.near_earth_objects {
            let g = geodetic_to_world_vec3(neo.lat_deg, neo.lon_deg, 1_650_000.0);
            let f = geodetic_to_flat_vec2(neo.lat_deg, neo.lon_deg);
            let Some(center) = project_pt(g, f) else { continue };
            let prefix = if neo.hazardous { "PHA" } else { "NEO" };
            let clean_name = neo.name.trim_matches(|c| c == '(' || c == ')');
            let lbl = format!("{prefix} {} · {:.1} LD", truncate_label(clean_name, 11), neo.miss_distance_lunar);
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
            if !bounds.contains_rect(rect)
                || placed_labels.iter().any(|r| r.expand(6.0_f32).intersects(rect))
            {
                continue;
            }
            placed_labels.push(rect);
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
                    bounds,
                    &mut placed_labels,
                    &mut anchor_mem,
                ) {
                    routine_count += 1;
                }
            }
        }
    }

    // Priority 6: Up to 4 major M5.0+ earthquakes when config.layers.earthquakes is on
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
            let pos_globe = geodetic_to_world_vec3(q.lat_deg, q.lon_deg, 4_600.0_f64);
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
                    &format!("EQ:{}", q.id),
                    pal,
                    bounds,
                    &mut placed_labels,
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
                        bounds,
                        &mut placed_labels,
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

#[allow(clippy::too_many_arguments)]
fn draw_selected_target_callout<F>(
    painter: &Painter,
    target: &SelectedTarget,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    now: DateTime<Utc>,
    camera_alt_km: f64,
    pal: &HudPalette,
    bounds: Rect,
    project_pt: &F,
    placed_labels: &mut Vec<Rect>,
    anchor_mem: &mut HashMap<String, usize>,
) where
    F: Fn(glam::Vec3, glam::Vec2) -> Option<Pos2>,
{
    // Single shared WGS-84 world anchor for BOTH GPU corner brackets and HUD reticle (zero parallax!)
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
                Some(format!(
                    "{alt_str}  {spd_kt} kt  HDG {:03.0}°",
                    ac.heading_deg
                )),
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
            (
                8.0_f32,
                pal.net_col,
                truncate_label(&st.name, 22),
                Some(kind.to_string()),
            )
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
            let col = if r.usv_h >= 0.4 { pal.err } else if r.usv_h >= 0.25 { pal.warn } else { pal.ok };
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
            let col = if h.is_central_bank { pal.warn } else if open { pal.ok } else { pal.info };
            let st = if h.is_central_bank { "CENTRAL BANK" } else if open { "MARKET OPEN" } else { "MARKET CLOSED" };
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
                Some(format!("{} networks · {} IXPs · {}", d.net_count, d.ix_count, d.city)),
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
                Some(format!("{:.1} LD · {:.0}m · {:.1} km/s", n.miss_distance_lunar, n.diameter_m_max, n.velocity_kms)),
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
        bounds,
        placed_labels,
        anchor_mem,
    );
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

/// Pure, unit-tested callout placement solver with temporal anchor hysteresis.
/// Preserves the previously chosen quadrant `(0..4)` as long as it remains inside `bounds`
/// and free of collisions with higher-priority labels, eliminating scroll-out/scroll-in bounce.
pub(crate) fn select_callout_rect_with_hysteresis(
    center: Pos2,
    radius: f32,
    box_size: Vec2,
    bounds: Rect,
    placed_labels: &[Rect],
    prev_quadrant: Option<usize>,
    force_place: bool,
) -> Option<(Rect, usize)> {
    let raw_candidates = [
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

    let clamp_rect = |origin: Pos2| -> Rect {
        Rect::from_min_size(
            Pos2::new(
                origin.x.clamp(
                    bounds.left(),
                    (bounds.right() - box_size.x).max(bounds.left()),
                ),
                origin.y.clamp(
                    bounds.top(),
                    (bounds.bottom() - box_size.y).max(bounds.top()),
                ),
            ),
            box_size,
        )
    };

    let collides = |r: Rect| -> bool {
        placed_labels
            .iter()
            .any(|existing| existing.expand(3.0_f32).intersects(r))
    };

    // Build priority order: previously anchored quadrant FIRST, then natural order 0..4
    let mut order = [0usize, 1, 2, 3];
    if let Some(prev) = prev_quadrant.filter(|&i| i < 4) {
        order[0] = prev;
        let mut slot = 1;
        for idx in 0..4 {
            if idx != prev {
                order[slot] = idx;
                slot += 1;
            }
        }
    }

    // Pass 1: Prefer an unclipped candidate (within 4pt tolerance) that doesn't collide
    let loose_bounds = bounds.expand(4.0_f32);
    for idx in order {
        let raw_r = Rect::from_min_size(raw_candidates[idx], box_size);
        if loose_bounds.contains_rect(raw_r) {
            let clamped = clamp_rect(raw_candidates[idx]);
            if !collides(clamped) {
                return Some((clamped, idx));
            }
        }
    }

    // Pass 2: Any clamped candidate that doesn't collide (keeping prev_quadrant first)
    for idx in order {
        let clamped = clamp_rect(raw_candidates[idx]);
        if !collides(clamped) {
            return Some((clamped, idx));
        }
    }

    // Pass 3: If force_place, stay on prev_quadrant (or 0) clamped cleanly inside bounds — never bounce!
    if force_place {
        let keep = prev_quadrant.filter(|&i| i < 4).unwrap_or(0);
        return Some((clamp_rect(raw_candidates[keep]), keep));
    }

    None
}

/// Draw a tactical reticle + leader line + monospace label box with temporal anchor hysteresis.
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
    anchor_key: &str,
    pal: &HudPalette,
    bounds: Rect,
    placed_labels: &mut Vec<Rect>,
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
        bounds,
        placed_labels,
        prev_quad,
        force_place,
    ) else {
        return false;
    };
    anchor_mem.insert(anchor_key.to_string(), chosen_quad);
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

                    // Graphics & Quality Settings Popover toggle ([GFX])
                    let gfx_open_id = Id::new("terra_gfx_popover_open");
                    let gfx_open = ctx.data_mut(|d| d.get_temp::<bool>(gfx_open_id).unwrap_or(false));
                    let gfx_pill = Button::new(
                        RichText::new("[GFX]")
                            .font(FontId::monospace(9.8_f32))
                            .color(if gfx_open {
                                pal.accent_bright
                            } else {
                                pal.text
                            })
                            .strong(),
                    )
                    .fill(if gfx_open { pal.bg_active } else { pal.bg_deep })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if gfx_open { pal.accent } else { pal.border },
                    ))
                    .corner_radius(CornerRadius::same(1))
                    .min_size(Vec2::new(0.0_f32, 18.0_f32));
                    if ui
                        .add(gfx_pill)
                        .on_hover_text("Graphics & Quality Settings (Preset, 4x MSAA, GPU CAD, 3D Buildings, Bloom)")
                        .clicked()
                    {
                        ctx.data_mut(|d| d.insert_temp(gfx_open_id, !gfx_open));
                    }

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

                    // Clickable Map Surface Style Pill [MAP | SAT | HYB] (F7)
                    let style_pill = Button::new(
                        RichText::new(format!("{} [F7]", config.map_style.label()))
                            .font(FontId::monospace(10.0_f32))
                            .color(if config.map_style.uses_satellite() {
                                pal.accent_bright
                            } else {
                                pal.text
                            })
                            .strong(),
                    )
                    .fill(if config.map_style.uses_satellite() {
                        pal.bg_active
                    } else {
                        pal.bg_deep
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if config.map_style.uses_satellite() {
                            pal.accent
                        } else {
                            pal.border
                        },
                    ))
                    .corner_radius(CornerRadius::same(1))
                    .min_size(Vec2::new(0.0_f32, 18.0_f32));
                    if ui
                        .add(style_pill)
                        .on_hover_text("Cycle Surface Mode: MAP (Vector) -> SAT (Satellite) -> HYB (Satellite + Roads) [F7]")
                        .clicked()
                    {
                        let next = config.map_style.next();
                        config.map_style = next;
                        action.map_style_changed = Some(next);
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

                    // Multi-Provider Weather Aggregator quick trigger for camera center
                    let wx_pill = Button::new(
                        RichText::new("LOCAL WX")
                            .font(FontId::monospace(9.5_f32))
                            .color(pal.info)
                            .strong(),
                    )
                    .fill(pal.bg_deep)
                    .stroke(Stroke::new(1.0_f32, pal.info))
                    .corner_radius(CornerRadius::same(1))
                    .min_size(Vec2::new(0.0_f32, 18.0_f32));
                    if ui
                        .add(wx_pill)
                        .on_hover_text("Aggregate multi-provider weather (ECMWF, GFS, ICON, MET Norway, Local DWD/METAR/NDBC) at current view center")
                        .clicked()
                    {
                        let (flat, flon) = camera.focus_lat_lon();
                        action.query_weather = Some((
                            format!(
                                "{} {}",
                                format_lat_short(flat),
                                format_lon_short(flon)
                            ),
                            flat,
                            flon,
                        ));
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
// 4. LEFT 280pt COLLAPSIBLE CATEGORIZED LAYER BROWSER & 44pt ICON RAIL
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_left_layer_browser(
    ctx: &Context,
    config: &mut AppConfig,
    camera: &PlanetCamera,
    telemetry: &mut TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    now: DateTime<Utc>,
    hud_h: f32,
    action: &mut HudAction,
) {
    let active_preset = config.active_preset;
    let expand_group_id = Id::new("terra_rail_open_group");

    // Collapsed 44pt sleek vertical icon rail
    if config.left_browser_collapsed {
        let space_on = config.layers.satellites
            || config.layers.orbits
            || config.layers.aurora
            || config.layers.dsn_beams
            || config.layers.launches;
        let air_sea_on = config.layers.aircraft
            || config.layers.military_aircraft
            || config.layers.ships
            || config.layers.military_ships;
        let wx_on = config.layers.weather_radar
            || config.layers.weather_clouds
            || config.layers.weather_badges
            || config.layers.severe_weather;
        let news_on = config.layers.news_events
            || config.layers.disasters
            || config.layers.earthquakes
            || config.layers.conflicts;
        let infra_on = config.layers.submarine_cables
            || config.layers.nuclear_reactors
            || config.layers.power_plants
            || config.layers.internet_outages;
        let gfx_open_id = Id::new("terra_gfx_popover_open");
        let gfx_open = ctx.data_mut(|d| d.get_temp::<bool>(gfx_open_id).unwrap_or(false));

        let rail_resp = Area::new(Id::new("terra_left_icon_rail"))
            .anchor(Align2::LEFT_TOP, Vec2::new(8.0_f32, 36.0_f32))
            .order(Order::Middle)
            .interactable(true)
            .show(ctx, |ui| {
                panel_frame_margin(config.theme, pal, Margin::symmetric(4, 6)).show(ui, |ui| {
                    // 36pt inner + 8pt horizontal margin = exact 44pt outer icon rail
                    ui.set_width(36.0_f32);
                    ui.spacing_mut().item_spacing.y = 5.0_f32;

                    let rail_btn = |ui: &mut Ui, glyph: &str, active: bool, accent: Color32, tip: &str| {
                        let btn = Button::new(
                            RichText::new(glyph)
                                .font(FontId::monospace(9.5_f32))
                                .color(if active { accent } else { pal.text_dim })
                                .strong(),
                        )
                        .fill(if active { pal.bg_active } else { pal.bg_deep })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if active { accent } else { pal.border_dim },
                        ))
                        .min_size(Vec2::new(34.0_f32, 26.0_f32));
                        ui.add(btn).on_hover_text(tip).clicked()
                    };

                    if rail_btn(ui, "»", true, pal.accent_bright, "Expand Layer Browser") {
                        config.left_browser_collapsed = false;
                        config.save_persisted();
                    }

                    draw_hsep(ui, pal);

                    let preset_tip = format!(
                        "Active Preset: {}\nClick to expand presets",
                        active_preset.map_or("CUSTOM", |p| p.label())
                    );
                    if rail_btn(ui, "PRE", active_preset.is_some(), pal.accent, &preset_tip) {
                        config.left_browser_collapsed = false;
                        config.save_persisted();
                    }

                    if rail_btn(ui, "SPC", space_on, pal.iss_col, "Space & Satellites") {
                        config.left_browser_collapsed = false;
                        config.save_persisted();
                        ctx.data_mut(|d| d.insert_temp(expand_group_id, Some("grp_space")));
                    }

                    if rail_btn(ui, "AIR", air_sea_on, pal.air_col, "Aviation & Maritime") {
                        config.left_browser_collapsed = false;
                        config.save_persisted();
                        ctx.data_mut(|d| d.insert_temp(expand_group_id, Some("grp_aviation_sea")));
                    }

                    if rail_btn(ui, "WX", wx_on, pal.info, "Weather & Seismic") {
                        config.left_browser_collapsed = false;
                        config.save_persisted();
                        ctx.data_mut(|d| d.insert_temp(expand_group_id, Some("grp_weather_seismic")));
                    }

                    if rail_btn(ui, "NWS", news_on, pal.warn, "Disasters, Hazards & World News") {
                        config.left_browser_collapsed = false;
                        config.save_persisted();
                        ctx.data_mut(|d| d.insert_temp(expand_group_id, Some("grp_disasters")));
                    }

                    if rail_btn(ui, "INF", infra_on, pal.net_col, "Energy, Power & Infrastructure") {
                        config.left_browser_collapsed = false;
                        config.save_persisted();
                        ctx.data_mut(|d| d.insert_temp(expand_group_id, Some("grp_internet_ew")));
                    }

                    draw_hsep(ui, pal);

                    if rail_btn(ui, "GFX", gfx_open, pal.accent_bright, "Graphics & Quality Settings") {
                        ctx.data_mut(|d| d.insert_temp(gfx_open_id, !gfx_open));
                    }
                });
            });

        let painter = ctx.layer_painter(rail_resp.response.layer_id);
        paint_panel_chrome(&painter, rail_resp.response.rect, config.theme, pal);
        return;
    }

    let bottom_reserve = 108.0_f32;
    let max_body_h = (hud_h - bottom_reserve).max(120.0_f32);

    // Track preset transitions so clicking WORLD NEWS / DEFENSE auto-opens DISASTERS & OSINT immediately
    let last_preset_id = Id::new("terra_last_browser_preset");
    let prev_preset = ctx.data_mut(|d| d.get_temp::<Option<LayerPreset>>(last_preset_id).flatten());
    let preset_changed = prev_preset != active_preset;
    if preset_changed {
        ctx.data_mut(|d| d.insert_temp(last_preset_id, active_preset));
    }
    let rail_target_group: Option<&'static str> =
        ctx.data_mut(|d| d.get_temp::<Option<&'static str>>(expand_group_id).flatten());
    if rail_target_group.is_some() {
        ctx.data_mut(|d| d.insert_temp(expand_group_id, Option::<&'static str>::None));
    }

    let area_resp = Area::new(Id::new("terra_left_layer_browser"))
        .anchor(Align2::LEFT_TOP, Vec2::new(8.0_f32, 36.0_f32))
        .order(Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            panel_frame(config.theme, pal).show(ui, |ui| {
                // 264pt inner + 16pt horizontal margin = clean 280pt outer panel width
                ui.set_width(264.0_f32);
                ui.spacing_mut().item_spacing.y = 5.0_f32;

                // Header + [−] Collapse to 44pt Rail Toggle
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SYS // LAYER BROWSER")
                            .font(FontId::monospace(11.0_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn = Button::new(
                            RichText::new("[−]")
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.text_dim),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE);
                        if ui
                            .add(btn)
                            .on_hover_text("Collapse to 44pt icon rail")
                            .clicked()
                        {
                            config.left_browser_collapsed = true;
                            config.save_persisted();
                        }
                    });
                });

                draw_hsep(ui, pal);

                // Symmetrical Preset Grid: full-width ALL LIVE top button + clean 2x6 grid for 12 specialized presets
                {
                    let all_active = active_preset == Some(LayerPreset::AllLive);
                    let all_btn = Button::new(
                        RichText::new(LayerPreset::AllLive.label())
                            .font(FontId::monospace(9.5_f32))
                            .color(if all_active {
                                pal.accent_bright
                            } else {
                                pal.text
                            })
                            .strong(),
                    )
                    .fill(if all_active { pal.bg_active } else { pal.bg_deep })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if all_active { pal.accent } else { pal.border_dim },
                    ))
                    .min_size(Vec2::new(264.0_f32, 18.5_f32));
                    if ui.add(all_btn).clicked() {
                        config.layers.apply_preset(LayerPreset::AllLive);
                        config.active_preset = Some(LayerPreset::AllLive);
                        action.preset_applied = Some(LayerPreset::AllLive);
                    }
                }

                Grid::new("terra_preset_grid")
                    .num_columns(2)
                    .spacing(Vec2::new(4.0_f32, 3.0_f32))
                    .show(ui, |ui| {
                        let btn_w = 130.0_f32;
                        for (i, &preset) in LayerPreset::ALL[1..].iter().enumerate() {
                            let is_active = active_preset == Some(preset);
                            let btn = Button::new(
                                RichText::new(preset.label())
                                    .font(FontId::monospace(9.2_f32))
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
                            .min_size(Vec2::new(btn_w, 17.5_f32));

                            if ui.add(btn).clicked() {
                                config.layers.apply_preset(preset);
                                config.active_preset = Some(preset);
                                if !config.layers.satellites {
                                    if matches!(telemetry.selected, Some(SelectedTarget::Satellite(_))) {
                                        telemetry.selected = None;
                                        telemetry.track_iss = false;
                                    }
                                }
                                action.preset_applied = Some(preset);
                            }
                            if i % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });

                draw_hsep(ui, pal);

                // 10 Collapsible Layer & Settings Groups
                let scroll_h = (max_body_h - 196.0_f32).max(240.0_f32);
                ScrollArea::vertical()
                    .id_salt("terra_left_layers_scroll")
                    .min_scrolled_height(scroll_h.min(540.0_f32))
                    .max_height(scroll_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0_f32;

                        // If rail icon requested a specific group, ensure its CollapsingState is open
                        if let Some(target_salt) = rail_target_group {
                            let gid = ui.make_persistent_id(target_salt);
                            let mut st = CollapsingState::load_with_default_open(ctx, gid, true);
                            st.set_open(true);
                            st.store(ctx);
                        }
                        if preset_changed
                            && matches!(active_preset, Some(LayerPreset::News | LayerPreset::Defense))
                        {
                            let gid = ui.make_persistent_id("grp_disasters");
                            let mut st = CollapsingState::load_with_default_open(ctx, gid, true);
                            st.set_open(true);
                            st.store(ctx);
                        }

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
                        .default_open(config.layers.satellites)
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

                            // Satellite Category Filter Chips (STN / SCI / MIL / WX / COM / GNSS / OBS)
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(3.0_f32, 3.0_f32);
                                sat_cat_chip(ui, "STN", &mut config.layers.sat_stations, pal.iss_col, pal);
                                sat_cat_chip(ui, "SCI", &mut config.layers.sat_science, pal.info, pal);
                                sat_cat_chip(ui, "MIL", &mut config.layers.sat_military, pal.err, pal);
                                sat_cat_chip(ui, "WX", &mut config.layers.sat_weather, pal.air_col, pal);
                                sat_cat_chip(ui, "COM", &mut config.layers.sat_comms, pal.dsn_col, pal);
                                sat_cat_chip(ui, "GNSS", &mut config.layers.sat_gnss, pal.warn, pal);
                                sat_cat_chip(ui, "OBS", &mut config.layers.sat_earth_obs, pal.ok, pal);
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
                            layer_feed_row_meta(
                                ui,
                                "Near-Earth Asteroids",
                                &mut config.layers.near_earth_objects,
                                &format!("{} NEO", telemetry.near_earth_objects.len()),
                                &telemetry.neo_meta,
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
                        let mil_air_cnt = telemetry.aircraft.iter().filter(|a| a.is_military).count();
                        let civil_air_cnt = telemetry.aircraft.len().saturating_sub(mil_air_cnt);
                        let mil_ship_cnt = telemetry
                            .ships
                            .values()
                            .filter(|s| s.category == ShipCategory::Military)
                            .count();
                        let fish_ship_cnt = telemetry
                            .ships
                            .values()
                            .filter(|s| s.category == ShipCategory::Fishing)
                            .count();
                        let civil_ship_cnt = telemetry
                            .ships
                            .len()
                            .saturating_sub(mil_ship_cnt + fish_ship_cnt);

                        let air_sea_hdr = format!(
                            "AVIATION & SEA  [{} AIR · {} MIL · {} AIS]",
                            telemetry.aircraft.len(),
                            mil_air_cnt,
                            telemetry.ships.len()
                        );
                        CollapsingHeader::new(
                            RichText::new(air_sea_hdr)
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_aviation_sea")
                        .default_open(
                            config.layers.aircraft
                                || config.layers.military_aircraft
                                || config.layers.ships
                                || config.layers.military_ships,
                        )
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            layer_feed_row_meta(
                                ui,
                                "Civil Aircraft",
                                &mut config.layers.aircraft,
                                &format_commas_u64(civil_air_cnt as u64),
                                &telemetry.air_meta,
                                now,
                                pal,
                            );
                            layer_feed_row(
                                ui,
                                "Military Air",
                                &mut config.layers.military_aircraft,
                                &format_commas_u64(mil_air_cnt as u64),
                                "MIL-ADSB",
                                pal.err,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "Merchant Ships",
                                &mut config.layers.ships,
                                &format_commas_u64(civil_ship_cnt as u64),
                                &telemetry.ship_meta,
                                now,
                                pal,
                            );
                            layer_feed_row(
                                ui,
                                "Naval / Mil Ships",
                                &mut config.layers.military_ships,
                                &format_commas_u64(mil_ship_cnt as u64),
                                "NAVAL",
                                pal.err,
                                pal,
                            );
                            layer_feed_row(
                                ui,
                                "Fishing Fleet",
                                &mut config.layers.fishing_ships,
                                &format_commas_u64(fish_ship_cnt as u64),
                                "FISHING",
                                pal.ok,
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
                        .default_open(matches!(
                            active_preset,
                            None
                                | Some(LayerPreset::AllLive)
                                | Some(LayerPreset::Weather)
                                | Some(LayerPreset::StormWatch)
                                | Some(LayerPreset::Seismic)
                        ))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            let radar_cnt = if telemetry.local_radar.valid && camera.altitude_km() < 3_000.0 {
                                match telemetry.local_radar.zoom {
                                    7 => "Z7 ULTRA",
                                    6 => "Z6 HI-RES",
                                    _ => "Z5 HI-RES",
                                }
                            } else if telemetry.global_sat_weather.has_imerg {
                                "GLOBAL+SAT"
                            } else {
                                "GLOBAL"
                            };
                            layer_feed_row_meta(
                                ui,
                                "Rain Radar",
                                &mut config.layers.weather_radar,
                                radar_cnt,
                                if telemetry.radar_meta.last_updated.is_some() {
                                    &telemetry.radar_meta
                                } else {
                                    &telemetry.sat_weather_meta
                                },
                                now,
                                pal,
                            );
                            let cloud_cnt = if telemetry.global_sat_weather.has_owm {
                                "OWM+SAT"
                            } else if telemetry.global_sat_weather.has_sat_clouds {
                                "SAT-IR+24x12"
                            } else {
                                "24x12"
                            };
                            let cloud_meta = if telemetry.global_sat_weather.has_owm
                                || (telemetry.global_weather_meta.status != crate::feeds::FeedStatus::Live
                                    && telemetry.sat_weather_meta.last_updated.is_some())
                            {
                                &telemetry.sat_weather_meta
                            } else {
                                &telemetry.global_weather_meta
                            };
                            layer_feed_row_meta(
                                ui,
                                "Cloud Cover",
                                &mut config.layers.weather_clouds,
                                cloud_cnt,
                                cloud_meta,
                                now,
                                pal,
                            );
                            layer_simple_row(
                                ui,
                                "Fog Density",
                                &mut config.layers.weather_fog,
                                Some("VIS/RH"),
                                pal,
                            );
                            layer_simple_row(
                                ui,
                                "Wind Streaks",
                                &mut config.layers.weather_wind,
                                Some("LIVE UV"),
                                pal,
                            );
                            let zoom_tier_tag = if camera.altitude_km() > 7_500.0 {
                                "ZONES"
                            } else if camera.altitude_km() > 1_200.0 {
                                "CITIES"
                            } else if camera.altitude_km() > 320.0 {
                                "LOCAL"
                            } else {
                                "PINPOINT"
                            };
                            layer_simple_row(
                                ui,
                                "Regional Badges",
                                &mut config.layers.weather_badges,
                                Some(zoom_tier_tag),
                                pal,
                            );

                            // Badge metric selector (Temp / Wind / AQI / Rain / Fog / Humidity)
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(3.0_f32, 3.0_f32);
                                ui.label(
                                    RichText::new("DATA:")
                                        .font(FontId::monospace(8.5_f32))
                                        .color(pal.text_dim),
                                );
                                for m in WeatherBadgeMetric::ALL {
                                    let active = config.weather_metric == m;
                                    let btn = Button::new(
                                        RichText::new(m.label())
                                            .font(FontId::monospace(8.5_f32))
                                            .color(if active { pal.accent_bright } else { pal.text_dim })
                                            .strong(),
                                    )
                                    .fill(if active { pal.bg_active } else { pal.bg_deep })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if active { pal.accent } else { pal.border_dim },
                                    ))
                                    .corner_radius(CornerRadius::same(1))
                                    .min_size(Vec2::new(30.0_f32, 16.0_f32));
                                    if ui.add(btn).clicked() {
                                        config.weather_metric = m;
                                    }
                                }
                            });

                            // Global heatmap overlay selector (Off / Temp / AQI / Wind)
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(3.0_f32, 3.0_f32);
                                ui.label(
                                    RichText::new("HEAT:")
                                        .font(FontId::monospace(8.5_f32))
                                        .color(pal.text_dim),
                                );
                                for hm in WeatherHeatmapMode::ALL {
                                    let active = config.weather_heatmap == hm;
                                    let btn = Button::new(
                                        RichText::new(hm.label())
                                            .font(FontId::monospace(8.5_f32))
                                            .color(if active { pal.accent_bright } else { pal.text_dim })
                                            .strong(),
                                    )
                                    .fill(if active { pal.bg_active } else { pal.bg_deep })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if active { pal.accent } else { pal.border_dim },
                                    ))
                                    .corner_radius(CornerRadius::same(1))
                                    .min_size(Vec2::new(38.0_f32, 16.0_f32));
                                    if ui.add(btn).clicked() {
                                        config.weather_heatmap = hm;
                                    }
                                }
                            });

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
                            layer_feed_row_meta(
                                ui,
                                "Surface METAR",
                                &mut config.layers.weather_stations,
                                &format_commas_u64(telemetry.weather_stations.len() as u64),
                                &telemetry.weather_stations_meta,
                                now,
                                pal,
                            );
                            if compact_toggle_btn(
                                ui,
                                "AGGREGATE VIEWPOINT WEATHER",
                                false,
                                244.0_f32,
                                pal,
                            ) {
                                let (flat, flon) = camera.focus_lat_lon();
                                action.query_weather = Some((
                                    format!(
                                        "{} {}",
                                        format_lat_short(flat),
                                        format_lon_short(flon)
                                    ),
                                    flat,
                                    flon,
                                ));
                            }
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
                            "DISASTERS & OSINT  [{} EVT · {} NEWS]",
                            telemetry.global_events.len(),
                            telemetry.news_items.len()
                        );
                        CollapsingHeader::new(
                            RichText::new(dis_hdr)
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_disasters")
                        .default_open(matches!(
                            active_preset,
                            Some(LayerPreset::News | LayerPreset::Defense)
                        ))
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
                            layer_feed_row_meta(
                                ui,
                                "Geolocated News",
                                &mut config.layers.news_events,
                                &format_commas_u64(telemetry.news_items.len() as u64),
                                &telemetry.news_meta,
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
                                "PeeringDB Datacenters",
                                &mut config.layers.datacenters,
                                &format_commas_u64(telemetry.datacenters.len() as u64),
                                &telemetry.datacenters_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "IODA+CF Outages",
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

                        // ---- 6b. POWER, ENERGY & RADIATION ----
                        let npp_cnt = telemetry
                            .power_plants
                            .iter()
                            .filter(|p| p.kind == crate::feeds::global_intel::PowerPlantKind::Nuclear)
                            .count();
                        let pwr_cnt = telemetry.power_plants.len().saturating_sub(npp_cnt);
                        CollapsingHeader::new(
                            RichText::new(format!(
                                "POWER & RADIATION  [{} NPP · {} RAD]",
                                npp_cnt,
                                telemetry.radiation_sensors.len()
                            ))
                            .font(FontId::monospace(9.5_f32))
                            .color(pal.accent_bright)
                            .strong(),
                        )
                        .id_salt("grp_power_energy")
                        .default_open(config.active_preset == Some(LayerPreset::Energy))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            layer_feed_row_meta(
                                ui,
                                "Nuclear Reactors",
                                &mut config.layers.nuclear_reactors,
                                &format!("{npp_cnt} NPP"),
                                &telemetry.energy_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "Mega Power & LNG",
                                &mut config.layers.power_plants,
                                &format!("{pwr_cnt} GW"),
                                &telemetry.energy_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "Safecast Radiation",
                                &mut config.layers.radiation_monitors,
                                &format_commas_u64(telemetry.radiation_sensors.len() as u64),
                                &telemetry.radiation_meta,
                                now,
                                pal,
                            );
                            layer_feed_row_meta(
                                ui,
                                "OpenAQ Air Sensors",
                                &mut config.layers.air_quality_stations,
                                &if telemetry.air_quality_stations.is_empty() {
                                    "KEY".to_string()
                                } else {
                                    format_commas_u64(telemetry.air_quality_stations.len() as u64)
                                },
                                &telemetry.openaq_meta,
                                now,
                                pal,
                            );
                        });

                        // ---- 6c. GLOBAL FINANCE & MACRO ----
                        let open_ex = telemetry
                            .financial_hubs
                            .iter()
                            .filter(|h| h.is_market_open(now))
                            .count();
                        CollapsingHeader::new(
                            RichText::new(format!(
                                "FINANCE & MACRO  [{open_ex} OPEN · {} HUBS]",
                                telemetry.financial_hubs.len()
                            ))
                            .font(FontId::monospace(9.5_f32))
                            .color(pal.accent_bright)
                            .strong(),
                        )
                        .id_salt("grp_finance_macro")
                        .default_open(config.active_preset == Some(LayerPreset::Finance))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0_f32;
                            layer_feed_row_meta(
                                ui,
                                "Exchanges & Banks",
                                &mut config.layers.financial_hubs,
                                &format!("{open_ex} OPEN"),
                                &telemetry.finance_meta,
                                now,
                                pal,
                            );
                            let m = &telemetry.macro_snapshot;
                            if m.gold_usd_oz.is_some()
                                || m.btc_usd.is_some()
                                || m.us_national_debt_trillions.is_some()
                            {
                                Frame::new()
                                    .fill(pal.bg_deep)
                                    .stroke(Stroke::new(1.0_f32, pal.border_dim))
                                    .corner_radius(CornerRadius::same(1))
                                    .inner_margin(Margin::symmetric(5, 3))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        let gold = m
                                            .gold_usd_oz
                                            .map(|v| format!("AU ${v:.0}"))
                                            .unwrap_or_else(|| "AU --".into());
                                        let btc = m
                                            .btc_usd
                                            .map(|v| format!("BTC ${:.1}k", v / 1000.0))
                                            .unwrap_or_else(|| "BTC --".into());
                                        let debt = m
                                            .us_national_debt_trillions
                                            .map(|v| format!("DEBT ${v:.2}T"))
                                            .unwrap_or_else(|| "DEBT --".into());
                                        ui.label(
                                            RichText::new(format!("{gold} · {btc} · {debt}"))
                                                .font(FontId::monospace(8.0_f32))
                                                .color(pal.warn),
                                        );
                                        if let (Some(eur), Some(gbp), Some(jpy)) = (
                                            m.fx_rates_vs_usd.get("EUR"),
                                            m.fx_rates_vs_usd.get("GBP"),
                                            m.fx_rates_vs_usd.get("JPY"),
                                        ) {
                                            ui.label(
                                                RichText::new(format!(
                                                    "USD: EUR {eur:.2} · GBP {gbp:.2} · JPY {jpy:.1}"
                                                ))
                                                .font(FontId::monospace(8.0_f32))
                                                .color(pal.text_dim),
                                            );
                                        }
                                        if m.brent_oil_usd.is_some() || m.us_10y_yield_pct.is_some() {
                                            let br = m
                                                .brent_oil_usd
                                                .map(|v| format!("BRENT ${v:.1}"))
                                                .unwrap_or_default();
                                            let y10 = m
                                                .us_10y_yield_pct
                                                .map(|v| format!("US10Y {v:.2}%"))
                                                .unwrap_or_default();
                                            ui.label(
                                                RichText::new(format!("{br}  {y10}").trim())
                                                    .font(FontId::monospace(8.0_f32))
                                                    .color(pal.info),
                                            );
                                        }
                                    });
                            }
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

                            // Surface Mode Selector: Vector / Satellite / Hybrid [F7]
                            ui.label(
                                RichText::new("SURFACE IMAGERY [F7]")
                                    .font(FontId::monospace(9.0_f32))
                                    .color(pal.text_dim),
                            );
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0_f32;
                                for style in MapStyle::ALL {
                                    let active = config.map_style == style;
                                    if compact_toggle_btn(ui, style.label(), active, 77.0_f32, pal)
                                        && !active
                                    {
                                        config.map_style = style;
                                        action.map_style_changed = Some(style);
                                    }
                                }
                            });
                            if config.map_style.uses_satellite() {
                                let mut esri = config.satellite_highres_esri;
                                if ui
                                    .checkbox(
                                        &mut esri,
                                        RichText::new("Esri Hi-Res z14-16 (client RAM only)")
                                            .font(FontId::monospace(8.5_f32))
                                            .color(pal.text_dim),
                                    )
                                    .on_hover_text(
                                        "Optional direct client-only Esri World Imagery for sub-meter close-up detail (never cached to disk or server)",
                                    )
                                    .changed()
                                {
                                    config.satellite_highres_esri = esri;
                                    action.satellite_highres_toggled = true;
                                }
                            }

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
                                    layer_chip(ui, "Map Labels", &mut config.layers.map_labels, w, pal);
                                    layer_chip(ui, "Streets <250k", &mut config.layers.street_detail, w, pal);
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

                        // ---- 8. API KEYS & RELAY (In-App Live Configuration + Direct Signup Links & Cost Badges) ----
                        let configured_keys = [
                            config.openweather_api_key.is_some(),
                            config.openwaters_api_key.is_some(),
                            config.nasa_api_key.is_some(),
                            config.nasa_firms_key.is_some(),
                            config.openaq_api_key.is_some(),
                            config.cloudflare_radar_token.is_some(),
                            config.fred_api_key.is_some(),
                            config.acled_api_key.is_some() && config.acled_email.is_some(),
                            config.argovis_api_key.is_some(),
                        ]
                        .iter()
                        .filter(|&&b| b)
                        .count();
                        CollapsingHeader::new(
                            RichText::new(format!("API KEYS & RELAY  [{configured_keys}/9]"))
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .id_salt("grp_api_keys")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 5.0_f32;
                            ui.label(
                                RichText::new("All keys are optional & free — saved locally & reload live:")
                                    .font(FontId::monospace(8.0_f32))
                                    .color(pal.text_dim),
                            );

                            for spec in API_KEY_SPECS {
                                match spec.id {
                                    "openweather" => draw_spec_key_card(
                                        ui,
                                        spec,
                                        ApiKeyField::OpenWeather,
                                        &mut config.openweather_api_key,
                                        None,
                                        pal,
                                        action,
                                    ),
                                    "openwaters" => draw_spec_key_card(
                                        ui,
                                        spec,
                                        ApiKeyField::OpenWaters,
                                        &mut config.openwaters_api_key,
                                        None,
                                        pal,
                                        action,
                                    ),
                                    "nasa_api" => draw_spec_key_card(
                                        ui,
                                        spec,
                                        ApiKeyField::NasaApi,
                                        &mut config.nasa_api_key,
                                        None,
                                        pal,
                                        action,
                                    ),
                                    "nasa_firms" => draw_spec_key_card(
                                        ui,
                                        spec,
                                        ApiKeyField::NasaFirms,
                                        &mut config.nasa_firms_key,
                                        None,
                                        pal,
                                        action,
                                    ),
                                    "openaq" => draw_spec_key_card(
                                        ui,
                                        spec,
                                        ApiKeyField::OpenAq,
                                        &mut config.openaq_api_key,
                                        None,
                                        pal,
                                        action,
                                    ),
                                    "cloudflare_radar" => draw_spec_key_card(
                                        ui,
                                        spec,
                                        ApiKeyField::CloudflareRadar,
                                        &mut config.cloudflare_radar_token,
                                        None,
                                        pal,
                                        action,
                                    ),
                                    "fred" => draw_spec_key_card(
                                        ui,
                                        spec,
                                        ApiKeyField::Fred,
                                        &mut config.fred_api_key,
                                        None,
                                        pal,
                                        action,
                                    ),
                                    "acled" => draw_spec_key_card(
                                        ui,
                                        spec,
                                        ApiKeyField::AcledKey,
                                        &mut config.acled_api_key,
                                        Some((
                                            "ACLED Email",
                                            ApiKeyField::AcledEmail,
                                            &mut config.acled_email,
                                        )),
                                        pal,
                                        action,
                                    ),
                                    "argovis" => draw_spec_key_card(
                                        ui,
                                        spec,
                                        ApiKeyField::Argovis,
                                        &mut config.argovis_api_key,
                                        None,
                                        pal,
                                        action,
                                    ),
                                    _ => {}
                                }
                            }

                            ui.separator();
                            draw_opt_key_input(
                                ui,
                                "Local Relay URL",
                                ApiKeyField::RelayUrl,
                                &mut config.relay_url,
                                false,
                                pal,
                                action,
                            );

                            if compact_toggle_btn(ui, "SAVE KEYS & RELOAD FEEDS", true, 244.0_f32, pal) {
                                action.reconnect_feeds = true;
                            }
                        });
                    });
            });
        });

    let painter = ctx.layer_painter(area_resp.response.layer_id);
    paint_panel_chrome(&painter, area_resp.response.rect, config.theme, pal);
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

fn draw_spec_key_card(
    ui: &mut Ui,
    spec: &crate::config::ApiKeySpec,
    field: ApiKeyField,
    slot: &mut Option<String>,
    extra_field: Option<(&str, ApiKeyField, &mut Option<String>)>,
    pal: &HudPalette,
    action: &mut HudAction,
) {
    let has_key = slot.is_some()
        && extra_field
            .as_ref()
            .map_or(true, |(_, _, extra)| extra.is_some());
    Frame::new()
        .fill(pal.bg_deep)
        .stroke(Stroke::new(
            1.0_f32,
            if has_key { pal.ok } else { pal.border_dim },
        ))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(5, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(spec.label)
                        .font(FontId::monospace(8.5_f32))
                        .color(if has_key { pal.accent_bright } else { pal.text })
                        .strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0_f32;
                    ui.hyperlink_to(
                        RichText::new("GET KEY ↗")
                            .font(FontId::monospace(7.5_f32))
                            .color(pal.info),
                        spec.signup_url,
                    )
                    .on_hover_text(format!("Open signup page:\n{}", spec.signup_url));
                    let cost_col = if spec.is_paid {
                        pal.warn
                    } else if spec.cost_badge.contains("LEGACY") {
                        pal.text_dim
                    } else {
                        pal.ok
                    };
                    draw_provenance_badge(ui, spec.cost_badge, cost_col);
                });
            });
            ui.label(
                RichText::new(spec.unlocks)
                    .font(FontId::monospace(7.5_f32))
                    .color(pal.text_dim),
            );
            draw_opt_key_input(ui, "API Key", field, slot, true, pal, action);
            if let Some((extra_lbl, extra_key_field, extra_slot)) = extra_field {
                draw_opt_key_input(ui, extra_lbl, extra_key_field, extra_slot, false, pal, action);
            }
        });
}

fn draw_opt_key_input(
    ui: &mut Ui,
    label: &str,
    field: ApiKeyField,
    slot: &mut Option<String>,
    is_secret: bool,
    pal: &HudPalette,
    action: &mut HudAction,
) {
    #[cfg(target_arch = "wasm32")]
    let _ = action;
    let mut buf = slot.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0_f32;
        ui.label(
            RichText::new(label)
                .font(FontId::monospace(8.5_f32))
                .color(pal.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0_f32;
            #[cfg(not(target_arch = "wasm32"))]
            {
                let paste_btn = Button::new(
                    RichText::new("PASTE")
                        .font(FontId::monospace(7.5_f32))
                        .color(pal.accent_bright),
                )
                .fill(pal.bg)
                .stroke(Stroke::new(1.0_f32, pal.border_dim))
                .corner_radius(CornerRadius::same(1));
                if ui
                    .add(paste_btn)
                    .on_hover_text("Paste from clipboard (Ctrl+V)")
                    .clicked()
                {
                    action.paste_key_field = Some(field);
                }
            }
            let te_w = ui.available_width().clamp(72.0_f32, 136.0_f32);
            let te = TextEdit::singleline(&mut buf)
                .id_salt(field.id_salt())
                .password(is_secret)
                .desired_width(te_w)
                .font(FontId::monospace(9.0_f32));
            let resp = ui.add(te);
            resp.context_menu(|ui| {
                #[cfg(not(target_arch = "wasm32"))]
                if ui.button("Paste").clicked() {
                    action.paste_key_field = Some(field);
                    ui.close_menu();
                }
                if ui.button("Clear").clicked() {
                    *slot = None;
                    ui.close_menu();
                }
            });
            if resp.changed() {
                *slot = crate::config::sanitize_pasted_key(&buf);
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

fn sat_cat_chip(ui: &mut Ui, label: &str, enabled: &mut bool, tint: Color32, pal: &HudPalette) {
    let btn = Button::new(
        RichText::new(label)
            .font(FontId::monospace(8.5_f32))
            .color(if *enabled { tint } else { pal.text_dim })
            .strong(),
    )
    .fill(if *enabled { pal.bg_active } else { pal.bg_deep })
    .stroke(Stroke::new(
        1.0_f32,
        if *enabled { tint } else { pal.border_dim },
    ))
    .corner_radius(CornerRadius::same(1))
    .min_size(Vec2::new(31.0_f32, 16.0_f32));
    if ui.add(btn).clicked() {
        *enabled = !*enabled;
    }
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
// 5. RIGHT 344pt CONTEXTUAL TARGET INSPECTOR (3D CAD Wireframe + Fixed CTA)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_right_target_inspector(
    ctx: &Context,
    theme: StyleTheme,
    camera: &PlanetCamera,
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

    let max_body_h = (hud_h - 168.0_f32).max(160.0_f32);
    let mut should_close = false;
    let mut open_dossier_clicked = false;
    let wf_model = crate::dossier::resolve_target_wireframe(&sel, telemetry);

    let area_resp = Area::new(Id::new("terra_right_inspector"))
        .anchor(Align2::RIGHT_TOP, Vec2::new(-8.0_f32, 35.0_f32))
        .order(Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            panel_frame(theme, pal).show(ui, |ui| {
                // 328pt inner + 16pt horizontal margin = Astra 6.3 spec 344pt outer panel width
                ui.set_width(328.0_f32);
                ui.spacing_mut().item_spacing.y = 5.0_f32;

                // Header with [FLY TO] and [×] Close
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(target_kind_header(&sel))
                            .font(FontId::monospace(10.5_f32))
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
                        .min_size(Vec2::new(22.0_f32, 18.0_f32));
                        if ui.add(close_btn).on_hover_text("Close inspector").clicked() {
                            should_close = true;
                        }

                        let fly_btn = Button::new(
                            RichText::new("[FLY TO]")
                                .font(FontId::monospace(9.2_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        )
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.accent))
                        .corner_radius(CornerRadius::same(1))
                        .min_size(Vec2::new(0.0_f32, 18.0_f32));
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
                    .min_scrolled_height(max_body_h.min(500.0_f32))
                    .max_height(max_body_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0_f32;
                        // Interactive real-world 3D CAD Wireframe Viewport (omitted for News so editorial leads)
                        if let Some(ref model) = wf_model {
                            crate::wireframe::draw_wireframe_viewport(
                                ui,
                                &format!("insp_{sel:?}"),
                                model,
                                pal,
                                theme,
                                telemetry.elapsed_sec,
                                Vec2::new(324.0_f32, 218.0_f32),
                                false,
                            );
                        }
                        draw_target_details(ui, &sel, camera, telemetry, geo, pal, now, action);
                    });

                draw_hsep(ui, pal);

                // Fixed bottom primary CTA button (outside scroll area per Astra 6.3 spec)
                let cta_label = if matches!(sel, SelectedTarget::NewsItem(_)) {
                    "OPEN FULL ARTICLE READER"
                } else {
                    "OPEN TECHNICAL DOSSIER"
                };
                let cta = Button::new(
                    RichText::new(cta_label)
                        .font(FontId::monospace(10.0_f32))
                        .color(pal.accent_bright)
                        .strong(),
                )
                .fill(pal.bg_active)
                .stroke(Stroke::new(1.0_f32, pal.accent))
                .corner_radius(CornerRadius::same(2))
                .min_size(Vec2::new(326.0_f32, 30.0_f32));
                if ui.add(cta).clicked() {
                    open_dossier_clicked = true;
                }
            });
        });

    if open_dossier_clicked {
        telemetry.dossier_open = true;
        if let SelectedTarget::NewsItem(ref news_id) = sel {
            action.fetch_news_detail = Some(news_id.clone());
        }
    }
    if should_close {
        telemetry.selected = None;
        telemetry.dossier_open = false;
        telemetry.track_iss = false;
    }

    let painter = ctx.layer_painter(area_resp.response.layer_id);
    paint_panel_chrome(&painter, area_resp.response.rect, theme, pal);
}

fn target_kind_header(sel: &SelectedTarget) -> &'static str {
    match sel {
        SelectedTarget::Satellite(_) => "TGT // ORBITAL SPACECRAFT",
        SelectedTarget::Aircraft(_) => "TGT // ADS-B AIRCRAFT",
        SelectedTarget::Ship(_) => "TGT // MARITIME AIS VESSEL",
        SelectedTarget::Station(_) => "TGT // NETWORK NODE",
        SelectedTarget::SubmarineCable(_) => "TGT // SUBSEA FIBER CABLE",
        SelectedTarget::Buoy(_) => "TGT // OCEAN BUOY",
        SelectedTarget::ArgoFloat(_) => "TGT // ARGO ROBOTIC FLOAT",
        SelectedTarget::Glider(_) => "TGT // UNDERWATER GLIDER",
        SelectedTarget::Earthquake(_) => "TGT // SEISMIC EVENT",
        SelectedTarget::GlobalEvent(_) => "TGT // GLOBAL HAZARD",
        SelectedTarget::WeatherWarning(_) => "TGT // SEVERE WEATHER",
        SelectedTarget::WeatherStation(_) => "TGT // MULTI-SRC WEATHER",
        SelectedTarget::WeatherPoint => "TGT // CONSENSUS WEATHER",
        SelectedTarget::InternetOutage(_) => "TGT // INTERNET OUTAGE",
        SelectedTarget::GpsJam(_) => "TGT // GNSS EW JAMMING",
        SelectedTarget::DsnDish(_) => "TGT // NASA DSN LINK",
        SelectedTarget::OrbitalLaunch(_) => "TGT // ORBITAL LAUNCH",
        SelectedTarget::NewsItem(_) => "TGT // GEOLOCATED NEWS",
        SelectedTarget::PowerPlant(_) => "TGT // POWER & REACTOR",
        SelectedTarget::RadiationSensor(_) => "TGT // RADIATION MONITOR",
        SelectedTarget::FinancialHub(_) => "TGT // GLOBAL FINANCE",
        SelectedTarget::Datacenter(_) => "TGT // PEERINGDB FACILITY",
        SelectedTarget::NearEarthObject(_) => "TGT // NEAR-EARTH ASTEROID",
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_target_details(
    ui: &mut Ui,
    sel: &SelectedTarget,
    camera: &PlanetCamera,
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
            let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == icao).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let enr = telemetry.aircraft_enrichment.get(&ac.icao24).cloned();
            let (lat, lon, alt_m) = ac.current_position(now);
            let callsign = if ac.callsign.is_empty() {
                ac.icao24.as_str()
            } else {
                ac.callsign.as_str()
            };
            let badge = if ac.is_military {
                "MILITARY"
            } else if ac.on_ground {
                "GROUND"
            } else {
                "AIRBORNE"
            };
            let badge_col = if ac.is_military { pal.err } else { pal.air_col };
            draw_inspector_title(ui, callsign, badge, badge_col, pal);

            let icao_type = enr
                .as_ref()
                .filter(|e| !e.icao_type.is_empty())
                .map(|e| e.icao_type.as_str())
                .unwrap_or(ac.aircraft_type.as_str());
            let spec = lookup_aircraft_spec(icao_type);
            let reg = enr
                .as_ref()
                .filter(|e| !e.registration.is_empty())
                .map(|e| e.registration.as_str())
                .unwrap_or(ac.registration.as_str());
            let owner = enr
                .as_ref()
                .filter(|e| !e.owner_operator.is_empty())
                .map(|e| e.owner_operator.as_str())
                .unwrap_or(ac.origin_country.as_str());
            let model_display = enr
                .as_ref()
                .filter(|e| !e.model.is_empty())
                .map(|e| {
                    if e.manufacturer.is_empty() {
                        e.model.clone()
                    } else {
                        format!("{} {}", e.manufacturer, e.model)
                    }
                })
                .or_else(|| spec.map(|s| s.model.to_string()))
                .unwrap_or_else(|| {
                    if icao_type.is_empty() {
                        "Unknown".to_string()
                    } else {
                        icao_type.to_string()
                    }
                });

            let alt_ft = (alt_m * 3.280_84_f64).round() as i64;
            let alt_metric = if ac.on_ground {
                "GND".to_string()
            } else {
                format!("{} ft", format_commas_i64(alt_ft))
            };
            let alt_detail = if ac.on_ground {
                "ON GROUND".to_string()
            } else {
                format!("{} ft ({:.0} m)", format_commas_i64(alt_ft), alt_m)
            };
            let spd_kt = ac.velocity_mps / 0.514_444_f64;
            let vs_fpm = (ac.vertical_rate_mps * 196.850_39_f64).round() as i64;
            crate::dossier::draw_primary_metric_strip(
                ui,
                &[
                    ("ALTITUDE", alt_metric, pal.accent_bright),
                    ("GND SPEED", format!("{:.0} kt", spd_kt), pal.ok),
                    ("TRACK", format!("{:03.0}°", ac.heading_deg), pal.info),
                ],
                pal,
            );
            // Cockpit View & 3D Skinned Chase Camera controls
            let in_cockpit = camera.view_mode == CameraViewMode::Cockpit(ac.icao24.clone());
            let in_chase = camera.view_mode == CameraViewMode::Chase(ac.icao24.clone());
            ui.add_space(4.0_f32);
            ui.columns(2, |cols| {
                let cockpit_btn = egui::Button::new(
                    RichText::new(if in_cockpit { "■ EXIT COCKPIT" } else { "✈ COCKPIT VIEW" })
                        .font(FontId::monospace(9.0_f32))
                        .strong()
                        .color(if in_cockpit { pal.bg_deep } else { pal.accent_bright }),
                )
                .fill(if in_cockpit { pal.accent_bright } else { pal.bg_active })
                .stroke(Stroke::new(1.0_f32, if in_cockpit { pal.accent_bright } else { pal.border }))
                .corner_radius(CornerRadius::same(2));
                if cols[0]
                    .add_sized(Vec2::new(cols[0].available_width(), 22.0_f32), cockpit_btn)
                    .clicked()
                {
                    action.set_camera_view = Some(if in_cockpit {
                        CameraViewMode::Orbital
                    } else {
                        CameraViewMode::Cockpit(ac.icao24.clone())
                    });
                }

                let chase_btn = egui::Button::new(
                    RichText::new(if in_chase { "■ EXIT CHASE" } else { "◎ CHASE CAM 3D" })
                        .font(FontId::monospace(9.0_f32))
                        .strong()
                        .color(if in_chase { pal.bg_deep } else { pal.info }),
                )
                .fill(if in_chase { pal.info } else { pal.bg_active })
                .stroke(Stroke::new(1.0_f32, if in_chase { pal.info } else { pal.border }))
                .corner_radius(CornerRadius::same(2));
                if cols[1]
                    .add_sized(Vec2::new(cols[1].available_width(), 22.0_f32), chase_btn)
                    .clicked()
                {
                    action.set_camera_view = Some(if in_chase {
                        CameraViewMode::Orbital
                    } else {
                        CameraViewMode::Chase(ac.icao24.clone())
                    });
                }
            });
            ui.add_space(4.0_f32);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "CALLSIGN", callsign, pal.accent_bright, pal);
                kv_row(ui, "ICAO24", &ac.icao24, pal.text, pal);
                if !reg.is_empty() {
                    kv_row(ui, "REG", reg, pal.accent_bright, pal);
                }
                kv_row(ui, "AIRCRAFT", &truncate_label(&model_display, 24), pal.text, pal);
                if !icao_type.is_empty() {
                    kv_row(ui, "ICAO TYPE", icao_type, pal.info, pal);
                }
                if let Some(sp) = spec {
                    kv_row(ui, "ROLE", &truncate_label(sp.role, 24), badge_col, pal);
                    kv_row(ui, "CAPACITY", sp.pax_estimate, pal.ok, pal);
                }
                if !owner.is_empty() {
                    kv_row(ui, "OPERATOR", &truncate_label(owner, 24), pal.text, pal);
                }
                if let Some(ref e) = enr {
                    if !e.route_str.is_empty() {
                        kv_row(ui, "ROUTE", &e.route_str, pal.iss_col, pal);
                    } else if e.loading {
                        kv_row(ui, "ENRICH", "QUERYING HEXDB...", pal.text_dim, pal);
                    }
                }
                kv_row(ui, "LATITUDE", &format_lat_deg(lat), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(lon), pal.text, pal);
                kv_row(
                    ui,
                    "ALTITUDE",
                    &alt_detail,
                    pal.accent_bright,
                    pal,
                );
                kv_row(ui, "GND SPEED", &format!("{:.0} kt", spd_kt), pal.text, pal);
                kv_row(ui, "HEADING", &format!("{:05.1}°", ac.heading_deg), pal.text, pal);
                kv_row(
                    ui,
                    "VERT SPEED",
                    &format!("{:+} fpm", vs_fpm),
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
                kv_row(
                    ui,
                    "FLIGHT PATH",
                    &format!("{} live pts + track", ac.trail.len()),
                    pal.info,
                    pal,
                );
                kv_row(ui, "SOURCE", ac.source, pal.info, pal);
            });
            if let Some(ref e) = enr {
                if !e.origin_name.is_empty() || !e.dest_name.is_empty() {
                    let route_detail = format!(
                        "FROM: {}\nTO:   {}",
                        if e.origin_name.is_empty() { &e.origin_icao } else { &e.origin_name },
                        if e.dest_name.is_empty() { &e.dest_icao } else { &e.dest_name },
                    );
                    draw_summary_box(ui, "PUBLIC ROUTE", &route_detail, pal);
                }
            }
        }
        SelectedTarget::Ship(mmsi) => {
            let Some(ship) = telemetry.ships.get(mmsi).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let (lat, lon) = ship.current_position(now);
            let cat_col = match ship.category {
                ShipCategory::Military => pal.err,
                ShipCategory::Fishing => pal.ok,
                _ => pal.ship_col,
            };
            draw_inspector_title(ui, &ship.name, ship.category.label(), cat_col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "NAME", &truncate_label(&ship.name, 22), pal.accent_bright, pal);
                kv_row(ui, "CLASS", ship.category.label(), cat_col, pal);
                kv_row(ui, "FLAG STATE", ship.flag_country, pal.info, pal);
                kv_row(ui, "MMSI", &ship.mmsi.to_string(), pal.text, pal);
                if let Some(imo) = ship.imo {
                    kv_row(ui, "IMO", &imo.to_string(), pal.text, pal);
                }
                if !ship.callsign.is_empty() {
                    kv_row(ui, "CALLSIGN", &ship.callsign, pal.text, pal);
                }
                if !ship.destination.is_empty() {
                    kv_row(ui, "DEST", &truncate_label(&ship.destination, 22), pal.iss_col, pal);
                }
                if let (Some(l), Some(b)) = (ship.length_m, ship.beam_m) {
                    kv_row(ui, "DIMENSIONS", &format!("{l}m × {b}m"), pal.text, pal);
                }
                if let Some(dr) = ship.draught_m {
                    kv_row(ui, "DRAUGHT", &format!("{dr:.1} m"), pal.text, pal);
                }
                kv_row(ui, "NAV STATUS", ship.nav_status_label(), pal.text, pal);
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

            // Show nearby submarine cables (clickable to inspect design capacity & redundancy!)
            let mut nearby: Vec<(usize, f64)> = geo
                .cables
                .iter()
                .enumerate()
                .map(|(ci, c)| {
                    let dlat = c.anchor_lat - st.lat;
                    let dlon = (c.anchor_lon - st.lon) * st.lat.to_radians().cos().abs().max(0.2);
                    (ci, dlat * dlat + dlon * dlon)
                })
                .filter(|&(_, d2)| d2 < 225.0)
                .collect();
            nearby.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            nearby.truncate(5);
            if !nearby.is_empty() {
                draw_kv_box(ui, pal, |ui| {
                    ui.label(
                        RichText::new("NEARBY SUBSEA CABLES (CLICK)")
                            .font(FontId::monospace(8.5_f32))
                            .color(pal.text_dim),
                    );
                    for (ci, _) in nearby {
                        let cab = &geo.cables[ci];
                        let label = format!(
                            "{}  ({:.0} Tbps)",
                            truncate_label(&cab.name, 19),
                            cab.capacity_tbps
                        );
                        if compact_toggle_btn(ui, &label, false, 260.0_f32, pal) {
                            telemetry.selected = Some(SelectedTarget::SubmarineCable(ci));
                            action.fly_to = Some(SelectedTarget::SubmarineCable(ci));
                        }
                    }
                });
            }
        }
        SelectedTarget::SubmarineCable(idx) => {
            let Some(c) = geo.cables.get(*idx) else {
                draw_missing_target(ui, pal);
                return;
            };
            let cap_badge = if c.is_capacity_known {
                "VERIFIED SPEC"
            } else {
                "ESTIMATED"
            };
            let cap_col = if c.is_capacity_known { pal.ok } else { pal.net_col };
            draw_inspector_title(ui, &c.name, cap_badge, cap_col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "SYSTEM", &truncate_label(&c.name, 22), pal.accent_bright, pal);
                kv_row(
                    ui,
                    "CAPACITY",
                    &format!("{:.0} Tbps", c.capacity_tbps),
                    pal.accent_bright,
                    pal,
                );
                kv_row(
                    ui,
                    "EST. LOAD",
                    &format!("~{:.0} Tbps (peak ~45%)", c.capacity_tbps * 0.45),
                    pal.info,
                    pal,
                );
                kv_row(ui, "FIBER PAIRS", &format!("{} pairs", c.fiber_pairs), pal.text, pal);
                kv_row(
                    ui,
                    "ROUTE LEN",
                    &format!("{} km", format_commas_u64(c.length_km.round() as u64)),
                    pal.text,
                    pal,
                );
                kv_row(
                    ui,
                    "REDUNDANCY",
                    &format!("{} corridor peers", c.redundancy_peers),
                    if c.redundancy_peers >= 4 {
                        pal.ok
                    } else if c.redundancy_peers >= 2 {
                        pal.warn
                    } else {
                        pal.err
                    },
                    pal,
                );
                if c.rfs_year > 0 {
                    kv_row(ui, "RFS YEAR", &c.rfs_year.to_string(), pal.text, pal);
                }
                kv_row(ui, "OWNERS", &truncate_label(c.owners, 22), pal.text, pal);
                kv_row(ui, "ANCHOR LAT", &format_lat_deg(c.anchor_lat), pal.text_dim, pal);
                kv_row(ui, "ANCHOR LON", &format_lon_deg(c.anchor_lon), pal.text_dim, pal);
            });
            let resilience = if c.redundancy_peers >= 6 {
                "HIGH RESILIENCE: Dense multi-cable corridor with automatic BGP/DWDM rerouting."
            } else if c.redundancy_peers >= 2 {
                "MODERATE RESILIENCE: Limited parallel subsea fallback paths in corridor."
            } else {
                "SINGLE-CORRIDOR CHOKEPOINT: Cut here risks significant regional latency/outage."
            };
            draw_summary_box(ui, "FALLBACK & RESILIENCE", resilience, pal);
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
        SelectedTarget::WeatherStation(id) => {
            let st = telemetry.weather_stations.iter().find(|s| &s.icao_id == id).cloned();
            let agg = telemetry.selected_weather.clone();
            if let Some(ref w) = agg {
                draw_aggregated_weather_panel(ui, w, st.as_ref(), pal);
            } else if let Some(ref s) = st {
                draw_inspector_title(ui, &format!("{} ({})", s.name, s.icao_id), &s.flight_cat, pal.info, pal);
                draw_kv_box(ui, pal, |ui| {
                    kv_row(ui, "TEMP", &opt_fmt(s.temp_c, |v| format!("{v:.1} °C")), pal.accent_bright, pal);
                    kv_row(ui, "DEWPOINT", &opt_fmt(s.dewpoint_c, |v| format!("{v:.1} °C")), pal.text, pal);
                    kv_row(ui, "PRESSURE", &opt_fmt(s.pressure_hpa, |v| format!("{v:.1} hPa")), pal.text, pal);
                    kv_row(ui, "VISIBILITY", &opt_fmt(s.visibility_km, |v| format!("{v:.1} km")), pal.text, pal);
                });
                if !s.raw_metar.is_empty() {
                    draw_summary_box(ui, "RAW METAR", &s.raw_metar, pal);
                }
            } else {
                draw_missing_target(ui, pal);
            }
        }
        SelectedTarget::WeatherPoint => {
            if let Some(w) = telemetry.selected_weather.clone() {
                draw_aggregated_weather_panel(ui, &w, None, pal);
            } else {
                draw_missing_target(ui, pal);
            }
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
        SelectedTarget::GpsJam(hex) => {
            let Some(z) = telemetry.gps_jam_zones.iter().find(|z| &z.hex_id == hex).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let pct = z.bad_ratio * 100.0;
            let (sev, sev_col) = if pct >= 50.0 {
                ("HIGH JAMMING", pal.err)
            } else if pct >= 20.0 {
                ("MODERATE EW", pal.warn)
            } else {
                ("ELEVATED RF", pal.info)
            };
            draw_inspector_title(ui, &format!("H3 CELL {}", z.hex_id), sev, sev_col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "INTERFERENCE", &format!("{pct:.1}% DEGRADED"), sev_col, pal);
                kv_row(ui, "AFFECTED AC", &z.bad_count.to_string(), pal.err, pal);
                kv_row(ui, "CLEAN AC", &z.good_count.to_string(), pal.ok, pal);
                kv_row(ui, "H3 RES-4 HEX", &z.hex_id, pal.text, pal);
                kv_row(ui, "LATITUDE", &format_lat_deg(z.lat_deg), pal.text, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(z.lon_deg), pal.text, pal);
                kv_row(ui, "DATASET", &telemetry.gpsjam_meta.source, pal.info, pal);
            });
            draw_summary_box(
                ui,
                "ASSESSMENT",
                "GNSS navigation accuracy (NACp) degradation reported by airborne ADS-B transponders traversing this H3 hexagon — indicative of active RF jamming or spoofing.",
                pal,
            );
            draw_http_hyperlink(ui, "OPEN GPSJAM.ORG ↗", "https://gpsjam.org/", pal);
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
        SelectedTarget::NewsItem(id) => {
            let Some(n) = telemetry.news_items.iter().find(|n| &n.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let badge = if n.is_military_related {
                "MILITARY / DEFENSE"
            } else {
                "WORLD NEWS"
            };
            let badge_col = if n.is_military_related { pal.err } else { pal.warn };
            let corrob = crate::dossier::find_corroborating_news(&n, &telemetry.news_items);

            // Full unwrapped editorial headline (no 34-char truncation!)
            ui.horizontal_wrapped(|ui| {
                draw_provenance_badge(ui, badge, badge_col);
                draw_provenance_badge(
                    ui,
                    n.location_precision.label(),
                    match n.location_precision {
                        crate::feeds::events::LocationPrecision::Street
                        | crate::feeds::events::LocationPrecision::Landmark => pal.ok,
                        crate::feeds::events::LocationPrecision::City => pal.info,
                        _ => pal.text_dim,
                    },
                );
            });
            ui.label(
                RichText::new(&n.title)
                    .font(FontId::proportional(14.5_f32))
                    .color(pal.accent_bright)
                    .strong(),
            );
            crate::dossier::draw_primary_metric_strip(
                ui,
                &[
                    ("PUBLISHER", truncate_label(&n.source, 10), pal.info),
                    ("PUBLISHED", n.time_utc.format("%H:%M UTC").to_string(), pal.text),
                    ("SOURCES", format!("{} REPTS", corrob.len() + 1), pal.ok),
                ],
                pal,
            );
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "REGION", &n.region_label, pal.accent_bright, pal);
                if let Some(ref addr) = n.street_address {
                    kv_row(ui, "STREET PIN", &truncate_label(addr, 26), pal.ok, pal);
                }
                kv_row(
                    ui,
                    "DATE UTC",
                    &n.time_utc.format("%Y-%m-%d %H:%M UTC").to_string(),
                    pal.text,
                    pal,
                );
                kv_row(ui, "COORDS", &format!("{:.4}°, {:.4}°", n.lat_deg, n.lon_deg), pal.text_dim, pal);
            });
            if !n.summary.is_empty() {
                draw_summary_box(ui, "DISPATCH SUMMARY", &n.summary, pal);
            }
            if !corrob.is_empty() {
                let srcs: Vec<String> = corrob.iter().map(|c| c.source.clone()).collect();
                draw_summary_box(
                    ui,
                    "CORROBORATING FEEDS",
                    &format!("Also covered by: {} — click OPEN FULL ARTICLE READER to compare.", srcs.join(", ")),
                    pal,
                );
            }
            draw_http_hyperlink(ui, "OPEN EXTERNAL LINK ↗", &n.url, pal);
        }
        SelectedTarget::PowerPlant(id) => {
            let Some(p) = telemetry.power_plants.iter().find(|p| &p.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let is_nuc = p.kind == crate::feeds::global_intel::PowerPlantKind::Nuclear;
            let badge_col = if is_nuc {
                Color32::from_rgb(190, 255, 64)
            } else {
                pal.info
            };
            draw_inspector_title(ui, &p.name, p.kind.label(), badge_col, pal);
            crate::dossier::draw_primary_metric_strip(
                ui,
                &[
                    ("CAPACITY", format!("{:.2} GW", p.capacity_mw as f32 / 1000.0), pal.ok),
                    ("UNITS", format!("{}×", p.reactors_or_units), pal.accent_bright),
                    ("STATUS", truncate_label(&p.status.to_ascii_uppercase(), 10), pal.warn),
                ],
                pal,
            );
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "COUNTRY", &p.country, pal.accent_bright, pal);
                kv_row(ui, "NAMEPLATE", &format!("{} MWe", format_commas_u64(p.capacity_mw as u64)), pal.ok, pal);
                if is_nuc {
                    let prof = crate::dossier::nuclear_reactor_tech_profile(&p);
                    let mwt = (p.capacity_mw as f32 / prof.thermal_efficiency).round() as u64;
                    kv_row(ui, "DESIGN", prof.family, pal.info, pal);
                    kv_row(ui, "EST. THERMAL", &format!("~{} MWt", format_commas_u64(mwt)), pal.warn, pal);
                    kv_row(ui, "COOLANT", &truncate_label(prof.coolant, 24), pal.text, pal);
                }
                if let Some(ren) = p.live_renewable_pct {
                    kv_row(ui, "GRID RENEW %", &format!("{ren:.1}% (Energy-Charts)"), pal.ok, pal);
                }
                if let Some((sen, dist_km)) = crate::dossier::nearest_safecast_sensor(
                    p.lat_deg,
                    p.lon_deg,
                    &telemetry.radiation_sensors,
                ) {
                    kv_row(
                        ui,
                        "NEAREST RAD",
                        &format!("{:.3} µSv/h ({:.0} km)", sen.usv_h, dist_km),
                        if sen.usv_h >= 0.35 { pal.warn } else { pal.ok },
                        pal,
                    );
                }
                kv_row(ui, "COORDS", &format!("{:.4}°, {:.4}°", p.lat_deg, p.lon_deg), pal.text_dim, pal);
            });
        }
        SelectedTarget::RadiationSensor(id) => {
            let Some(r) = telemetry.radiation_sensors.iter().find(|r| &r.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let (status, col) = if r.usv_h >= 0.40 {
                ("ELEVATED", pal.err)
            } else if r.usv_h >= 0.25 {
                ("ABOVE BASE", pal.warn)
            } else {
                ("NORMAL BG", pal.ok)
            };
            draw_inspector_title(ui, &truncate_label(&r.location_name, 30), status, col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "DOSE RATE", &format!("{:.3} uSv/h", r.usv_h), col, pal);
                kv_row(ui, "RAW COUNTS", &format!("{:.1} CPM", r.cpm), pal.text, pal);
                kv_row(ui, "SOURCE", "Safecast CC0", pal.info, pal);
                kv_row(ui, "CAPTURED", &r.captured_utc.format("%Y-%m-%d %H:%M UTC").to_string(), pal.text_dim, pal);
                kv_row(ui, "LATITUDE", &format_lat_deg(r.lat_deg), pal.text_dim, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(r.lon_deg), pal.text_dim, pal);
            });
        }
        SelectedTarget::FinancialHub(id) => {
            let Some(h) = telemetry.financial_hubs.iter().find(|h| &h.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let open = h.is_market_open(now);
            let (badge, col) = if h.is_central_bank {
                ("CENTRAL BANK", pal.warn)
            } else if open {
                ("MARKET OPEN", pal.ok)
            } else {
                ("MARKET CLOSED", pal.text_dim)
            };
            draw_inspector_title(ui, &h.name, badge, col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "MIC / CODE", &h.mic, pal.accent_bright, pal);
                kv_row(ui, "CITY", &format!("{}, {}", h.city, h.country), pal.text, pal);
                kv_row(ui, "CURRENCY", &h.currency, pal.info, pal);
                if let Some(rate) = h.fx_per_usd {
                    kv_row(ui, "USD FX RATE", &format!("1 USD = {rate:.4} {}", h.currency), pal.ok, pal);
                }
                if !h.is_central_bank {
                    kv_row(ui, "SESSION UTC", &format!("{:02}:00 - {:02}:00 UTC", h.open_utc_h, h.close_utc_h), pal.text, pal);
                }
                kv_row(ui, "LATITUDE", &format_lat_deg(h.lat_deg), pal.text_dim, pal);
                kv_row(ui, "LONGITUDE", &format_lon_deg(h.lon_deg), pal.text_dim, pal);
            });
        }
        SelectedTarget::Datacenter(id) => {
            let Some(d) = telemetry.datacenters.iter().find(|d| &d.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            draw_inspector_title(ui, &d.name, "PEERINGDB", pal.net_col, pal);
            crate::dossier::draw_primary_metric_strip(
                ui,
                &[
                    ("NETWORKS", format_commas_u64(d.net_count as u64), pal.ok),
                    ("IXPs", format!("{}", d.ix_count), pal.info),
                    ("CARRIERS", format!("{}", d.carrier_count), pal.warn),
                ],
                pal,
            );
            draw_kv_box(ui, pal, |ui| {
                if !d.operator.is_empty() {
                    kv_row(ui, "OPERATOR", &truncate_label(&d.operator, 26), pal.accent_bright, pal);
                }
                kv_row(ui, "LOCATION", &format!("{}, {}", d.city, d.country), pal.text, pal);
                kv_row(ui, "COORDS", &format!("{:.4}°, {:.4}°", d.lat_deg, d.lon_deg), pal.text_dim, pal);
                kv_row(ui, "SOURCE", "PeeringDB Open API v2", pal.info, pal);
            });
        }
        SelectedTarget::NearEarthObject(id) => {
            let Some(n) = telemetry.near_earth_objects.iter().find(|n| &n.id == id).cloned() else {
                draw_missing_target(ui, pal);
                return;
            };
            let (badge, col) = if n.hazardous {
                ("POTENTIALLY HAZARDOUS", pal.err)
            } else {
                ("NASA NEOWS FLYBY", pal.warn)
            };
            draw_inspector_title(ui, &n.name, badge, col, pal);
            draw_kv_box(ui, pal, |ui| {
                kv_row(ui, "MAX DIAMETER", &format!("{:.0} m", n.diameter_m_max), pal.accent_bright, pal);
                kv_row(ui, "MISS DISTANCE", &format!("{:.2} Lunar Dist", n.miss_distance_lunar), col, pal);
                kv_row(ui, "REL VELOCITY", &format!("{:.2} km/s", n.velocity_kms), pal.info, pal);
                kv_row(ui, "APPROACH", &n.close_approach_utc, pal.text, pal);
                kv_row(ui, "SOURCE", "NASA JPL NeoWs", pal.text_dim, pal);
            });
        }
    }
}

fn draw_aggregated_weather_panel(
    ui: &mut Ui,
    w: &crate::feeds::weather::AggregatedWeather,
    metar_st: Option<&crate::feeds::weather::WeatherStation>,
    pal: &HudPalette,
) {
    let badge = if w.loading {
        "SYNCING...".to_string()
    } else {
        format!("{}% CONF · {} SRC", w.confidence_pct, w.providers.len())
    };
    let badge_col = if w.loading {
        pal.info
    } else if w.confidence_pct >= 80 {
        pal.ok
    } else if w.confidence_pct >= 60 {
        pal.warn
    } else {
        pal.err
    };
    draw_inspector_title(ui, &w.label, &badge, badge_col, pal);

    draw_kv_box(ui, pal, |ui| {
        kv_row(ui, "CONDITION", &truncate_label(&w.condition, 24), pal.accent_bright, pal);
        let temp_str = match (w.temp_c, w.temp_spread_c) {
            (Some(c), Some(sp)) => format!("{c:.1}°C ({:.0}°F) ±{sp:.1}°", c * 1.8 + 32.0),
            (Some(c), None) => format!("{c:.1}°C ({:.0}°F)", c * 1.8 + 32.0),
            _ => "N/A".to_string(),
        };
        kv_row(ui, "TEMP", &temp_str, pal.accent_bright, pal);
        if let Some(fl) = w.feels_like_c {
            kv_row(ui, "FEELS LIKE", &format!("{fl:.1}°C ({:.0}°F)", fl * 1.8 + 32.0), pal.text, pal);
        }
        if let Some(dp) = w.dewpoint_c {
            kv_row(ui, "DEWPOINT", &format!("{dp:.1}°C"), pal.text, pal);
        }
        if let Some(rh) = w.humidity_pct {
            kv_row(ui, "HUMIDITY", &format!("{rh:.0}%"), pal.info, pal);
        }
        if let Some(p) = w.pressure_hpa {
            kv_row(ui, "PRESSURE", &format!("{p:.1} hPa"), pal.text, pal);
        }
        if let Some(ws) = w.wind_speed_mps {
            let kt = ws / 0.514_444;
            let dir = w.wind_dir_deg.map(|d| format!("{d:03.0}°")).unwrap_or_else(|| "VRB".into());
            let gust = w
                .wind_gust_mps
                .map(|g| format!(" G{:.0}", g / 0.514_444))
                .unwrap_or_default();
            kv_row(ui, "WIND", &format!("{kt:.0}{gust} kt @ {dir}"), pal.text, pal);
        }
        if let Some(cl) = w.cloud_cover_pct {
            kv_row(ui, "CLOUDS", &format!("{cl:.0}%"), pal.text, pal);
        }
        if let Some(pr) = w.precip_mm_h {
            kv_row(
                ui,
                "PRECIP",
                &format!("{pr:.2} mm/h"),
                if pr > 0.2 { pal.warn } else { pal.text },
                pal,
            );
        }
        if let Some(vis) = w.visibility_km {
            kv_row(ui, "VISIBILITY", &format!("{vis:.1} km"), pal.text, pal);
        }
        kv_row(ui, "COORDS", &format!("{} {}", format_lat_short(w.lat_deg), format_lon_short(w.lon_deg)), pal.text_dim, pal);
    });

    // Air Quality & UV Index
    let aq = &w.air_quality;
    if aq.us_aqi.is_some() || aq.pm2_5.is_some() || aq.uv_index.is_some() {
        draw_kv_box(ui, pal, |ui| {
            ui.label(
                RichText::new("AIR QUALITY & UV (OPEN-METEO)")
                    .font(FontId::monospace(8.5_f32))
                    .color(pal.text_dim),
            );
            if let Some(aqi) = aq.us_aqi {
                let col = if aqi >= 150 { pal.err } else if aqi >= 100 { pal.warn } else { pal.ok };
                kv_row(ui, "US / EU AQI", &format!("{aqi} / {}", aq.eu_aqi.map(|v| v.to_string()).unwrap_or_else(|| "--".into())), col, pal);
            }
            if let Some(pm25) = aq.pm2_5 {
                let pm10_s = aq.pm10.map(|v| format!(" · PM10 {v:.0}")).unwrap_or_default();
                kv_row(ui, "PARTICULATES", &format!("PM2.5 {pm25:.1}{pm10_s} µg/m³"), pal.text, pal);
            }
            if let Some(uv) = aq.uv_index {
                let uv_col = if uv >= 8.0 { pal.err } else if uv >= 6.0 { pal.warn } else { pal.info };
                kv_row(ui, "UV INDEX", &format!("{uv:.1}"), uv_col, pal);
            }
        });
    }

    // Marine / Coastal Conditions
    let mar = &w.marine;
    if mar.wave_height_m.is_some() || mar.sea_surface_temp_c.is_some() {
        draw_kv_box(ui, pal, |ui| {
            ui.label(
                RichText::new("MARINE & COASTAL")
                    .font(FontId::monospace(8.5_f32))
                    .color(pal.text_dim),
            );
            if let Some(wh) = mar.wave_height_m {
                let per = mar.wave_period_s.map(|p| format!(" @ {p:.1}s")).unwrap_or_default();
                kv_row(ui, "SIGNIF WAVE", &format!("{wh:.2} m{per}"), pal.ocean_col, pal);
            }
            if let Some(sst) = mar.sea_surface_temp_c {
                kv_row(ui, "SEA TEMP", &format!("{sst:.1}°C"), pal.info, pal);
            }
        });
    }

    // Contributing Provider Comparison Table
    if !w.providers.is_empty() {
        draw_kv_box(ui, pal, |ui| {
            ui.label(
                RichText::new("PROVIDER CONSENSUS BREAKDOWN")
                    .font(FontId::monospace(8.5_f32))
                    .color(pal.text_dim),
            );
            for p in &w.providers {
                let t = p.temp_c.map(|v| format!("{v:.1}°C")).unwrap_or_else(|| "--".into());
                let wind = p
                    .wind_speed_mps
                    .map(|v| format!(" {:.0}kt", v / 0.514_444))
                    .unwrap_or_default();
                let col = if p.is_local_obs { pal.ok } else { pal.text };
                kv_row(ui, &truncate_label(&p.provider, 20), &format!("{t}{wind}"), col, pal);
            }
        });
    }

    // 5-Day Forecast
    if !w.daily_forecast.is_empty() {
        draw_kv_box(ui, pal, |ui| {
            ui.label(
                RichText::new("5-DAY FORECAST (UTC)")
                    .font(FontId::monospace(8.5_f32))
                    .color(pal.text_dim),
            );
            for d in &w.daily_forecast {
                let short_date = d.date.get(5..10).unwrap_or(&d.date);
                let rain = if d.precip_mm > 0.1 {
                    format!(" {:.1}mm", d.precip_mm)
                } else {
                    String::new()
                };
                kv_row(
                    ui,
                    &format!("{short_date} {}", truncate_label(&d.condition, 11)),
                    &format!("{:.0}..{:.0}°C{rain}", d.temp_min_c, d.temp_max_c),
                    pal.text,
                    pal,
                );
            }
        });
    }

    if let Some(st) = metar_st {
        if !st.raw_metar.is_empty() {
            draw_summary_box(ui, "RAW METAR", &st.raw_metar, pal);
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
                .font(FontId::monospace(10.0_f32))
                .color(pal.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(val)
                    .font(FontId::monospace(10.6_f32))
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
                    || config.layers.conflicts
                    || config.layers.news_events;
                if fkey_pill(ui, "[F5]", "EARTH", earth_on, pal) {
                    let next = !earth_on;
                    config.layers.earthquakes = next;
                    config.layers.lightning = next;
                    config.layers.severe_weather = next;
                    config.layers.disasters = next;
                    config.layers.thermal_firms = next;
                    config.layers.conflicts = next;
                    config.layers.news_events = next;
                }

                if fkey_pill(ui, "[F6]", "CRT", config.layers.crt_fx, pal) {
                    config.layers.crt_fx = !config.layers.crt_fx;
                }

                if fkey_pill(
                    ui,
                    "[F7]",
                    config.map_style.label(),
                    config.map_style.uses_satellite(),
                    pal,
                ) {
                    let next = config.map_style.next();
                    config.map_style = next;
                    action.map_style_changed = Some(next);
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

fn format_weather_badge_value(
    pt: &crate::feeds::weather::RegionalWeatherPoint,
    metric: WeatherBadgeMetric,
) -> Option<(String, Color32)> {
    match metric {
        WeatherBadgeMetric::Temp => {
            let t = pt.temp_c?;
            let col = if t <= -10.0 {
                Color32::from_rgb(138, 168, 255)
            } else if t <= 0.0 {
                Color32::from_rgb(88, 212, 255)
            } else if t <= 10.0 {
                Color32::from_rgb(84, 232, 224)
            } else if t <= 20.0 {
                Color32::from_rgb(92, 240, 164)
            } else if t <= 30.0 {
                Color32::from_rgb(255, 206, 86)
            } else {
                Color32::from_rgb(255, 108, 96)
            };
            Some((format!("{:.0}°", t.round()), col))
        }
        WeatherBadgeMetric::Wind => {
            let ws = pt.wind_speed_mps?;
            let kt = ws / 0.514_444;
            let col = if kt < 8.0 {
                Color32::from_rgb(96, 224, 216)
            } else if kt < 18.0 {
                Color32::from_rgb(104, 198, 255)
            } else if kt < 30.0 {
                Color32::from_rgb(245, 168, 86)
            } else {
                Color32::from_rgb(255, 92, 178)
            };
            Some((format!("{:.0}kt", kt.round()), col))
        }
        WeatherBadgeMetric::Aqi => {
            let aqi = pt.us_aqi?;
            let col = if aqi <= 50 {
                Color32::from_rgb(86, 236, 148)
            } else if aqi <= 100 {
                Color32::from_rgb(248, 224, 92)
            } else if aqi <= 150 {
                Color32::from_rgb(255, 152, 74)
            } else {
                Color32::from_rgb(255, 86, 104)
            };
            Some((format!("AQ{aqi}"), col))
        }
        WeatherBadgeMetric::Precip => {
            let pr = pt.precip_mm?;
            let col = if pr < 0.1 {
                Color32::from_rgb(122, 184, 214)
            } else if pr < 1.5 {
                Color32::from_rgb(84, 178, 255)
            } else if pr < 5.0 {
                Color32::from_rgb(174, 114, 255)
            } else {
                Color32::from_rgb(255, 96, 128)
            };
            Some((format!("{pr:.1}mm"), col))
        }
        WeatherBadgeMetric::FogVis => {
            let v = pt.visibility_km?;
            let col = if v < 1.5 {
                Color32::from_rgb(255, 162, 92)
            } else if v < 6.0 {
                Color32::from_rgb(242, 218, 134)
            } else {
                Color32::from_rgb(112, 232, 196)
            };
            Some((format!("{v:.0}km"), col))
        }
        WeatherBadgeMetric::Humidity => {
            let h = pt.humidity_pct?;
            let col = if h >= 85.0 {
                Color32::from_rgb(96, 196, 255)
            } else if h >= 55.0 {
                Color32::from_rgb(98, 236, 192)
            } else {
                Color32::from_rgb(248, 214, 116)
            };
            Some((format!("{h:.0}%"), col))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_flight_camera_hud(
    ctx: &Context,
    config: &mut AppConfig,
    camera: &PlanetCamera,
    telemetry: &TelemetryState,
    pal: &HudPalette,
    now: DateTime<Utc>,
    hud_w: f32,
    hud_h: f32,
    action: &mut HudAction,
) {
    let Some(icao) = camera.view_mode.followed_aircraft() else {
        return;
    };
    let is_cockpit = matches!(camera.view_mode, CameraViewMode::Cockpit(_));
    let ac = telemetry.aircraft.iter().find(|a| a.icao24 == icao);
    let (label, alt_ft_opt, vs_fpm, spd_kt, spd_kmh, hdg_deg, pitch_deg, roll_deg, lat_deg, lon_deg) =
        if let Some(ac) = ac {
            let kin = ac.current_kinematics(now);
            let name = if ac.callsign.is_empty() {
                ac.icao24.to_uppercase()
            } else if !ac.aircraft_type.is_empty() {
                format!("{} · {}", ac.callsign, ac.aircraft_type)
            } else {
                ac.callsign.clone()
            };
            let alt_ft = if ac.on_ground {
                None
            } else {
                Some((kin.alt_m * 3.280_84).round() as i64)
            };
            let vs = (ac.vertical_rate_mps * 196.850_4).round() as i64;
            let kt = (ac.velocity_mps / 0.514_444).round() as i64;
            let kmh = (ac.velocity_mps * 3.6).round() as i64;
            (
                name,
                alt_ft,
                vs,
                kt,
                kmh,
                kin.fuselage_heading_deg,
                kin.pitch_deg,
                kin.roll_deg,
                kin.lat_deg,
                kin.lon_deg,
            )
        } else {
            (icao.to_string(), None, 0, 0, 0, 0.0, 0.0, 0.0, 0.0, 0.0)
        };

    let look_yaw_deg = camera.look_yaw_rad.to_degrees();
    let look_pitch_deg = camera.look_pitch_rad.to_degrees();
    let view_hdg = (hdg_deg + look_yaw_deg).rem_euclid(360.0);

    let painter = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("terra_flight_hud_gfx")));
    let cx = hud_w * 0.5_f32;
    let cy = hud_h * 0.5_f32;
    let hud_col = Color32::from_rgba_unmultiplied(
        pal.accent_bright.r(),
        pal.accent_bright.g(),
        pal.accent_bright.b(),
        195,
    );
    let hud_dim = Color32::from_rgba_unmultiplied(
        pal.accent_bright.r(),
        pal.accent_bright.g(),
        pal.accent_bright.b(),
        115,
    );

    // 1. Top-Center Scrolling Compass Heading Tape (matching OSIRIS/EFIS glass cockpit look in theme palette)
    let tape_y = 46.0_f32;
    let tape_half_w = 152.0_f32;
    let px_per_deg = 2.6_f32;
    // Subtle dark strip backing for guaranteed readability against bright sky or satellite horizon
    let tape_bg = Rect::from_min_max(
        Pos2::new(cx - tape_half_w - 8.0, tape_y - 14.0),
        Pos2::new(cx + tape_half_w + 8.0, tape_y + 42.0),
    );
    painter.rect_filled(
        tape_bg,
        CornerRadius::same(3),
        Color32::from_rgba_unmultiplied(pal.bg_deep.r(), pal.bg_deep.g(), pal.bg_deep.b(), 145),
    );
    painter.line_segment(
        [
            Pos2::new(cx - tape_half_w, tape_y + 6.0),
            Pos2::new(cx + tape_half_w, tape_y + 6.0),
        ],
        Stroke::new(1.0_f32, hud_dim),
    );
    let base_tick = ((view_hdg / 5.0).floor() as i32) * 5;
    for step in -14..=14 {
        let deg_raw = base_tick + step * 5;
        let deg = deg_raw.rem_euclid(360);
        let mut diff = (deg_raw as f64) - view_hdg;
        if diff > 180.0 {
            diff -= 360.0;
        } else if diff < -180.0 {
            diff += 360.0;
        }
        let x = cx + (diff as f32) * px_per_deg;
        if (x - cx).abs() > tape_half_w - 4.0 {
            continue;
        }
        let edge_fade = (1.0 - ((x - cx).abs() / tape_half_w).powf(2.0)).clamp(0.15, 1.0);
        let alpha = (210.0 * edge_fade) as u8;
        let tick_col = Color32::from_rgba_unmultiplied(
            pal.accent_bright.r(),
            pal.accent_bright.g(),
            pal.accent_bright.b(),
            alpha,
        );
        let is_major = deg % 30 == 0;
        let is_med = deg % 10 == 0;
        let h_tick = if is_major {
            7.0_f32
        } else if is_med {
            4.5_f32
        } else {
            2.5_f32
        };
        painter.line_segment(
            [Pos2::new(x, tape_y + 6.0 - h_tick), Pos2::new(x, tape_y + 6.0)],
            Stroke::new(if is_major { 1.3_f32 } else { 0.9_f32 }, tick_col),
        );
        if is_major {
            let lbl = match deg {
                0 => "N".to_string(),
                90 => "E".to_string(),
                180 => "S".to_string(),
                270 => "W".to_string(),
                _ => format!("{:02}", deg / 10),
            };
            let lbl_col = if deg % 90 == 0 {
                Color32::from_rgba_unmultiplied(pal.warn.r(), pal.warn.g(), pal.warn.b(), alpha)
            } else {
                tick_col
            };
            painter.text(
                Pos2::new(x, tape_y - 6.0),
                Align2::CENTER_CENTER,
                lbl,
                FontId::monospace(if deg % 90 == 0 { 9.5_f32 } else { 8.5_f32 }),
                lbl_col,
            );
        }
    }
    // Center caret triangle
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(cx, tape_y + 7.5),
            Pos2::new(cx - 4.5, tape_y + 13.0),
            Pos2::new(cx + 4.5, tape_y + 13.0),
        ],
        hud_col,
        Stroke::NONE,
    ));
    // TRK + Coordinates + Callsign strip below caret
    let mode_short = if is_cockpit { "COCKPIT" } else { "CHASE 3D" };
    painter.text(
        Pos2::new(cx, tape_y + 21.0),
        Align2::CENTER_CENTER,
        format!("{mode_short} · {label} · TRK {:03.0}°", hdg_deg.rem_euclid(360.0)),
        FontId::monospace(9.5_f32),
        pal.accent_bright,
    );
    painter.text(
        Pos2::new(cx, tape_y + 33.0),
        Align2::CENTER_CENTER,
        format!("{}   {}", format_lat_deg(lat_deg), format_lon_deg(lon_deg)),
        FontId::monospace(8.2_f32),
        pal.text_dim,
    );
    if look_yaw_deg.abs() > 1.0 || look_pitch_deg.abs() > 1.0 {
        let h_dir = if look_yaw_deg >= 0.0 { "RIGHT" } else { "LEFT" };
        let v_dir = if look_pitch_deg >= 0.0 { "UP" } else { "DN" };
        let look_txt = format!(
            "LOOK {h_dir} {:.0}° · {v_dir} {:.0}°",
            look_yaw_deg.abs(),
            look_pitch_deg.abs()
        );
        let gal = painter.layout_no_wrap(look_txt, FontId::monospace(8.5_f32), pal.info);
        let pill = Rect::from_center_size(
            Pos2::new(cx, tape_y + 50.0),
            gal.size() + Vec2::new(10.0, 4.0),
        );
        painter.rect_filled(
            pill,
            CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(pal.bg_deep.r(), pal.bg_deep.g(), pal.bg_deep.b(), 205),
        );
        painter.rect_stroke(
            pill,
            CornerRadius::same(2),
            Stroke::new(1.0_f32, pal.info),
            StrokeKind::Inside,
        );
        painter.galley(pill.min + Vec2::new(5.0, 2.0), gal, pal.info);
    }

    // 2. Cockpit Center Glass Instruments (Horizon Line, Pitch Ladder, SPEED KT & ALT FT Boxes)
    if is_cockpit {
        let stroke = Stroke::new(1.3_f32, hud_col);
        let fine = Stroke::new(1.0_f32, hud_dim);
        let faint = Stroke::new(
            0.9_f32,
            Color32::from_rgba_unmultiplied(hud_col.r(), hud_col.g(), hud_col.b(), 65),
        );

        // Wide subtle horizon reference guides
        painter.line_segment([Pos2::new(cx - 260.0, cy), Pos2::new(cx - 130.0, cy)], faint);
        painter.line_segment([Pos2::new(cx + 130.0, cy), Pos2::new(cx + 260.0, cy)], faint);

        // Center aircraft boresight watermark (-v-)
        painter.line_segment([Pos2::new(cx - 22.0, cy), Pos2::new(cx - 8.0, cy)], stroke);
        painter.line_segment([Pos2::new(cx - 8.0, cy), Pos2::new(cx, cy + 7.0)], stroke);
        painter.line_segment([Pos2::new(cx, cy + 7.0), Pos2::new(cx + 8.0, cy)], stroke);
        painter.line_segment([Pos2::new(cx + 8.0, cy), Pos2::new(cx + 22.0, cy)], stroke);

        // Artificial horizon & pitch ladder tilted by bank angle
        let bank_rad = -(roll_deg as f32).to_radians();
        let pitch_px = (pitch_deg as f32).clamp(-20.0, 20.0) * 5.0_f32;
        let (sb, cb) = bank_rad.sin_cos();
        let rot = |dx: f32, dy: f32| {
            Pos2::new(cx + dx * cb - dy * sb, cy + pitch_px + dx * sb + dy * cb)
        };
        painter.line_segment([rot(-96.0, 0.0), rot(-34.0, 0.0)], fine);
        painter.line_segment([rot(34.0, 0.0), rot(96.0, 0.0)], fine);
        for &p_deg in &[-10.0_f32, -5.0, 5.0, 10.0] {
            let py = -p_deg * 5.0;
            let hw = if p_deg.abs() > 7.5 { 44.0 } else { 32.0 };
            painter.line_segment([rot(-hw, py), rot(-18.0, py)], fine);
            painter.line_segment([rot(18.0, py), rot(hw, py)], fine);
            if p_deg.abs() > 7.5 {
                let lbl = format!("{:+.0}", p_deg);
                painter.text(rot(-hw - 12.0, py), Align2::CENTER_CENTER, &lbl, FontId::monospace(8.0), hud_dim);
                painter.text(rot(hw + 12.0, py), Align2::CENTER_CENTER, &lbl, FontId::monospace(8.0), hud_dim);
            }
        }

        // Flanking Tactical Readout Boxes: Left SPEED KT & Right ALT FT (+ VS FPM)
        let box_offset_x = (hud_w * 0.145).clamp(112.0, 195.0);
        let draw_hud_box = |center_x: f32, hdr: &str, big: &str, sub: &str, accent: Color32| {
            let rect = Rect::from_center_size(Pos2::new(center_x, cy + 4.0), Vec2::new(88.0, 48.0));
            painter.rect_filled(
                rect,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(pal.bg_deep.r(), pal.bg_deep.g(), pal.bg_deep.b(), 196),
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 175)),
                StrokeKind::Inside,
            );
            painter.text(
                Pos2::new(rect.center().x, rect.top() + 8.5),
                Align2::CENTER_CENTER,
                hdr,
                FontId::monospace(7.8_f32),
                pal.text_dim,
            );
            painter.text(
                Pos2::new(rect.center().x, rect.top() + 24.0),
                Align2::CENTER_CENTER,
                big,
                FontId::monospace(13.5_f32),
                accent,
            );
            painter.text(
                Pos2::new(rect.center().x, rect.bottom() - 8.5),
                Align2::CENTER_CENTER,
                sub,
                FontId::monospace(8.0_f32),
                pal.text,
            );
        };

        draw_hud_box(
            cx - box_offset_x,
            "SPEED KT",
            &format!("{spd_kt}"),
            &format!("{spd_kmh} KM/H"),
            pal.accent_bright,
        );
        let alt_big = alt_ft_opt
            .map(format_commas_i64)
            .unwrap_or_else(|| "GND".to_string());
        let vs_sub = if alt_ft_opt.is_none() {
            "ON GROUND".to_string()
        } else if vs_fpm > 50 {
            format!("↑ {} FPM", format_commas_i64(vs_fpm))
        } else if vs_fpm < -50 {
            format!("↓ {} FPM", format_commas_i64(vs_fpm.abs()))
        } else {
            "LEVEL".to_string()
        };
        draw_hud_box(
            cx + box_offset_x,
            "ALT FT",
            &alt_big,
            &vs_sub,
            pal.info,
        );
    }

    // 3. Bottom-Center Flight Control Dock ([RESET LOOK] [MAP | SAT | HYB] [COCKPIT | CHASE 3D] [EXIT])
    Area::new(Id::new("terra_flight_camera_dock"))
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0_f32, -64.0_f32))
        .order(Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            Frame::new()
                .fill(Color32::from_rgba_unmultiplied(
                    pal.bg_deep.r(),
                    pal.bg_deep.g(),
                    pal.bg_deep.b(),
                    225,
                ))
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_cockpit { pal.accent } else { pal.info },
                ))
                .corner_radius(CornerRadius::same(2))
                .inner_margin(Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0_f32;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0_f32;

                            // Reset Look button
                            if ui
                                .add(
                                    Button::new(
                                        RichText::new("RESET LOOK")
                                            .font(FontId::monospace(8.5_f32))
                                            .color(pal.text),
                                    )
                                    .fill(pal.bg_deep)
                                    .stroke(Stroke::new(1.0_f32, pal.border_dim))
                                    .corner_radius(CornerRadius::same(1)),
                                )
                                .on_hover_text("Recenter cockpit / chase look angle [R]")
                                .clicked()
                            {
                                action.reset_flight_look = true;
                            }

                            draw_vsep(ui, pal);

                            // Instant Surface Style switcher: MAP | SAT | HYB
                            for style in MapStyle::ALL {
                                let active = config.map_style == style;
                                let lbl = match style {
                                    MapStyle::Vector => "MAP",
                                    MapStyle::Satellite => "SAT",
                                    MapStyle::Hybrid => "HYB",
                                };
                                if ui
                                    .add(
                                        Button::new(
                                            RichText::new(lbl)
                                                .font(FontId::monospace(8.5_f32))
                                                .strong()
                                                .color(if active {
                                                    pal.accent_bright
                                                } else {
                                                    pal.text_dim
                                                }),
                                        )
                                        .fill(if active { pal.bg_active } else { pal.bg_deep })
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            if active { pal.accent } else { pal.border_dim },
                                        ))
                                        .corner_radius(CornerRadius::same(1)),
                                    )
                                    .clicked()
                                    && !active
                                {
                                    config.map_style = style;
                                    action.map_style_changed = Some(style);
                                }
                            }

                            draw_vsep(ui, pal);

                            // Cockpit / Chase 3D switcher
                            let cockpit_btn = Button::new(
                                RichText::new("COCKPIT")
                                    .font(FontId::monospace(8.5_f32))
                                    .strong()
                                    .color(if is_cockpit { pal.accent_bright } else { pal.text_dim }),
                            )
                            .fill(if is_cockpit { pal.bg_active } else { pal.bg_deep })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if is_cockpit { pal.accent } else { pal.border_dim },
                            ))
                            .corner_radius(CornerRadius::same(1));
                            if ui.add(cockpit_btn).clicked() && !is_cockpit {
                                action.set_camera_view = Some(CameraViewMode::Cockpit(icao.to_string()));
                            }

                            let chase_btn = Button::new(
                                RichText::new("CHASE 3D")
                                    .font(FontId::monospace(8.5_f32))
                                    .strong()
                                    .color(if !is_cockpit { pal.info } else { pal.text_dim }),
                            )
                            .fill(if !is_cockpit { pal.bg_active } else { pal.bg_deep })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if !is_cockpit { pal.info } else { pal.border_dim },
                            ))
                            .corner_radius(CornerRadius::same(1));
                            if ui.add(chase_btn).clicked() && is_cockpit {
                                action.set_camera_view = Some(CameraViewMode::Chase(icao.to_string()));
                            }

                            draw_vsep(ui, pal);

                            // Exit to Orbital view
                            if ui
                                .add(
                                    Button::new(
                                        RichText::new("EXIT · ESC")
                                            .font(FontId::monospace(8.5_f32))
                                            .strong()
                                            .color(pal.warn),
                                    )
                                    .fill(pal.bg_active)
                                    .stroke(Stroke::new(1.0_f32, pal.warn))
                                    .corner_radius(CornerRadius::same(1)),
                                )
                                .clicked()
                            {
                                action.set_camera_view = Some(CameraViewMode::Orbital);
                            }
                        });
                        ui.label(
                            RichText::new("DRAG TO LOOK · SCROLL ZOOM (CHASE) · R RESET · C SWITCH · F7 MAP/SAT/HYB · ESC EXIT")
                                .font(FontId::monospace(7.5_f32))
                                .color(pal.text_dim),
                        );
                    });
                });
        });
}

/// Compact bottom-right satellite/vector imagery attribution & cache badge
/// (required by EOX / NASA GIBS / Esri / OpenStreetMap open imagery licenses, kept visible in Passive mode!).
fn draw_satellite_attribution(
    ctx: &Context,
    config: &AppConfig,
    telemetry: &TelemetryState,
    pal: &HudPalette,
    passive_mode: bool,
) {
    let text = if config.map_style.uses_satellite() {
        let attr = if !telemetry.sat_tiles.active_attribution.is_empty() {
            telemetry.sat_tiles.active_attribution.as_str()
        } else if config.satellite_highres_esri {
            "NASA GIBS · EOxCloudless · Esri"
        } else {
            "NASA GIBS · EOxCloudless 2025"
        };
        if passive_mode {
            format!("IMAGERY · {attr}")
        } else {
            let loaded = telemetry.sat_tiles.resident.len();
            let inflight = telemetry.sat_tiles.inflight.len();
            let status = if inflight > 0 {
                format!("{} · {loaded} TILES ({inflight}↓)", config.map_style.label())
            } else {
                format!("{} · {loaded} TILES", config.map_style.label())
            };
            format!("{status} · {attr}")
        }
    } else {
        "MAP DATA · © OpenStreetMap · OpenFreeMap".to_string()
    };
    let bottom_y = if passive_mode { -10.0_f32 } else { -58.0_f32 };
    Area::new(Id::new("terra_sat_attribution"))
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-10.0_f32, bottom_y))
        .order(Order::Middle)
        .interactable(false)
        .show(ctx, |ui| {
            let mut frame = panel_frame_margin(config.theme, pal, Margin::symmetric(6, 2));
            frame.fill = Color32::from_rgba_unmultiplied(
                pal.bg_deep.r(),
                pal.bg_deep.g(),
                pal.bg_deep.b(),
                188,
            );
            frame.stroke = Stroke::new(1.0_f32, pal.border_dim);
            frame.show(ui, |ui| {
                ui.label(
                    RichText::new(text)
                        .font(FontId::monospace(8.0_f32))
                        .color(pal.text_dim),
                );
            });
        });
}

/// Returns `true` if the user clicked `[DETAILS]` to promote the pinpoint banner to `SelectedTarget::WeatherPoint`.
fn draw_pinpoint_weather_banner(
    ctx: &Context,
    theme: StyleTheme,
    w: &crate::feeds::weather::AggregatedWeather,
    pal: &HudPalette,
    x_offset: f32,
    y_offset: f32,
) -> bool {
    let mut clicked_details = false;
    Area::new(Id::new("terra_pinpoint_wx_banner"))
        .anchor(Align2::CENTER_TOP, Vec2::new(x_offset, y_offset))
        .order(Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            let mut frame = panel_frame_margin(theme, pal, Margin::symmetric(10, 4));
            frame.stroke = Stroke::new(1.0_f32, pal.info);
            frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0_f32;
                        draw_provenance_badge(ui, "PINPOINT WX", pal.info);
                        ui.label(
                            RichText::new(truncate_label(&w.label, 22))
                                .font(FontId::monospace(10.0_f32))
                                .color(pal.accent_bright)
                                .strong(),
                        );
                        if let Some(t) = w.temp_c {
                            let sp = w.temp_spread_c.map(|s| format!(" ±{s:.1}°")).unwrap_or_default();
                            ui.label(
                                RichText::new(format!("{t:.1}°C{sp}"))
                                    .font(FontId::monospace(10.5_f32))
                                    .color(pal.ok)
                                    .strong(),
                            );
                        }
                        if let Some(ws) = w.wind_speed_mps {
                            ui.label(
                                RichText::new(format!("{:.0}kt", ws / 0.514_444))
                                    .font(FontId::monospace(9.5_f32))
                                    .color(pal.text),
                            );
                        }
                        if let Some(aqi) = w.air_quality.us_aqi {
                            ui.label(
                                RichText::new(format!("AQI {aqi}"))
                                    .font(FontId::monospace(9.5_f32))
                                    .color(pal.text),
                            );
                        }
                        ui.label(
                            RichText::new(format!("{} SRC · {}%", w.providers.len(), w.confidence_pct))
                                .font(FontId::monospace(8.5_f32))
                                .color(pal.text_dim),
                        );
                        let btn = Button::new(
                            RichText::new("[DETAILS]")
                                .font(FontId::monospace(8.5_f32))
                                .color(pal.accent_bright),
                        )
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.accent))
                        .corner_radius(CornerRadius::same(1));
                        if ui.add(btn).clicked() {
                            clicked_details = true;
                        }
                    });
                });
        });
    clicked_details
}

/// Top-center News Desk interactive ribbon (owned by the unified top-center banner slot when WORLD NEWS preset is active).
fn draw_news_desk_banner(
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
                    ui.label(
                        RichText::new(format!("{total} LIVE"))
                            .font(FontId::monospace(9.0_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );
                    draw_vsep(ui, pal);
                    for chip in [
                        "ALL", "MIL", "AMERICAS", "EUROPE", "MENA", "AFRICA", "ASIA-PAC", "OCEANIA",
                    ] {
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
                                if chip == "MIL" { pal.err } else { pal.warn }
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

/// Compact top-center Global Macro Finance Ribbon (Gold, BTC, EUR, GBP, JPY, US National Debt, Brent/10Y).
fn draw_macro_finance_banner(
    ctx: &Context,
    theme: StyleTheme,
    telemetry: &TelemetryState,
    now: DateTime<Utc>,
    pal: &HudPalette,
    x_offset: f32,
    y_offset: f32,
) {
    let m = &telemetry.macro_snapshot;
    let open_ex = telemetry
        .financial_hubs
        .iter()
        .filter(|h| h.is_market_open(now))
        .count();
    Area::new(Id::new("terra_macro_finance_banner"))
        .anchor(Align2::CENTER_TOP, Vec2::new(x_offset, y_offset))
        .order(Order::Middle)
        .interactable(false)
        .show(ctx, |ui| {
            let mut frame = panel_frame_margin(theme, pal, Margin::symmetric(10, 4));
            frame.stroke = Stroke::new(1.0_f32, pal.warn);
            frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 9.0_f32;
                        draw_provenance_badge(ui, "GLOBAL MACRO", pal.warn);
                        ui.label(
                            RichText::new(format!("{open_ex} EXCH OPEN"))
                                .font(FontId::monospace(9.5_f32))
                                .color(if open_ex > 0 { pal.ok } else { pal.text_dim })
                                .strong(),
                        );
                        if let Some(gold) = m.gold_usd_oz {
                            ui.label(
                                RichText::new(format!("GOLD ${gold:.0}/oz"))
                                    .font(FontId::monospace(9.5_f32))
                                    .color(pal.warn)
                                    .strong(),
                            );
                        }
                        if let Some(btc) = m.btc_usd {
                            let chg = m
                                .btc_24h_pct
                                .map(|c| format!(" ({c:+.1}%)"))
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(format!("BTC ${btc:.0}{chg}"))
                                    .font(FontId::monospace(9.5_f32))
                                    .color(pal.accent_bright),
                            );
                        }
                        if let (Some(eur), Some(gbp), Some(jpy)) = (
                            m.fx_rates_vs_usd.get("EUR"),
                            m.fx_rates_vs_usd.get("GBP"),
                            m.fx_rates_vs_usd.get("JPY"),
                        ) {
                            ui.label(
                                RichText::new(format!("EUR {eur:.2} · GBP {gbp:.2} · JPY {jpy:.1}"))
                                    .font(FontId::monospace(9.0_f32))
                                    .color(pal.info),
                            );
                        }
                        if let Some(debt) = m.us_national_debt_trillions {
                            ui.label(
                                RichText::new(format!("US DEBT ${debt:.2}T"))
                                    .font(FontId::monospace(9.0_f32))
                                    .color(pal.text),
                            );
                        }
                    });
                });
        });
}

/// Compact bottom-center Doppler radar playback controller with Play/Pause, step buttons,
/// clickable frame timeline scrubber, UTC timestamp readout, and active zoom tier badge.
fn draw_radar_playback_bar(
    ctx: &Context,
    theme: StyleTheme,
    camera: &PlanetCamera,
    telemetry: &mut TelemetryState,
    pal: &HudPalette,
    now: DateTime<Utc>,
    bottom_reserve: f32,
) {
    let frame_count = telemetry.radar_frames.len();
    let cur_idx = if frame_count > 0 {
        telemetry.radar_frame_idx.min(frame_count - 1)
    } else {
        0
    };
    let active_time = telemetry
        .active_radar_frame()
        .map(|f| (f.time, f.is_nowcast))
        .unwrap_or((telemetry.global_radar.radar_time, false));

    Area::new(Id::new("terra_radar_playback_bar"))
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0_f32, -bottom_reserve))
        .order(Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            panel_frame_margin(theme, pal, Margin::symmetric(8, 4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0_f32;

                        draw_provenance_badge(ui, "DOPPLER", pal.info);

                        // Play / Pause toggle
                        let play_lbl = if telemetry.radar_playback_playing {
                            "❚❚"
                        } else {
                            "▶"
                        };
                        let play_btn = Button::new(
                            RichText::new(play_lbl)
                                .font(FontId::monospace(9.5_f32))
                                .color(if telemetry.radar_playback_playing {
                                    pal.ok
                                } else {
                                    pal.accent_bright
                                }),
                        )
                        .fill(if telemetry.radar_playback_playing {
                            pal.bg_active
                        } else {
                            pal.bg_deep
                        })
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(1))
                        .min_size(Vec2::new(22.0_f32, 18.0_f32));
                        if ui
                            .add_enabled(frame_count >= 2, play_btn)
                            .on_hover_text("Play / Pause animated Doppler radar timeline")
                            .clicked()
                        {
                            telemetry.radar_playback_playing = !telemetry.radar_playback_playing;
                        }

                        // Step back / forward
                        let step_btn = |ui: &mut Ui, lbl: &str| {
                            ui.add_enabled(
                                frame_count >= 2,
                                Button::new(
                                    RichText::new(lbl)
                                        .font(FontId::monospace(9.5_f32))
                                        .color(pal.text),
                                )
                                .fill(pal.bg_deep)
                                .stroke(Stroke::new(1.0_f32, pal.border_dim))
                                .corner_radius(CornerRadius::same(1))
                                .min_size(Vec2::new(18.0_f32, 18.0_f32)),
                            )
                            .clicked()
                        };
                        if step_btn(ui, "‹") {
                            telemetry.radar_playback_playing = false;
                            let prev = (cur_idx + frame_count - 1) % frame_count;
                            telemetry.select_radar_frame(prev);
                        }

                        // Interactive clickable frame scrubber pills
                        if frame_count > 0 {
                            let mut jump_to: Option<usize> = None;
                            for i in 0..frame_count {
                                let is_cur = i == cur_idx;
                                let meta = &telemetry.radar_frames[i];
                                let cached = telemetry.radar_global_frames.contains_key(&meta.time);
                                let fill = if is_cur {
                                    if meta.is_nowcast {
                                        pal.warn
                                    } else {
                                        pal.accent
                                    }
                                } else if cached {
                                    Color32::from_rgba_unmultiplied(
                                        pal.info.r(),
                                        pal.info.g(),
                                        pal.info.b(),
                                        120,
                                    )
                                } else {
                                    pal.bg_deep
                                };
                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(if is_cur { 14.0_f32 } else { 10.0_f32 }, 10.0_f32),
                                    Sense::click(),
                                );
                                ui.painter().rect_filled(rect, CornerRadius::same(2), fill);
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(2),
                                    Stroke::new(1.0_f32, pal.border_dim),
                                    StrokeKind::Inside,
                                );
                                if resp.clicked() {
                                    jump_to = Some(i);
                                }
                            }
                            if let Some(target_idx) = jump_to {
                                telemetry.radar_playback_playing = false;
                                telemetry.select_radar_frame(target_idx);
                            }
                        }

                        if step_btn(ui, "›") {
                            telemetry.radar_playback_playing = false;
                            let next = (cur_idx + 1) % frame_count;
                            telemetry.select_radar_frame(next);
                        }

                        // UTC timestamp + relative offset / NOWCAST tag
                        let ts_str = if active_time.0 > 0 {
                            if let Some(dt) = DateTime::from_timestamp(active_time.0, 0) {
                                let mins = (now - dt).num_minutes();
                                let rel = if active_time.1 {
                                    "NOWCAST".to_string()
                                } else if mins <= 12 {
                                    "LIVE".to_string()
                                } else {
                                    format!("-{}m", mins)
                                };
                                format!("{} UTC · {}", dt.format("%H:%M"), rel)
                            } else {
                                "SYNC...".to_string()
                            }
                        } else {
                            "SYNC...".to_string()
                        };
                        ui.label(
                            RichText::new(ts_str)
                                .font(FontId::monospace(9.5_f32))
                                .color(if active_time.1 {
                                    pal.warn
                                } else {
                                    pal.accent_bright
                                })
                                .strong(),
                        );

                        // Active zoom resolution indicator
                        let zoom_lbl =
                            if telemetry.local_radar.valid && camera.altitude_km() < 3_000.0 {
                                format!("Z{}", telemetry.local_radar.zoom)
                            } else {
                                "Z2".to_string()
                            };
                        draw_provenance_badge(ui, &zoom_lbl, pal.ok);
                    });
                });
        });
}

/// Compact floating meteorological color-scale legend for Doppler Radar and active Heatmaps.
/// Uses `HudLayout` to stay cleanly clear of the 344pt Right Target Inspector (fixing the 300pt vs 344pt collision).
fn draw_weather_legend(
    ctx: &Context,
    config: &AppConfig,
    layout: &HudLayout,
    pal: &HudPalette,
    hud_w: f32,
) {
    let right_offset = if let Some(r) = layout.right_panel_rect {
        if hud_w >= 1100.0_f32 {
            -((hud_w - r.left()).max(352.0_f32) + 12.0_f32)
        } else {
            -10.0_f32
        }
    } else {
        -10.0_f32
    };

    let bottom_offset = if config.map_style.uses_satellite() {
        -(layout.bottom_reserve + 22.0_f32)
    } else {
        -layout.bottom_reserve
    };

    Area::new(Id::new("terra_weather_legend"))
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(right_offset, bottom_offset))
        .order(Order::Middle)
        .interactable(false)
        .show(ctx, |ui| {
            let mut frame = panel_frame_margin(config.theme, pal, Margin::symmetric(8, 5));
            frame.stroke = Stroke::new(1.0_f32, pal.border_dim);
            frame.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0_f32;

                    if config.layers.weather_radar {
                        draw_legend_ramp(
                            ui,
                            "DOPPLER dBZ",
                            &[
                                Color32::from_rgb(76, 168, 236),
                                Color32::from_rgb(54, 174, 255),
                                Color32::from_rgb(48, 102, 255),
                                Color32::from_rgb(255, 186, 44),
                                Color32::from_rgb(244, 46, 76),
                                Color32::from_rgb(255, 134, 236),
                            ],
                            &["LT", "MOD", "HVY", "EXTR"],
                            pal,
                        );
                    }

                    match config.weather_heatmap {
                        WeatherHeatmapMode::Off => {}
                        WeatherHeatmapMode::Temperature => {
                            draw_legend_ramp(
                                ui,
                                "TEMP (°C)",
                                &[
                                    Color32::from_rgb(98, 62, 210),
                                    Color32::from_rgb(48, 134, 255),
                                    Color32::from_rgb(56, 224, 232),
                                    Color32::from_rgb(64, 232, 138),
                                    Color32::from_rgb(255, 198, 64),
                                    Color32::from_rgb(255, 74, 74),
                                ],
                                &["-40°", "0°", "+20°", "+45°"],
                                pal,
                            );
                        }
                        WeatherHeatmapMode::AirQuality => {
                            draw_legend_ramp(
                                ui,
                                "US AQI",
                                &[
                                    Color32::from_rgb(48, 224, 132),
                                    Color32::from_rgb(245, 218, 72),
                                    Color32::from_rgb(255, 138, 48),
                                    Color32::from_rgb(248, 62, 82),
                                    Color32::from_rgb(184, 78, 255),
                                ],
                                &["0", "100", "200", "300+"],
                                pal,
                            );
                        }
                        WeatherHeatmapMode::WindSpeed => {
                            draw_legend_ramp(
                                ui,
                                "WIND (kt)",
                                &[
                                    Color32::from_rgb(26, 128, 162),
                                    Color32::from_rgb(56, 222, 240),
                                    Color32::from_rgb(104, 138, 255),
                                    Color32::from_rgb(236, 84, 212),
                                    Color32::from_rgb(255, 198, 72),
                                ],
                                &["5", "20", "35", "55+"],
                                pal,
                            );
                        }
                    }
                });
        });
}

fn draw_legend_ramp(
    ui: &mut Ui,
    title: &str,
    stops: &[Color32],
    labels: &[&str],
    pal: &HudPalette,
) {
    let bar_w = 148.0_f32;
    let bar_h = 6.0_f32;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0_f32;
        ui.label(
            RichText::new(title)
                .font(FontId::monospace(8.2_f32))
                .color(pal.text_dim)
                .strong(),
        );
        let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, bar_h), Sense::hover());
        let segs = stops.len().saturating_sub(1).max(1);
        let seg_w = bar_w / segs as f32;
        for i in 0..segs {
            let c0 = stops[i];
            let c1 = stops[(i + 1).min(stops.len() - 1)];
            // Subdivide each stop into 4 micro-steps for a smooth gradient bar
            for s in 0..4 {
                let t = (s as f32 + 0.5) / 4.0;
                let col = Color32::from_rgb(
                    (c0.r() as f32 * (1.0 - t) + c1.r() as f32 * t).round() as u8,
                    (c0.g() as f32 * (1.0 - t) + c1.g() as f32 * t).round() as u8,
                    (c0.b() as f32 * (1.0 - t) + c1.b() as f32 * t).round() as u8,
                );
                let x0 = rect.left() + (i as f32 + s as f32 / 4.0) * seg_w;
                let x1 = rect.left() + (i as f32 + (s + 1) as f32 / 4.0) * seg_w + 0.4;
                let sr = Rect::from_min_max(Pos2::new(x0, rect.top()), Pos2::new(x1, rect.bottom()));
                ui.painter().rect_filled(sr, CornerRadius::ZERO, col);
            }
        }
        ui.painter().rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, pal.border_dim),
            StrokeKind::Inside,
        );
        let (lbl_rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, 11.0_f32), Sense::hover());
        let n = labels.len();
        for (idx, lbl) in labels.iter().enumerate() {
            let align = if idx == 0 {
                Align2::LEFT_CENTER
            } else if idx + 1 == n {
                Align2::RIGHT_CENTER
            } else {
                Align2::CENTER_CENTER
            };
            let t = if n <= 1 {
                0.0
            } else {
                idx as f32 / (n - 1) as f32
            };
            let x = lbl_rect.left() + t * bar_w;
            ui.painter().text(
                Pos2::new(x, lbl_rect.center().y),
                align,
                *lbl,
                FontId::monospace(8.0_f32),
                pal.text_dim,
            );
        }
    });
}

/// Compact Graphics & Quality Settings popover toggled via `[GFX]` in Top Bar or 44pt Rail.
fn draw_graphics_settings_popover(ctx: &Context, config: &mut AppConfig, pal: &HudPalette) {
    let open_id = Id::new("terra_gfx_popover_open");
    let mut is_open = ctx.data_mut(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    if !is_open {
        return;
    }

    let saved_flash_id = Id::new("terra_gfx_saved_msg");
    let mut saved_flag = ctx.data_mut(|d| d.get_temp::<bool>(saved_flash_id).unwrap_or(false));

    let area_resp = Area::new(Id::new("terra_gfx_settings_popover"))
        .anchor(Align2::RIGHT_TOP, Vec2::new(-10.0_f32, 36.0_f32))
        .order(Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            panel_frame(config.theme, pal).show(ui, |ui| {
                ui.set_width(304.0_f32);
                ui.spacing_mut().item_spacing.y = 6.0_f32;

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("GFX // QUALITY & RENDER SETTINGS")
                            .font(FontId::monospace(10.0_f32))
                            .color(pal.accent_bright)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close_btn = Button::new(
                            RichText::new("[×]")
                                .font(FontId::monospace(9.5_f32))
                                .color(pal.text_dim),
                        )
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim))
                        .min_size(Vec2::new(22.0_f32, 18.0_f32));
                        if ui.add(close_btn).clicked() {
                            is_open = false;
                        }
                    });
                });

                draw_hsep(ui, pal);

                // Quality Preset selector (2x3 grid for all 6 QualityPreset tiers)
                ui.label(
                    RichText::new("QUALITY PRESET")
                        .font(FontId::monospace(8.5_f32))
                        .color(pal.text_dim),
                );
                Grid::new("terra_gfx_preset_grid")
                    .num_columns(2)
                    .spacing(Vec2::new(4.0_f32, 4.0_f32))
                    .show(ui, |ui| {
                        let btn_w = 148.0_f32;
                        for (i, &qp) in QualityPreset::ALL.iter().enumerate() {
                            let active = config.quality_preset == qp;
                            let btn = Button::new(
                                RichText::new(qp.label())
                                    .font(FontId::monospace(8.8_f32))
                                    .color(if active { pal.accent_bright } else { pal.text })
                                    .strong(),
                            )
                            .fill(if active { pal.bg_active } else { pal.bg_deep })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if active { pal.accent } else { pal.border_dim },
                            ))
                            .min_size(Vec2::new(btn_w, 19.0_f32));
                            if ui.add(btn).clicked() {
                                config.quality_preset = qp;
                                saved_flag = false;
                            }
                            if i % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });

                draw_hsep(ui, pal);

                // Individual QualityOverrides rows (AUTO / ON / OFF)
                ui.label(
                    RichText::new("FEATURE OVERRIDES")
                        .font(FontId::monospace(8.5_f32))
                        .color(pal.text_dim),
                );

                let mut changed_any = false;
                let mut draw_override_row = |ui: &mut Ui, label: &str, slot: &mut Option<bool>| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(label)
                                .font(FontId::monospace(9.0_f32))
                                .color(pal.text),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 3.0_f32;
                            for (opt_val, tag, col) in [
                                (Some(false), "OFF", pal.err),
                                (Some(true), "ON", pal.ok),
                                (None, "AUTO", pal.info),
                            ] {
                                let active = *slot == opt_val;
                                let btn = Button::new(
                                    RichText::new(tag)
                                        .font(FontId::monospace(8.0_f32))
                                        .color(if active { col } else { pal.text_dim })
                                        .strong(),
                                )
                                .fill(if active { pal.bg_active } else { pal.bg_deep })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if active { col } else { pal.border_dim },
                                ))
                                .min_size(Vec2::new(34.0_f32, 16.0_f32));
                                if ui.add(btn).clicked() && !active {
                                    *slot = opt_val;
                                    changed_any = true;
                                }
                            }
                        });
                    });
                };

                draw_kv_box(ui, pal, |ui| {
                    draw_override_row(ui, "4× Scene MSAA", &mut config.quality_overrides.scene_msaa_4x);
                    draw_override_row(ui, "GPU CAD Preview", &mut config.quality_overrides.gpu_cad_preview);
                    draw_override_row(ui, "3D Extruded Bldgs", &mut config.quality_overrides.buildings_3d);
                    draw_override_row(ui, "Multires Bloom", &mut config.quality_overrides.multires_bloom);
                    draw_override_row(
                        ui,
                        "Hi-Detail PBR Air",
                        &mut config.quality_overrides.aircraft_high_detail,
                    );
                });
                if changed_any {
                    saved_flag = false;
                }

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0_f32;
                    if compact_toggle_btn(ui, "RESET AUTO", false, 114.0_f32, pal) {
                        config.quality_preset = QualityPreset::Auto;
                        config.quality_overrides = Default::default();
                        config.save_persisted();
                        saved_flag = true;
                    }
                    let save_lbl = if saved_flag {
                        "✓ SAVED TO CONFIG"
                    } else {
                        "SAVE & PERSIST"
                    };
                    if compact_toggle_btn(ui, save_lbl, true, 182.0_f32, pal) {
                        config.save_persisted();
                        saved_flag = true;
                    }
                });

                ui.label(
                    RichText::new("Persisted to config.json. MSAA & pipeline overrides apply on restart.")
                        .font(FontId::monospace(7.6_f32))
                        .color(pal.text_dim),
                );
            });
        });

    let painter = ctx.layer_painter(area_resp.response.layer_id);
    paint_panel_chrome(&painter, area_resp.response.rect, config.theme, pal);

    ctx.data_mut(|d| {
        d.insert_temp(open_id, is_open);
        d.insert_temp(saved_flash_id, saved_flag);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feeds::weather::AggregatedWeather;

    #[test]
    fn callout_hysteresis_keeps_anchor_quadrant_and_prevents_bounce() {
        let bounds = Rect::from_min_max(Pos2::new(10.0, 30.0), Pos2::new(1900.0, 1020.0));
        let box_sz = Vec2::new(150.0, 32.0);
        // Initially anchored to left quadrant (2)
        let (r1, q1) = select_callout_rect_with_hysteresis(
            Pos2::new(900.0, 500.0),
            8.5,
            box_sz,
            bounds,
            &[],
            Some(2),
            true,
        )
        .unwrap();
        assert_eq!(q1, 2);
        assert!(r1.right() < 900.0);

        // Even after slight scroll movement where quadrant 0 is also free, hysteresis keeps quadrant 2!
        let (_r2, q2) = select_callout_rect_with_hysteresis(
            Pos2::new(880.0, 495.0),
            8.5,
            box_sz,
            bounds,
            &[],
            Some(q1),
            true,
        )
        .unwrap();
        assert_eq!(q2, 2);

        // Only switches away from quadrant 2 when left edge clips it!
        let (_r3, q3) = select_callout_rect_with_hysteresis(
            Pos2::new(40.0, 495.0),
            8.5,
            box_sz,
            bounds,
            &[],
            Some(2),
            true,
        )
        .unwrap();
        assert!(q3 == 0 || q3 == 1);
    }

    #[test]
    fn selected_weather_and_pinpoint_weather_are_decoupled_and_anchor_matches_renderer() {
        let mut tele = TelemetryState::new();
        let geo = GeoDataset::build_embedded();
        tele.selected_weather = Some(AggregatedWeather::loading_placeholder(
            "London".into(),
            51.507,
            -0.128,
        ));
        tele.pinpoint_weather = Some(AggregatedWeather::loading_placeholder(
            "Sheffield".into(),
            53.381,
            -1.470,
        ));
        tele.selected = Some(SelectedTarget::WeatherPoint);

        // Changing pinpoint_weather must NEVER move the resolved SelectedTarget::WeatherPoint anchor!
        let (pg1, pf1) = resolve_selected_pos(
            &SelectedTarget::WeatherPoint,
            &tele,
            &geo,
            Utc::now(),
            1_000.0,
        )
        .unwrap();
        tele.pinpoint_weather = Some(AggregatedWeather::loading_placeholder(
            "Edinburgh".into(),
            55.953,
            -3.188,
        ));
        let (pg2, pf2) = resolve_selected_pos(
            &SelectedTarget::WeatherPoint,
            &tele,
            &geo,
            Utc::now(),
            1_000.0,
        )
        .unwrap();
        assert!((pg1 - pg2).length() < 1e-6);
        assert!((pf1 - pf2).length() < 1e-6);
    }

    #[test]
    fn hud_layout_clears_344pt_inspector_and_44pt_collapsed_rail() {
        let expanded = HudLayout::compute(1920.0, 1080.0, false, false, false, true);
        let left = expanded.left_panel_rect.unwrap();
        let right = expanded.right_panel_rect.unwrap();
        assert!((left.width() - 280.0).abs() < 1e-3);
        assert!((right.width() - 344.0).abs() < 1e-3);
        assert!(right.left() >= 1920.0 - 352.5);

        let collapsed = HudLayout::compute(1920.0, 1080.0, false, false, true, false);
        assert!((collapsed.left_panel_rect.unwrap().width() - 44.0).abs() < 1e-3);
        assert!(collapsed.right_panel_rect.is_none());

        let passive = HudLayout::compute(1920.0, 1080.0, true, false, false, true);
        assert!(passive.left_panel_rect.is_none());
        assert!(passive.right_panel_rect.is_none());
    }
}
