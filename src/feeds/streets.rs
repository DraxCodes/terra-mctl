//! Pixel-perfect zoomed-in Web Mercator Slippy Map street & road tile engine (z=8..16).
//! Fetches 5x5 (1280x1280) native Web Mercator tiles from OpenStreetMap (with Esri World Street fallback),
//! caches tiles in RAM + local disk (`%LOCALAPPDATA%/terra-mctl/tiles/`), and hands exact tile bounds
//! to the GPU `street_tiles.wgsl` shader for zero-reprojection-blur rendering on both 3D Globe and 2D Flat map.

use std::collections::HashMap;
use std::f64::consts::PI;

pub const STREET_TILE_PX: usize = 256;
pub const STREET_GRID_N: usize = 5;
pub const STREET_TEX_W: usize = STREET_TILE_PX * STREET_GRID_N; // 1280
pub const STREET_TEX_H: usize = STREET_TILE_PX * STREET_GRID_N; // 1280

#[derive(Debug, Clone)]
pub struct StreetMapPatch {
    pub valid: bool,
    pub zoom: u32,
    pub x0: u32,
    pub y0: u32,
    pub min_lat: f64,
    pub max_lat: f64,
    pub min_lon: f64,
    pub max_lon: f64,
    pub rgba: Vec<u8>,
    pub version: u64,
}

impl StreetMapPatch {
    pub fn empty() -> Self {
        Self {
            valid: false,
            zoom: 12,
            x0: 0,
            y0: 0,
            min_lat: 0.0,
            max_lat: 0.0,
            min_lon: 0.0,
            max_lon: 0.0,
            rgba: Vec::new(),
            version: 0,
        }
    }
}

/// Maps camera altitude (km) to optimal Web Mercator zoom level `z` (`8..=16`).
pub fn select_street_zoom(alt_km: f64) -> u32 {
    if alt_km < 2.2 {
        16
    } else if alt_km < 5.5 {
        15
    } else if alt_km < 13.0 {
        14
    } else if alt_km < 30.0 {
        13
    } else if alt_km < 70.0 {
        12
    } else if alt_km < 155.0 {
        11
    } else if alt_km < 330.0 {
        10
    } else if alt_km < 700.0 {
        9
    } else {
        8
    }
}

/// Continuous Web Mercator tile coordinates `(fx, fy)` at zoom `z`.
pub fn lon_lat_to_tile_f(lat_deg: f64, lon_deg: f64, z: u32) -> (f64, f64) {
    let n = (1u64 << z) as f64;
    let lat_clamped = lat_deg.clamp(-85.0511, 85.0511);
    let lat_rad = lat_clamped.to_radians();
    let fx = ((lon_deg + 180.0) / 360.0) * n;
    let fy = (1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / PI) * 0.5 * n;
    (fx.clamp(0.0, n - 1e-6), fy.clamp(0.0, n - 1e-6))
}

pub fn tile_x_to_lon(x: f64, z: u32) -> f64 {
    let n = (1u64 << z) as f64;
    (x / n) * 360.0 - 180.0
}

pub fn tile_y_to_lat(y: f64, z: u32) -> f64 {
    let n = (1u64 << z) as f64;
    let rad = (PI * (1.0 - 2.0 * y / n)).sinh().atan();
    rad.to_degrees()
}

/// Computes the 5x5 tile origin `(x0, y0)` centered around `(lat_deg, lon_deg)` at zoom `z`.
pub fn centered_tile_origin(lat_deg: f64, lon_deg: f64, z: u32) -> (u32, u32) {
    let n = 1u32 << z;
    let (fx, fy) = lon_lat_to_tile_f(lat_deg, lon_deg, z);
    let half = (STREET_GRID_N / 2) as i64;
    let cx = fx.floor() as i64;
    let cy = fy.floor() as i64;
    let max_origin = (n as i64 - STREET_GRID_N as i64).max(0);
    let x0 = (cx - half).clamp(0, max_origin) as u32;
    let y0 = (cy - half).clamp(0, max_origin) as u32;
    (x0, y0)
}

pub fn osm_tile_url(z: u32, x: u32, y: u32) -> String {
    format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png")
}

pub fn esri_street_tile_url(z: u32, x: u32, y: u32) -> String {
    format!(
        "https://server.arcgisonline.com/ArcGIS/rest/services/World_Street_Map/MapServer/tile/{z}/{y}/{x}"
    )
}

