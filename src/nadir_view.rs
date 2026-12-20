//! Live Nadir `"VIEW BELOW"` Optical Sensor Viewport for the Right Inspector & Technical Dossier.
//!
//! Renders a 60 FPS live scrolling (and optionally Track-Up rotated) satellite / sub-meter aerial
//! orthophoto ground view directly below ANY selected target (aircraft, satellites, ships,
//! nuclear/power stations, datacenters, cables, quakes, weather stations, news pins, etc.),
//! strictly alongside — never replacing — the interactive 3D CAD Wireframe viewport.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use egui::{
    epaint::{Mesh, Vertex},
    pos2, Align2, Color32, ColorImage, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};

use crate::config::InspectorViewportMode;
use crate::feeds::satellite_tiles::{
    nadir_mode_bucket, select_nadir_zoom, NadirImageryMode, NadirTileKey, SAT_TILE_PX,
};
use crate::feeds::vector_tiles::lon_lat_to_tile_f;
use crate::feeds::{SelectedTarget, TelemetryState};
use crate::geo_data::GeoDataset;
use crate::geodesy::{geodetic_to_world_dvec3, subsolar_point};
use crate::hud::HudPalette;

/// Geometric & orbital context for the currently selected target's nadir ground point.
#[derive(Debug, Clone, Copy)]
pub struct NadirTargetInfo {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_km: f64,
    pub heading_deg: Option<f64>,
    pub base_swath_km: f64,
    pub is_orbital: bool,
    pub is_moving: bool,
}

/// Non-blocking fetch request emitted by `draw_nadir_viewport` so the app loop dispatches
/// `request_nadir_tiles` without holding the `TelemetryState` lock during network I/O.
#[derive(Debug, Clone, Copy)]
pub struct NadirFetchRequest {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub heading_deg: Option<f64>,
    pub z: u32,
    pub mode: NadirImageryMode,
    pub is_night_orbital: bool,
}

/// Persisted UI interaction state for the `"VIEW BELOW"` optical sensor box.
#[derive(Debug, Clone, Copy)]
struct NadirUiState {
    zoom_idx: usize,
    track_up: bool,
    mode: NadirImageryMode,
}

impl Default for NadirUiState {
    fn default() -> Self {
        Self {
            zoom_idx: 1, // 1x default
            track_up: false,
            mode: NadirImageryMode::Auto,
        }
    }
}

const ZOOM_STEPS: [f64; 6] = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
const ZOOM_LABELS: [&str; 6] = ["0.5×", "1×", "2×", "4×", "8×", "16×"];
const MAX_NADIR_GPU_TEXTURES: usize = 84;

/// Per-egui-context LRU cache of nadir tile GPU textures.
///
/// Tracks `last_pass` (`Context::cumulative_pass_nr`) so eviction NEVER drops a texture that was
/// already painted in the current egui pass (even when both Inspector and Dossier draw nadir views
/// in the same frame), avoiding mid-frame texture churn and same-frame destroy-while-in-use bugs.
#[derive(Clone, Default)]
struct NadirTextureCache {
    entries: HashMap<NadirTileKey, (u64, u64, TextureHandle)>,
    seq: u64,
}

impl NadirTextureCache {
    fn touch(&mut self, key: NadirTileKey, pass_nr: u64) -> Option<TextureHandle> {
        let ent = self.entries.get_mut(&key)?;
        self.seq = self.seq.wrapping_add(1);
        ent.0 = pass_nr;
        ent.1 = self.seq;
        Some(ent.2.clone())
    }

    fn insert(&mut self, key: NadirTileKey, handle: TextureHandle, pass_nr: u64) {
        self.seq = self.seq.wrapping_add(1);
        self.entries.insert(key, (pass_nr, self.seq, handle));
    }

    /// Evicts least-recently-used textures from strictly earlier passes until at or below capacity.
    fn evict_stale(&mut self, current_pass: u64, max_entries: usize) {
        while self.entries.len() > max_entries {
            let victim = self
                .entries
                .iter()
                .filter(|(_, (last_pass, _, _))| *last_pass < current_pass)
                .min_by_key(|(_, (last_pass, last_seq, _))| (*last_pass, *last_seq))
                .map(|(&k, _)| k);
            let Some(k) = victim else {
                break;
            };
            self.entries.remove(&k);
        }
    }
}

