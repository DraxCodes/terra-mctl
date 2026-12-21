//! WORLD CAMS: projected map pins, the searchable explorer dock and nearby-target shortcuts.
//!
//! The catalogue is only requested through [`load_index`], which callers invoke solely while
//! `AppConfig::world_cams` is on, so a disabled layer makes no HTTP requests.

use std::collections::HashMap;
use std::sync::Arc;

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Align2, Area, Button, Color32, ComboBox, Context, CornerRadius, CursorIcon, FontId, Id,
    LayerId, Layout, Order, Painter, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape,
    Stroke, StrokeKind, TextEdit, Ui, Vec2, WidgetInfo, WidgetType,
};

use crate::camera::PlanetCamera;
use crate::config::{AppConfig, LayerPreset};
use crate::feeds::{SelectedTarget, TelemetryState};
use crate::geo_data::GeoDataset;
use crate::geodesy::{geodetic_to_flat_vec2, geodetic_to_world_vec3, haversine_km};
use crate::hud::{paint_panel_chrome, panel_frame, HudAction, HudLayout, HudPalette};
use crate::worldcam::Camera;

const CLUSTER_RADIUS_PT: f32 = 30.0;
const HIT_RADIUS_PT: f32 = 13.0;
const ROW_H: f32 = 34.0;

/// Per-session explorer state. Empty strings / vectors mean "no filter".
#[derive(Clone, Default)]
struct CamState {
    open: bool,
    query: String,
    category: String,
    country: String,
    favorites_only: bool,
    video_only: bool,
    near_target: bool,
    /// Camera ids of a co-located pin group being listed.
    site: Vec<String>,
    /// Camera id shown in the detail view.
    selected: String,
    seen_target: Option<SelectedTarget>,
}

fn state_id() -> Id {
    Id::new("terra_world_cams_state")
}

fn load_state(ctx: &Context) -> CamState {
    ctx.data_mut(|d| d.get_temp::<CamState>(state_id()).unwrap_or_default())
}

fn store_state(ctx: &Context, state: CamState) {
    ctx.data_mut(|d| d.insert_temp(state_id(), state));
}

pub(crate) fn is_open(ctx: &Context) -> bool {
    load_state(ctx).open
}

pub(crate) fn set_open(ctx: &Context, open: bool) {
    let mut state = load_state(ctx);
    state.open = open;
    store_state(ctx, state);
}

/// Call once per interactive frame. Returns whether the explorer owns the right dock.
/// Picking a different map target hands the dock back to the target inspector.
pub(crate) fn sync_explorer(
    ctx: &Context,
    config: &AppConfig,
    target: &Option<SelectedTarget>,
) -> bool {
    let mut state = load_state(ctx);
    if state.seen_target != *target {
        if target.is_some() {
            state.open = false;
        }
        state.near_target = false;
        state.seen_target = target.clone();
    }
    if !config.world_cams {
        state.open = false;
    }
    let open = state.open;
    store_state(ctx, state);
    open
}

/// Catalogue plus the per-camera data that only changes when the catalogue does.
pub(crate) struct CamIndex {
    cameras: Arc<Vec<Camera>>,
    anchors: Vec<(glam::Vec3, glam::Vec2)>,
    categories: Vec<(String, usize)>,
    countries: Vec<(String, usize)>,
}

fn facet_counts<'a>(values: impl Iterator<Item = &'a str>) -> Vec<(String, usize)> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for value in values.filter(|v| !v.is_empty()) {
        *counts.entry(value).or_default() += 1;
    }
    let mut out: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(k, n)| (k.to_string(), n))
        .collect();
    out.sort();
    out
}

pub(crate) fn load_index(ctx: &Context, config: &AppConfig) -> Arc<CamIndex> {
    let cameras = crate::cam_client::catalogue(ctx, config);
    let id = Id::new("terra_world_cams_index");
    if let Some(index) = ctx.data_mut(|d| d.get_temp::<Arc<CamIndex>>(id)) {
        if Arc::ptr_eq(&index.cameras, &cameras) {
            return index;
        }
    }
    let anchors = cameras
        .iter()
        .map(|c| {
            (
                geodetic_to_world_vec3(c.lat, c.lon, 500.0),
                geodetic_to_flat_vec2(c.lat, c.lon),
            )
        })
        .collect();
    let index = Arc::new(CamIndex {
        anchors,
        categories: facet_counts(cameras.iter().map(|c| c.category.as_str())),
        countries: facet_counts(cameras.iter().map(|c| c.country.as_str())),
        cameras,
    });
    ctx.data_mut(|d| d.insert_temp(id, index.clone()));
    index
}

#[derive(Clone, Default, PartialEq)]
struct Filter {
    query: String,
    category: String,
    country: String,
    favorites_only: bool,
    video_only: bool,
    favorites: Vec<String>,
    site: Vec<String>,
}

