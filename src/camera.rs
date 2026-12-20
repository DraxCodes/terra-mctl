//! Smooth inertial orbital & 2D orthographic tactical map camera with f64 precision,
//! non-collapsing 3D<->2D projection transition, ellipsoid ray occlusion, high-altitude
//! satellite framing (e.g. GPS at 20,200 km), and ENU screen-space heading projection.

use glam::{DMat3, DMat4, DVec3, Mat4, Vec2, Vec3};

use crate::config::ProjectionMode;
use crate::geodesy::{
    enu_basis, geodetic_to_flat_vec2, geodetic_to_world_dvec3, FLAT_MAP_HALF_HEIGHT,
    FLAT_MAP_HALF_WIDTH, WGS84_A_KM, WGS84_A_M, WGS84_B_NORM,
};
use crate::wireframe::solid_aircraft::aircraft_basis;

/// Active camera framing mode: standard planetary orbit, pilot's-eye cockpit view,
/// or trailing 3D chase camera with skinned airframe rendering.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CameraViewMode {
    #[default]
    Orbital,
    Cockpit(String),
    Chase(String),
}

/// Curated chase-camera viewing angles for inspecting the 3D PBR aircraft in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChaseCameraAngle {
    /// Elevated rear 3/4 view showcasing 3D fuselage contour, engines & livery (default).
    #[default]
    RearQuarter,
    /// Tight trailing tail chase view.
    CloseTail,
    /// Starboard wingtip/engine cinematic profile view.
    WingView,
    /// High tactical overhead chase angle.
    Overhead,
}

impl ChaseCameraAngle {
    pub const ALL: [ChaseCameraAngle; 4] = [
        Self::RearQuarter,
        Self::CloseTail,
        Self::WingView,
        Self::Overhead,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::RearQuarter => Self::CloseTail,
            Self::CloseTail => Self::WingView,
            Self::WingView => Self::Overhead,
            Self::Overhead => Self::RearQuarter,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::RearQuarter => "REAR 3/4",
            Self::CloseTail => "CLOSE",
            Self::WingView => "WING",
            Self::Overhead => "TOP",
        }
    }

    /// `(azimuth_offset_rad, pitch_offset_rad, distance_multiplier)` relative to tail-rear axis.
    pub fn preset_offsets(self) -> (f64, f64, f64) {
        match self {
            Self::RearQuarter => (24.0_f64.to_radians(), 0.06, 1.00),
            Self::CloseTail => (0.0, -0.07, 0.72),
            Self::WingView => (74.0_f64.to_radians(), -0.04, 0.86),
            Self::Overhead => (12.0_f64.to_radians(), 0.74, 1.24),
        }
    }
}

/// Analytic critically damped 2nd-order spring step (stable for any `dt > 0`, zero overshoot).
#[inline]
fn critically_damped_step(value: f64, target: f64, vel: &mut f64, omega: f64, dt: f64) -> f64 {
    let delta = value - target;
    let exp = (-omega * dt).exp();
    let new_delta = (delta + (*vel + omega * delta) * dt) * exp;
    *vel = (*vel - (*vel + omega * delta) * omega * dt) * exp;
    target + new_delta
}

impl CameraViewMode {
    pub fn followed_aircraft(&self) -> Option<&str> {
        match self {
            CameraViewMode::Cockpit(id) | CameraViewMode::Chase(id) => Some(id.as_str()),
            CameraViewMode::Orbital => None,
        }
    }

    pub fn is_flight_view(&self) -> bool {
        !matches!(self, CameraViewMode::Orbital)
    }
}

/// Real-time double-precision flight camera pose & aircraft body frame for Cockpit / Chase views.
#[derive(Debug, Clone, Copy)]
pub struct FlightCameraPose {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub real_alt_m: f64,
    pub visual_alt_m: f64,
    pub body: DMat3,
    pub origin_world: DVec3,
    pub eye_world: DVec3,
    pub target_world: DVec3,
    pub up_world: DVec3,
    pub fov_y_rad: f64,
    pub near_m: f64,
    pub is_cockpit: bool,
    pub heading_deg: f64,
    pub pitch_deg: f64,
    pub roll_deg: f64,
}

/// Shared physical anchor used consistently across GPU rendering, mouse picking, HUD callouts, and Fly-To.
#[derive(Debug, Clone, Copy)]
pub struct WorldAnchor {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_km: f64,
    pub pos_globe: Vec3,
    pub pos_flat: Vec2,
}

impl WorldAnchor {
    pub fn from_geodetic(lat_deg: f64, lon_deg: f64, alt_m: f64) -> Self {
        let pos_globe = geodetic_to_world_dvec3(lat_deg, lon_deg, alt_m).as_vec3();
        let pos_flat = geodetic_to_flat_vec2(lat_deg, lon_deg);
        Self {
            lat_deg,
            lon_deg,
            alt_km: alt_m / 1000.0,
            pos_globe,
            pos_flat,
        }
    }

    pub fn from_world_and_geodetic(world: DVec3, lat_deg: f64, lon_deg: f64, alt_km: f64) -> Self {
        Self {
            lat_deg,
            lon_deg,
            alt_km,
            pos_globe: world.as_vec3(),
            pos_flat: geodetic_to_flat_vec2(lat_deg, lon_deg),
        }
    }
}

/// Precomputed per-frame camera projection & ellipsoid-occlusion state.
/// Built ONCE per frame via `PlanetCamera::frame(vw, vh)` to avoid recomputing
/// `view_proj_mat4()` across 25,000+ entities, picking checks, and HUD callouts.
#[derive(Debug, Clone, Copy)]
pub struct CameraFrame {
    pub vp: Mat4,
    pub eye: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    eye_scaled: DVec3,
    eye_c_term: f64,
    pub morph: f32,
    pub aspect: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,
}

impl CameraFrame {
    const INV_B: f64 = 1.0 / WGS84_B_NORM;
    const OCCLUDE_R2: f64 = 0.9975 * 0.9975;

    #[inline]
    pub fn is_occluded_by_earth(&self, point: DVec3) -> bool {
        if self.morph > 0.45 {
            return false;
        }
        let p = DVec3::new(point.x, point.y * Self::INV_B, point.z);
        let d = p - self.eye_scaled;
        let a = d.length_squared();
        if a < 1e-12 {
            return false;
        }
        let b = 2.0 * self.eye_scaled.dot(d);
        let disc = b * b - 4.0 * a * self.eye_c_term;
        if disc <= 0.0 {
            return false;
        }
        let sqrt_d = disc.sqrt();
        let inv_2a = 0.5 / a;
        let t1 = (-b - sqrt_d) * inv_2a;
        let t2 = (-b + sqrt_d) * inv_2a;
        (t1 > 0.001 && t1 < 0.992) || (t2 > 0.001 && t2 < 0.992)
    }