/// Composes a pixel-perfect 1280x1280 native Web Mercator RGBA8 buffer from decoded 256x256 tiles.
pub fn compose_street_patch(
    z: u32,
    x0: u32,
    y0: u32,
    tiles: &HashMap<(u32, u32, u32), Vec<u8>>,
    version: u64,
) -> StreetMapPatch {
    let mut rgba = vec![0u8; STREET_TEX_W * STREET_TEX_H * 4];
    let mut painted = 0usize;

    for dy in 0..STREET_GRID_N {
        for dx in 0..STREET_GRID_N {
            let tx = x0 + dx as u32;
            let ty = y0 + dy as u32;
            if let Some(tile_rgba) = tiles.get(&(z, tx, ty)) {
                if tile_rgba.len() == STREET_TILE_PX * STREET_TILE_PX * 4 {
                    painted += 1;
                    let dst_x0 = dx * STREET_TILE_PX;
                    let dst_y0 = dy * STREET_TILE_PX;
                    for row in 0..STREET_TILE_PX {
                        let src_off = row * STREET_TILE_PX * 4;
                        let dst_off = ((dst_y0 + row) * STREET_TEX_W + dst_x0) * 4;
                        rgba[dst_off..dst_off + STREET_TILE_PX * 4]
                            .copy_from_slice(&tile_rgba[src_off..src_off + STREET_TILE_PX * 4]);
                    }
                }
            }
        }
    }

    let min_lon = tile_x_to_lon(x0 as f64, z);
    let max_lon = tile_x_to_lon((x0 + STREET_GRID_N as u32) as f64, z);
    let max_lat = tile_y_to_lat(y0 as f64, z);
    let min_lat = tile_y_to_lat((y0 + STREET_GRID_N as u32) as f64, z);

    StreetMapPatch {
        valid: painted > 0,
        zoom: z,
        x0,
        y0,
        min_lat,
        max_lat,
        min_lon,
        max_lon,
        rgba,
        version,
    }
}

/// Decodes a PNG/JPEG tile into a 256x256 RGBA8 pixel buffer (resizing cleanly if a server returns 512px).
pub fn decode_tile_rgba256(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = if img.width() == STREET_TILE_PX as u32 && img.height() == STREET_TILE_PX as u32 {
        img.to_rgba8()
    } else {
        img.resize_exact(
            STREET_TILE_PX as u32,
            STREET_TILE_PX as u32,
            image::imageops::FilterType::Triangle,
        )
        .to_rgba8()
    };
    Some(rgba.into_raw())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn disk_tile_path(z: u32, x: u32, y: u32) -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| std::path::PathBuf::from(h).join(".cache"))
        })?;
    Some(base.join("terra-mctl").join("tiles").join(format!("{z}_{x}_{y}.png")))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_disk_tile(z: u32, x: u32, y: u32, max_age_secs: u64) -> Option<Vec<u8>> {
    let path = disk_tile_path(z, x, y)?;
    let meta = std::fs::metadata(&path).ok()?;
    let modified = meta.modified().ok()?;
    let age = std::time::SystemTime::now().duration_since(modified).ok()?.as_secs();
    if age > max_age_secs {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    decode_tile_rgba256(&bytes)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_disk_tile(z: u32, x: u32, y: u32, png_bytes: &[u8]) {
    if let Some(path) = disk_tile_path(z, x, y) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, png_bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_mercator_tile_roundtrip_is_exact() {
        let (x0, y0) = centered_tile_origin(51.5074, -0.1278, 15);
        let min_lon = tile_x_to_lon(x0 as f64, 15);
        let max_lon = tile_x_to_lon((x0 + STREET_GRID_N as u32) as f64, 15);
        let max_lat = tile_y_to_lat(y0 as f64, 15);
        let min_lat = tile_y_to_lat((y0 + STREET_GRID_N as u32) as f64, 15);
        assert!(min_lon < -0.1278 && -0.1278 < max_lon);
        assert!(min_lat < 51.5074 && 51.5074 < max_lat);
        assert_eq!(select_street_zoom(1.5), 16);
        assert_eq!(select_street_zoom(4.0), 15);
        assert_eq!(select_street_zoom(25.0), 13);
        assert_eq!(select_street_zoom(900.0), 8);
    }
}