impl Filter {
    fn from_state(state: &CamState, config: &AppConfig) -> Self {
        Self {
            query: state.query.trim().to_lowercase(),
            category: state.category.clone(),
            country: state.country.clone(),
            favorites_only: state.favorites_only,
            video_only: state.video_only,
            favorites: config.camera_favorites.clone(),
            site: state.site.clone(),
        }
    }

    fn narrows(&self) -> bool {
        !self.query.is_empty()
            || !self.category.is_empty()
            || !self.country.is_empty()
            || self.favorites_only
            || self.video_only
            || !self.site.is_empty()
    }

    fn matches(&self, cam: &Camera) -> bool {
        if (!self.category.is_empty() && cam.category != self.category)
            || (!self.country.is_empty() && cam.country != self.country)
            || (self.favorites_only && !self.favorites.contains(&cam.id))
            || (self.video_only && cam.hls.is_empty() && cam.youtube.is_empty())
            || (!self.site.is_empty() && !self.site.contains(&cam.id))
        {
            return false;
        }
        if self.query.is_empty() {
            return true;
        }
        let haystack = format!(
            "{} {} {} {}",
            cam.name, cam.provider, cam.country, cam.category
        )
        .to_lowercase();
        self.query
            .split_whitespace()
            .all(|term| haystack.contains(term))
    }
}

/// Keep global highlights visible above dense regional road networks.
fn filtered(cameras: &[Camera], filter: &Filter) -> Vec<usize> {
    let mut out: Vec<usize> = (0..cameras.len())
        .filter(|&i| filter.matches(&cameras[i]))
        .collect();
    out.sort_by_cached_key(|&i| {
        (
            !filter.favorites.contains(&cameras[i].id),
            !cameras[i].id.starts_with("curated-"),
            cameras[i].name.to_lowercase(),
        )
    });
    out
}

#[derive(Clone)]
struct FilterCache {
    index: Arc<CamIndex>,
    filter: Filter,
    list: Arc<Vec<usize>>,
}

fn visible(ctx: &Context, index: &Arc<CamIndex>, filter: Filter) -> Arc<Vec<usize>> {
    let id = Id::new("terra_world_cams_filtered");
    if let Some(cache) = ctx.data_mut(|d| d.get_temp::<FilterCache>(id)) {
        if Arc::ptr_eq(&cache.index, index) && cache.filter == filter {
            return cache.list;
        }
    }
    let list = Arc::new(filtered(&index.cameras, &filter));
    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            FilterCache {
                index: index.clone(),
                filter,
                list: list.clone(),
            },
        )
    });
    list
}

// ---------------------------------------------------------------------------
// Map pins
// ---------------------------------------------------------------------------

struct Cluster {
    /// Screen position of the first member, so a cluster does not jitter as members change.
    pos: Pos2,
    members: Vec<usize>,
}

/// Greedy screen-space clustering backed by a spatial hash.
fn cluster_points(points: &[(usize, Pos2)], radius: f32) -> Vec<Cluster> {
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for &(idx, pos) in points {
        let cx = (pos.x / radius).floor() as i32;
        let cy = (pos.y / radius).floor() as i32;
        let near = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (cx + dx, cy + dy)))
            .filter_map(|cell| grid.get(&cell))
            .flatten()
            .copied()
            .find(|&c| clusters[c].pos.distance(pos) <= radius);
        match near {
            Some(c) => clusters[c].members.push(idx),
            None => {
                grid.entry((cx, cy)).or_default().push(clusters.len());
                clusters.push(Cluster {
                    pos,
                    members: vec![idx],
                });
            }
        }
    }
    clusters
}

fn hit_test(clusters: &[Cluster], at: Pos2, radius: f32) -> Option<usize> {
    clusters
        .iter()
        .enumerate()
        .map(|(i, c)| (i, c.pos.distance(at)))
        .filter(|&(_, dist)| dist <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Spherical centroid `(lat, lon)` of a group and its largest radius from that point in km.
fn group_center(cameras: &[Camera], members: &[usize]) -> (f64, f64, f64) {
    let (mut x, mut y, mut z) = (0.0_f64, 0.0_f64, 0.0_f64);
    for &i in members {
        let (lat, lon) = (cameras[i].lat.to_radians(), cameras[i].lon.to_radians());
        x += lat.cos() * lon.cos();
        y += lat.cos() * lon.sin();
        z += lat.sin();
    }
    let lat = z.atan2(x.hypot(y)).to_degrees();
    let lon = y.atan2(x).to_degrees();
    let spread = members
        .iter()
        .map(|&i| haversine_km(lat, lon, cameras[i].lat, cameras[i].lon))
        .fold(0.0, f64::max);
    (lat, lon, spread)
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Small camcorder glyph on a dark disc.
fn paint_camera_pin(painter: &Painter, at: Pos2, color: Color32, pal: &HudPalette) {
    painter.circle_filled(at, 8.0, with_alpha(pal.bg_deep, 232));
    painter.circle_stroke(at, 8.0, Stroke::new(1.0_f32, color));
    let body = Rect::from_center_size(at + Vec2::new(-1.4, 0.0), Vec2::new(6.4, 5.4));
    painter.rect_filled(body, CornerRadius::same(1), color);
    painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(body.right(), at.y),
            Pos2::new(body.right() + 3.0, at.y - 2.8),
            Pos2::new(body.right() + 3.0, at.y + 2.8),
        ],
        color,
        Stroke::NONE,
    ));
}