/// Resolves nadir ground coordinates, heading, and natural optical swath width for EVERY target type.
pub fn resolve_nadir_target(
    sel: &SelectedTarget,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    now: DateTime<Utc>,
) -> Option<NadirTargetInfo> {
    match sel {
        SelectedTarget::Aircraft(icao) => {
            let ac = telemetry.aircraft.iter().find(|a| &a.icao24 == icao)?;
            let kin = ac.current_kinematics(now);
            let alt_km = if ac.on_ground {
                0.0
            } else {
                (kin.alt_m / 1000.0).max(0.05)
            };
            // Low approach / ground -> crisp ~0.3 km swath; cruise FL350 -> ~4.5 km swath (zoomable to 0.3 km!)
            let base_swath_km = if ac.on_ground {
                0.30
            } else {
                (alt_km * 0.42).clamp(0.30, 5.2)
            };
            Some(NadirTargetInfo {
                lat_deg: kin.lat_deg,
                lon_deg: kin.lon_deg,
                alt_km,
                heading_deg: Some(kin.fuselage_heading_deg),
                base_swath_km,
                is_orbital: false,
                is_moving: !ac.on_ground,
            })
        }
        SelectedTarget::Satellite(norad_id) => {
            let sat = telemetry.find_satellite(*norad_id)?;
            if !sat.valid {
                return None;
            }
            // Compute instantaneous ground-track heading via short forward SGP4 step or velocity vector
            let hdg = estimate_satellite_heading_deg(sat);
            let alt_km = sat.alt_km.max(180.0);
            let base_swath_km = (alt_km * 0.65).clamp(45.0, 1800.0);
            Some(NadirTargetInfo {
                lat_deg: sat.lat_deg,
                lon_deg: sat.lon_deg,
                alt_km,
                heading_deg: hdg,
                base_swath_km,
                is_orbital: true,
                is_moving: true,
            })
        }
        SelectedTarget::PowerPlant(id) => {
            let p = telemetry.power_plants.iter().find(|p| &p.id == id)?;
            let swath = match p.kind {
                crate::feeds::global_intel::PowerPlantKind::Nuclear => 0.75,
                crate::feeds::global_intel::PowerPlantKind::Hydro => 1.60,
                crate::feeds::global_intel::PowerPlantKind::Solar => 2.20,
                crate::feeds::global_intel::PowerPlantKind::Wind => 4.00,
                crate::feeds::global_intel::PowerPlantKind::LngOilGas => 1.20,
            };
            Some(NadirTargetInfo {
                lat_deg: p.lat_deg,
                lon_deg: p.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: swath,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::Ship(mmsi) => {
            let s = telemetry.ships.get(mmsi)?;
            Some(NadirTargetInfo {
                lat_deg: s.lat_deg,
                lon_deg: s.lon_deg,
                alt_km: 0.0,
                heading_deg: Some(s.cog_deg),
                base_swath_km: 0.45,
                is_orbital: false,
                is_moving: s.sog_knots > 0.4,
            })
        }
        SelectedTarget::Datacenter(id) => {
            let d = telemetry.datacenters.iter().find(|d| &d.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: d.lat_deg,
                lon_deg: d.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 0.55,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::Station(idx) => {
            let st = geo.landing_stations.get(*idx)?;
            Some(NadirTargetInfo {
                lat_deg: st.lat,
                lon_deg: st.lon,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 0.85,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::SubmarineCable(idx) => {
            let c = geo.cables.get(*idx)?;
            Some(NadirTargetInfo {
                lat_deg: c.anchor_lat,
                lon_deg: c.anchor_lon,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 24.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::Buoy(id) => {
            let b = telemetry.buoys.iter().find(|b| &b.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: b.lat_deg,
                lon_deg: b.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 6.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::ArgoFloat(id) => {
            let a = telemetry.argo_floats.iter().find(|a| &a.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: a.lat_deg,
                lon_deg: a.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 12.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::Glider(id) => {
            let g = telemetry.gliders.iter().find(|g| &g.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: g.lat_deg,
                lon_deg: g.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 8.0,
                is_orbital: false,
                is_moving: true,
            })
        }
        SelectedTarget::Earthquake(id) => {
            let q = telemetry.earthquakes.iter().find(|q| &q.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: q.lat_deg,
                lon_deg: q.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 12.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::GlobalEvent(id) => {
            let e = telemetry.global_events.iter().find(|e| &e.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: e.lat_deg,
                lon_deg: e.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 8.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::WeatherWarning(id) => {
            let w = telemetry.weather_warnings.iter().find(|w| &w.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: w.lat_deg,
                lon_deg: w.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 20.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::WeatherStation(id) => {
            let s = telemetry.weather_stations.iter().find(|s| &s.icao_id == id)?;
            Some(NadirTargetInfo {
                lat_deg: s.lat_deg,
                lon_deg: s.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 1.8,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::WeatherPoint => {
            let wx = telemetry
                .selected_weather
                .as_ref()
                .or(telemetry.pinpoint_weather.as_ref())?;
            Some(NadirTargetInfo {
                lat_deg: wx.lat_deg,
                lon_deg: wx.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 4.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::InternetOutage(id) => {
            let o = telemetry.internet_outages.iter().find(|o| &o.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: o.lat_deg,
                lon_deg: o.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 18.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::GpsJam(id) => {
            let z = telemetry.gps_jam_zones.iter().find(|z| &z.hex_id == id)?;
            Some(NadirTargetInfo {
                lat_deg: z.lat_deg,
                lon_deg: z.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 24.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::DsnDish(id) => {
            let d = telemetry.dsn_links.iter().find(|d| &d.dish_name == id)?;
            Some(NadirTargetInfo {
                lat_deg: d.station_lat,
                lon_deg: d.station_lon,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 0.55,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::OrbitalLaunch(id) => {
            let l = telemetry.launches.iter().find(|l| &l.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: l.lat_deg,
                lon_deg: l.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 0.90,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::NewsItem(id) => {
            let n = telemetry.news_items.iter().find(|n| &n.id == id)?;
            let swath = match n.location_precision {
                crate::feeds::events::LocationPrecision::Street => 0.45,
                crate::feeds::events::LocationPrecision::Landmark => 0.85,
                crate::feeds::events::LocationPrecision::City => 4.5,
                _ => 24.0,
            };
            Some(NadirTargetInfo {
                lat_deg: n.lat_deg,
                lon_deg: n.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: swath,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::RadiationSensor(id) => {
            let r = telemetry.radiation_sensors.iter().find(|r| &r.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: r.lat_deg,
                lon_deg: r.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 1.5,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::FinancialHub(id) => {
            let h = telemetry.financial_hubs.iter().find(|h| &h.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: h.lat_deg,
                lon_deg: h.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 0.90,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::NearEarthObject(id) => {
            let n = telemetry.near_earth_objects.iter().find(|n| &n.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: n.lat_deg,
                lon_deg: n.lon_deg,
                alt_km: 800.0,
                heading_deg: None,
                base_swath_km: 900.0,
                is_orbital: true,
                is_moving: true,
            })
        }
        SelectedTarget::Train(id) => {
            let tr = telemetry.trains.iter().find(|t| &t.id == id)?;
            let (lat, lon) = tr.current_position(now);
            Some(NadirTargetInfo {
                lat_deg: lat,
                lon_deg: lon,
                alt_km: 0.0,
                heading_deg: Some(tr.heading_deg as f64),
                base_swath_km: 0.35,
                is_orbital: false,
                is_moving: tr.speed_kmh > 2.0,
            })
        }
        SelectedTarget::RailStatus(id) => {
            let rs = telemetry.rail_statuses.iter().find(|r| &r.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: rs.lat_deg,
                lon_deg: rs.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 2.5,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::WeatherBalloon(id) => {
            let b = telemetry.weather_balloons.iter().find(|b| &b.id == id)?;
            let alt_km = (b.alt_m / 1000.0).max(0.2);
            Some(NadirTargetInfo {
                lat_deg: b.lat_deg,
                lon_deg: b.lon_deg,
                alt_km,
                heading_deg: Some(b.heading_deg as f64),
                base_swath_km: (alt_km * 0.55).clamp(1.2, 24.0),
                is_orbital: false,
                is_moving: true,
            })
        }
        SelectedTarget::AirportDelay(iata) => {
            let d = telemetry.airport_delays.iter().find(|d| &d.iata == iata)?;
            Some(NadirTargetInfo {
                lat_deg: d.lat_deg,
                lon_deg: d.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 4.5,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::TideGauge(code) => {
            let tg = telemetry.tide_gauges.iter().find(|t| &t.code == code)?;
            Some(NadirTargetInfo {
                lat_deg: tg.lat_deg,
                lon_deg: tg.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 2.2,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::Chokepoint(id) => {
            let cp = telemetry.chokepoints.iter().find(|c| &c.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: cp.lat_deg,
                lon_deg: cp.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 32.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::RiverFlood(id) => {
            let rf = telemetry.river_floods.iter().find(|f| &f.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: rf.lat_deg,
                lon_deg: rf.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 14.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::GridNode(id) => {
            let gn = telemetry.grid_nodes.iter().find(|n| &n.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: gn.lat_deg,
                lon_deg: gn.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 12.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::DeepSpaceEvent(id) => {
            let ds = telemetry.deep_space_events.iter().find(|e| &e.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: ds.lat_deg,
                lon_deg: ds.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 80.0,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::Humanitarian(id) => {
            let hu = telemetry.humanitarian_alerts.iter().find(|h| &h.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: hu.lat_deg,
                lon_deg: hu.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: if hu.is_country_centroid { 160.0 } else { 24.0 },
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::GroundActivity(id) => {
            let ga = telemetry.ground_activities.iter().find(|a| &a.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: ga.lat_deg,
                lon_deg: ga.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                base_swath_km: 1.8,
                is_orbital: false,
                is_moving: false,
            })
        }
        SelectedTarget::BioSighting(id) => {
            let bs = telemetry.bio_sightings.iter().find(|b| &b.id == id)?;
            Some(NadirTargetInfo {
                lat_deg: bs.lat_deg,
                lon_deg: bs.lon_deg,
                alt_km: 0.0,
                heading_deg: None,
                // Keep wide swath when coordinates are obscured for threatened species!
                base_swath_km: if bs.obscured { 45.0 } else { 3.5 },
                is_orbital: false,
                is_moving: false,
            })
        }
    }
}

/// Estimates instantaneous satellite ground-track heading from orbital inclination & current latitude.
fn estimate_satellite_heading_deg(sat: &crate::feeds::satellites::TrackedSatellite) -> Option<f64> {
    let inc = sat.inclination_deg.to_radians();
    let lat = sat.lat_deg.to_radians();
    let cos_lat = lat.cos().abs().max(0.05);
    let sin_az = (inc.cos() / cos_lat).clamp(-1.0, 1.0);
    let az_deg = sin_az.asin().to_degrees();
    Some(az_deg.rem_euclid(360.0))
}

/// Formats ground swath width cleanly (`0.3 KM`, `1.4 KM`, `285 KM`).
pub fn format_swath_km(swath_km: f64) -> String {
    if swath_km < 10.0 {
        format!("{swath_km:.1} KM")
    } else if swath_km < 1000.0 {
        format!("{swath_km:.0} KM")
    } else {
        format!("{:.0} KM", swath_km)
    }
}

/// Renders the compact `[VIEW | 3D MODEL | BOTH]` toggle strip (also used standalone when `Model3D`
/// mode is active so the user can always bring `"VIEW BELOW"` back with 1 click).
pub fn draw_viewport_mode_strip(
    ui: &mut Ui,
    mode: &mut InspectorViewportMode,
    has_wireframe: bool,
    pal: &HudPalette,
) -> bool {
    if !has_wireframe {
        return false;
    }
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0_f32;
        for (m, lbl) in [
            (InspectorViewportMode::ViewBelow, "VIEW BELOW"),
            (InspectorViewportMode::Model3D, "3D MODEL"),
            (InspectorViewportMode::Both, "BOTH"),
        ] {
            let active = *mode == m;
            let btn = egui::Button::new(
                egui::RichText::new(lbl)
                    .font(FontId::monospace(8.4_f32))
                    .color(if active { pal.accent_bright } else { pal.text_dim })
                    .strong(),
            )
            .fill(if active { pal.bg_active } else { pal.bg_deep })
            .stroke(Stroke::new(
                if active { 1.1_f32 } else { 0.8_f32 },
                if active { pal.accent } else { pal.border_dim },
            ))
            .corner_radius(CornerRadius::same(2))
            .min_size(Vec2::new(0.0_f32, 18.0_f32));
            if ui.add(btn).clicked() && !active {
                *mode = m;
                changed = true;
            }
        }
    });
    changed
}

/// Draws the interactive Live Nadir `"VIEW BELOW"` optical sensor viewport.
/// Returns a `NadirFetchRequest` so the frame loop streams any missing/lookahead tiles off-thread.
#[allow(clippy::too_many_arguments)]
pub fn draw_nadir_viewport(
    ui: &mut Ui,
    id_salt: &str,
    target: NadirTargetInfo,
    telemetry: &mut TelemetryState,
    pal: &HudPalette,
    now: DateTime<Utc>,
    size: Vec2,
    inspector_mode: Option<&mut InspectorViewportMode>,
    has_wireframe: bool,
    mode_changed_out: Option<&mut bool>,
) -> NadirFetchRequest {
    let state_id = Id::new(("terra_nadir_ui_state", id_salt));
    let mut st = ui
        .ctx()
        .data_mut(|d| d.get_temp::<NadirUiState>(state_id).unwrap_or_default());

    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());

    // Scroll-wheel optical zoom when hovering the VIEW BELOW viewport
    if resp.hovered() {
        let scroll_y = ui.ctx().input(|i| i.raw_scroll_delta.y);
        if scroll_y > 6.0 && st.zoom_idx + 1 < ZOOM_STEPS.len() {
            st.zoom_idx += 1;
        } else if scroll_y < -6.0 && st.zoom_idx > 0 {
            st.zoom_idx -= 1;
        }
    }

    let zoom_mult = ZOOM_STEPS[st.zoom_idx.min(ZOOM_STEPS.len() - 1)];
    let swath_km = (target.base_swath_km / zoom_mult).clamp(0.12, 3200.0);

    // Determine whether an orbital target is currently on Earth's night side (for AUTO Black Marble!)
    let (_, _, sun_dir) = subsolar_point(now);
    let sub_unit = geodetic_to_world_dvec3(target.lat_deg, target.lon_deg, 0.0).normalize();
    let is_night_orbital = target.is_orbital && sub_unit.dot(sun_dir) < -0.05;

    let max_z = st.mode.max_zoom();
    let z = select_nadir_zoom(target.lat_deg, swath_km, rect.width(), max_z);
    let bucket = nadir_mode_bucket(st.mode, is_night_orbital);

    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(2), pal.bg_deep);

    // Composite 3x3 (or 5x5 when rotated) Web Mercator tile grid into the clipped viewport rect
    let max_c = 1i64 << z;
    let (fx, fy) = lon_lat_to_tile_f(target.lat_deg, target.lon_deg, z);
    let cx = fx.floor() as i64;
    let cy = fy.floor() as i64;

    // Exact screen pixels per Mercator tile so ground swath matches `swath_km` 1:1
    let cos_lat = target.lat_deg.to_radians().cos().abs().max(0.12);
    let tile_width_km = (40_075.016_686 * cos_lat) / (max_c as f64);
    let px_per_tile = ((tile_width_km / swath_km) * rect.width() as f64).clamp(48.0, 1024.0) as f32;

    let rot_rad = if st.track_up {
        target.heading_deg.unwrap_or(0.0).to_radians() as f32
    } else {
        0.0_f32
    };
    let (sin_r, cos_r) = (-rot_rad).sin_cos();
    let center = rect.center();

    let to_screen = |dx_tiles: f32, dy_tiles: f32| -> Pos2 {
        let px = dx_tiles * px_per_tile;
        let py = dy_tiles * px_per_tile;
        pos2(
            center.x + px * cos_r - py * sin_r,
            center.y + px * sin_r + py * cos_r,
        )
    };

    // Per-egui-context GPU TextureHandle LRU cache (completely isolated from 3D globe atlas)
    let pass_nr = ui.ctx().cumulative_pass_nr();
    let tex_cache_id = Id::new("terra_nadir_egui_textures");
    let mut tex_cache: NadirTextureCache = ui
        .ctx()
        .data_mut(|d| d.remove_temp::<NadirTextureCache>(tex_cache_id))
        .unwrap_or_default();

    let mut active_attr = telemetry.nadir_tiles.last_attribution.clone();
    let mut active_tag = telemetry.nadir_tiles.last_short_tag.clone();
    let mut any_tile_drawn = false;

    for dy in -1i64..=1 {
        for dx in -1i64..=1 {
            let tx = (cx + dx).rem_euclid(max_c) as u32;
            let ty = (cy + dy).clamp(0, max_c - 1) as u32;
            let want_key = NadirTileKey { bucket, z, x: tx, y: ty };

            let Some((found_key, uv)) = telemetry.nadir_tiles.find_exact_or_ancestor(want_key)
            else {
                continue;
            };

            // Touch LRU & obtain/upload egui TextureHandle
            let handle = if let Some(h) = tex_cache.touch(found_key, pass_nr) {
                if let Some(ent) = telemetry.nadir_tiles.touch_and_get(found_key) {
                    if found_key == want_key {
                        active_attr = ent.attribution.clone();
                        active_tag = ent.short_tag.clone();
                    }
                }
                h
            } else if let Some(ent) = telemetry.nadir_tiles.touch_and_get(found_key) {
                if found_key == want_key {
                    active_attr = ent.attribution.clone();
                    active_tag = ent.short_tag.clone();
                }
                if ent.rgba.len() == (SAT_TILE_PX * SAT_TILE_PX * 4) as usize {
                    let img = ColorImage::from_rgba_unmultiplied(
                        [SAT_TILE_PX as usize, SAT_TILE_PX as usize],
                        &ent.rgba,
                    );
                    let h = ui.ctx().load_texture(
                        format!(
                            "nadir_{}_{}_{}_{}",
                            found_key.bucket, found_key.z, found_key.x, found_key.y
                        ),
                        img,
                        TextureOptions::LINEAR,
                    );
                    tex_cache.insert(found_key, h.clone(), pass_nr);
                    h
                } else {
                    continue;
                }
            } else {
                continue;
            };

            let x0 = (cx + dx) as f32 - fx as f32;
            let y0 = (cy + dy) as f32 - fy as f32;
            let x1 = x0 + 1.0_f32;
            let y1 = y0 + 1.0_f32;

            let p00 = to_screen(x0, y0);
            let p10 = to_screen(x1, y0);
            let p11 = to_screen(x1, y1);
            let p01 = to_screen(x0, y1);

            let mut mesh = Mesh::with_texture(handle.id());
            mesh.vertices.push(Vertex { pos: p00, uv: pos2(uv[0], uv[1]), color: Color32::WHITE });
            mesh.vertices.push(Vertex { pos: p10, uv: pos2(uv[2], uv[1]), color: Color32::WHITE });
            mesh.vertices.push(Vertex { pos: p11, uv: pos2(uv[2], uv[3]), color: Color32::WHITE });
            mesh.vertices.push(Vertex { pos: p01, uv: pos2(uv[0], uv[3]), color: Color32::WHITE });
            mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
            p.add(egui::Shape::mesh(mesh));
            any_tile_drawn = true;
        }
    }

    tex_cache.evict_stale(pass_nr, MAX_NADIR_GPU_TEXTURES);
    ui.ctx().data_mut(|d| d.insert_temp(tex_cache_id, tex_cache));

    // Subtle radar grid placeholder while initial tiles stream in
    if !any_tile_drawn {
        let grid_col = Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 26);
        for i in 1..6 {
            let x = rect.left() + rect.width() * (i as f32 / 6.0);
            p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(0.7_f32, grid_col));
        }
        for j in 1..4 {
            let y = rect.top() + rect.height() * (j as f32 / 4.0);
            p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(0.7_f32, grid_col));
        }
        p.text(
            pos2(center.x, center.y + 22.0),
            Align2::CENTER_CENTER,
            "ACQUIRING NADIR OPTICAL FEED...",
            FontId::monospace(8.5_f32),
            pal.text_dim,
        );
    }

    // Subtle vignette framing edges so HUD overlays stay ultra-legible over bright snow/clouds
    let glass_bg = Color32::from_rgba_unmultiplied(8, 12, 16, 198);
    let glass_active = Color32::from_rgba_unmultiplied(28, 36, 42, 224);
    let glass_stroke = Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(210, 230, 240, 46));
    let ret_col = if pal.warn.r() > 200 { pal.warn } else { pal.accent_bright };

    // Center Nadir Crosshair Reticle (`+` with center dot & crisp dark shadow casing)
    let shadow = Stroke::new(3.2_f32, Color32::from_rgba_unmultiplied(4, 8, 10, 210));
    let arm = Stroke::new(1.7_f32, ret_col);
    let gap = 5.0_f32;
    let len = 13.5_f32;
    for (a, b) in [
        (pos2(center.x - len, center.y), pos2(center.x - gap, center.y)),
        (pos2(center.x + gap, center.y), pos2(center.x + len, center.y)),
        (pos2(center.x, center.y - len), pos2(center.x, center.y - gap)),
        (pos2(center.x, center.y + gap), pos2(center.x, center.y + len)),
    ] {
        p.line_segment([a, b], shadow);
        p.line_segment([a, b], arm);
    }
    p.circle_filled(center, 3.0_f32, Color32::from_rgba_unmultiplied(4, 8, 10, 220));
    p.circle_filled(center, 1.8_f32, ret_col);

    // Top-left pill: `VIEW BELOW · 0.3 KM ACROSS` + clickable imagery mode tag (`AUTO`/`VIIRS`/`NIGHT`/`CLARITY`)
    let swath_label = format!("VIEW BELOW · {} ACROSS", format_swath_km(swath_km));
    let swath_g = p.layout_no_wrap(swath_label, FontId::monospace(8.6_f32), Color32::from_rgb(236, 244, 248));
    let tl_rect = Rect::from_min_size(
        pos2(rect.left() + 6.0, rect.top() + 6.0),
        Vec2::new(swath_g.size().x + 12.0, 19.0),
    );
    p.rect_filled(tl_rect, CornerRadius::same(4), glass_bg);
    p.rect_stroke(tl_rect, CornerRadius::same(4), glass_stroke, StrokeKind::Inside);
    p.galley(pos2(tl_rect.left() + 6.0, tl_rect.center().y - swath_g.size().y * 0.5), swath_g, Color32::WHITE);

    // Compact source mode cycler pill beside top-left (`AUTO` / `DAY` / `VIIRS` / `NIGHT` / `CLARITY`)
    let mode_txt = if st.mode == NadirImageryMode::Auto {
        active_tag.as_str()
    } else {
        st.mode.label()
    };
    let mode_g = p.layout_no_wrap(mode_txt.to_string(), FontId::monospace(7.6_f32), pal.accent_bright);
    let mode_rect = Rect::from_min_size(
        pos2(tl_rect.right() + 4.0, rect.top() + 6.0),
        Vec2::new((mode_g.size().x + 10.0).min((rect.right() - tl_rect.right() - 38.0).max(0.0)), 19.0),
    );
    if mode_rect.width() >= 34.0 {
        let m_resp = ui.interact(mode_rect, Id::new((id_salt, "nadir_src_mode")), Sense::click());
        p.rect_filled(
            mode_rect,
            CornerRadius::same(4),
            if m_resp.hovered() { glass_active } else { glass_bg },
        );
        p.rect_stroke(mode_rect, CornerRadius::same(4), glass_stroke, StrokeKind::Inside);
        p.galley(
            pos2(mode_rect.left() + 5.0, mode_rect.center().y - mode_g.size().y * 0.5),
            mode_g,
            pal.accent_bright,
        );
        if m_resp
            .on_hover_text("Click to cycle imagery source: AUTO (8-country 8–30cm + Esri 0.3m + Auto Night) → ESRI 0.3m → ESRI CLARITY → LIVE VIIRS → BLACK MARBLE NIGHT")
            .clicked()
        {
            st.mode = st.mode.next();
        }
    }

    // Top-right circular compass / heading chevron (click toggles NORTH-UP <-> TRACK-UP)
    let compass_r = 12.5_f32;
    let compass_c = pos2(rect.right() - 18.0, rect.top() + 18.0);
    let compass_rect = Rect::from_center_size(compass_c, Vec2::splat(compass_r * 2.0));
    let comp_resp = ui.interact(compass_rect, Id::new((id_salt, "nadir_compass")), Sense::click());
    p.circle_filled(
        compass_c,
        compass_r,
        if comp_resp.hovered() || st.track_up { glass_active } else { glass_bg },
    );
    p.circle_stroke(
        compass_c,
        compass_r,
        if st.track_up { Stroke::new(1.1_f32, ret_col) } else { glass_stroke },
    );
    let arrow_angle = if st.track_up {
        0.0_f32
    } else {
        target.heading_deg.unwrap_or(0.0).to_radians() as f32
    };
    let (sa, ca) = arrow_angle.sin_cos();
    let rot_pt = |lx: f32, ly: f32| -> Pos2 {
        pos2(compass_c.x + lx * ca - ly * sa, compass_c.y + lx * sa + ly * ca)
    };
    let tip = rot_pt(0.0, -7.2);
    let r_wing = rot_pt(5.2, 5.6);
    let notch = rot_pt(0.0, 2.6);
    let l_wing = rot_pt(-5.2, 5.6);
    // Render crisp sleek outlined chevron (two convex halves + crisp closed stroke, matching reference)
    let fill_col = Color32::from_rgba_unmultiplied(245, 250, 252, 48);
    let stroke_col = Stroke::new(1.5_f32, Color32::from_rgb(245, 250, 252));
    p.add(egui::Shape::convex_polygon(vec![tip, r_wing, notch], fill_col, Stroke::NONE));
    p.add(egui::Shape::convex_polygon(vec![tip, notch, l_wing], fill_col, Stroke::NONE));
    p.add(egui::Shape::closed_line(vec![tip, r_wing, notch, l_wing], stroke_col));
    let comp_tip = match target.heading_deg {
        Some(h) => format!(
            "Heading {:03.0}° · {} (click to toggle North-Up / Track-Up)",
            h,
            if st.track_up { "TRACK-UP" } else { "NORTH-UP" }
        ),
        None => "North-Up orientation".to_string(),
    };
    if comp_resp.on_hover_text(comp_tip).clicked() && target.heading_deg.is_some() {
        st.track_up = !st.track_up;
    }

    // Bottom-left segmented mode switcher `[VIEW | 3D MODEL | BOTH]` (when in Right Inspector)
    let bot_y = rect.bottom() - 34.0;
    if let (Some(cur_mode), true) = (inspector_mode, has_wireframe) {
        let mut bx = rect.left() + 6.0;
        let btn_h = 20.0_f32;
        let specs = [
            (InspectorViewportMode::ViewBelow, "VIEW"),
            (InspectorViewportMode::Model3D, "3D MODEL"),
            (InspectorViewportMode::Both, "BOTH"),
        ];
        let mut changed = false;
        for (m, lbl) in specs {
            let active = *cur_mode == m;
            let fg = if active { ret_col } else { Color32::from_rgb(206, 220, 228) };
            let g = p.layout_no_wrap(lbl.to_string(), FontId::monospace(8.2_f32), fg);
            let r = Rect::from_min_size(pos2(bx, bot_y), Vec2::new(g.size().x + 11.0, btn_h));
            let br = ui.interact(r, Id::new((id_salt, "nadir_mode", lbl)), Sense::click());
            p.rect_filled(
                r,
                CornerRadius::same(3),
                if active || br.hovered() { glass_active } else { glass_bg },
            );
            p.rect_stroke(
                r,
                CornerRadius::same(3),
                if active { Stroke::new(1.0_f32, ret_col) } else { glass_stroke },
                StrokeKind::Inside,
            );
            p.galley(pos2(r.left() + 5.5, r.center().y - g.size().y * 0.5), g, fg);
            if br.clicked() && !active {
                *cur_mode = m;
                changed = true;
            }
            bx = r.right() + 2.0;
        }
        if let Some(flag) = mode_changed_out {
            *flag = changed;
        }
    }

    // Bottom-right optical zoom control `[−  1×  +]`
    let zoom_w = 78.0_f32;
    let zoom_h = 20.0_f32;
    let zoom_rect = Rect::from_min_size(
        pos2(rect.right() - zoom_w - 6.0, bot_y),
        Vec2::new(zoom_w, zoom_h),
    );
    p.rect_filled(zoom_rect, CornerRadius::same(4), glass_bg);
    p.rect_stroke(zoom_rect, CornerRadius::same(4), glass_stroke, StrokeKind::Inside);

    let minus_r = Rect::from_min_size(zoom_rect.min, Vec2::new(22.0, zoom_h));
    let plus_r = Rect::from_min_size(pos2(zoom_rect.right() - 22.0, zoom_rect.top()), Vec2::new(22.0, zoom_h));
    let m_resp = ui.interact(minus_r, Id::new((id_salt, "nadir_zm_minus")), Sense::click());
    let p_resp = ui.interact(plus_r, Id::new((id_salt, "nadir_zm_plus")), Sense::click());
    if m_resp.hovered() {
        p.rect_filled(minus_r, CornerRadius::same(3), glass_active);
    }
    if p_resp.hovered() {
        p.rect_filled(plus_r, CornerRadius::same(3), glass_active);
    }
    p.text(
        minus_r.center(),
        Align2::CENTER_CENTER,
        "−",
        FontId::monospace(11.0_f32),
        if st.zoom_idx > 0 { Color32::WHITE } else { pal.text_dim },
    );
    p.text(
        zoom_rect.center(),
        Align2::CENTER_CENTER,
        ZOOM_LABELS[st.zoom_idx.min(ZOOM_LABELS.len() - 1)],
        FontId::monospace(8.6_f32),
        Color32::from_rgb(240, 248, 252),
    );
    p.text(
        plus_r.center(),
        Align2::CENTER_CENTER,
        "+",
        FontId::monospace(11.0_f32),
        if st.zoom_idx + 1 < ZOOM_STEPS.len() { Color32::WHITE } else { pal.text_dim },
    );
    if m_resp.on_hover_text("Zoom out (wider swath)").clicked() && st.zoom_idx > 0 {
        st.zoom_idx -= 1;
    }
    if p_resp.on_hover_text("Zoom in (finer detail)").clicked() && st.zoom_idx + 1 < ZOOM_STEPS.len() {
        st.zoom_idx += 1;
    }

    // Bottom micro-attribution strip (honors Esri / IGN / swisstopo / NASA GIBS attribution)
    let attr_rect = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 12.0), rect.max);
    p.rect_filled(attr_rect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(4, 8, 12, 185));
    p.text(
        pos2(rect.left() + 5.0, rect.bottom() - 1.5),
        Align2::LEFT_BOTTOM,
        &active_attr,
        FontId::monospace(6.8_f32),
        Color32::from_rgb(176, 198, 212),
    );
    p.text(
        pos2(rect.right() - 5.0, rect.bottom() - 1.5),
        Align2::RIGHT_BOTTOM,
        format!("z{z}"),
        FontId::monospace(6.8_f32),
        pal.text_dim,
    );

    // Outer frame border matching HUD panel chrome
    p.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, pal.border_dim),
        StrokeKind::Inside,
    );

    ui.ctx().data_mut(|d| d.insert_temp(state_id, st));

    NadirFetchRequest {
        lat_deg: target.lat_deg,
        lon_deg: target.lon_deg,
        heading_deg: target.heading_deg,
        z,
        mode: st.mode,
        is_night_orbital,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feeds::TelemetryState;
    use crate::geo_data::GeoDataset;

    #[test]
    fn resolve_nadir_target_covers_sites_satellites_and_swath_formatting() {
        let tele = TelemetryState::new();
        let geo = GeoDataset::build_embedded();
        let now = Utc::now();

        let sz = resolve_nadir_target(
            &SelectedTarget::PowerPlant("npp_uk_sizewell_b".into()),
            &tele,
            &geo,
            now,
        )
        .expect("Sizewell B nadir target");
        assert!((sz.lat_deg - 52.214).abs() < 0.05);
        assert!((sz.base_swath_km - 0.75).abs() < 1e-3);
        assert!(!sz.is_orbital);

        assert_eq!(format_swath_km(0.32), "0.3 KM");
        assert_eq!(format_swath_km(4.78), "4.8 KM");
        assert_eq!(format_swath_km(284.4), "284 KM");
    }

    #[test]
    fn nadir_texture_cache_lru_never_evicts_current_pass_textures() {
        let ctx = egui::Context::default();
        let mut cache = NadirTextureCache::default();

        // Populate 90 textures across early passes (0..10), then evict at pass 10 -> capped at 84.
        for i in 0..90u32 {
            let key = NadirTileKey { bucket: 0, z: 16, x: i, y: 0 };
            let pass_nr = (i / 9) as u64;
            let h = ctx.load_texture(
                format!("test_nadir_{i}"),
                ColorImage::example(),
                TextureOptions::LINEAR,
            );
            cache.insert(key, h, pass_nr);
        }
        cache.evict_stale(10, MAX_NADIR_GPU_TEXTURES);
        assert_eq!(cache.entries.len(), MAX_NADIR_GPU_TEXTURES);
        // Oldest 6 keys (0..6, from pass 0) must have been evicted first.
        for i in 0..6u32 {
            assert!(!cache.entries.contains_key(&NadirTileKey { bucket: 0, z: 16, x: i, y: 0 }));
        }

        // Now simulate zooming in on pass 11: touch 4 existing tiles + insert 5 new tiles (exceeding 84).
        let current_pass = 11;
        let mut used_this_pass = Vec::new();
        for i in 6..10u32 {
            let key = NadirTileKey { bucket: 0, z: 16, x: i, y: 0 };
            let h = cache.touch(key, current_pass).expect("existing tile retained");
            used_this_pass.push((key, h.id()));
        }
        for i in 100..105u32 {
            let key = NadirTileKey { bucket: 0, z: 17, x: i, y: 0 };
            let h = ctx.load_texture(
                format!("test_nadir_zoom_{i}"),
                ColorImage::example(),
                TextureOptions::LINEAR,
            );
            used_this_pass.push((key, h.id()));
            cache.insert(key, h, current_pass);
        }
        cache.evict_stale(current_pass, MAX_NADIR_GPU_TEXTURES);

        assert_eq!(cache.entries.len(), MAX_NADIR_GPU_TEXTURES);
        // Every single tile touched or inserted on pass 11 must still be alive in the cache.
        for (key, _) in &used_this_pass {
            assert!(cache.entries.contains_key(key), "current-pass tile {key:?} was evicted!");
        }

        // Verify none of the current-pass TextureIds appear in egui's textures_delta.free.
        let out = ctx.run(egui::RawInput::default(), |_| {});
        for (_, tex_id) in &used_this_pass {
            assert!(
                !out.textures_delta.free.contains(tex_id),
                "current-pass texture {tex_id:?} was freed!"
            );
        }
    }
}