    #[inline]
    pub fn project_to_screen(&self, pos_globe: Vec3, pos_flat: Vec2) -> Option<(Vec2, f32)> {
        if self.morph < 0.45 && self.is_occluded_by_earth(pos_globe.as_dvec3()) {
            return None;
        }
        let pos = if self.morph <= 0.0001 {
            pos_globe
        } else {
            pos_globe.lerp(Vec3::new(pos_flat.x, pos_flat.y, 0.002), self.morph)
        };
        let clip = self.vp * pos.extend(1.0);
        if clip.w <= 0.00001 {
            return None;
        }
        let inv_w = 1.0 / clip.w;
        let ndc_x = clip.x * inv_w;
        let ndc_y = clip.y * inv_w;
        let ndc_z = clip.z * inv_w;
        if ndc_x.abs() > 1.08 || ndc_y.abs() > 1.08 || ndc_z < 0.0 || ndc_z > 1.0 {
            return None;
        }
        let sx = (ndc_x * 0.5 + 0.5) * self.viewport_w;
        let sy = (1.0 - (ndc_y * 0.5 + 0.5)) * self.viewport_h;
        Some((Vec2::new(sx, sy), ndc_z))
    }

    #[inline]
    pub fn project_heading_rad(
        &self,
        lat_deg: f64,
        lon_deg: f64,
        heading_deg: f64,
        pos_globe: Vec3,
        pos_flat: Vec2,
    ) -> f32 {
        if self.morph > 0.75 {
            // In entities.wgsl: rp = rot2d(p, a) = (px*cos(a) - py*sin(a), px*sin(a) + py*cos(a)),
            // with nose at rp=(0, +1). For clockwise heading +a from North (+Y), screen nose
            // at p=(sin(a), cos(a)) maps to rp=(0, +1) when angle = +heading_rad!
            return (heading_deg as f32).to_radians();
        }
        let (east, north, _) = enu_basis(lat_deg, lon_deg);
        let h_rad = heading_deg.to_radians();
        let tangent = (north * h_rad.cos() + east * h_rad.sin()).as_vec3();
        let p0 = if self.morph <= 0.0001 {
            pos_globe
        } else {
            pos_globe.lerp(Vec3::new(pos_flat.x, pos_flat.y, 0.002), self.morph)
        };
        let p1 = if self.morph <= 0.0001 {
            pos_globe + tangent * 0.015
        } else {
            (pos_globe + tangent * 0.015).lerp(
                Vec3::new(
                    pos_flat.x + (h_rad.sin() as f32) * 0.015,
                    pos_flat.y + (h_rad.cos() as f32) * 0.015,
                    0.002,
                ),
                self.morph,
            )
        };
        let c0 = self.vp * p0.extend(1.0);
        let c1 = self.vp * p1.extend(1.0);
        if c0.w.abs() < 1e-4 || c1.w.abs() < 1e-4 {
            return (heading_deg as f32).to_radians();
        }
        let ndc0 = c0.truncate() / c0.w;
        let ndc1 = c1.truncate() / c1.w;
        let dx = (ndc1.x - ndc0.x) * self.aspect;
        let dy = ndc1.y - ndc0.y;
        if dx * dx + dy * dy < 1e-10 {
            return (heading_deg as f32).to_radians();
        }
        dx.atan2(dy)
    }
}

pub struct PlanetCamera {
    /// Center target latitude / longitude in degrees
    pub lat_deg: f64,
    pub lon_deg: f64,
    /// Camera altitude above WGS-84 surface in km (1:1 physical scale, log-damped)
    pub altitude_km: f64,
    pub target_lat_deg: f64,
    pub target_lon_deg: f64,
    pub target_altitude_km: f64,

    /// Legacy-compatible Earth-radii distance (1.0 + altitude_km / WGS84_A_KM)
    pub distance: f64,
    /// Smooth quintic-eased morph parameter: 0.0 = 3D WGS-84 Globe, 1.0 = 2D MCTL Flat Map
    pub morph: f32,
    morph_linear: f32,
    pub target_morph: f32,

    /// Vertical field of view (radians) for 3D perspective
    pub fov_y_rad: f64,
    pub aspect: f64,

    /// Independent 2D orthographic framing (fills ~94% of viewport cleanly!)
    pub flat_center: Vec2,
    pub target_flat_center: Vec2,
    pub flat_zoom: f64,
    pub target_flat_zoom: f64,

    /// Tilted 3D orbital inspection angle in degrees (`0.0` = nadir, up to `55.0` oblique skyline view)
    pub tilt_deg: f64,
    pub target_tilt_deg: f64,

    /// Active flight camera mode (Orbital / Cockpit / Chase) + smoothed flight pose
    pub view_mode: CameraViewMode,
    pub chase_angle: ChaseCameraAngle,
    pub flight_pose: Option<FlightCameraPose>,
    pub look_yaw_rad: f64,
    pub look_pitch_rad: f64,
    pub chase_dist_mul: f64,
    smooth_flight_hdg_deg: Option<f64>,
    smooth_flight_pitch_deg: f64,
    smooth_flight_roll_deg: f64,
    flight_hdg_vel: f64,
    flight_pitch_vel: f64,
    flight_roll_vel: f64,
    smooth_chase_yaw: f64,
    smooth_chase_pitch: f64,
    smooth_chase_dist: f64,
    chase_yaw_vel: f64,
    chase_pitch_vel: f64,
    chase_dist_vel: f64,
}

impl PlanetCamera {
    pub const MIN_ALTITUDE_KM: f64 = 0.8;
    pub const MAX_ALTITUDE_KM: f64 = 72_000.0;
    /// Visual ground datum matching the 3,470m vector airport runways (+15m clearance)
    pub const FLIGHT_GROUND_DATUM_M: f64 = 3_485.0;