/// Paint (and, when `interactive`, hit-test) the camera layer. Passive mode gets faint dots only.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_map_pins(
    ctx: &Context,
    config: &AppConfig,
    camera: &PlanetCamera,
    index: &Arc<CamIndex>,
    pal: &HudPalette,
    layout: &HudLayout,
    viewport_w: f32,
    viewport_h: f32,
    ppp: f32,
    interactive: bool,
    action: &mut HudAction,
) {
    let mut state = load_state(ctx);
    let list = visible(ctx, index, Filter::from_state(&state, config));
    let frame = camera.frame(viewport_w, viewport_h);
    let bounds = layout.safe_map_bounds;
    let under_panel = |p: Pos2| {
        [layout.left_panel_rect, layout.right_panel_rect]
            .iter()
            .flatten()
            .any(|r| r.expand(8.0).contains(p))
    };
    let project = |i: usize| -> Option<Pos2> {
        let (globe, flat) = index.anchors[i];
        let (px, _) = frame.project_to_screen(globe, flat)?;
        let pos = Pos2::new(px.x / ppp, px.y / ppp);
        (bounds.contains(pos) && !under_panel(pos)).then_some(pos)
    };
    let points: Vec<(usize, Pos2)> = list
        .iter()
        .filter_map(|&i| project(i).map(|p| (i, p)))
        .collect();
    let painter = ctx.layer_painter(LayerId::background());

    if !interactive {
        for cluster in cluster_points(&points, CLUSTER_RADIUS_PT * 0.6) {
            let r = if cluster.members.len() > 1 { 3.2 } else { 2.2 };
            painter.circle_filled(cluster.pos, r + 1.2, with_alpha(pal.bg_deep, 170));
            painter.circle_filled(cluster.pos, r, with_alpha(pal.info, 165));
        }
        // Wallpaper may display a single explicitly saved still. Never start
        // playback or expose navigation controls in the passive viewport.
        if config.wallpaper_mode && ctx.screen_rect().width() >= 720.0 {
            if let Some(cam) = config.camera_favorites.iter().find_map(|id| {
                index
                    .cameras
                    .iter()
                    .find(|cam| &cam.id == id && !cam.image.is_empty())
            }) {
                Area::new(Id::new("terra_wallpaper_camera"))
                    .anchor(Align2::LEFT_TOP, Vec2::splat(12.0))
                    .interactable(false)
                    .show(ctx, |ui| {
                        panel_frame(config.theme, pal).show(ui, |ui| {
                            ui.set_width(240.);
                            ui.add(
                                egui::Label::new(mono(&cam.name, 10., pal.accent_bright))
                                    .truncate(),
                            );
                            crate::cam_client::preview(ui, config, cam, pal);
                        })
                    });
            }
        }
        return;
    }

    let selected = index
        .cameras
        .iter()
        .position(|c| c.id == state.selected)
        .filter(|_| state.open);
    let others: Vec<(usize, Pos2)> = points
        .into_iter()
        .filter(|&(i, _)| Some(i) != selected)
        .collect();
    let mut clusters = cluster_points(&others, CLUSTER_RADIUS_PT);

    for cluster in &clusters {
        let favorite = cluster
            .members
            .iter()
            .any(|&i| config.camera_favorites.contains(&index.cameras[i].id));
        let color = if favorite { pal.warn } else { pal.info };
        if cluster.members.len() == 1 {
            paint_camera_pin(&painter, cluster.pos, color, pal);
        } else {
            let n = cluster.members.len();
            let r = if n >= 100 { 12.5 } else { 10.0 };
            painter.circle_filled(cluster.pos, r, with_alpha(pal.bg_deep, 236));
            painter.circle_stroke(cluster.pos, r, Stroke::new(1.4_f32, color));
            painter.circle_stroke(
                cluster.pos,
                r + 2.6,
                Stroke::new(1.0_f32, with_alpha(color, 70)),
            );
            painter.text(
                cluster.pos,
                Align2::CENTER_CENTER,
                n.to_string(),
                FontId::monospace(9.0),
                pal.text,
            );
        }
    }
    if let Some((i, pos)) = selected.and_then(|i| project(i).map(|p| (i, p))) {
        painter.circle_stroke(pos, 12.5, Stroke::new(1.8_f32, pal.accent_bright));
        paint_camera_pin(&painter, pos, pal.accent_bright, pal);
        clusters.push(Cluster {
            pos,
            members: vec![i],
        });
    }

    // One invisible hit area under the pointer is enough: it makes egui claim the click (so the
    // globe does not also pick or drag) without creating a widget for every camera.
    // While a button is held, test the press origin so map drags never turn into pin clicks.
    let Some(probe) = ctx.input(|i| {
        i.pointer
            .press_origin()
            .or_else(|| i.pointer.interact_pos())
    }) else {
        return;
    };
    let hit_id = Id::new("terra_world_cam_pin_hit");
    let covered = ctx
        .layer_id_at(probe)
        .is_some_and(|layer| layer.order != Order::Background && layer.id != hit_id);
    if covered {
        return;
    }
    let Some(cluster) = hit_test(&clusters, probe, HIT_RADIUS_PT).map(|i| &clusters[i]) else {
        return;
    };
    let response = Area::new(hit_id)
        .order(Order::Middle)
        .fixed_pos(cluster.pos - Vec2::splat(HIT_RADIUS_PT))
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.allocate_exact_size(Vec2::splat(HIT_RADIUS_PT * 2.0), Sense::click())
                .1
        })
        .inner
        .on_hover_cursor(CursorIcon::PointingHand);
    let clicked = response.clicked();
    let first = &index.cameras[cluster.members[0]];
    if cluster.members.len() == 1 {
        response.on_hover_text(format!(
            "{}\n{} · {}\nClick to preview",
            first.name, first.provider, first.country
        ));
        if clicked {
            state.selected = first.id.clone();
            state.open = true;
            store_state(ctx, state);
        }
    } else {
        let (lat, lon, spread_km) = group_center(&index.cameras, &cluster.members);
        let can_zoom = spread_km > 1.0 && camera.altitude_km() > 30.0;
        response.on_hover_text(format!(
            "{} cameras\nClick to {}",
            cluster.members.len(),
            if can_zoom { "zoom in" } else { "list them" }
        ));
        if clicked {
            if can_zoom {
                action.fly_to_camera = Some((lat, lon, (camera.altitude_km() * 0.4).max(25.0)));
            } else {
                state.site = cluster
                    .members
                    .iter()
                    .map(|&i| index.cameras[i].id.clone())
                    .collect();
                state.selected.clear();
                state.near_target = false;
                state.open = true;
                store_state(ctx, state);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Explorer dock
// ---------------------------------------------------------------------------

fn mono(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text)
        .font(FontId::monospace(size))
        .color(color)
}

fn chip(ui: &mut Ui, label: &str, active: bool, pal: &HudPalette) -> Response {
    let response = ui.add(
        Button::new(mono(
            label,
            9.5,
            if active { pal.accent_bright } else { pal.text },
        ))
        .fill(if active { pal.bg_active } else { pal.bg_deep })
        .stroke(Stroke::new(
            1.0_f32,
            if active { pal.accent } else { pal.border_dim },
        ))
        .corner_radius(CornerRadius::same(2))
        .min_size(Vec2::new(0.0, 20.0)),
    );
    response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, active, label));
    response
}

