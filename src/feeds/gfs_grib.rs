//! Pure-Rust NOAA GFS 0.25° AWS Open Data GRIB2 Gridder (`noaa-gfs-bdp-pds`).
//!
//! Fetches ONLY the 13 required meteorological records (~8.5 MB total) via `.idx` HTTP `Range:`
//! byte-range requests directly from NOAA's public-domain AWS Open Data bucket (zero API key,
//! zero rate limit, zero Open-Meteo quota usage), decodes the native `1440×721` (0.25°, ~1.04M
//! points) global grids with pure-Rust `grib`, and box-averages cleanly into a `360×180` (1.0°)
//! `GlobalWeatherGrid` including MSLP, CAPE, and 250 hPa jet stream winds.

use std::collections::HashMap;
use std::io::Cursor;
use std::time::Duration;

use chrono::{DateTime, Timelike, Utc};

use crate::feeds::weather::{
    fog_density_from_obs, GlobalWeatherGrid, GridCell, GFS_GRID_LAT, GFS_GRID_LON,
};

const GFS_S3_BASE: &str = "https://noaa-gfs-bdp-pds.s3.amazonaws.com";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GfsField {
    Tmp2m,
    Rh2m,
    U10m,
    V10m,
    Prmsl,
    Prate,
    Tcdc,
    Lcdc,
    Hcdc,
    Vis,
    Cape,
    U250,
    V250,
}

impl GfsField {
    /// Exact `.idx` variable & level matchers. Prefers instantaneous forecast steps (never `"ave fcst"`).
    fn match_idx_line(line: &str) -> Option<Self> {
        if line.contains("ave fcst") || line.contains("acc fcst") {
            return None;
        }
        if line.contains(":TMP:2 m above ground:") {
            Some(Self::Tmp2m)
        } else if line.contains(":RH:2 m above ground:") {
            Some(Self::Rh2m)
        } else if line.contains(":UGRD:10 m above ground:") {
            Some(Self::U10m)
        } else if line.contains(":VGRD:10 m above ground:") {
            Some(Self::V10m)
        } else if line.contains(":PRMSL:mean sea level:") {
            Some(Self::Prmsl)
        } else if line.contains(":PRATE:surface:") {
            Some(Self::Prate)
        } else if line.contains(":TCDC:entire atmosphere:") {
            Some(Self::Tcdc)
        } else if line.contains(":LCDC:low cloud layer:") {
            Some(Self::Lcdc)
        } else if line.contains(":HCDC:high cloud layer:") {
            Some(Self::Hcdc)
        } else if line.contains(":VIS:surface:") {
            Some(Self::Vis)
        } else if line.contains(":CAPE:surface:") {
            Some(Self::Cape)
        } else if line.contains(":UGRD:250 mb:") {
            Some(Self::U250)
        } else if line.contains(":VGRD:250 mb:") {
            Some(Self::V250)
        } else {
            None
        }
    }
}

/// Parse a NOAA GFS `.idx` file into `(field -> (start_byte, end_byte_inclusive))`.
pub fn parse_gfs_idx_ranges(idx_text: &str) -> HashMap<GfsField, (u64, Option<u64>)> {
    let entries: Vec<(u64, &str)> = idx_text
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let mut parts = trimmed.splitn(3, ':');
            let _rec = parts.next()?;
            let offset: u64 = parts.next()?.parse().ok()?;
            Some((offset, trimmed))
        })
        .collect();

    let mut out = HashMap::new();
    for (i, &(start, line)) in entries.iter().enumerate() {
        if let Some(field) = GfsField::match_idx_line(line) {
            let end = entries.get(i + 1).and_then(|&(next_off, _)| next_off.checked_sub(1));
            out.entry(field).or_insert((start, end));
        }
    }
    out
}

/// Decode a single GRIB2 message buffer into `(ni, nj, values)`.
fn decode_single_grib2(bytes: &[u8]) -> Result<(usize, usize, Vec<f32>), String> {
    let cursor = Cursor::new(bytes);
    let grib2 = grib::from_reader(cursor).map_err(|e| format!("grib parse: {e}"))?;
    let (_idx, sub) = grib2
        .iter()
        .next()
        .ok_or_else(|| "empty grib2 submessage".to_string())?;
    let (ni, nj) = sub.grid_shape().map_err(|e| format!("grid_shape: {e}"))?;
    let decoder =
        grib::Grib2SubmessageDecoder::from(sub).map_err(|e| format!("grib decoder init: {e}"))?;
    let values: Vec<f32> = decoder
        .dispatch()
        .map_err(|e| format!("grib dispatch: {e}"))?
        .collect();
    if values.len() < ni * nj {
        return Err(format!(
            "grib short decode: got {} expected {}",
            values.len(),
            ni * nj
        ));
    }
    Ok((ni, nj, values))
}

