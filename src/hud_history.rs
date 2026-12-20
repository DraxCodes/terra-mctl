//! Phase 17 — Native `egui` Historical Analytics & TimescaleDB Graphs Drawer (`[F9]`).
//!
//! Displays live multi-year time-series charts (`1H`, `24H`, `7D`, `30D`, `1Y`, `5Y`)
//! powered by `terra-relay`'s `/api/history/keys` and `/api/history/series` endpoints,
//! alongside live archive growth metrics from TimescaleDB.

use chrono::DateTime;
use egui::{
    Align2, Area, Color32, Context, CornerRadius, FontId, Frame, Id, Key, Margin, Order, Pos2,
    Rect, RichText, ScrollArea, Sense, Stroke, Vec2,
};

use crate::config::AppConfig;
use crate::feeds::TelemetryState;
use crate::hud::HudPalette;

/// Renders the `[F9]` Historical Trends & TimescaleDB Analytics drawer when `telemetry.wave2.history.open` is true.
/// Returns `true` if a new `/api/history/series` fetch should be triggered.
pub fn draw_history_drawer(
    ctx: &Context,
    telemetry: &mut TelemetryState,
    config: &AppConfig,
    pal: &HudPalette,
    hud_w: f32,
    hud_h: f32,
) -> bool {
    if !telemetry.wave2.history.open {
        return false;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        telemetry.wave2.history.open = false;
        return false;
    }

    let modal_w = (hud_w * 0.80).clamp(560.0, 960.0).min(hud_w - 32.0);
    let modal_h = (hud_h * 0.74).clamp(400.0, 640.0).min(hud_h - 48.0);
    let mut trigger_fetch = telemetry.wave2.history.dirty && !telemetry.wave2.history.loading;
    let mut close_now = false;

    let origin = Pos2::new((hud_w - modal_w) * 0.5, (hud_h - modal_h) * 0.5);
    let resp = Area::new(Id::new("terra_history_analytics_drawer"))
        .fixed_pos(origin)
        .constrain(true)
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
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    let inner_w = (modal_w - 28.0).max(480.0);
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.set_min_height(modal_h - 20.0);
                    ui.set_max_height(modal_h - 20.0);

                    // Header bar
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("TIMESCALEDB // HISTORICAL ANALYTICS & MULTI-YEAR GRAPHS [F9]")
                                .font(FontId::monospace(10.5))
                                .color(pal.accent_bright)
                                .strong(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("✕ CLOSE [ESC]")
                                            .font(FontId::monospace(8.5))
                                            .color(pal.text),
                                    )
                                    .fill(pal.bg_deep)
                                    .stroke(Stroke::new(1.0_f32, pal.border_dim)),
                                )
                                .clicked()
                            {
                                close_now = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("↻ REFRESH")
                                            .font(FontId::monospace(8.5))
                                            .color(pal.accent_bright),
                                    )
                                    .fill(pal.bg_deep)
                                    .stroke(Stroke::new(1.0_f32, pal.border)),
                                )
                                .clicked()
                            {
                                trigger_fetch = true;
                            }
                        });
                    });

                    ui.add_space(4.0);

                    // Live Archive Status Strip
                    Frame::new()
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim))
                        .corner_radius(CornerRadius::same(2))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if let Some(ref bs) = telemetry.backend_status {
                                    if let Some(ref h) = bs.history {
                                        if h.connected {
                                            let mb = h.total_bytes as f64 / (1024.0 * 1024.0);
                                            let span_s = if h.oldest_unix > 0 && h.newest_unix >= h.oldest_unix {
                                                (h.newest_unix - h.oldest_unix) as u64
                                            } else {
                                                0
                                            };
                                            let span_lbl = if span_s >= 86400 {
                                                format!("{}d {}h", span_s / 86400, (span_s % 86400) / 3600)
                                            } else if span_s >= 3600 {
                                                format!("{}h {}m", span_s / 3600, (span_s % 3600) / 60)
                                            } else {
                                                format!("{}m", span_s / 60)
                                            };
                                            ui.label(
                                                RichText::new(format!("● {}", h.pg_version))
                                                    .font(FontId::monospace(8.5))
                                                    .color(pal.ok)
                                                    .strong(),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "·  SPAN: {span_lbl}  ·  {} ROWS ({} metrics · {} events · {} tracks · {} H3)  ·  {mb:.1} MiB / 40 GiB 5y budget",
                                                    h.total_rows, h.metric_rows, h.event_rows, h.track_rows, h.rollup_rows
                                                ))
                                                .font(FontId::monospace(8.2))
                                                .color(pal.text),
                                            );
                                        } else {
                                            ui.label(
                                                RichText::new("TimescaleDB not connected on relay — set DATABASE_URL in deploy/docker-compose.yml")
                                                    .font(FontId::monospace(8.2))
                                                    .color(pal.warn),
                                            );
                                        }
                                    } else {
                                        ui.label(
                                            RichText::new("Relay connected — awaiting history stats from /api/system/status")
                                                .font(FontId::monospace(8.2))
                                                .color(pal.info),
                                        );
                                    }
                                } else if config.relay_url.is_none() {
                                    ui.label(
                                        RichText::new("Connect a terra-relay server to browse multi-year TimescaleDB graphs")
                                            .font(FontId::monospace(8.2))
                                            .color(pal.warn),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("Connecting to terra-relay TimescaleDB archive...")
                                            .font(FontId::monospace(8.2))
                                            .color(pal.info),
                                    );
                                }
                            });
                        });

                    ui.add_space(6.0);

                    // Time-range & quick metric buttons
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("WINDOW:")
                                .font(FontId::monospace(8.5))
                                .color(pal.text_dim),
                        );
                        for (lbl, hrs) in [
                            ("1H", 1i64),
                            ("6H", 6),
                            ("24H", 24),
                            ("7D", 168),
                            ("30D", 720),
                            ("1Y", 8760),
                            ("5Y", 43800),
                        ] {
                            let active = telemetry.wave2.history.range_hours == hrs;
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(lbl)
                                            .font(FontId::monospace(8.2))
                                            .color(if active { pal.bg } else { pal.text }),
                                    )
                                    .fill(if active { pal.accent } else { pal.bg_deep })
                                    .stroke(Stroke::new(1.0_f32, if active { pal.accent_bright } else { pal.border_dim })),
                                )
                                .clicked()
                            {
                                telemetry.wave2.history.range_hours = hrs;
                                trigger_fetch = true;
                            }
                        }
                    });

                    ui.add_space(6.0);

                    // Split layout: left key list (215px), right interactive chart
                    let body_h = (modal_h - 155.0).max(210.0);
                    let left_w = 215.0_f32;
                    let chart_w = ((modal_w - 28.0) - left_w - 38.0).max(260.0);
                    ui.horizontal_top(|ui| {
                        // Left metric series selector
                        Frame::new()
                            .fill(pal.bg_deep)
                            .stroke(Stroke::new(1.0_f32, pal.border_dim))
                            .corner_radius(CornerRadius::same(2))
                            .inner_margin(Margin::same(6))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_min_width(left_w);
                                    ui.set_max_width(left_w);
                                    ui.set_min_height(body_h);
                                    ui.set_max_height(body_h);
                                    ui.label(
                                        RichText::new(format!(
                                            "RECORDED SERIES ({})",
                                            telemetry.wave2.history.available_keys.len()
                                        ))
                                        .font(FontId::monospace(8.2))
                                        .color(pal.accent_bright)
                                        .strong(),
                                    );
                                    ui.separator();
                                    ScrollArea::vertical().id_salt("hist_keys_scroll").show(ui, |ui| {
                                        if telemetry.wave2.history.available_keys.is_empty() {
                                            ui.label(
                                                RichText::new("Collecting initial samples...\nFirst metrics arrive within 60s of relay boot.")
                                                    .font(FontId::monospace(8.0))
                                                    .color(pal.text_dim),
                                            );
                                        } else {
                                            let keys_clone = telemetry.wave2.history.available_keys.clone();
                                            for k in &keys_clone {
                                                let selected = telemetry.wave2.history.selected_key == k.key;
                                                let row_txt = format!("{} ({:.1} {})", k.key, k.latest, k.unit);
                                                if ui
                                                    .selectable_label(
                                                        selected,
                                                        RichText::new(row_txt)
                                                            .font(FontId::monospace(7.6))
                                                            .color(if selected { pal.accent_bright } else { pal.text }),
                                                    )
                                                    .clicked()
                                                {
                                                    telemetry.wave2.history.selected_key = k.key.clone();
                                                    trigger_fetch = true;
                                                }
                                            }
                                        }
                                    });
                                });
                            });

                        ui.add_space(6.0);

                        // Right interactive chart canvas
                        Frame::new()
                            .fill(pal.bg_deep)
                            .stroke(Stroke::new(1.0_f32, pal.border_dim))
                            .corner_radius(CornerRadius::same(2))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_min_width(chart_w);
                                    ui.set_max_width(chart_w);
                                    ui.set_min_height(body_h);
                                    ui.set_max_height(body_h);

                                    let hist = &telemetry.wave2.history;
                                    let unit = hist
                                        .available_keys
                                        .iter()
                                        .find(|k| k.key == hist.selected_key)
                                        .map(|k| k.unit.as_str())
                                        .unwrap_or("");

                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("SERIES: {}", hist.selected_key))
                                                .font(FontId::monospace(9.2))
                                                .color(pal.accent_bright)
                                                .strong(),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} pts · {} res",
                                                    hist.points.len(),
                                                    hist.resolution
                                                ))
                                                .font(FontId::monospace(8.0))
                                                .color(pal.text_dim),
                                            );
                                        });
                                    });

                                    if let Some(ref err) = hist.last_error {
                                        ui.label(
                                            RichText::new(err)
                                                .font(FontId::monospace(8.0))
                                                .color(pal.err),
                                        );
                                    }

                                    let plot_h = (body_h - 68.0).max(150.0);
                                    let (rect, plot_resp) = ui.allocate_exact_size(
                                        Vec2::new(chart_w - 16.0, plot_h),
                                        Sense::hover(),
                                    );
                                    draw_time_series_plot(ui, rect, &hist.points, unit, pal, plot_resp.hover_pos());

                                    // Stats footer
                                    if !hist.points.is_empty() {
                                        let min_v = hist.points.iter().map(|p| p.2).fold(f64::INFINITY, f64::min);
                                        let max_v = hist.points.iter().map(|p| p.3).fold(f64::NEG_INFINITY, f64::max);
                                        let first_v = hist.points.first().map(|p| p.1).unwrap_or(0.0);
                                        let last_v = hist.points.last().map(|p| p.1).unwrap_or(0.0);
                                        let delta = last_v - first_v;
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "LATEST: {last_v:.2} {unit}   ·   MIN: {min_v:.2}   ·   MAX: {max_v:.2}   ·   Δ: {delta:+.2}"
                                                ))
                                                .font(FontId::monospace(8.4))
                                                .color(pal.text),
                                            );
                                        });
                                    }
                                });
                            });
                    });
                });
        });
    ctx.move_to_top(resp.response.layer_id);

    if close_now {
        telemetry.wave2.history.open = false;
    }
    if trigger_fetch {
        telemetry.wave2.history.dirty = true;
    }
    trigger_fetch
}