fn pretty(value: &str) -> String {
    value.replace(['_', '-'], " ").to_uppercase()
}

fn format_distance(km: f64) -> String {
    if km < 1.0 {
        format!("{:.0} m", km * 1000.0)
    } else if km < 10.0 {
        format!("{km:.1} km")
    } else {
        format!("{km:.0} km")
    }
}

fn subtitle(cam: &Camera) -> String {
    let medium = if !cam.hls.is_empty() {
        "VIDEO"
    } else if !cam.youtube.is_empty() {
        "YOUTUBE"
    } else if !cam.image.is_empty() {
        "SNAPSHOT"
    } else {
        "EXTERNAL"
    };
    [
        medium.to_owned(),
        cam.country.clone(),
        pretty(&cam.category),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

fn toggle_favorite(config: &mut AppConfig, id: &str) {
    match config.camera_favorites.iter().position(|f| f == id) {
        Some(i) => {
            config.camera_favorites.remove(i);
        }
        None => config.camera_favorites.push(id.to_string()),
    }
    config.save_persisted();
}

fn paint_line(ui: &Ui, pos: Pos2, width: f32, text: &str, size: f32, color: Color32) {
    let mut job = LayoutJob::simple_singleline(text.to_string(), FontId::monospace(size), color);
    job.wrap = TextWrapping::truncate_at_width(width);
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(pos, galley, color);
}

/// Two-line, keyboard-focusable list row.
fn camera_row(
    ui: &mut Ui,
    width: f32,
    title: &str,
    detail: &str,
    selected: bool,
    pal: &HudPalette,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_H), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            true,
            selected,
            format!("{title}, {detail}"),
        )
    });
    if ui.is_rect_visible(rect) {
        let hot = response.hovered() || response.has_focus();
        let fill = if selected {
            pal.bg_active
        } else if hot {
            pal.bg_hover
        } else {
            pal.bg_deep
        };
        let edge = if selected || hot {
            pal.accent
        } else {
            pal.border_dim
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(2),
            fill,
            Stroke::new(1.0_f32, edge),
            StrokeKind::Inside,
        );
        let text_w = (width - 12.0).max(20.0);
        paint_line(
            ui,
            rect.min + Vec2::new(6.0, 4.0),
            text_w,
            title,
            10.5,
            pal.text,
        );
        paint_line(
            ui,
            rect.min + Vec2::new(6.0, 19.0),
            text_w,
            detail,
            9.0,
            pal.text_dim,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn facet_combo(
    ui: &mut Ui,
    salt: &str,
    all_label: &str,
    value: &mut String,
    options: &[(String, usize)],
    width: f32,
) {
    let shown = if value.is_empty() {
        all_label.to_string()
    } else {
        pretty(value)
    };
    ComboBox::from_id_salt(salt)
        .selected_text(RichText::new(shown).font(FontId::monospace(9.5)))
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            ui.selectable_value(value, String::new(), all_label);
            for (option, count) in options {
                ui.selectable_value(
                    value,
                    option.clone(),
                    format!("{}  ({count})", pretty(option)),
                );
            }
        })
        .response
        .on_hover_text(all_label);
}