    pub fn new(lat_deg: f64, lon_deg: f64, altitude_km: f64, aspect: f64) -> Self {
        let alt = altitude_km.clamp(Self::MIN_ALTITUDE_KM, Self::MAX_ALTITUDE_KM);
        let dist = 1.0 + alt / WGS84_A_KM;
        Self {
            lat_deg,
            lon_deg,
            altitude_km: alt,
            target_lat_deg: lat_deg,
            target_lon_deg: lon_deg,
            target_altitude_km: alt,
            distance: dist,
            morph: 0.0,
            morph_linear: 0.0,
            target_morph: 0.0,
            fov_y_rad: 42.0_f64.to_radians(),
            aspect: aspect.max(0.1),
            flat_center: Vec2::ZERO,
            target_flat_center: Vec2::ZERO,
            flat_zoom: 1.0,
            target_flat_zoom: 1.0,
            tilt_deg: 0.0,
            target_tilt_deg: 0.0,
            view_mode: CameraViewMode::Orbital,
            chase_angle: ChaseCameraAngle::RearQuarter,
            flight_pose: None,
            look_yaw_rad: 0.0,
            look_pitch_rad: 0.0,
            chase_dist_mul: 1.0,
            smooth_flight_hdg_deg: None,
            smooth_flight_pitch_deg: 0.0,
            smooth_flight_roll_deg: 0.0,
            flight_hdg_vel: 0.0,
            flight_pitch_vel: 0.0,
            flight_roll_vel: 0.0,
            smooth_chase_yaw: ChaseCameraAngle::RearQuarter.preset_offsets().0,
            smooth_chase_pitch: ChaseCameraAngle::RearQuarter.preset_offsets().1,
            smooth_chase_dist: ChaseCameraAngle::RearQuarter.preset_offsets().2,
            chase_yaw_vel: 0.0,
            chase_pitch_vel: 0.0,
            chase_dist_vel: 0.0,
        }
    }

    /// Adjusts the 3D orbital inspection camera tilt angle (`0.0..=55.0` degrees).
    pub fn set_tilt_delta(&mut self, d_deg: f64) {
        self.target_tilt_deg = (self.target_tilt_deg + d_deg).clamp(0.0, 55.0);
    }

    pub fn set_tilt_deg(&mut self, deg: f64) {
        self.target_tilt_deg = deg.clamp(0.0, 55.0);
    }

    pub fn set_chase_angle(&mut self, angle: ChaseCameraAngle) {
        self.chase_angle = angle;
        self.look_yaw_rad = 0.0;
        self.look_pitch_rad = 0.0;
        self.chase_dist_mul = 1.0;
    }

    pub fn cycle_chase_angle(&mut self) {
        self.set_chase_angle(self.chase_angle.next());
    }

    pub fn set_view_mode(&mut self, mode: CameraViewMode) {
        if mode == self.view_mode {
            return;
        }
        if mode.is_flight_view() {
            // Flight views are always 3D globe perspective
            self.morph = 0.0;
            self.morph_linear = 0.0;
            self.target_morph = 0.0;
            self.look_yaw_rad = 0.0;
            self.look_pitch_rad = 0.0;
            self.chase_dist_mul = 1.0;
            if self.view_mode.followed_aircraft() != mode.followed_aircraft() {
                self.smooth_flight_hdg_deg = None;
                self.smooth_flight_pitch_deg = 0.0;
                self.smooth_flight_roll_deg = 0.0;
                self.flight_hdg_vel = 0.0;
                self.flight_pitch_vel = 0.0;
                self.flight_roll_vel = 0.0;
                let (py, pp, pd) = self.chase_angle.preset_offsets();
                self.smooth_chase_yaw = py;
                self.smooth_chase_pitch = pp;
                self.smooth_chase_dist = pd;
                self.chase_yaw_vel = 0.0;
                self.chase_pitch_vel = 0.0;
                self.chase_dist_vel = 0.0;
            }
        } else {
            if let Some(fp) = self.flight_pose {
                self.focus_on(
                    fp.lat_deg,
                    fp.lon_deg,
                    Some((fp.real_alt_m / 1000.0 * 3.5).clamp(25.0, 220.0)),
                );
            }
            self.flight_pose = None;
            self.smooth_flight_hdg_deg = None;
            self.flight_hdg_vel = 0.0;
            self.flight_pitch_vel = 0.0;
            self.flight_roll_vel = 0.0;
        }
        self.view_mode = mode;
    }

    pub fn exit_flight_view(&mut self) {
        self.set_view_mode(CameraViewMode::Orbital);
    }

    pub fn reset_flight_look(&mut self) {
        self.look_yaw_rad = 0.0;
        self.look_pitch_rad = 0.0;
        self.chase_dist_mul = 1.0;
    }

