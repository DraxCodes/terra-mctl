//! True 1:1 WGS-84 ellipsoid geodesy, orbital coordinate transforms (TEME/ECI -> ECEF),
//! and real-time solar ephemeris in f64 precision.
//!
//! World space normalization:
//!   1.0 scene unit = WGS84_A (6,378.137 km = 6,378,137.0 m)
//!   Right-handed Y-up coordinate system matching standard graphics cameras:
//!     +X = 0° lat, 0° lon (Prime Meridian / Greenwich)
//!     +Y = +90° lat (North Pole, polar radius = B / A ≈ 0.996647189335)
//!     +Z = 0° lat, -90° lon (90°W) so that rotating +lon goes counter-clockwise when viewed from North Pole!
//!   Wait: let's verify right-handedness!
//!     Standard ECEF is:
//!       X_ecef = (N + h) cos(lat) cos(lon)  (0°E)
//!       Y_ecef = (N + h) cos(lat) sin(lon)  (90°E)
//!       Z_ecef = (N(1 - e²) + h) sin(lat)   (North Pole)
//!     Mapping ECEF -> Y-up right-handed graphics frame:
//!       x_gl =  X_ecef  (0°E)
//!       y_gl =  Z_ecef  (North Pole)
//!       z_gl = -Y_ecef  (90°W; thus +lon = East goes from +X toward -Z, i.e. CCW looking down from +Y!)
//!     Check determinant of [[1,0,0],[0,0,1],[0,-1,0]]: det = +1 (proper right-handed rotation!).

use chrono::{DateTime, Datelike, Timelike, Utc};
use glam::{DVec3, Vec2, Vec3};
use std::f64::consts::PI;

/// WGS-84 equatorial semi-major axis in meters.
pub const WGS84_A_M: f64 = 6_378_137.0;
/// WGS-84 equatorial semi-major axis in kilometers.
pub const WGS84_A_KM: f64 = 6_378.137;
/// WGS-84 flattening factor f = 1 / 298.257223563.
pub const WGS84_F: f64 = 1.0 / 298.257_223_563;
/// WGS-84 polar semi-minor axis in meters.
pub const WGS84_B_M: f64 = WGS84_A_M * (1.0 - WGS84_F);
/// WGS-84 polar semi-minor axis normalized to equatorial radius.
pub const WGS84_B_NORM: f64 = 1.0 - WGS84_F;
/// WGS-84 first eccentricity squared: e² = 2f - f².
pub const WGS84_E2: f64 = 2.0 * WGS84_F - WGS84_F * WGS84_F;

/// Equirectangular 2D projection scale (half-width in world units = π * 0.55 ≈ 1.728).
pub const FLAT_MAP_HALF_WIDTH: f64 = 1.85;
pub const FLAT_MAP_HALF_HEIGHT: f64 = FLAT_MAP_HALF_WIDTH * 0.5;

/// Convert geodetic (latitude deg, longitude deg, altitude meters above WGS-84 ellipsoid)
/// into normalized Y-up right-handed ECEF coordinates (1.0 unit = 6,378.137 km).
#[inline]
pub fn geodetic_to_world_dvec3(lat_deg: f64, lon_deg: f64, alt_m: f64) -> DVec3 {
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians();
    let (sin_lat, cos_lat) = lat.sin_cos();
    let (sin_lon, cos_lon) = lon.sin_cos();

    let n = WGS84_A_M / (1.0 - WGS84_E2 * sin_lat * sin_lat).sqrt();
    let x_ecef = (n + alt_m) * cos_lat * cos_lon;
    let y_ecef = (n + alt_m) * cos_lat * sin_lon;
    let z_ecef = (n * (1.0 - WGS84_E2) + alt_m) * sin_lat;

    DVec3::new(x_ecef / WGS84_A_M, z_ecef / WGS84_A_M, -y_ecef / WGS84_A_M)
}

#[inline]
pub fn geodetic_to_world_vec3(lat_deg: f64, lon_deg: f64, alt_m: f64) -> Vec3 {
    geodetic_to_world_dvec3(lat_deg, lon_deg, alt_m).as_vec3()
}