/// The explorer, drawn in the right dock in place of the target inspector.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_explorer(
    ctx: &Context,
    config: &mut AppConfig,
    index: &Arc<CamIndex>,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
    hud_w: f32,
    hud_h: f32,
    action: &mut HudAction,
    focus: (f64, f64),
) {
    let mut state = load_state(ctx);
    let theme = config.theme;
    if telemetry.selected.is_none() {
        state.near_target = false;
    }

    // Cameras in list order, with a distance when scoped to the selected target.
    let filter = Filter::from_state(&state, config);
    let narrowed = filter.narrows() || state.near_target;
    let items: Vec<(usize, Option<f64>)> = if state.near_target {
        crate::cam_links::nearby(telemetry, geo, &index.cameras)
            .into_iter()
            .filter(|&(i, _)| index.cameras.get(i).is_some_and(|c| filter.matches(c)))
            .map(|(i, km)| (i, Some(km)))
            .collect()
    } else {
        visible(ctx, index, filter)
            .iter()
            .map(|&i| (i, None))
            .collect()
    };

    let outer_w = 344.0_f32.min(hud_w - 16.0).max(240.0);
    let inner_w = outer_w - 16.0;
    let body_h = (hud_h - 176.0).max(180.0);
    // On narrow windows the dock has to float above the layer browser.
    let order = if hud_w < 640.0 {
        Order::Foreground
    } else {
        Order::Middle
    };

    let area = Area::new(Id::new("terra_world_cams_explorer"))
        .anchor(Align2::RIGHT_TOP, Vec2::new(-8.0, 35.0))
        .order(order)
        .interactable(true)
        .show(ctx, |ui| {
            panel_frame(theme, pal).show(ui, |ui| {
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 5.0);

                ui.horizontal(|ui| {
                    ui.label(mono("WORLD CAMS", 11.0, pal.accent_bright).strong());
                    ui.label(mono(
                        if narrowed {
                            format!("{}/{}", items.len(), index.cameras.len())
                        } else {
                            index.cameras.len().to_string()
                        },
                        9.5,
                        pal.text_dim,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if chip(ui, "[×]", false, pal)
                            .on_hover_text("Close explorer")
                            .clicked()
                        {
                            state.open = false;
                        }
                        if chip(ui, "CAMS FOCUS", false, pal)
                            .on_hover_text("Hide the other data layers so the cameras stand out")
                            .clicked()
                        {
                            config.layers.apply_preset(LayerPreset::MinimalGeo);
                            config.active_preset = None;
                        }
                    });
                });
                let status = crate::cam_client::status(ctx);
                ui.horizontal(|ui| {
                    if crate::cam_client::networks(ui, focus) {
                        state = CamState {
                            open: true,
                            query: "Windy".into(),
                            seen_target: telemetry.selected.clone(),
                            ..Default::default()
                        };
                    }
                    ui.add(egui::Label::new(mono(status, 9.0, pal.text_dim)).truncate());
                });
                ui.separator();

                let current = index.cameras.iter().position(|c| c.id == state.selected);
                match current {
                    Some(current) => draw_detail(
                        ui, config, index, &items, current, &mut state, pal, body_h, action,
                    ),
                    None => draw_list(
                        ui, config, index, &items, telemetry, &mut state, pal, inner_w, body_h,
                    ),
                }
            });
        });

    let painter = ctx.layer_painter(area.response.layer_id);
    paint_panel_chrome(&painter, area.response.rect, theme, pal);
    store_state(ctx, state);
}