    /// Update the smoothed Cockpit or Chase camera pose from live aircraft kinematics.
    #[allow(clippy::too_many_arguments)]
    pub fn update_flight_pose(
        &mut self,
        dt_sec: f32,
        lat_deg: f64,
        lon_deg: f64,
        real_alt_m: f64,
        heading_deg: f64,
        pitch_deg: f64,
        roll_deg: f64,
        cockpit_eye_local: Vec3,
        chase_offset_local: Vec3,
    ) {
        let is_cockpit = matches!(self.view_mode, CameraViewMode::Cockpit(_));
        if !self.view_mode.is_flight_view() {
            self.flight_pose = None;
            return;
        }
        let dt = dt_sec.clamp(0.001, 0.1) as f64;
        // Critically damped spring frequencies: responsive in cockpit, cinematic lag in chase cam!
        let omega_att = if is_cockpit { 10.5 } else { 6.2 };
        let omega_roll = if is_cockpit { 10.0 } else { 4.8 };

        let sm_hdg = match self.smooth_flight_hdg_deg {
            Some(prev) => {
                let diff = ((heading_deg - prev + 540.0).rem_euclid(360.0)) - 180.0;
                let unwrapped_target = prev + diff;
                critically_damped_step(
                    prev,
                    unwrapped_target,
                    &mut self.flight_hdg_vel,
                    omega_att,
                    dt,
                )
                .rem_euclid(360.0)
            }
            None => {
                self.flight_hdg_vel = 0.0;
                heading_deg.rem_euclid(360.0)
            }
        };
        self.smooth_flight_hdg_deg = Some(sm_hdg);
        self.smooth_flight_pitch_deg = critically_damped_step(
            self.smooth_flight_pitch_deg,
            pitch_deg,
            &mut self.flight_pitch_vel,
            omega_att,
            dt,
        );
        self.smooth_flight_roll_deg = critically_damped_step(
            self.smooth_flight_roll_deg,
            roll_deg,
            &mut self.flight_roll_vel,
            omega_roll,
            dt,
        );

        let visual_alt_m = Self::FLIGHT_GROUND_DATUM_M + real_alt_m.max(0.0);
        let origin_world = geodetic_to_world_dvec3(lat_deg, lon_deg, visual_alt_m);
        let body = aircraft_basis(
            lat_deg,
            lon_deg,
            sm_hdg.to_radians(),
            self.smooth_flight_pitch_deg.to_radians(),
            self.smooth_flight_roll_deg.to_radians(),
        );

        let (eye_world, target_world, up_world, fov_y_rad, near_m) = if is_cockpit {
            // Place pilot eye slightly forward of windshield so exterior fuselage never occludes view
            let eye_local = cockpit_eye_local.as_dvec3();
            let eye = origin_world + body * eye_local / WGS84_A_M;
            let (sy, cy) = self.look_yaw_rad.sin_cos();
            let (sp, cp) = self.look_pitch_rad.sin_cos();
            // Local +X forward, +Y up, +Z starboard
            let look_local = DVec3::new(cy * cp, sp, sy * cp);
            let look_world = (body * look_local).normalize();
            let target = eye + look_world * (500.0 / WGS84_A_M);
            (eye, target, body.y_axis, 68.0_f64.to_radians(), 12.0)
        } else {
            // Critically damped Chase Cam preset + user orbit + gentle banking lag feel
            let (preset_yaw, preset_pitch, preset_dist) = self.chase_angle.preset_offsets();
            let target_yaw = preset_yaw + self.look_yaw_rad;
            let target_pitch = preset_pitch + self.look_pitch_rad;
            let target_dist = (preset_dist * self.chase_dist_mul).clamp(0.50, 3.4);

            // Shortest angular delta for damped yaw transitions across presets
            let yaw_diff = ((target_yaw - self.smooth_chase_yaw + std::f64::consts::PI)
                .rem_euclid(std::f64::consts::TAU))
                - std::f64::consts::PI;
            self.smooth_chase_yaw = critically_damped_step(
                self.smooth_chase_yaw,
                self.smooth_chase_yaw + yaw_diff,
                &mut self.chase_yaw_vel,
                6.5,
                dt,
            );
            self.smooth_chase_pitch = critically_damped_step(
                self.smooth_chase_pitch,
                target_pitch,
                &mut self.chase_pitch_vel,
                6.5,
                dt,
            );
            self.smooth_chase_dist = critically_damped_step(
                self.smooth_chase_dist,
                target_dist,
                &mut self.chase_dist_vel,
                6.5,
                dt,
            );

            let base = chase_offset_local.as_dvec3() * self.smooth_chase_dist;
            let dist_xz = base.x.hypot(base.z).max(12.0);
            let base_pitch = (base.y / dist_xz).atan();
            let orb_pitch = (base_pitch + self.smooth_chase_pitch).clamp(-0.60, 1.25);
            // Subtle bank-induced trailing yaw swing makes turns look naturally alive
            let bank_lag_yaw = -(self.smooth_flight_roll_deg.to_radians() * 0.14).clamp(-0.14, 0.14);
            let orb_yaw = self.smooth_chase_yaw + bank_lag_yaw;
            let total_dist = base.length().max(16.0);
            let (sy, cy) = orb_yaw.sin_cos();
            let (sp, cp) = orb_pitch.sin_cos();
            // Behind aircraft at yaw=0 -> local (-X, +Y, 0); +yaw orbits starboard so rear 3/4 shows flank
            let local_off = DVec3::new(-cy * cp * total_dist, sp * total_dist, sy * cp * total_dist);
            let (_, _, enu_up) = enu_basis(lat_deg, lon_deg);
            let eye = origin_world + body * local_off / WGS84_A_M;
            let target = origin_world + body.x_axis * (4.5 / WGS84_A_M);
            let up = enu_up.lerp(body.y_axis, 0.28).normalize();
            let near_m = (total_dist * 0.10).clamp(2.5, 20.0);
            (eye, target, up, 50.0_f64.to_radians(), near_m)
        };

        // Keep orbital/tile-streaming lat/lon/altitude synced to the aircraft!
        self.lat_deg = lat_deg.clamp(-85.0, 85.0);
        self.lon_deg = lon_deg;
        self.target_lat_deg = self.lat_deg;
        self.target_lon_deg = self.lon_deg;
        self.altitude_km = (real_alt_m / 1000.0).max(Self::MIN_ALTITUDE_KM);
        self.target_altitude_km = self.altitude_km;
        self.distance = 1.0 + self.altitude_km / WGS84_A_KM;
        self.morph = 0.0;
        self.morph_linear = 0.0;
        self.target_morph = 0.0;

        self.flight_pose = Some(FlightCameraPose {
            lat_deg,
            lon_deg,
            real_alt_m,
            visual_alt_m,
            body,
            origin_world,
            eye_world,
            target_world,
            up_world,
            fov_y_rad,
            near_m,
            is_cockpit,
            heading_deg: sm_hdg,
            pitch_deg: self.smooth_flight_pitch_deg,
            roll_deg: self.smooth_flight_roll_deg,
        });
    }

    /// Projects the aircraft's true 3D ENU velocity vector into the active flight camera's
    /// normalized half-screen coordinates `(dx_norm, dy_norm)` (`+x` right, `+y` down),
    /// matching the exact camera FOV and head-look orientation for collimated FPM HUD rendering.
    /// Multiply by `(hud_w * 0.5, hud_h * 0.5)` to obtain pixel offset from screen center.
    pub fn velocity_vector_screen_offset(
        &self,
        track_deg: f64,
        gs_mps: f64,
        vr_mps: f64,
    ) -> Option<(f32, f32)> {
        let fp = self.flight_pose?;
        let speed = gs_mps.hypot(vr_mps);
        if !speed.is_finite() || speed < 5.0 {
            return None;
        }
        let (east, north, up) = enu_basis(fp.lat_deg, fp.lon_deg);
        let trk = track_deg.to_radians();
        let horiz = north * trk.cos() + east * trk.sin();
        let vel_world = (horiz * gs_mps + up * vr_mps) / speed;

        let fwd = (fp.target_world - fp.eye_world).normalize();
        let right = fwd.cross(fp.up_world).normalize();
        let cam_up = right.cross(fwd).normalize();

        let vz = vel_world.dot(fwd);
        if vz <= 0.15 {
            return None;
        }
        let vx = vel_world.dot(right);
        let vy = vel_world.dot(cam_up);

        let tan_half_y = (fp.fov_y_rad * 0.5).tan().max(1e-4);
        let tan_half_x = tan_half_y * self.aspect.max(0.1);
        let dx_norm = (vx / vz) / tan_half_x;
        let dy_norm = -(vy / vz) / tan_half_y;
        if dx_norm.abs() > 1.25 || dy_norm.abs() > 1.25 {
            return None;
        }
        Some((dx_norm as f32, dy_norm as f32))
    }

    pub fn set_projection(&mut self, mode: ProjectionMode) {
        self.target_morph = match mode {
            ProjectionMode::Globe3D => 0.0,
            ProjectionMode::FlatMctl => 1.0,
        };
        if mode == ProjectionMode::FlatMctl {
            self.target_tilt_deg = 0.0;
            // Preserve current focus if zoomed in, or frame full world cleanly at overview
            if self.altitude_km > 9_000.0 {
                self.target_flat_center = Vec2::ZERO;
                self.target_flat_zoom = 1.0;
            } else {
                self.target_flat_center = geodetic_to_flat_vec2(self.lat_deg, self.lon_deg);
                self.target_flat_zoom = (14_500.0 / self.altitude_km.max(3.6)).clamp(1.0, 4_000.0);
            }
        }
    }