fn draw_time_series_plot(
    ui: &egui::Ui,
    rect: Rect,
    points: &[(i64, f64, f64, f64)],
    unit: &str,
    pal: &HudPalette,
    hover_pos: Option<Pos2>,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(2), Color32::from_rgba_unmultiplied(4, 9, 14, 220));
    painter.rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.0_f32, pal.border_dim), egui::StrokeKind::Inside);

    if points.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "No samples in selected window yet — TimescaleDB archives every 60s",
            FontId::monospace(9.0),
            pal.text_dim,
        );
        return;
    }

    let pad_l = 52.0;
    let pad_r = 12.0;
    let pad_t = 12.0;
    let pad_b = 22.0;
    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + pad_l, rect.min.y + pad_t),
        Pos2::new(rect.max.x - pad_r, rect.max.y - pad_b),
    );
    if plot.width() < 20.0 || plot.height() < 20.0 {
        return;
    }

    let t_min = points.first().map(|p| p.0).unwrap_or(0) as f64;
    let t_max = points.last().map(|p| p.0).unwrap_or(1).max(points.first().map(|p| p.0 + 1).unwrap_or(1)) as f64;
    let mut y_min = points.iter().map(|p| p.2).fold(f64::INFINITY, f64::min);
    let mut y_max = points.iter().map(|p| p.3).fold(f64::NEG_INFINITY, f64::max);
    if (y_max - y_min).abs() < 1e-6 {
        y_min -= 1.0;
        y_max += 1.0;
    } else {
        let margin = (y_max - y_min) * 0.08;
        y_min -= margin;
        y_max += margin;
    }

    // Horizontal gridlines & Y labels
    for i in 0..=4 {
        let f = i as f32 / 4.0;
        let y = plot.max.y - f * plot.height();
        let val = y_min + (y_max - y_min) * f as f64;
        painter.line_segment(
            [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
            Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(120, 150, 175, 40)),
        );
        painter.text(
            Pos2::new(plot.min.x - 4.0, y),
            Align2::RIGHT_CENTER,
            format!("{val:.1}"),
            FontId::monospace(7.5),
            pal.text_dim,
        );
    }

    let map_pt = |t: f64, v: f64| -> Pos2 {
        let fx = ((t - t_min) / (t_max - t_min).max(1.0)).clamp(0.0, 1.0) as f32;
        let fy = ((v - y_min) / (y_max - y_min).max(1e-6)).clamp(0.0, 1.0) as f32;
        Pos2::new(plot.min.x + fx * plot.width(), plot.max.y - fy * plot.height())
    };

    // Plot polyline (or single dot if 1 point)
    if points.len() == 1 {
        let p = map_pt(points[0].0 as f64, points[0].1);
        painter.circle_filled(p, 4.0, pal.accent_bright);
    } else {
        let line_pts: Vec<Pos2> = points.iter().map(|p| map_pt(p.0 as f64, p.1)).collect();
        painter.add(egui::Shape::line(line_pts, Stroke::new(1.8_f32, pal.accent_bright)));
    }

    // X-axis start & end timestamps
    let fmt_ts = |unix: i64| {
        DateTime::from_timestamp(unix, 0)
            .map(|d| d.format("%m-%d %H:%M").to_string())
            .unwrap_or_default()
    };
    painter.text(
        Pos2::new(plot.min.x, plot.max.y + 4.0),
        Align2::LEFT_TOP,
        fmt_ts(t_min as i64),
        FontId::monospace(7.5),
        pal.text_dim,
    );
    painter.text(
        Pos2::new(plot.max.x, plot.max.y + 4.0),
        Align2::RIGHT_TOP,
        fmt_ts(t_max as i64),
        FontId::monospace(7.5),
        pal.text_dim,
    );

    // Interactive hover crosshair
    if let Some(hp) = hover_pos {
        if plot.contains(hp) {
            let fx = ((hp.x - plot.min.x) / plot.width()).clamp(0.0, 1.0) as f64;
            let target_t = t_min + fx * (t_max - t_min);
            if let Some(nearest) = points.iter().min_by(|a, b| {
                ((a.0 as f64) - target_t)
                    .abs()
                    .total_cmp(&((b.0 as f64) - target_t).abs())
            }) {
                let p = map_pt(nearest.0 as f64, nearest.1);
                painter.line_segment(
                    [Pos2::new(p.x, plot.min.y), Pos2::new(p.x, plot.max.y)],
                    Stroke::new(0.8_f32, pal.info),
                );
                painter.circle_filled(p, 3.5, pal.ok);
                let tip = format!("{} · {:.2} {unit}", fmt_ts(nearest.0), nearest.1);
                let tip_x = p.x.clamp(plot.min.x + 70.0, plot.max.x - 70.0);
                painter.text(
                    Pos2::new(tip_x, plot.min.y + 4.0),
                    Align2::CENTER_TOP,
                    tip,
                    FontId::monospace(8.0),
                    pal.accent_bright,
                );
            }
        }
    }
}