#[allow(clippy::too_many_arguments)]
fn draw_detail(
    ui: &mut Ui,
    config: &mut AppConfig,
    index: &CamIndex,
    items: &[(usize, Option<f64>)],
    current: usize,
    state: &mut CamState,
    pal: &HudPalette,
    body_h: f32,
    action: &mut HudAction,
) {
    let cam = &index.cameras[current];
    let at = items.iter().position(|&(i, _)| i == current);
    ui.horizontal(|ui| {
        if chip(ui, "‹ LIST", false, pal).clicked() {
            state.selected.clear();
        }
        let step = |delta: usize| {
            let len = items.len();
            let next = at.map_or(0, |p| (p + delta) % len);
            index.cameras[items[next].0].id.clone()
        };
        let can_step = !items.is_empty() && (at.is_none() || items.len() > 1);
        ui.add_enabled_ui(can_step, |ui| {
            if chip(ui, "PREV", false, pal).clicked() {
                state.selected = step(items.len() - 1);
            }
            if chip(ui, "NEXT", false, pal).clicked() {
                state.selected = step(1);
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if chip(ui, "FLY TO", false, pal)
                .on_hover_text("Fly the camera to this location")
                .clicked()
            {
                action.fly_to_camera = Some((cam.lat, cam.lon, 40.0));
            }
            let favorite = config.camera_favorites.contains(&cam.id);
            if chip(
                ui,
                if favorite { "★ SAVED" } else { "☆ SAVE" },
                favorite,
                pal,
            )
            .clicked()
            {
                toggle_favorite(config, &cam.id);
            }
        });
    });

    ScrollArea::vertical()
        .id_salt(("terra_world_cam_detail", &cam.id))
        .min_scrolled_height((body_h - 30.0).min(480.0))
        .max_height(body_h - 30.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add(egui::Label::new(mono(&cam.name, 12.5, pal.accent_bright).strong()).wrap());
            let mut place = subtitle(cam);
            if let Some(km) = at.and_then(|p| items[p].1) {
                place = format!("{place} · {} from target", format_distance(km));
            }
            ui.add(egui::Label::new(mono(place, 10.0, pal.info)).wrap());
            let mut position = format!("{:.4}°, {:.4}°", cam.lat, cam.lon);
            if let Some(bearing) = cam.bearing {
                position.push_str(&format!(" · facing {bearing:.0}°"));
            }
            ui.label(mono(position, 9.5, pal.text_dim));
            ui.add_space(2.0);
            crate::cam_client::preview(ui, config, cam, pal);
        });
}