    pub fn reset_home(&mut self, lat_deg: f64, lon_deg: f64, altitude_km: f64) {
        self.focus_on(lat_deg, lon_deg, Some(altitude_km));
        self.target_flat_center = Vec2::ZERO;
        self.target_flat_zoom = 1.0;
        self.target_tilt_deg = 0.0;
    }

    /// Shortest-longitude smooth Fly-To with automatic high-altitude clearance for orbital targets
    /// and true street-level zoom support for surface targets.
    pub fn fly_to(&mut self, lat_deg: f64, lon_deg: f64, target_alt_km: f64, preferred_cam_alt_km: f64) {
        let safe_cam_alt = if target_alt_km >= 50.0 {
            let clearance = (target_alt_km * 0.45).max(3_200.0);
            preferred_cam_alt_km
                .max(target_alt_km + clearance)
                .clamp(Self::MIN_ALTITUDE_KM, Self::MAX_ALTITUDE_KM)
        } else {
            preferred_cam_alt_km.clamp(Self::MIN_ALTITUDE_KM, Self::MAX_ALTITUDE_KM)
        };
        self.focus_on(lat_deg, lon_deg, Some(safe_cam_alt));
        self.target_flat_center = geodetic_to_flat_vec2(lat_deg, lon_deg);
        self.target_flat_zoom = (14_500.0 / safe_cam_alt.max(3.6)).clamp(1.2, 4_000.0);
    }

    pub fn focus_on(&mut self, lat_deg: f64, lon_deg: f64, altitude_km: Option<f64>) {
        self.target_lat_deg = lat_deg.clamp(-85.0, 85.0);
        // Choose shortest longitude wrap relative to current camera longitude
        let mut dlon = (lon_deg - self.lon_deg).rem_euclid(360.0);
        if dlon > 180.0 {
            dlon -= 360.0;
        }
        self.target_lon_deg = self.lon_deg + dlon;
        if let Some(alt) = altitude_km {
            self.target_altitude_km = alt.clamp(Self::MIN_ALTITUDE_KM, Self::MAX_ALTITUDE_KM);
        }
        self.target_flat_center = geodetic_to_flat_vec2(lat_deg, lon_deg);
    }

    /// Half-height of the 2D flat world view in flat-map world units (fits 94% of viewport cleanly).
    pub fn flat_half_height(&self) -> f64 {
        let base_half_h = FLAT_MAP_HALF_HEIGHT
            .max(FLAT_MAP_HALF_WIDTH / self.aspect.max(0.25))
            / 0.94;
        base_half_h / self.flat_zoom.clamp(0.85, 4_000.0)
    }

    /// Active geographic focus `(lat_deg, lon_deg)` in EITHER 3D Globe or 2D Flat projection.
    pub fn focus_lat_lon(&self) -> (f64, f64) {
        if self.morph > 0.5 {
            let lat = ((self.flat_center.y as f64 / FLAT_MAP_HALF_HEIGHT) * 90.0).clamp(-85.0, 85.0);
            let lon = ((self.flat_center.x as f64 / FLAT_MAP_HALF_WIDTH) * 180.0).clamp(-180.0, 180.0);
            (lat, lon)
        } else {
            let lon = ((self.lon_deg + 180.0).rem_euclid(360.0)) - 180.0;
            (self.lat_deg.clamp(-85.0, 85.0), lon)
        }
    }

    pub fn orbit_drag(&mut self, dx_px: f32, dy_px: f32, viewport_h: f32) {
        let vh = viewport_h.max(1.0) as f64;
        if self.view_mode.is_flight_view() {
            let sens = 2.6 / vh;
            if matches!(self.view_mode, CameraViewMode::Cockpit(_)) {
                self.look_yaw_rad =
                    (self.look_yaw_rad + dx_px as f64 * sens).clamp(-1.45, 1.45);
                self.look_pitch_rad =
                    (self.look_pitch_rad - dy_px as f64 * sens).clamp(-0.65, 0.55);
            } else {
                self.look_yaw_rad =
                    (self.look_yaw_rad + dx_px as f64 * sens).rem_euclid(std::f64::consts::TAU);
                self.look_pitch_rad =
                    (self.look_pitch_rad + dy_px as f64 * sens).clamp(-0.55, 0.95);
            }
            return;
        }
        if self.morph > 0.5 {
            let world_per_px = (2.0 * self.flat_half_height()) / vh;
            self.target_flat_center.x = (self.target_flat_center.x
                - (dx_px as f64 * world_per_px) as f32)
                .clamp(-(FLAT_MAP_HALF_WIDTH as f32), FLAT_MAP_HALF_WIDTH as f32);
            self.target_flat_center.y = (self.target_flat_center.y
                + (dy_px as f64 * world_per_px) as f32)
                .clamp(-(FLAT_MAP_HALF_HEIGHT as f32), FLAT_MAP_HALF_HEIGHT as f32);
            // Keep 3D lat/lon synced to 2D pan so zoom-in feeds & 2D->3D switches stay centered!
            self.target_lat_deg = ((self.target_flat_center.y as f64 / FLAT_MAP_HALF_HEIGHT) * 90.0)
                .clamp(-85.0, 85.0);
            self.target_lon_deg = ((self.target_flat_center.x as f64 / FLAT_MAP_HALF_WIDTH) * 180.0)
                .clamp(-180.0, 180.0);
        } else {
            let alt_frac = (self.altitude_km / WGS84_A_KM).max(0.00012);
            let scale = (alt_frac * 102.0).clamp(0.010, 280.0) / vh;
            self.target_lon_deg -= dx_px as f64 * scale;
            self.target_lat_deg = (self.target_lat_deg + dy_px as f64 * scale).clamp(-85.0, 85.0);
        }
    }