/// 4×4 box-average a native NOAA GFS 0.25° (`1440×721`, North→South, 0..360°E) grid into
/// a `360×180` (1.0°, South→North, -180..+180°E) flat vector.
fn downsample_gfs_to_360x180(ni: usize, nj: usize, vals: &[f32], default_val: f32) -> Vec<f32> {
    let mut out = vec![default_val; GFS_GRID_LON * GFS_GRID_LAT];
    if ni == 0 || nj == 0 || vals.len() < ni * nj {
        return out;
    }
    let sx = ni as f64 / GFS_GRID_LON as f64;
    let sy = (nj.saturating_sub(1)).max(1) as f64 / GFS_GRID_LAT as f64;

    for iy in 0..GFS_GRID_LAT {
        // iy=0 is South (-89.5°), iy=179 is North (+89.5°). GFS row 0 is North (+90°).
        let north_band = (GFS_GRID_LAT - 1 - iy) as f64;
        let gy0 = (north_band * sy).floor() as usize;
        let gy1 = (((north_band + 1.0) * sy).ceil() as usize).min(nj);

        for ix in 0..GFS_GRID_LON {
            // ix=0 is -179.5° (= 180.5°E in GFS 0..360°), ix=180 is +0.5°E (= 0.5°E in GFS)
            let lon_east_idx = (ix + GFS_GRID_LON / 2) % GFS_GRID_LON;
            let gx0 = (lon_east_idx as f64 * sx).floor() as usize;
            let gx1 = (((lon_east_idx + 1) as f64 * sx).ceil() as usize).min(ni);

            let mut sum = 0.0_f64;
            let mut cnt = 0u32;
            for gy in gy0..gy1 {
                let row_off = gy * ni;
                for gx in gx0..gx1 {
                    let v = vals[row_off + (gx % ni)];
                    if v.is_finite() {
                        sum += v as f64;
                        cnt += 1;
                    }
                }
            }
            if cnt > 0 {
                out[iy * GFS_GRID_LON + ix] = (sum / cnt as f64) as f32;
            }
        }
    }
    out
}

/// Candidate recent NOAA GFS 0.25° cycles & forecast hours matching `now` UTC.
fn candidate_gfs_urls(now: DateTime<Utc>) -> Vec<(String, String, String)> {
    // Round down to latest 6-hour synoptic cycle, then walk back 4 cycles (0..24h).
    // Note: GFS cycles take ~3.5-4.5 hours to publish on AWS S3, so start at `now - 4h`.
    let anchor = now - chrono::Duration::hours(4);
    let anchor_cyc_hour = (anchor.hour() / 6) * 6;
    let base_cycle = anchor
        .date_naive()
        .and_hms_opt(anchor_cyc_hour, 0, 0)
        .map(|ndt| ndt.and_utc())
        .unwrap_or(anchor);

    let mut out = Vec::with_capacity(5);
    for back in 0..5 {
        let cyc = base_cycle - chrono::Duration::hours(back * 6);
        let lead_h = ((now - cyc).num_hours()).clamp(1, 24) as u32;
        let ymd = cyc.format("%Y%m%d");
        let cc = format!("{:02}", cyc.hour());
        let fhh = format!("{lead_h:03}");
        let grib_url =
            format!("{GFS_S3_BASE}/gfs.{ymd}/{cc}/atmos/gfs.t{cc}z.pgrb2.0p25.f{fhh}");
        let idx_url = format!("{grib_url}.idx");
        let tag = format!("NOAA-GFS-0.25 ({ymd} {cc}Z +{fhh}h)");
        out.push((idx_url, grib_url, tag));
    }
    out
}