#[allow(clippy::too_many_arguments)]
fn draw_list(
    ui: &mut Ui,
    config: &mut AppConfig,
    index: &CamIndex,
    items: &[(usize, Option<f64>)],
    telemetry: &TelemetryState,
    state: &mut CamState,
    pal: &HudPalette,
    inner_w: f32,
    body_h: f32,
) {
    let search = ui.add(
        TextEdit::singleline(&mut state.query)
            .hint_text("Search place, provider, country…")
            .font(FontId::monospace(10.5))
            .desired_width(f32::INFINITY),
    );
    if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        if let Some(&(i, _)) = items.first() {
            state.selected = index.cameras[i].id.clone();
        }
    }

    ui.horizontal(|ui| {
        let width = (inner_w - 4.0) * 0.5 - 8.0;
        facet_combo(
            ui,
            "terra_cam_category",
            "All categories",
            &mut state.category,
            &index.categories,
            width,
        );
        facet_combo(
            ui,
            "terra_cam_country",
            "All countries",
            &mut state.country,
            &index.countries,
            width,
        );
    });

    ui.horizontal_wrapped(|ui| {
        let favorites = format!("★ FAVORITES {}", config.camera_favorites.len());
        if chip(ui, &favorites, state.favorites_only, pal).clicked() {
            state.favorites_only = !state.favorites_only;
        }
        if chip(ui, "VIDEO", state.video_only, pal)
            .on_hover_text("HLS and YouTube streams")
            .clicked()
        {
            state.video_only = !state.video_only;
        }
        if telemetry.selected.is_some()
            && chip(ui, "NEAR TARGET", state.near_target, pal)
                .on_hover_text("Only cameras near the selected target, closest first")
                .clicked()
        {
            state.near_target = !state.near_target;
        }
        if !state.site.is_empty()
            && chip(ui, "PIN GROUP ×", true, pal)
                .on_hover_text("Showing one map cluster. Click to show all cameras")
                .clicked()
        {
            state.site.clear();
        }
        let filtered = !state.query.is_empty()
            || !state.category.is_empty()
            || !state.country.is_empty()
            || state.favorites_only
            || state.video_only
            || state.near_target
            || !state.site.is_empty();
        if filtered && chip(ui, "RESET", false, pal).clicked() {
            state.query.clear();
            state.category.clear();
            state.country.clear();
            state.favorites_only = false;
            state.video_only = false;
            state.near_target = false;
            state.site.clear();
        }
    });

    if items.is_empty() {
        let message = if index.cameras.is_empty() {
            "No cameras available yet. The catalogue may still be loading."
        } else if state.near_target {
            "No cameras near this target."
        } else {
            "No cameras match these filters."
        };
        ui.add_space(8.0);
        ui.add(egui::Label::new(mono(message, 10.0, pal.text_dim)).wrap());
        ui.add_space(8.0);
        return;
    }

    let list_h = (body_h - 90.0).max(100.0);
    ui.spacing_mut().item_spacing.y = 3.0;
    ScrollArea::vertical()
        .id_salt("terra_world_cam_list")
        .min_scrolled_height(list_h.min(420.0))
        .max_height(list_h)
        .auto_shrink([false, true])
        .show_rows(ui, ROW_H, items.len(), |ui, range| {
            for &(i, km) in &items[range] {
                let cam = &index.cameras[i];
                let favorite = config.camera_favorites.contains(&cam.id);
                let detail = match km {
                    Some(km) => format!("{} · {}", format_distance(km), subtitle(cam)),
                    None => subtitle(cam),
                };
                ui.horizontal(|ui| {
                    let row_w = (ui.available_width() - 30.0).max(120.0);
                    if camera_row(ui, row_w, &cam.name, &detail, false, pal).clicked() {
                        state.selected = cam.id.clone();
                    }
                    let star = ui
                        .add_sized(
                            Vec2::new(26.0, ROW_H),
                            Button::new(mono(
                                if favorite { "★" } else { "☆" },
                                13.0,
                                if favorite { pal.warn } else { pal.text_dim },
                            ))
                            .fill(pal.bg_deep),
                        )
                        .on_hover_text(if favorite {
                            "Remove from favorites"
                        } else {
                            "Add to favorites"
                        });
                    star.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::Checkbox,
                            true,
                            favorite,
                            format!("Favorite {}", cam.name),
                        )
                    });
                    if star.clicked() {
                        toggle_favorite(config, &cam.id);
                    }
                });
            }
        });
}

// ---------------------------------------------------------------------------
// Entry points embedded in the existing HUD
// ---------------------------------------------------------------------------

/// Layer toggle plus explorer button for the layer browser. Returns `true` if the explorer
/// was just opened.
pub(crate) fn draw_layer_row(
    ui: &mut Ui,
    config: &mut AppConfig,
    index: Option<&CamIndex>,
    pal: &HudPalette,
) -> bool {
    let mut opened = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let on = config.world_cams;
        let label = match index {
            Some(index) if on => format!("WORLD CAMS · ON · {}", index.cameras.len()),
            _ if on => "WORLD CAMS · ON".to_string(),
            _ => "WORLD CAMS · OFF".to_string(),
        };
        let toggle = ui.add(
            Button::new(mono(&label, 9.5, if on { pal.accent_bright } else { pal.text }).strong())
                .fill(if on { pal.bg_active } else { pal.bg_deep })
                .stroke(Stroke::new(
                    1.0_f32,
                    if on { pal.accent } else { pal.border_dim },
                ))
                .min_size(Vec2::new(178.0, 20.0)),
        );
        toggle
            .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, "World cameras"));
        if toggle
            .on_hover_text("Show public live cameras on the map (downloads the camera catalogue)")
            .clicked()
        {
            config.world_cams = !on;
            config.save_persisted();
        }
        if ui
            .add(
                Button::new(mono("EXPLORE ›", 9.5, pal.info).strong())
                    .fill(pal.bg_deep)
                    .stroke(Stroke::new(1.0_f32, pal.info))
                    .min_size(Vec2::new(82.0, 20.0)),
            )
            .on_hover_text("Browse and search world cameras")
            .clicked()
        {
            open_explorer(ui.ctx(), config);
            opened = true;
        }
    });
    opened
}

/// Enable the layer (if needed) and show the camera list.
pub(crate) fn open_explorer(ctx: &Context, config: &mut AppConfig) {
    if !config.world_cams {
        config.world_cams = true;
        config.save_persisted();
    }
    let mut state = load_state(ctx);
    state.open = true;
    state.selected.clear();
    store_state(ctx, state);
}