    pub fn zoom(&mut self, delta: f32) {
        let clamped_delta = delta.clamp(-4.0, 4.0) as f64;
        if matches!(self.view_mode, CameraViewMode::Chase(_)) {
            let factor = (-clamped_delta * 0.12).exp();
            self.chase_dist_mul = (self.chase_dist_mul * factor).clamp(0.55, 3.2);
            return;
        }
        if matches!(self.view_mode, CameraViewMode::Cockpit(_)) {
            return;
        }
        if self.morph > 0.5 {
            let factor = (clamped_delta * 0.14).exp();
            self.target_flat_zoom = (self.target_flat_zoom * factor).clamp(0.95, 4_000.0);
            // Keep 3D altitude synced so 2D deep zoom triggers z=5..7 radar, pinpoint WX & streets!
            self.target_altitude_km =
                (14_500.0 / self.target_flat_zoom).clamp(Self::MIN_ALTITUDE_KM, Self::MAX_ALTITUDE_KM);
        } else {
            let factor = (-clamped_delta * 0.14).exp();
            self.target_altitude_km =
                (self.target_altitude_km * factor).clamp(Self::MIN_ALTITUDE_KM, Self::MAX_ALTITUDE_KM);
        }
    }

    pub fn update(&mut self, dt_sec: f32, auto_rotate: bool, auto_rotate_speed: f32) {
        let dt = dt_sec.clamp(0.001, 0.1) as f64;
        if auto_rotate && self.morph < 0.25 {
            self.target_lon_deg += auto_rotate_speed as f64 * 32.0 * dt;
        }
        if self.target_lon_deg > 360.0 {
            self.target_lon_deg -= 360.0;
            self.lon_deg -= 360.0;
        } else if self.target_lon_deg < -360.0 {
            self.target_lon_deg += 360.0;
            self.lon_deg += 360.0;
        }

        // Smooth damping (logarithmic damping for altitude so deep zoom feels silky!)
        let k = 1.0 - (-9.5 * dt).exp();
        self.lat_deg += (self.target_lat_deg - self.lat_deg) * k;
        self.lon_deg += (self.target_lon_deg - self.lon_deg) * k;

        let log_cur = self.altitude_km.max(Self::MIN_ALTITUDE_KM).ln();
        let log_tgt = self.target_altitude_km.max(Self::MIN_ALTITUDE_KM).ln();
        self.altitude_km = (log_cur + (log_tgt - log_cur) * k).exp();
        self.distance = 1.0 + self.altitude_km / WGS84_A_KM;

        self.flat_center += (self.target_flat_center - self.flat_center) * k as f32;
        let log_fz = self.flat_zoom.ln();
        let log_tfz = self.target_flat_zoom.ln();
        self.flat_zoom = (log_fz + (log_tfz - log_fz) * k).exp();

        self.target_tilt_deg = self.target_tilt_deg.clamp(0.0, 55.0);
        self.tilt_deg = (self.tilt_deg + (self.target_tilt_deg - self.tilt_deg) * k).clamp(0.0, 55.0);

        // Smooth 650ms quintic-eased 3D <-> 2D morph transition
        let step = (dt_sec / 0.65).min(1.0);
        if (self.target_morph - self.morph_linear).abs() <= step {
            self.morph_linear = self.target_morph;
        } else if self.target_morph > self.morph_linear {
            self.morph_linear = (self.morph_linear + step).min(1.0);
        } else {
            self.morph_linear = (self.morph_linear - step).max(0.0);
        }
        let t = self.morph_linear;
        self.morph = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    }

    pub fn altitude_km(&self) -> f64 {
        self.altitude_km
    }

    /// Effective perspective-equivalent ground altitude (km) for viewport tile frustum sizing.
    /// In 3D Globe mode equals `altitude_km`; in 2D Flat MCTL mode matches the exact orthographic
    /// half-height so vector tiles fill 100% edge-to-edge in BOTH 3D and 2D projections!
    pub fn effective_ground_alt_km(&self) -> f64 {
        let m = self.morph as f64;
        if m <= 0.001 {
            return self.altitude_km;
        }
        let flat_half_h_km = self.flat_half_height() * 90.0 * 111.32;
        let flat_equiv_alt = (flat_half_h_km / 0.383864).clamp(Self::MIN_ALTITUDE_KM, Self::MAX_ALTITUDE_KM);
        self.altitude_km + (flat_equiv_alt - self.altitude_km) * m
    }

    /// Ellipsoid-aware 3D eye with optional tilted orbital inspection (`tilt_deg` in `0.0..=55.0`).
    /// At `tilt_deg == 0.0`, identical to `surface_point + up * (altitude_km + 3.45) / WGS84_A_KM`.
    fn globe_eye_dvec3(&self) -> DVec3 {
        let surf = geodetic_to_world_dvec3(self.lat_deg, self.lon_deg, 0.0);
        let (_, north, up) = enu_basis(self.lat_deg, self.lon_deg);
        let tilt = self.tilt_deg.clamp(0.0, 55.0);
        if tilt <= 1e-4 {
            return surf + up * ((self.altitude_km + 3.45) / WGS84_A_KM);
        }
        let surf_datum = surf + up * (3.45 / WGS84_A_KM);
        let (st, ct) = tilt.to_radians().sin_cos();
        let eye_dir = (up * ct - north * st).normalize();
        surf_datum + eye_dir * (self.altitude_km / WGS84_A_KM)
    }

    /// Safe, non-collapsing eye interpolation (spherical slerp/arc around origin so eye NEVER passes through 0!).
    pub fn eye_world_dvec3(&self) -> DVec3 {
        let g_eye = self.globe_eye_dvec3();
        // Keep orthographic camera at a safe constant Z (2.0) when in 2D Flat mode so deep street-level
        // zoom NEVER near-plane-clips aircraft, ships, coastlines, weather, or street tiles!
        let flat_z = if self.morph > 0.999 {
            2.0_f64
        } else {
            let flat_half_h = self.flat_half_height();
            (flat_half_h / (self.fov_y_rad * 0.5).tan()).max(0.25)
        };
        let f_eye = DVec3::new(self.flat_center.x as f64, self.flat_center.y as f64, flat_z);

        let m = self.morph as f64;
        if m <= 0.0001 {
            return g_eye;
        }
        if m >= 0.9999 {
            return f_eye;
        }

        // Interpolate direction on unit sphere (keeping safe arc outside radius >= 1.5 even from 0N 90E!)
        let g_dir = g_eye.normalize();
        let f_dir = f_eye.normalize();
        let mut dir = g_dir.lerp(f_dir, m);
        if dir.length_squared() < 0.05 {
            // Antipodal safeguard (near 0°N, 90°E): arc cleanly over +X/+Y
            dir = DVec3::new(0.8, 0.6, 0.0);
        }
        let r_g = g_eye.length();
        let r_f = f_eye.length();
        let r = r_g + (r_f - r_g) * m;
        dir.normalize() * r
    }