/// Fetch & decode the latest NOAA GFS 0.25° global atmospheric grid directly from AWS Open Data.
/// Returns a ready-to-render `360×180` (1.0°) `GlobalWeatherGrid` (64,800 cells, 0 Open-Meteo calls!).
pub async fn fetch_latest_gfs_global_grid(
    client: &reqwest::Client,
    prev_version: u64,
) -> Result<GlobalWeatherGrid, String> {
    let now = Utc::now();
    let candidates = candidate_gfs_urls(now);

    let mut chosen: Option<(String, String, HashMap<GfsField, (u64, Option<u64>)>)> = None;
    for (idx_url, grib_url, tag) in candidates {
        let Ok(resp) = client
            .get(&idx_url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(text) = resp.text().await else {
            continue;
        };
        let ranges = parse_gfs_idx_ranges(&text);
        if ranges.contains_key(&GfsField::Tmp2m)
            && ranges.contains_key(&GfsField::U10m)
            && ranges.contains_key(&GfsField::V10m)
        {
            chosen = Some((grib_url, tag, ranges));
            break;
        }
    }

    let (grib_url, tag, ranges) =
        chosen.ok_or_else(|| "No recent NOAA GFS 0.25° AWS cycle available".to_string())?;

    // Download the ~13 selected byte ranges concurrently (capped naturally by 13 fields)
    let mut handles = Vec::with_capacity(ranges.len());
    for (field, (start, end_opt)) in ranges {
        let client = client.clone();
        let url = grib_url.clone();
        handles.push(tokio::spawn(async move {
            let range_hdr = match end_opt {
                Some(end) => format!("bytes={start}-{end}"),
                None => format!("bytes={start}-"),
            };
            let resp = client
                .get(&url)
                .header("Range", range_hdr)
                .timeout(Duration::from_secs(20))
                .send()
                .await
                .map_err(|e| format!("range fetch {field:?}: {e}"))?;
            if !(resp.status().is_success() || resp.status().as_u16() == 206) {
                return Err(format!("range fetch {field:?}: HTTP {}", resp.status()));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("range body {field:?}: {e}"))?;
            Ok::<(GfsField, Vec<u8>), String>((field, bytes.to_vec()))
        }));
    }

    let mut raw_fields: HashMap<GfsField, Vec<u8>> = HashMap::new();
    for h in handles {
        if let Ok(Ok((field, bytes))) = h.await {
            raw_fields.insert(field, bytes);
        }
    }

    if !raw_fields.contains_key(&GfsField::Tmp2m) || !raw_fields.contains_key(&GfsField::U10m) {
        return Err("NOAA GFS byte-range download missing core fields".to_string());
    }

    // CPU-bound GRIB2 decoding & 4×4 box-averaging offloaded to blocking pool
    tokio::task::spawn_blocking(move || build_grid_from_raw_fields(raw_fields, tag, prev_version))
        .await
        .map_err(|e| format!("gfs decode join: {e}"))?
}

fn build_grid_from_raw_fields(
    raw_fields: HashMap<GfsField, Vec<u8>>,
    tag: String,
    prev_version: u64,
) -> Result<GlobalWeatherGrid, String> {
    let decode_down = |field: GfsField, def: f32| -> Vec<f32> {
        let Some(bytes) = raw_fields.get(&field) else {
            return vec![def; GFS_GRID_LON * GFS_GRID_LAT];
        };
        match decode_single_grib2(bytes) {
            Ok((ni, nj, vals)) => downsample_gfs_to_360x180(ni, nj, &vals, def),
            Err(_) => vec![def; GFS_GRID_LON * GFS_GRID_LAT],
        }
    };

    let tmp_k = decode_down(GfsField::Tmp2m, 287.15);
    let rh = decode_down(GfsField::Rh2m, 60.0);
    let u10 = decode_down(GfsField::U10m, 0.0);
    let v10 = decode_down(GfsField::V10m, 0.0);
    let prmsl_pa = decode_down(GfsField::Prmsl, 101_325.0);
    let prate_kg = decode_down(GfsField::Prate, 0.0);
    let tcdc = decode_down(GfsField::Tcdc, 0.0);
    let lcdc = decode_down(GfsField::Lcdc, 0.0);
    let hcdc = decode_down(GfsField::Hcdc, 0.0);
    let vis_m = decode_down(GfsField::Vis, 24_000.0);
    let cape = decode_down(GfsField::Cape, 0.0);
    let u250 = decode_down(GfsField::U250, 0.0);
    let v250 = decode_down(GfsField::V250, 0.0);

    let n = GFS_GRID_LON * GFS_GRID_LAT;
    let mut cells = Vec::with_capacity(n);
    for i in 0..n {
        let temp_c = (tmp_k[i] - 273.15).clamp(-85.0, 60.0);
        let humidity_pct = rh[i].clamp(0.0, 100.0);
        let wind_u_mps = u10[i].clamp(-75.0, 75.0);
        let wind_v_mps = v10[i].clamp(-75.0, 75.0);
        let wind_speed_mps = (wind_u_mps * wind_u_mps + wind_v_mps * wind_v_mps).sqrt();
        // PRATE is kg/(m^2 * s) = mm/s -> multiply by 3600 for mm/h
        let precip_mm = (prate_kg[i] * 3600.0).clamp(0.0, 120.0);
        let cloud_cover = tcdc[i].clamp(0.0, 100.0);
        let cloud_low = lcdc[i].clamp(0.0, 100.0);
        let cloud_high = hcdc[i].clamp(0.0, 100.0);
        let visibility_m = vis_m[i].clamp(50.0, 25_000.0);
        let fog_density = fog_density_from_obs(Some(visibility_m), Some(humidity_pct));
        let pressure_msl_hpa = (prmsl_pa[i] / 100.0).clamp(870.0, 1085.0);
        let cape_jkg = cape[i].clamp(0.0, 8000.0);
        let jet_u_250_mps = u250[i].clamp(-140.0, 140.0);
        let jet_v_250_mps = v250[i].clamp(-140.0, 140.0);

        cells.push(GridCell {
            temp_c,
            cloud_cover,
            cloud_low,
            cloud_high,
            precip_mm,
            wind_u_mps,
            wind_v_mps,
            wind_speed_mps,
            visibility_m,
            humidity_pct,
            fog_density,
            us_aqi: 20.0,
            pressure_msl_hpa,
            cape_jkg,
            jet_u_250_mps,
            jet_v_250_mps,
        });
    }

    Ok(GlobalWeatherGrid::from_high_res_cells(
        GFS_GRID_LON,
        GFS_GRID_LAT,
        cells,
        tag,
        prev_version,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gfs_idx_and_skips_average_duplicates() {
        let sample = "\
1:0:d=2026122018:PRMSL:mean sea level:3 hour fcst:
2:1009490:d=2026122018:TMP:2 m above ground:3 hour fcst:
3:1886860:d=2026122018:PRATE:surface:3 hour fcst:
4:2571349:d=2026122018:PRATE:surface:0-3 hour ave fcst:
5:3266038:d=2026122018:UGRD:250 mb:3 hour fcst:
6:3855538:d=2026122018:VGRD:250 mb:3 hour fcst:
";
        let ranges = parse_gfs_idx_ranges(sample);
        assert_eq!(ranges.get(&GfsField::Prmsl), Some(&(0, Some(1009489))));
        assert_eq!(ranges.get(&GfsField::Tmp2m), Some(&(1009490, Some(1886859))));
        assert_eq!(ranges.get(&GfsField::Prate), Some(&(1886860, Some(2571348))));
        assert_eq!(ranges.get(&GfsField::U250), Some(&(3266038, Some(3855537))));
        assert_eq!(ranges.get(&GfsField::V250), Some(&(3855538, None)));
    }

    #[test]
    fn downsamples_gfs_025_north_to_south_and_shifts_lon_correctly() {
        // Synthetic 1440x721 grid where North Pole (+90°, lon 0°E -> gx=0, gy=0) = 100.0
        // and South-West (-90°, lon -180°/180°E -> gx=720, gy=720) = -50.0
        let ni = 1440;
        let nj = 721;
        let mut vals = vec![0.0_f32; ni * nj];
        for gy in 0..4 {
            for gx in 0..4 {
                vals[gy * ni + gx] = 100.0; // lat ~89.5°N, lon ~0.5°E -> ix=180, iy=179
            }
        }
        let out = downsample_gfs_to_360x180(ni, nj, &vals, -999.0);
        assert!((out[179 * 360 + 180] - 100.0).abs() < 1e-4);
        assert!((out[0] - 0.0).abs() < 1e-4);
    }
}