/// Target-inspector section listing the closest cameras to the selected target.
pub(crate) fn draw_nearby_section(
    ui: &mut Ui,
    config: &mut AppConfig,
    index: Option<&CamIndex>,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    pal: &HudPalette,
) {
    let width = 324.0_f32;
    if let Some((label, url)) = crate::cam_links::special(telemetry) {
        if matches!(telemetry.selected, Some(SelectedTarget::Ship(_))) {
            ui.hyperlink_to(mono(format!("{label} ↗"), 10.0, pal.info), url);
        } else {
            ui.label(mono("ISS · LIVE SPACE FEEDS", 9.5, pal.info).strong());
            if !telemetry.dossier_open {
                crate::cam_video::show_iss_live_feeds(
                    ui,
                    config.wallpaper_mode,
                    pal,
                    "inspector",
                );
            } else {
                ui.label(mono("Live feeds active inside ISS Dossier", 9.0, pal.text_dim));
            }
            return;
        }
    }
    let Some(index) = index.filter(|_| config.world_cams) else {
        if !config.world_cams
            && chip(ui, "FIND NEARBY WORLD CAMS", false, pal)
                .on_hover_text("Turns on the World Cams layer and downloads the camera catalogue")
                .clicked()
        {
            config.world_cams = true;
            config.save_persisted();
        }
        return;
    };
    let hits = crate::cam_links::nearby(telemetry, geo, &index.cameras);
    if hits.is_empty() {
        ui.label(mono("NEARBY CAMS · none in range", 9.5, pal.text_dim));
        return;
    }

    let mut open: Option<String> = None;
    ui.horizontal(|ui| {
        ui.label(mono(format!("NEARBY CAMS · {}", hits.len()), 9.5, pal.info).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if chip(ui, "EXPLORE ›", false, pal).clicked() {
                open = Some(String::new());
            }
        });
    });
    for &(i, km) in hits.iter().take(3) {
        let Some(cam) = index.cameras.get(i) else {
            continue;
        };
        let detail = format!("{} · {}", format_distance(km), subtitle(cam));
        if camera_row(ui, width, &cam.name, &detail, false, pal).clicked() {
            open = Some(cam.id.clone());
        }
    }
    if let Some(selected) = open {
        let mut state = load_state(ui.ctx());
        state = CamState {
            open: true,
            near_target: true,
            selected,
            seen_target: state.seen_target,
            ..CamState::default()
        };
        store_state(ui.ctx(), state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(id: &str, name: &str, country: &str, category: &str, lat: f64, lon: f64) -> Camera {
        Camera {
            id: id.into(),
            name: name.into(),
            country: country.into(),
            category: category.into(),
            lat,
            lon,
            ..Camera::default()
        }
    }

    #[test]
    fn filters_combine_and_favorites_sort_first() {
        let cams = vec![
            cam("a", "Harbour Bridge", "AU", "traffic", -33.85, 151.21),
            cam("b", "Alpine Pass", "CH", "weather", 46.5, 8.0),
            cam("c", "Harbour Front", "NO", "harbour", 60.4, 5.3),
        ];
        let mut filter = Filter {
            query: "harbour".into(),
            favorites: vec!["c".into()],
            ..Filter::default()
        };
        assert_eq!(filtered(&cams, &filter), vec![2, 0]);
        filter.query = "harbour au".into();
        assert_eq!(filtered(&cams, &filter), vec![0]);
        filter.query.clear();
        filter.category = "weather".into();
        assert_eq!(filtered(&cams, &filter), vec![1]);
        filter.favorites_only = true;
        assert!(filtered(&cams, &filter).is_empty());
    }

    #[test]
    fn nearby_points_cluster_and_hit_test_picks_the_closest() {
        let clusters = cluster_points(
            &[
                (0, Pos2::new(29.0, 29.0)),
                (1, Pos2::new(31.0, 31.0)),
                (2, Pos2::new(200.0, 200.0)),
            ],
            30.0,
        );
        assert_eq!(clusters.len(), 2);
        assert_eq!(clusters[0].members, vec![0, 1]);
        assert_eq!(hit_test(&clusters, Pos2::new(195.0, 204.0), 13.0), Some(1));
        assert_eq!(hit_test(&clusters, Pos2::new(100.0, 100.0), 13.0), None);
    }

    #[test]
    fn group_center_handles_the_antimeridian() {
        let cams = vec![
            cam("w", "West", "FJ", "weather", 0.0, 179.0),
            cam("e", "East", "FJ", "weather", 0.0, -179.0),
        ];
        let (lat, lon, spread) = group_center(&cams, &[0, 1]);
        assert!(lat.abs() < 1e-6);
        assert!(lon.abs() > 179.9);
        assert!(spread > 100.0 && spread < 120.0);
    }
}