    pub fn target_world_dvec3(&self) -> DVec3 {
        let flat_target = DVec3::new(self.flat_center.x as f64, self.flat_center.y as f64, 0.0);
        let tilt = self.tilt_deg.clamp(0.0, 55.0);
        let globe_target = if tilt <= 1e-4 {
            DVec3::ZERO
        } else {
            let surf = geodetic_to_world_dvec3(self.lat_deg, self.lon_deg, 0.0);
            let (_, _, up) = enu_basis(self.lat_deg, self.lon_deg);
            let surf_datum = surf + up * (3.45 / WGS84_A_KM);
            let blend = (tilt / 8.0).clamp(0.0, 1.0);
            DVec3::ZERO.lerp(surf_datum, blend)
        };
        globe_target.lerp(flat_target, self.morph as f64)
    }

    pub fn view_proj_mat4_and_proj(&self) -> (Mat4, DMat4, Vec3, Vec3, Vec3) {
        if let Some(fp) = self.flight_pose {
            let view = DMat4::look_at_rh(fp.eye_world, fp.target_world, fp.up_world);
            let near = (fp.near_m / WGS84_A_M).max(1e-7);
            let far = 48.0;
            let proj = DMat4::perspective_rh(fp.fov_y_rad, self.aspect, near, far);
            let vp = (proj * view).as_mat4();
            let fwd = (fp.target_world - fp.eye_world).normalize();
            let right = fwd.cross(fp.up_world).normalize();
            let up = right.cross(fwd).normalize();
            return (
                vp,
                proj,
                fp.eye_world.as_vec3(),
                right.as_vec3(),
                up.as_vec3(),
            );
        }

        let eye = self.eye_world_dvec3();
        let target = self.target_world_dvec3();
        let view = DMat4::look_at_rh(eye, target, DVec3::Y);

        let near = ((self.altitude_km / WGS84_A_KM) * 0.015).clamp(0.000025, 0.25);
        let far = (self.distance + 32.0).max(48.0);
        let proj = if self.morph > 0.999 {
            // Pure aspect-fitted orthographic projection in 2D MCTL mode (constant safe near/far prevents clipping!)
            let half_h = self.flat_half_height();
            let half_w = half_h * self.aspect;
            DMat4::orthographic_rh(-half_w, half_w, -half_h, half_h, 0.05, 10.0)
        } else {
            DMat4::perspective_rh(self.fov_y_rad, self.aspect, near, far)
        };
        let vp = (proj * view).as_mat4();

        let fwd = (target - eye).normalize();
        let right = fwd.cross(DVec3::Y).normalize();
        let up = right.cross(fwd).normalize();

        (vp, proj, eye.as_vec3(), right.as_vec3(), up.as_vec3())
    }

    pub fn view_proj_mat4(&self) -> (Mat4, Vec3, Vec3, Vec3) {
        let (vp, _, eye, right, up) = self.view_proj_mat4_and_proj();
        (vp, eye, right, up)
    }

    /// Precompute a reusable per-frame camera projection & occlusion handle.
    pub fn frame(&self, viewport_w: f32, viewport_h: f32) -> CameraFrame {
        let (vp, eye, right, up) = self.view_proj_mat4();
        let eye_d = eye.as_dvec3();
        let eye_scaled = DVec3::new(eye_d.x, eye_d.y * CameraFrame::INV_B, eye_d.z);
        let eye_c_term = eye_scaled.length_squared() - CameraFrame::OCCLUDE_R2;
        CameraFrame {
            vp,
            eye,
            right,
            up,
            eye_scaled,
            eye_c_term,
            morph: self.morph,
            aspect: self.aspect as f32,
            viewport_w,
            viewport_h,
        }
    }

    /// Exact ray-vs-WGS-84-ellipsoid occlusion check: returns `true` if `point` is occluded by Earth from `eye`.
    pub fn is_occluded_by_earth(&self, eye: DVec3, point: DVec3) -> bool {
        if self.morph > 0.45 {
            return false;
        }
        // Transform into unit-sphere space by scaling Y by 1 / WGS84_B_NORM
        let inv_b = 1.0 / WGS84_B_NORM;
        let o = DVec3::new(eye.x, eye.y * inv_b, eye.z);
        let p = DVec3::new(point.x, point.y * inv_b, point.z);
        let d = p - o;
        let len_sq = d.length_squared();
        if len_sq < 1e-12 {
            return false;
        }
        // Slight shrink (0.9975) so surface markers on the front horizon remain cleanly visible
        let r2 = 0.9975 * 0.9975;
        let a = len_sq;
        let b = 2.0 * o.dot(d);
        let c = o.length_squared() - r2;
        let disc = b * b - 4.0 * a * c;
        if disc <= 0.0 {
            return false;
        }
        let sqrt_d = disc.sqrt();
        let t1 = (-b - sqrt_d) / (2.0 * a);
        let t2 = (-b + sqrt_d) / (2.0 * a);
        // Occluded if the ray hits Earth strictly between eye (t=0) and point (t=0.992)
        (t1 > 0.001 && t1 < 0.992) || (t2 > 0.001 && t2 < 0.992)
    }

    /// Project a world position (globe/flat morphed) into physical screen pixels `(x, y)` if visible.
    pub fn project_to_screen(
        &self,
        pos_globe: Vec3,
        pos_flat: Vec2,
        viewport_w: f32,
        viewport_h: f32,
    ) -> Option<(Vec2, f32)> {
        let (vp, eye, _, _) = self.view_proj_mat4();
        if self.morph < 0.45 && self.is_occluded_by_earth(eye.as_dvec3(), pos_globe.as_dvec3()) {
            return None;
        }
        let pos = pos_globe.lerp(Vec3::new(pos_flat.x, pos_flat.y, 0.002), self.morph);
        let clip = vp * pos.extend(1.0);
        if clip.w <= 0.001 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if ndc.x.abs() > 1.08 || ndc.y.abs() > 1.08 || ndc.z < 0.0 || ndc.z > 1.0 {
            return None;
        }
        let sx = (ndc.x * 0.5 + 0.5) * viewport_w;
        let sy = (1.0 - (ndc.y * 0.5 + 0.5)) * viewport_h;
        Some((Vec2::new(sx, sy), ndc.z))
    }