/// Convert geodetic (lat deg, lon deg) to 2D MCTL Equirectangular coordinates (x, y) in scene units.
#[inline]
pub fn geodetic_to_flat_vec2(lat_deg: f64, lon_deg: f64) -> Vec2 {
    let x = (lon_deg / 180.0) * FLAT_MAP_HALF_WIDTH;
    let y = (lat_deg / 90.0) * FLAT_MAP_HALF_HEIGHT;
    Vec2::new(x as f32, y as f32)
}

/// Inverse conversion: Y-up normalized world position -> (lat_deg, lon_deg, alt_km)
/// using Bowring's iterative WGS-84 method (accurate to < 1 millimeter).
pub fn world_to_geodetic(world: DVec3) -> (f64, f64, f64) {
    let x = world.x * WGS84_A_M;
    let y = -world.z * WGS84_A_M;
    let z = world.y * WGS84_A_M;

    let lon = y.atan2(x);
    let p = (x * x + y * y).sqrt();
    if p < 1e-6 {
        let lat = if z >= 0.0 { 90.0 } else { -90.0 };
        let alt_km = (z.abs() - WGS84_B_M) / 1000.0;
        return (lat, 0.0, alt_km);
    }

    let mut lat = (z / (p * (1.0 - WGS84_E2))).atan();
    for _ in 0..5 {
        let sin_lat = lat.sin();
        let n = WGS84_A_M / (1.0 - WGS84_E2 * sin_lat * sin_lat).sqrt();
        lat = ((z + WGS84_E2 * n * sin_lat) / p).atan();
    }
    let sin_lat = lat.sin();
    let cos_lat = lat.cos();
    let n = WGS84_A_M / (1.0 - WGS84_E2 * sin_lat * sin_lat).sqrt();
    let alt_m = if cos_lat.abs() > 1e-6 {
        p / cos_lat - n
    } else {
        z / sin_lat - n * (1.0 - WGS84_E2)
    };
    (lat.to_degrees(), lon.to_degrees(), alt_m / 1000.0)
}

/// Compute Julian Date from UTC DateTime.
pub fn julian_date(utc: DateTime<Utc>) -> f64 {
    let mut y = utc.year() as f64;
    let mut m = utc.month() as f64;
    let d = utc.day() as f64;
    let frac_day = (utc.hour() as f64
        + utc.minute() as f64 / 60.0
        + (utc.second() as f64 + utc.nanosecond() as f64 * 1e-9) / 3600.0)
        / 24.0;

    if m <= 2.0 {
        y -= 1.0;
        m += 12.0;
    }
    let a = (y / 100.0).floor();
    let b = 2.0 - a + (a / 4.0).floor();
    (365.25 * (y + 4716.0)).floor() + (30.6001 * (m + 1.0)).floor() + d + frac_day + b - 1524.5
}

/// Greenwich Mean Sidereal Time (GMST) in radians (IAU 1982 / Vallado Eq. 3-47).
pub fn gmst_rad(utc: DateTime<Utc>) -> f64 {
    let jd = julian_date(utc);
    let t_ut1 = (jd - 2_451_545.0) / 36_525.0;
    let gmst_sec = 67_310.548_41
        + (876_600.0 * 3600.0 + 8_640_184.812_866) * t_ut1
        + 0.093_104 * t_ut1 * t_ut1
        - 6.2e-6 * t_ut1 * t_ut1 * t_ut1;
    let rad = (gmst_sec.rem_euclid(86_400.0)) * (2.0 * PI / 86_400.0);
    rad
}