    /// Project a geographic heading (clockwise from True North, degrees) into a screen-space rotation angle (radians)
    /// for aircraft & ship SDF silhouettes so markers point accurately even near the poles or limb!
    pub fn project_heading_rad(
        &self,
        lat_deg: f64,
        lon_deg: f64,
        heading_deg: f64,
        pos_globe: Vec3,
        pos_flat: Vec2,
    ) -> f32 {
        if self.morph > 0.75 {
            return (heading_deg as f32).to_radians();
        }
        let (east, north, _) = enu_basis(lat_deg, lon_deg);
        let h_rad = heading_deg.to_radians();
        let tangent = (north * h_rad.cos() + east * h_rad.sin()).as_vec3();
        let (vp, _, _, _) = self.view_proj_mat4();
        let p0 = pos_globe.lerp(Vec3::new(pos_flat.x, pos_flat.y, 0.002), self.morph);
        let p1 = (pos_globe + tangent * 0.015).lerp(
            Vec3::new(
                pos_flat.x + (h_rad.sin() as f32) * 0.015,
                pos_flat.y + (h_rad.cos() as f32) * 0.015,
                0.002,
            ),
            self.morph,
        );
        let c0 = vp * p0.extend(1.0);
        let c1 = vp * p1.extend(1.0);
        if c0.w.abs() < 1e-4 || c1.w.abs() < 1e-4 {
            return (heading_deg as f32).to_radians();
        }
        let ndc0 = c0.truncate() / c0.w;
        let ndc1 = c1.truncate() / c1.w;
        let dx = (ndc1.x - ndc0.x) * self.aspect as f32;
        let dy = ndc1.y - ndc0.y;
        if dx * dx + dy * dy < 1e-10 {
            return (heading_deg as f32).to_radians();
        }
        // In entities.wgsl rot2d(p, a) = (px*cos a - py*sin a, px*sin a + py*cos a),
        // +Y is nose up, so clockwise screen heading (dx, dy) aligns nose with (dx, dy) at +atan2(dx, dy)!
        dx.atan2(dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wgsl_rot2d(p: (f32, f32), a: f32) -> (f32, f32) {
        let (c, s) = (a.cos(), a.sin());
        (p.0 * c - p.1 * s, p.0 * s + p.1 * c)
    }

    #[test]
    fn heading_projection_aligns_aircraft_nose_with_travel_direction() {
        let cam = PlanetCamera::new(40.0, -70.0, 2_000.0, 16.0 / 9.0);
        let frame = cam.frame(1920.0, 1080.0);
        let anchor = WorldAnchor::from_geodetic(40.0, -70.0, 10_000.0);

        // East (HDG 090°): screen right p=(+1, 0) must map to SDF nose rp=(0, +1)!
        let a_east = frame.project_heading_rad(40.0, -70.0, 90.0, anchor.pos_globe, anchor.pos_flat);
        let rp_east = wgsl_rot2d((1.0, 0.0), a_east);
        assert!(rp_east.0.abs() < 0.05 && rp_east.1 > 0.95, "East nose mismatch: {rp_east:?}");

        // West (HDG 270°): screen left p=(-1, 0) must map to SDF nose rp=(0, +1)!
        let a_west = frame.project_heading_rad(40.0, -70.0, 270.0, anchor.pos_globe, anchor.pos_flat);
        let rp_west = wgsl_rot2d((-1.0, 0.0), a_west);
        assert!(rp_west.0.abs() < 0.05 && rp_west.1 > 0.95, "West nose mismatch: {rp_west:?}");

        // North (HDG 000°): screen up p=(0, +1) must map to SDF nose rp=(0, +1)!
        let a_north = frame.project_heading_rad(40.0, -70.0, 0.0, anchor.pos_globe, anchor.pos_flat);
        let rp_north = wgsl_rot2d((0.0, 1.0), a_north);
        assert!(rp_north.0.abs() < 0.05 && rp_north.1 > 0.95, "North nose mismatch: {rp_north:?}");
    }

    #[test]
    fn chase_camera_angles_and_tilted_orbital_camera_behave_cleanly() {
        assert_eq!(ChaseCameraAngle::default(), ChaseCameraAngle::RearQuarter);
        assert_eq!(ChaseCameraAngle::RearQuarter.label(), "REAR 3/4");
        assert_eq!(ChaseCameraAngle::RearQuarter.next(), ChaseCameraAngle::CloseTail);
        assert_eq!(ChaseCameraAngle::CloseTail.next(), ChaseCameraAngle::WingView);
        assert_eq!(ChaseCameraAngle::WingView.next(), ChaseCameraAngle::Overhead);
        assert_eq!(ChaseCameraAngle::Overhead.next(), ChaseCameraAngle::RearQuarter);

        // Tilted orbital inspection camera defaults to 0° and stays valid up to 55° over cities
        let mut cam = PlanetCamera::new(40.7128, -74.0060, 4.5, 16.0 / 9.0);
        assert_eq!(cam.tilt_deg, 0.0);
        let eye_nadir = cam.eye_world_dvec3();
        let target_nadir = cam.target_world_dvec3();
        assert_eq!(target_nadir, DVec3::ZERO);

        cam.set_tilt_delta(80.0);
        assert_eq!(cam.target_tilt_deg, 55.0);
        for _ in 0..80 {
            cam.update(0.05, false, 0.0);
        }
        assert!((cam.tilt_deg - 55.0).abs() < 0.25);
        let (vp, eye, right, up) = cam.view_proj_mat4();
        assert!(vp.is_finite() && eye.is_finite() && right.is_finite() && up.is_finite());
        assert!(cam.eye_world_dvec3().distance(eye_nadir) > 1e-5);
        assert!(cam.target_world_dvec3().length() > 0.99);
    }

    #[test]
    fn velocity_vector_screen_offset_matches_fov_for_crab_and_climb() {
        let mut cam = PlanetCamera::new(51.47, -0.46, 10.0, 16.0 / 9.0);
        cam.set_view_mode(CameraViewMode::Cockpit("406A91".into()));
        // Level flight heading due East (090°), pitch 0, roll 0
        for _ in 0..30 {
            cam.update_flight_pose(
                0.05,
                51.47,
                -0.46,
                10_000.0,
                90.0,
                0.0,
                0.0,
                Vec3::new(16.0, 1.5, 0.0),
                Vec3::new(-55.0, 17.0, 0.0),
            );
        }
        // Straight ahead (track == heading, vr == 0) -> centered FPM
        let (dx0, dy0) = cam.velocity_vector_screen_offset(90.0, 220.0, 0.0).unwrap();
        assert!(dx0.abs() < 0.01 && dy0.abs() < 0.01, "expected centered FPM, got ({dx0}, {dy0})");

        // 5° starboard crosswind crab + climbing flight path angle (+5°)
        let gs = 200.0;
        let vr = gs * 5.0_f64.to_radians().tan();
        let (dx, dy) = cam.velocity_vector_screen_offset(95.0, gs, vr).unwrap();
        let fp = cam.flight_pose.unwrap();
        let expected_dy = -(5.0_f64.to_radians().tan() / (fp.fov_y_rad * 0.5).tan()) as f32;
        assert!(dx > 0.05, "starboard crab should shift FPM right: dx={dx}");
        assert!(
            (dy - expected_dy).abs() < 0.02,
            "climb FPM mismatch: got {dy}, expected {expected_dy}"
        );
    }
}