/// Convert TEME/ECI position (in km, as returned by SGP4) to normalized Y-up world ECEF.
pub fn teme_km_to_world(pos_km: [f64; 3], utc: DateTime<Utc>) -> DVec3 {
    let theta = gmst_rad(utc);
    let (sin_t, cos_t) = theta.sin_cos();

    // Rotate ECI -> ECEF around Z_ecef (Earth rotation axis) by +GMST
    let x_ecef = pos_km[0] * cos_t + pos_km[1] * sin_t;
    let y_ecef = -pos_km[0] * sin_t + pos_km[1] * cos_t;
    let z_ecef = pos_km[2];

    // Map ECEF -> Y-up normalized graphics frame
    DVec3::new(
        x_ecef / WGS84_A_KM,
        z_ecef / WGS84_A_KM,
        -y_ecef / WGS84_A_KM,
    )
}

/// Compute real-time subsolar point `(lat_deg, lon_deg)` and unit Sun direction in Y-up ECEF.
/// Accurate to ~0.01° (Astronomical Almanac low-precision solar coordinates).
pub fn subsolar_point(utc: DateTime<Utc>) -> (f64, f64, DVec3) {
    let jd = julian_date(utc);
    let n = jd - 2_451_545.0;

    // Mean longitude & mean anomaly of the Sun (degrees)
    let l = (280.460 + 0.985_647_4 * n).rem_euclid(360.0);
    let g = (357.528 + 0.985_600_3 * n).rem_euclid(360.0).to_radians();

    // Ecliptic longitude (radians)
    let lambda = (l + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    // Obliquity of ecliptic (radians)
    let epsilon = (23.439 - 0.000_000_4 * n).to_radians();

    // Right ascension & declination
    let ra = (epsilon.cos() * lambda.sin()).atan2(lambda.cos());
    let dec = (epsilon.sin() * lambda.sin()).asin();

    let gmst = gmst_rad(utc);
    let mut sub_lon = (ra - gmst).to_degrees();
    while sub_lon > 180.0 {
        sub_lon -= 360.0;
    }
    while sub_lon < -180.0 {
        sub_lon += 360.0;
    }
    let sub_lat = dec.to_degrees();
    let sun_dir = geodetic_to_world_dvec3(sub_lat, sub_lon, 0.0).normalize();
    (sub_lat, sub_lon, sun_dir)
}

/// Advance a geodetic position along a rhumb/great-circle heading for dead-reckoning aircraft & ships.
/// `speed_mps`: ground speed in meters/second; `heading_deg`: clockwise from true North (0..360);
/// `dt_sec`: elapsed seconds since last telemetry fix.
pub fn dead_reckon(lat_deg: f64, lon_deg: f64, speed_mps: f64, heading_deg: f64, dt_sec: f64) -> (f64, f64) {
    if speed_mps.abs() < 0.01 || dt_sec.abs() < 1e-4 {
        return (lat_deg, lon_deg);
    }
    let dist_m = speed_mps * dt_sec;
    let ang_dist = dist_m / WGS84_A_M;
    let lat1 = lat_deg.to_radians();
    let lon1 = lon_deg.to_radians();
    let brng = heading_deg.to_radians();

    let sin_lat2 = lat1.sin() * ang_dist.cos() + lat1.cos() * ang_dist.sin() * brng.cos();
    let lat2 = sin_lat2.clamp(-1.0, 1.0).asin();
    let lon2 = lon1
        + (brng.sin() * ang_dist.sin() * lat1.cos())
            .atan2(ang_dist.cos() - lat1.sin() * lat2.sin());

    let mut lon2_deg = lon2.to_degrees();
    while lon2_deg > 180.0 {
        lon2_deg -= 360.0;
    }
    while lon2_deg < -180.0 {
        lon2_deg += 360.0;
    }
    (lat2.to_degrees().clamp(-89.99, 89.99), lon2_deg)
}

/// Local East-North-Up (ENU) basis vectors at `(lat_deg, lon_deg)` in Y-up normalized world coordinates.
pub fn enu_basis(lat_deg: f64, lon_deg: f64) -> (DVec3, DVec3, DVec3) {
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians();
    let (sin_lat, cos_lat) = lat.sin_cos();
    let (sin_lon, cos_lon) = lon.sin_cos();

    // Up (geodetic normal)
    let up = DVec3::new(cos_lat * cos_lon, sin_lat, -cos_lat * sin_lon).normalize();
    // East (+lon direction)
    let east = DVec3::new(-sin_lon, 0.0, -cos_lon).normalize();
    // North (+lat direction)
    let north = up.cross(east).normalize();
    (east, north, up)
}

/// Great-circle horizon/footprint angular radius (radians) for a satellite at `alt_km` above Earth,
/// given minimum elevation angle `min_elev_deg` (e.g. 0° = geometric horizon, 10° = comms link).
pub fn satellite_footprint_angle_rad(alt_km: f64, min_elev_deg: f64) -> f64 {
    let r = WGS84_A_KM;
    let elev = min_elev_deg.to_radians();
    let cos_arg = (r / (r + alt_km.max(1.0))) * elev.cos();
    cos_arg.clamp(-1.0, 1.0).acos() - elev
}

/// Sample a circle of angular radius `ang_rad` centered at `(center_lat_deg, center_lon_deg)`.
pub fn sample_geodesic_circle(
    center_lat_deg: f64,
    center_lon_deg: f64,
    ang_rad: f64,
    segments: usize,
) -> Vec<(f64, f64)> {
    let lat1 = center_lat_deg.to_radians();
    let lon1 = center_lon_deg.to_radians();
    let mut pts = Vec::with_capacity(segments + 1);
    for i in 0..=segments {
        let brng = (i as f64 / segments as f64) * 2.0 * PI;
        let lat2 = (lat1.sin() * ang_rad.cos() + lat1.cos() * ang_rad.sin() * brng.cos())
            .clamp(-1.0, 1.0)
            .asin();
        let lon2 = lon1
            + (brng.sin() * ang_rad.sin() * lat1.cos())
                .atan2(ang_rad.cos() - lat1.sin() * lat2.sin());
        let mut lon2_deg = lon2.to_degrees();
        while lon2_deg > 180.0 {
            lon2_deg -= 360.0;
        }
        while lon2_deg < -180.0 {
            lon2_deg += 360.0;
        }
        pts.push((lat2.to_degrees(), lon2_deg));
    }
    pts
}

/// Great-circle surface distance in kilometers between two WGS-84 coordinates.
pub fn haversine_km(lat1_deg: f64, lon1_deg: f64, lat2_deg: f64, lon2_deg: f64) -> f64 {
    let dlat = (lat2_deg - lat1_deg).to_radians();
    let dlon = (lon2_deg - lon1_deg).to_radians();
    let lat1 = lat1_deg.to_radians();
    let lat2 = lat2_deg.to_radians();
    let a = (dlat * 0.5).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon * 0.5).sin().powi(2);
    2.0 * WGS84_A_KM * a.sqrt().min(1.0).asin()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgs84_roundtrip_accuracy() {
        let cases = [
            (0.0, 0.0, 0.0),
            (51.5074, -0.1278, 12.0),
            (-33.8688, 151.2093, 408_000.0),
            (89.5, 135.0, 10_000.0),
            (-77.84, 166.67, 500.0),
        ];
        for (lat, lon, alt_m) in cases {
            let p = geodetic_to_world_dvec3(lat, lon, alt_m);
            let (lat2, lon2, alt_km2) = world_to_geodetic(p);
            assert!((lat - lat2).abs() < 1e-6, "lat mismatch {lat} vs {lat2}");
            assert!((lon - lon2).abs() < 1e-6, "lon mismatch {lon} vs {lon2}");
            assert!(
                (alt_m / 1000.0 - alt_km2).abs() < 1e-5,
                "alt mismatch {} vs {alt_km2}",
                alt_m / 1000.0
            );
        }
    }

    #[test]
    fn polar_flattening_is_exact() {
        let eq = geodetic_to_world_dvec3(0.0, 0.0, 0.0).length();
        let pole = geodetic_to_world_dvec3(90.0, 0.0, 0.0).length();
        assert!((eq - 1.0).abs() < 1e-12);
        assert!((pole - WGS84_B_NORM).abs() < 1e-12);
    }
}
