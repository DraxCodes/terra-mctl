//! Multi-Provider Aggregated Global & Local Weather Engine:
//! - Global Live Surface Station Network: Aviation Weather Center METAR (80+ global airports)
//! - Multi-Provider Consensus Blending (weighted ground-truth + global NWP ensemble + regional/local APIs):
//!     1. Open-Meteo Multi-Model Ensemble (ECMWF IFS 0.25°, NOAA GFS, DWD ICON + 5-day forecast)
//!     2. MET Norway Locationforecast 2.0 (official global high-res model)
//!     3. Open-Meteo Air Quality & UV Index (US/EU AQI, PM2.5, PM10, UV)
//!     4. Open-Meteo Marine (wave height, swell, sea surface temp when coastal/oceanic)
//!     5. Bright Sky / DWD (official Central Europe local station observations)
//!     6. NOAA NWS (official US local gridpoint forecast summary)
//!     7. Nearest live METAR & NOAA NDBC buoy ground-truth observations (in-memory blend)

use chrono::{DateTime, Utc};
use serde_json::Value;

/// ~165 globally balanced WMO/ICAO airport weather stations providing live surface METAR telemetry
/// across every continent, Siberia, Central Asia, Africa, South America, Pacific & polar gateways.
pub const GLOBAL_METAR_STATIONS: &str = "KJFK,KLAX,KORD,KATL,KDFW,KDEN,KSEA,KMIA,KBOS,KSFO,KPHX,KMSP,KIAH,PANC,PHNL,PAFA,CYYZ,CYVR,CYUL,CYYC,CYWG,CYHZ,CYZF,MMMX,MMUN,MMGL,MROC,MPTO,TJSJ,MUHA,SBGR,SBGL,SBBR,SBEG,SBSV,SCEL,SAEZ,SACO,SAME,SKBO,SPJC,SEQM,SVMI,SUMU,SGAS,SLLP,EGLL,EGCC,EGPH,EIDW,LFPG,LFML,LFBO,EDDF,EDDM,EDDB,EHAM,EBBR,LEMD,LEBL,LPPT,LIRF,LIMC,LSZH,LOWW,LKPR,EPWA,LHBP,LROP,LGAV,LTFM,ESSA,ENGM,EFHK,EKCH,BIKF,ENTC,BGSF,UUEE,ULLI,USSS,UNNT,UIII,UHWW,UHHH,UHPP,UKBB,UAAA,UTTT,UBBB,UGTB,HECA,HEGN,GMMN,DAAG,DTTA,HLLT,GOOY,DGAA,DNMM,DNAA,FKKD,FZAA,FNLU,HKJK,HTDA,HAAB,HSSS,HUEN,FMMI,FIMP,FAOR,FACT,FALE,FYWH,FBSK,FVHA,OMDB,OMAA,OERK,OEJN,OTHH,OKBK,OOMS,LLBG,OJAI,OLBA,ORBI,OIIE,OAKB,OPKC,OPLA,OPIS,VIDP,VABB,VOBL,VOMM,VECC,VOHS,VCBI,VGHS,VNKT,VYYY,VTBS,VTCC,WSSS,WMKK,WIII,WADD,WARR,RPLL,RPVM,VVNB,VVTS,VHHH,VMMC,ZBAA,ZSPD,ZGGG,ZUUU,ZPPP,ZLXY,ZWWW,ZYTX,RCTP,RJTT,RJBB,RJCC,RJFF,ROAH,RKSI,RKPK,ZMUB,YSSY,YMML,YBBN,YPPH,YPAD,YPDN,YBCS,NZAA,NZCH,NZWN,NFFN,NTAA,PGUM,AYPY";

#[derive(Debug, Clone)]
pub struct WeatherStation {
    pub icao_id: String,
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub elevation_m: Option<f32>,
    pub temp_c: Option<f32>,
    pub dewpoint_c: Option<f32>,
    pub wind_dir_deg: Option<f32>,
    pub wind_speed_kt: Option<f32>,
    pub wind_gust_kt: Option<f32>,
    pub pressure_hpa: Option<f32>,
    pub pressure_is_slp: bool,
    pub pres_tendency_hpa: Option<f32>,
    pub visibility_km: Option<f32>,
    pub visibility_capped: bool,
    pub cloud_cover_pct: Option<f32>,
    pub precip_mm_h: Option<f32>,
    pub flight_cat: String,
    pub wx_string: String,
    pub raw_metar: String,
    pub obs_utc: DateTime<Utc>,
}

/// A single weather provider's observation/forecast contribution for consensus blending.
#[derive(Debug, Clone)]
pub struct ProviderSample {
    pub provider: String,
    pub is_local_obs: bool,
    pub weight: f32,
    /// Independence family key (e.g. `"ecmwf"`, `"gfs"`, `"icon"`, `"ukmo"`, `"obs"`) so
    /// correlated sources don't inflate ensemble confidence.
    pub source_group: String,
    /// Distance from query point in km (for local observations / stations).
    pub distance_km: Option<f32>,
    /// Observation age in minutes (for local observations; >90m dropped from current blend).
    pub age_mins: Option<f32>,
    /// Station elevation in meters ASL (for lapse-rate elevation correction).
    pub elevation_m: Option<f32>,
    pub temp_c: Option<f32>,
    pub feels_like_c: Option<f32>,
    pub dewpoint_c: Option<f32>,
    pub humidity_pct: Option<f32>,
    pub pressure_hpa: Option<f32>,
    pub wind_speed_mps: Option<f32>,
    pub wind_gust_mps: Option<f32>,
    pub wind_dir_deg: Option<f32>,
    pub cloud_cover_pct: Option<f32>,
    pub precip_mm_h: Option<f32>,
    /// True if `precip_mm_h` is a future forecast window (e.g. next_1_hours) rather than current/past obs.
    pub precip_is_forecast: bool,
    pub visibility_km: Option<f32>,
    /// True if visibility is sensor-capped (e.g. METAR `"10+"` / `"6+"` SM) and should not pull clear model visibility down.
    pub visibility_capped: bool,
    pub condition: String,
}

#[derive(Debug, Clone)]
pub struct DailyForecastDay {
    pub date: String,
    pub temp_min_c: f32,
    pub temp_max_c: f32,
    pub precip_mm: f32,
    pub precip_prob_pct: Option<u8>,
    pub wind_max_kmh: f32,
    pub condition: String,
}

#[derive(Debug, Clone, Default)]
pub struct AirQualitySnapshot {
    pub us_aqi: Option<u16>,
    pub eu_aqi: Option<u16>,
    pub pm2_5: Option<f32>,
    pub pm10: Option<f32>,
    pub uv_index: Option<f32>,
    pub no2: Option<f32>,
    pub o3: Option<f32>,
    pub so2: Option<f32>,
    pub co: Option<f32>,
    pub dust: Option<f32>,
    pub aod: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct MarineWeatherSnapshot {
    pub wave_height_m: Option<f32>,
    pub wave_period_s: Option<f32>,
    pub sea_surface_temp_c: Option<f32>,
}

/// Extra high-resolution point telemetry parsed from Open-Meteo (CAPE, solar, freezing level, 250 hPa jet, 15m nowcast).
#[derive(Debug, Clone, Default)]
pub struct PointExtraTelemetry {
    pub elevation_m: Option<f32>,
    pub cape_jkg: Option<f32>,
    pub wet_bulb_c: Option<f32>,
    pub shortwave_wm2: Option<f32>,
    pub snow_depth_m: Option<f32>,
    pub freezing_level_m: Option<f32>,
    pub jet_250_mps: Option<f32>,
    pub jet_250_dir_deg: Option<f32>,
    pub precip_next_15m_mm: Option<f32>,
    pub precip_next_60m_mm: Option<f32>,
    pub regional_model: Option<String>,
}

/// Unified multi-provider consensus weather report for any coordinate on Earth.
#[derive(Debug, Clone)]
pub struct AggregatedWeather {
    pub label: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub updated_utc: DateTime<Utc>,
    pub loading: bool,
    // Blended consensus metrics
    pub temp_c: Option<f32>,
    pub temp_spread_c: Option<f32>,
    pub feels_like_c: Option<f32>,
    pub dewpoint_c: Option<f32>,
    pub humidity_pct: Option<f32>,
    pub pressure_hpa: Option<f32>,
    pub wind_speed_mps: Option<f32>,
    pub wind_gust_mps: Option<f32>,
    pub wind_dir_deg: Option<f32>,
    pub cloud_cover_pct: Option<f32>,
    pub precip_mm_h: Option<f32>,
    pub visibility_km: Option<f32>,
    pub condition: String,
    pub confidence_pct: u8,
    // Extended convective, radiation, upper-air & 15-min nowcast telemetry
    pub extra: PointExtraTelemetry,
    // Auxiliary environmental telemetry
    pub air_quality: AirQualitySnapshot,
    pub marine: MarineWeatherSnapshot,
    // Individual contributing providers + multi-day forecast
    pub providers: Vec<ProviderSample>,
    pub daily_forecast: Vec<DailyForecastDay>,
}

impl AggregatedWeather {
    pub fn loading_placeholder(label: String, lat_deg: f64, lon_deg: f64) -> Self {
        Self {
            label,
            lat_deg,
            lon_deg,
            updated_utc: Utc::now(),
            loading: true,
            temp_c: None,
            temp_spread_c: None,
            feels_like_c: None,
            dewpoint_c: None,
            humidity_pct: None,
            pressure_hpa: None,
            wind_speed_mps: None,
            wind_gust_mps: None,
            wind_dir_deg: None,
            cloud_cover_pct: None,
            precip_mm_h: None,
            visibility_km: None,
            condition: "AGGREGATING PROVIDERS...".to_string(),
            confidence_pct: 0,
            extra: PointExtraTelemetry::default(),
            air_quality: AirQualitySnapshot::default(),
            marine: MarineWeatherSnapshot::default(),
            providers: Vec::new(),
            daily_forecast: Vec::new(),
        }
    }
}

/// Magnus-Tetens saturation vapor pressure formula: derive RH (0..100%) from `T` & `Td` (°C).
pub fn rh_from_temp_dewpoint(temp_c: f32, dewpoint_c: f32) -> f32 {
    let td = dewpoint_c.min(temp_c);
    let es = ((17.625 * temp_c) / (243.04 + temp_c)).exp();
    let e = ((17.625 * td) / (243.04 + td)).exp();
    ((e / es) * 100.0).clamp(1.0, 100.0)
}

/// Magnus inverse: derive dewpoint `Td` (°C) from `T` (°C) and `RH` (1..100%).
pub fn dewpoint_from_temp_rh(temp_c: f32, rh_pct: f32) -> f32 {
    let rh = rh_pct.clamp(1.0, 100.0) / 100.0;
    let gamma = rh.ln() + (17.625 * temp_c) / (243.04 + temp_c);
    (243.04 * gamma / (17.625 - gamma)).min(temp_c)
}

/// Effective Optimal-Interpolation observation weight with Gaussian distance, elevation, and age decay.
fn obs_oi_weight(s: &ProviderSample, dist_scale_km: f32, target_elev_m: Option<f32>) -> f32 {
    if let Some(age) = s.age_mins {
        if age > 90.0 {
            return 0.0;
        }
    }
    let d_w = match s.distance_km {
        Some(d) if d.is_finite() => (-(d / dist_scale_km).powi(2)).exp(),
        _ => 0.75,
    };
    let age_w = match s.age_mins {
        Some(a) if a.is_finite() => (-(a.max(0.0) / 60.0)).exp(),
        _ => 0.85,
    };
    let elev_w = match (s.elevation_m, target_elev_m) {
        (Some(se), Some(te)) if se.is_finite() && te.is_finite() => {
            (-((se - te) / 350.0).powi(2)).exp()
        }
        _ => 1.0,
    };
    (s.weight.max(0.1) * d_w * age_w * elev_w).max(0.0)
}

/// Barnes / Optimal Interpolation increment blend:
/// `analysis = B + Σ w_i · (O_i' - B) / (Σ w_i + λ)`
/// where `B` is the independent NWP model consensus background and `O_i'` is each local
/// observation adjusted for distance, age, and elevation lapse rate.
fn oi_blend_scalar<F>(
    models: &[&ProviderSample],
    obs: &[&ProviderSample],
    dist_scale_km: f32,
    lambda: f32,
    target_elev_m: Option<f32>,
    lapse_k_per_km: f32,
    extract: F,
) -> Option<f32>
where
    F: Fn(&ProviderSample) -> Option<f32>,
{
    let mut m_sum = 0.0_f32;
    let mut m_w = 0.0_f32;
    for s in models {
        if let Some(v) = extract(s) {
            if v.is_finite() {
                let w = s.weight.max(0.1);
                m_sum += v * w;
                m_w += w;
            }
        }
    }
    let bg = (m_w > 0.0).then_some(m_sum / m_w);

    let mut o_inc_sum = 0.0_f32;
    let mut o_abs_sum = 0.0_f32;
    let mut o_w = 0.0_f32;
    for s in obs {
        if let Some(mut v) = extract(s) {
            if !v.is_finite() {
                continue;
            }
            if lapse_k_per_km != 0.0 {
                if let (Some(se), Some(te)) = (s.elevation_m, target_elev_m) {
                    if se.is_finite() && te.is_finite() {
                        // Clamp elevation adjustment to ±800 m so deep valley inversions don't overshoot
                        let dz_km = ((te - se).clamp(-800.0, 800.0)) / 1000.0;
                        v += lapse_k_per_km * dz_km;
                    }
                }
            }
            let w = obs_oi_weight(s, dist_scale_km, target_elev_m);
            if w > 0.01 {
                if let Some(b) = bg {
                    o_inc_sum += w * (v - b);
                }
                o_abs_sum += w * v;
                o_w += w;
            }
        }
    }

    match (bg, o_w > 0.0) {
        (Some(b), true) => Some(b + o_inc_sum / (o_w + lambda)),
        (Some(b), false) => Some(b),
        (None, true) => Some(o_abs_sum / o_w),
        (None, false) => None,
    }
}

/// Speed-weighted circular wind direction blend (calm `0°` reports cannot pull direction north!).
fn weighted_vector_dir(samples: &[ProviderSample], target_elev_m: Option<f32>) -> Option<f32> {
    let mut sx = 0.0_f32;
    let mut sy = 0.0_f32;
    let mut count = 0usize;
    for s in samples {
        let Some(deg) = s.wind_dir_deg.filter(|d| d.is_finite()) else {
            continue;
        };
        let spd = s.wind_speed_mps.unwrap_or(1.5).max(0.0);
        // Calm wind (< 0.4 m/s) has undefined bearing; skip so 0° calm METARs don't bias North
        if spd < 0.4 {
            continue;
        }
        let base_w = if s.is_local_obs {
            obs_oi_weight(s, 35.0, target_elev_m) * 1.6
        } else {
            s.weight.max(0.1)
        };
        if base_w <= 0.01 {
            continue;
        }
        let w = base_w * spd.min(25.0);
        let rad = deg.to_radians();
        sx += rad.sin() * w;
        sy += rad.cos() * w;
        count += 1;
    }
    if count == 0 || (sx * sx + sy * sy) < 1e-6 {
        return None;
    }
    Some(sx.atan2(sy).to_degrees().rem_euclid(360.0))
}

/// Blend all collected provider samples into a single meteorologically consistent `AggregatedWeather`
/// report using Barnes / Optimal Interpolation increments, dewpoint-based RH, speed-weighted wind
/// vectors, separated precip windows, and independent-model spread calibration.
pub fn aggregate_weather_samples(
    label: String,
    lat_deg: f64,
    lon_deg: f64,
    samples: Vec<ProviderSample>,
    air_quality: AirQualitySnapshot,
    marine: MarineWeatherSnapshot,
    daily_forecast: Vec<DailyForecastDay>,
) -> AggregatedWeather {
    aggregate_weather_samples_with_extra(
        label,
        lat_deg,
        lon_deg,
        samples,
        PointExtraTelemetry::default(),
        air_quality,
        marine,
        daily_forecast,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn aggregate_weather_samples_with_extra(
    label: String,
    lat_deg: f64,
    lon_deg: f64,
    samples: Vec<ProviderSample>,
    extra: PointExtraTelemetry,
    air_quality: AirQualitySnapshot,
    marine: MarineWeatherSnapshot,
    daily_forecast: Vec<DailyForecastDay>,
) -> AggregatedWeather {
    let target_elev_m = extra.elevation_m;
    let models: Vec<&ProviderSample> = samples.iter().filter(|s| !s.is_local_obs).collect();
    let obs: Vec<&ProviderSample> = samples.iter().filter(|s| s.is_local_obs).collect();

    // OI increment blending with physically calibrated length scales & elevation lapse rates
    let temp_c = oi_blend_scalar(&models, &obs, 65.0, 0.55, target_elev_m, -6.5, |s| s.temp_c);
    let feels_like_c =
        oi_blend_scalar(&models, &obs, 65.0, 0.70, target_elev_m, -6.5, |s| s.feels_like_c)
            .or(temp_c);

    // Blend Dewpoint (linear thermodynamic quantity), falling back to deriving Td from T + RH
    let dewpoint_c = oi_blend_scalar(&models, &obs, 65.0, 0.60, target_elev_m, -2.0, |s| {
        s.dewpoint_c.or_else(|| {
            let t = s.temp_c?;
            let rh = s.humidity_pct?;
            Some(dewpoint_from_temp_rh(t, rh))
        })
    });
    // Derive consensus RH physically via Magnus from blended (T, Td), never naive linear RH averaging
    let humidity_pct = match (temp_c, dewpoint_c) {
        (Some(t), Some(td)) => Some(rh_from_temp_dewpoint(t, td)),
        _ => oi_blend_scalar(&models, &obs, 65.0, 0.65, target_elev_m, 0.0, |s| s.humidity_pct),
    };

    let pressure_hpa = oi_blend_scalar(&models, &obs, 200.0, 0.50, None, 0.0, |s| s.pressure_hpa);
    let wind_speed_mps = oi_blend_scalar(&models, &obs, 35.0, 0.65, target_elev_m, 0.0, |s| {
        s.wind_speed_mps
    });
    // Gusts are an extreme-value metric: take the highest observed gust if fresh & close, else upper-tier model blend
    let wind_gust_mps = obs
        .iter()
        .filter(|s| obs_oi_weight(s, 45.0, target_elev_m) > 0.25)
        .filter_map(|s| s.wind_gust_mps.filter(|g| g.is_finite()))
        .reduce(f32::max)
        .or_else(|| {
            models
                .iter()
                .filter_map(|s| s.wind_gust_mps.filter(|g| g.is_finite()))
                .reduce(f32::max)
        });
    let wind_dir_deg = weighted_vector_dir(&samples, target_elev_m);
    let cloud_cover_pct =
        oi_blend_scalar(&models, &obs, 50.0, 0.65, None, 0.0, |s| s.cloud_cover_pct);

    // Separate current/past-hour observed precip from forecast precip (never average 0 obs with next-hr forecast)
    let obs_precip = oi_blend_scalar(&[], &obs, 40.0, 0.50, None, 0.0, |s| {
        (!s.precip_is_forecast).then_some(s.precip_mm_h).flatten()
    });
    let model_precip = oi_blend_scalar(&models, &[], 50.0, 0.65, None, 0.0, |s| s.precip_mm_h);
    let precip_mm_h = obs_precip.or(model_precip);

    // Visibility: skip sensor-capped ("10+" / "6+" SM) METARs when models report clear visibility
    let model_vis = oi_blend_scalar(&models, &[], 50.0, 0.65, None, 0.0, |s| s.visibility_km);
    let obs_vis_uncapped = oi_blend_scalar(&[], &obs, 45.0, 0.55, None, 0.0, |s| {
        if s.visibility_capped && model_vis.is_some_and(|mv| mv > s.visibility_km.unwrap_or(0.0)) {
            None
        } else {
            s.visibility_km
        }
    });
    let visibility_km = match (model_vis, obs_vis_uncapped) {
        (Some(mv), Some(ov)) => Some(ov * 0.72 + mv * 0.28),
        (None, Some(ov)) => Some(ov),
        (Some(mv), None) => Some(mv),
        (None, None) => oi_blend_scalar(&[], &obs, 45.0, 0.55, None, 0.0, |s| s.visibility_km),
    };

    // Collapse correlated provider groups when computing temperature spread & calibrated confidence
    let mut group_temps: std::collections::BTreeMap<&str, (f32, f32)> =
        std::collections::BTreeMap::new();
    for s in &samples {
        if let Some(t) = s.temp_c.filter(|v| v.is_finite()) {
            let key = if s.source_group.is_empty() {
                s.provider.as_str()
            } else {
                s.source_group.as_str()
            };
            let entry = group_temps.entry(key).or_insert((0.0, 0.0));
            let w = s.weight.max(0.1);
            entry.0 += t * w;
            entry.1 += w;
        }
    }
    let indep_temps: Vec<f32> = group_temps
        .values()
        .filter(|(_, w)| *w > 0.0)
        .map(|(sum, w)| sum / w)
        .collect();
    let temp_spread_c = if indep_temps.len() >= 2 {
        let min_t = indep_temps.iter().copied().fold(f32::INFINITY, f32::min);
        let max_t = indep_temps.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        Some((max_t - min_t) * 0.5)
    } else {
        None
    };

    // Calibrated confidence from independent group count, spread, and best local obs proximity/freshness
    let n_indep = indep_temps.len() as f32;
    let best_obs_w = obs
        .iter()
        .map(|s| obs_oi_weight(s, 65.0, target_elev_m))
        .fold(0.0_f32, f32::max);
    let obs_bonus = (best_obs_w * 14.0).min(18.0);
    let spread_penalty = temp_spread_c.map(|sp| (sp * 9.0).min(34.0)).unwrap_or(8.0);
    let base = (44.0 + n_indep * 10.0 + obs_bonus - spread_penalty).clamp(25.0, 99.0);
    let confidence_pct = if samples.is_empty() { 0 } else { base.round() as u8 };

    // Prefer fresh local observation's explicit weather condition, otherwise highest-weight HD model
    let condition = samples
        .iter()
        .filter(|s| !s.condition.trim().is_empty())
        .max_by(|a, b| {
            let sa = if a.is_local_obs {
                obs_oi_weight(a, 65.0, target_elev_m) + 0.6
            } else {
                a.weight
            };
            let sb = if b.is_local_obs {
                obs_oi_weight(b, 65.0, target_elev_m) + 0.6
            } else {
                b.weight
            };
            sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|s| s.condition.clone())
        .unwrap_or_else(|| "Nominal".to_string());

    AggregatedWeather {
        label,
        lat_deg,
        lon_deg,
        updated_utc: Utc::now(),
        loading: false,
        temp_c,
        temp_spread_c,
        feels_like_c,
        dewpoint_c,
        humidity_pct,
        pressure_hpa,
        wind_speed_mps,
        wind_gust_mps,
        wind_dir_deg,
        cloud_cover_pct,
        precip_mm_h,
        visibility_km,
        condition,
        confidence_pct,
        extra,
        air_quality,
        marine,
        providers: samples,
        daily_forecast,
    }
}

pub fn wmo_code_description(code: u64) -> &'static str {
    match code {
        0 => "Clear Sky",
        1 => "Mainly Clear",
        2 => "Partly Cloudy",
        3 => "Overcast",
        45 | 48 => "Fog / Rime Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing Drizzle",
        61 => "Light Rain",
        63 => "Moderate Rain",
        65 => "Heavy Rain",
        66 | 67 => "Freezing Rain",
        71 | 73 => "Snowfall",
        75 | 77 => "Heavy Snow",
        80..=82 => "Rain Showers",
        85 | 86 => "Snow Showers",
        95 => "Thunderstorm",
        96 | 99 => "Severe Thunderstorm + Hail",
        _ => "Cloudy",
    }
}

fn sky_cover_to_pct(code: &str) -> Option<f32> {
    match code.trim().to_ascii_uppercase().as_str() {
        "SKC" | "CLR" | "CAVOK" | "NCD" | "NSC" => Some(0.0),
        "FEW" => Some(19.0),
        "SCT" => Some(44.0),
        "BKN" => Some(75.0),
        "OVC" | "OVX" | "VV" => Some(100.0),
        _ => None,
    }
}

/// Parse Aviation Weather Center JSON METAR list (`/api/data/metar?ids=...&format=json`).
/// Prefers true `slp` over QNH `altim`, captures `elev`, `clouds[]`, `presTend`, `precip`, and
/// tracks whether visibility is sensor-capped (`"10+"` / `"6+"`).
pub fn parse_avwx_metars(json: &str) -> Vec<WeatherStation> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for m in items {
        let Some(icao_id) = m.get("icaoId").and_then(|v| v.as_str()).map(str::trim) else {
            continue;
        };
        let Some(lat_deg) = m.get("lat").and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(lon_deg) = m.get("lon").and_then(|v| v.as_f64()) else {
            continue;
        };
        if !lat_deg.is_finite() || !lon_deg.is_finite() {
            continue;
        }
        let name = m
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(icao_id)
            .trim()
            .to_string();
        let elevation_m = m.get("elev").and_then(|v| v.as_f64()).map(|x| x as f32);
        let temp_c = m.get("temp").and_then(|v| v.as_f64()).map(|x| x as f32);
        let dewpoint_c = m.get("dewp").and_then(|v| v.as_f64()).map(|x| x as f32);
        let wind_dir_deg = m
            .get("wdir")
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()))
            .map(|x| x as f32);
        let wind_speed_kt = m.get("wspd").and_then(|v| v.as_f64()).map(|x| x as f32);
        let wind_gust_kt = m.get("wgst").and_then(|v| v.as_f64()).map(|x| x as f32);
        let slp = m.get("slp").and_then(|v| v.as_f64()).map(|x| x as f32);
        let altim = m.get("altim").and_then(|v| v.as_f64()).map(|x| x as f32);
        let (pressure_hpa, pressure_is_slp) = match (slp, altim) {
            (Some(s), _) => (Some(s), true),
            (None, Some(a)) => (Some(a), false),
            _ => (None, false),
        };
        let pres_tendency_hpa = m.get("presTend").and_then(|v| v.as_f64()).map(|x| x as f32);
        let (visibility_km, visibility_capped) = match m.get("visib") {
            Some(Value::Number(n)) => (n.as_f64().map(|sm| (sm * 1.60934) as f32), false),
            Some(Value::String(s)) => {
                let capped = s.trim().ends_with('+');
                let km = s
                    .trim()
                    .trim_end_matches('+')
                    .parse::<f64>()
                    .ok()
                    .map(|sm| (sm * 1.60934) as f32);
                (km, capped)
            }
            _ => (None, false),
        };
        let cloud_cover_pct = m
            .get("clouds")
            .and_then(|v| v.as_array())
            .and_then(|arr| {
                arr.iter()
                    .filter_map(|c| c.get("cover").and_then(|v| v.as_str()).and_then(sky_cover_to_pct))
                    .reduce(f32::max)
            })
            .or_else(|| m.get("cover").and_then(|v| v.as_str()).and_then(sky_cover_to_pct));
        let precip_mm_h = m
            .get("precip")
            .and_then(|v| v.as_f64())
            .map(|inches| (inches.max(0.0) * 25.4) as f32);
        let flight_cat = m
            .get("fltCat")
            .and_then(|v| v.as_str())
            .unwrap_or("VFR")
            .to_ascii_uppercase();
        let wx_string = m
            .get("wxString")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let raw_metar = m
            .get("rawOb")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let obs_utc = m
            .get("obsTime")
            .and_then(|v| v.as_i64())
            .and_then(|ts| DateTime::from_timestamp(ts, 0))
            .unwrap_or_else(Utc::now);

        out.push(WeatherStation {
            icao_id: icao_id.to_string(),
            name,
            lat_deg,
            lon_deg,
            elevation_m,
            temp_c,
            dewpoint_c,
            wind_dir_deg,
            wind_speed_kt,
            wind_gust_kt,
            pressure_hpa,
            pressure_is_slp,
            pres_tendency_hpa,
            visibility_km,
            visibility_capped,
            cloud_cover_pct,
            precip_mm_h,
            flight_cat,
            wx_string,
            raw_metar,
            obs_utc,
        });
    }
    out
}

fn split_csv_row(line: &str) -> Vec<&str> {
    let mut cols = Vec::with_capacity(48);
    let bytes = line.as_bytes();
    let mut i = 0;
    let n = bytes.len();
    while i <= n {
        if i == n {
            cols.push("");
            break;
        }
        if bytes[i] == b'"' {
            i += 1;
            let start = i;
            while i < n {
                if bytes[i] == b'"' {
                    if i + 1 < n && bytes[i + 1] == b'"' {
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            cols.push(&line[start..i]);
            if i < n && bytes[i] == b'"' {
                i += 1;
            }
            if i < n && bytes[i] == b',' {
                i += 1;
            } else {
                break;
            }
        } else {
            let start = i;
            while i < n && bytes[i] != b',' {
                i += 1;
            }
            cols.push(&line[start..i]);
            if i < n && bytes[i] == b',' {
                i += 1;
            } else {
                break;
            }
        }
    }
    cols
}

/// Decompress and parse Aviation Weather Center's single-file global bulk cache
/// (`https://aviationweather.gov/data/cache/metars.cache.csv.gz`, ~280 KB gzipped -> ~5,500+ stations!).
pub fn parse_avwx_metars_csv_gz(bytes: &[u8]) -> Vec<WeatherStation> {
    use std::io::Read;
    let text = if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let mut decoder = flate2::read::GzDecoder::new(bytes);
        let mut s = String::new();
        if decoder.read_to_string(&mut s).is_err() {
            return Vec::new();
        }
        s
    } else {
        match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => return Vec::new(),
        }
    };
    parse_avwx_metars_csv(&text)
}

/// Parse decoded AWC `metars.cache.csv` text into deduplicated `WeatherStation` rows (newest per ICAO).
pub fn parse_avwx_metars_csv(csv: &str) -> Vec<WeatherStation> {
    let mut lines = csv.lines();
    let mut header_cols: Vec<&str> = Vec::new();
    for line in lines.by_ref() {
        let trimmed = line.trim();
        if trimmed.starts_with("raw_text,") {
            header_cols = split_csv_row(trimmed);
            break;
        }
    }
    if header_cols.is_empty() {
        return Vec::new();
    }
    let col_idx = |name: &str| header_cols.iter().position(|&c| c == name);
    let idx_raw = col_idx("raw_text").unwrap_or(0);
    let idx_id = col_idx("station_id").unwrap_or(1);
    let idx_time = col_idx("observation_time").unwrap_or(2);
    let idx_lat = col_idx("latitude").unwrap_or(3);
    let idx_lon = col_idx("longitude").unwrap_or(4);
    let idx_temp = col_idx("temp_c").unwrap_or(5);
    let idx_dewp = col_idx("dewpoint_c").unwrap_or(6);
    let idx_wdir = col_idx("wind_dir_degrees").unwrap_or(7);
    let idx_wspd = col_idx("wind_speed_kt").unwrap_or(8);
    let idx_wgst = col_idx("wind_gust_kt").unwrap_or(9);
    let idx_vis = col_idx("visibility_statute_mi").unwrap_or(10);
    let idx_altim = col_idx("altim_in_hg").unwrap_or(11);
    let idx_slp = col_idx("sea_level_pressure_mb").unwrap_or(12);
    let idx_wx = col_idx("wx_string").unwrap_or(21);
    let idx_flt = col_idx("flight_category").unwrap_or(30);
    let idx_tend = col_idx("three_hr_pressure_tendency_mb").unwrap_or(31);
    let idx_pcp = col_idx("precip_in").unwrap_or(36);
    let idx_elev = col_idx("elevation_m").unwrap_or(43);
    let sky_indices: Vec<usize> = header_cols
        .iter()
        .enumerate()
        .filter_map(|(i, &c)| (c == "sky_cover").then_some(i))
        .collect();

    let mut seen = std::collections::HashSet::with_capacity(6000);
    let mut out = Vec::with_capacity(5500);
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols = split_csv_row(trimmed);
        let get = |idx: usize| cols.get(idx).copied().unwrap_or("").trim();
        let icao_id = get(idx_id);
        if icao_id.is_empty() || !seen.insert(icao_id.to_string()) {
            continue;
        }
        let (Ok(lat_deg), Ok(lon_deg)) = (get(idx_lat).parse::<f64>(), get(idx_lon).parse::<f64>()) else {
            continue;
        };
        if !lat_deg.is_finite() || !lon_deg.is_finite() || lat_deg.abs() > 90.0 || lon_deg.abs() > 180.0 {
            continue;
        }
        let parse_f = |idx: usize| -> Option<f32> {
            let s = get(idx);
            (!s.is_empty()).then(|| s.parse::<f32>().ok()).flatten().filter(|v| v.is_finite())
        };
        let slp = parse_f(idx_slp);
        let altim_hpa = parse_f(idx_altim).map(|inhg| inhg * 33.8639);
        let (pressure_hpa, pressure_is_slp) = match (slp, altim_hpa) {
            (Some(s), _) => (Some(s), true),
            (None, Some(a)) => (Some(a), false),
            _ => (None, false),
        };
        let vis_raw = get(idx_vis);
        let visibility_capped = vis_raw.ends_with('+');
        let visibility_km = vis_raw
            .trim_end_matches('+')
            .parse::<f32>()
            .ok()
            .map(|sm| sm * 1.60934);
        let cloud_cover_pct = sky_indices
            .iter()
            .filter_map(|&si| sky_cover_to_pct(get(si)))
            .reduce(f32::max);
        let precip_mm_h = parse_f(idx_pcp).map(|inches| inches.max(0.0) * 25.4);
        let obs_utc = DateTime::parse_from_rfc3339(get(idx_time))
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let flight_cat_raw = get(idx_flt);
        let flight_cat = if flight_cat_raw.is_empty() {
            "VFR".to_string()
        } else {
            flight_cat_raw.to_ascii_uppercase()
        };

        out.push(WeatherStation {
            icao_id: icao_id.to_string(),
            name: icao_id.to_string(),
            lat_deg,
            lon_deg,
            elevation_m: parse_f(idx_elev),
            temp_c: parse_f(idx_temp),
            dewpoint_c: parse_f(idx_dewp),
            wind_dir_deg: parse_f(idx_wdir),
            wind_speed_kt: parse_f(idx_wspd),
            wind_gust_kt: parse_f(idx_wgst),
            pressure_hpa,
            pressure_is_slp,
            pres_tendency_hpa: parse_f(idx_tend),
            visibility_km,
            visibility_capped,
            cloud_cover_pct,
            precip_mm_h,
            flight_cat,
            wx_string: get(idx_wx).to_string(),
            raw_metar: get(idx_raw).to_string(),
            obs_utc,
        });
    }
    out
}

/// Parse keyless Environment Canada MSC GeoMet SWOB-ML realtime surface weather GeoJSON
/// (`https://api.weather.gc.ca/collections/swob-realtime/items?f=json&limit=250`).
pub fn parse_canada_swob_geojson(json: &str) -> Vec<WeatherStation> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(feats) = root.get("features").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(feats.len());
    for feat in feats {
        let Some(coords) = feat
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(|c| c.as_array())
        else {
            continue;
        };
        if coords.len() < 2 {
            continue;
        }
        let (Some(lon_deg), Some(lat_deg)) = (coords[0].as_f64(), coords[1].as_f64()) else {
            continue;
        };
        let Some(props) = feat.get("properties") else {
            continue;
        };
        let code = props
            .get("tc_id-value")
            .or_else(|| props.get("wmo_synop_id-value"))
            .or_else(|| props.get("msc_id-value"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("");
        if code.is_empty() {
            continue;
        }
        let id = format!("CA:{code}");
        if !seen.insert(id.clone()) {
            continue;
        }
        let get_f = |k: &str| props.get(k).and_then(|v| v.as_f64()).map(|x| x as f32);
        let temp_c = get_f("air_temp");
        let rh = get_f("rel_hum");
        let dewpoint_c = get_f("dwpt_temp").or_else(|| Some(dewpoint_from_temp_rh(temp_c?, rh?)));
        let pressure_hpa = get_f("mslp");
        let wind_speed_kt = get_f("avg_wnd_spd_10m_pst10mts").map(|kmh| kmh / 1.852);
        let wind_gust_kt = get_f("max_wnd_spd_10m_pst10mts").map(|kmh| kmh / 1.852);
        let wind_dir_deg = get_f("avg_wnd_dir_10m_pst10mts");
        let precip_mm_h = get_f("pcpn_amt_pst1hr");
        let name = props
            .get("stn_nam-value")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(code)
            .to_string();
        let obs_utc = props
            .get("date_tm-value")
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(Utc::now);

        out.push(WeatherStation {
            icao_id: id,
            name,
            lat_deg,
            lon_deg,
            elevation_m: coords.get(2).and_then(|v| v.as_f64()).map(|x| x as f32),
            temp_c,
            dewpoint_c,
            wind_dir_deg,
            wind_speed_kt,
            wind_gust_kt,
            pressure_hpa,
            pressure_is_slp: pressure_hpa.is_some(),
            pres_tendency_hpa: None,
            visibility_km: get_f("vis").map(|m| m / 1000.0),
            visibility_capped: false,
            cloud_cover_pct: None,
            precip_mm_h,
            flight_cat: "SWOB".to_string(),
            wx_string: String::new(),
            raw_metar: format!("ECCC SWOB {code}"),
            obs_utc,
        });
    }
    out
}

/// Select the highest-resolution 1–3 km regional NWP model available on Open-Meteo for `(lat, lon)`.
pub fn regional_hd_model_for(lat: f64, lon: f64) -> Option<(&'static str, &'static str)> {
    if (49.5..=61.0).contains(&lat) && (-11.0..=2.5).contains(&lon) {
        Some(("ukmo_seamless", "UK Met Office UKV 2km"))
    } else if (45.5..=55.5).contains(&lat) && (5.5..=17.0).contains(&lon) {
        Some(("icon_d2", "DWD ICON-D2 2.2km"))
    } else if (42.0..=51.5).contains(&lat) && (-5.5..=8.5).contains(&lon) {
        Some(("meteofrance_seamless", "Météo-France AROME 1.3km"))
    } else if (55.0..=72.0).contains(&lat) && (4.0..=32.0).contains(&lon) {
        Some(("metno_seamless", "MET Norway Nordic 2.5km"))
    } else if (24.0..=50.0).contains(&lat) && (-125.0..=-66.0).contains(&lon) {
        Some(("gfs_hrrr", "NOAA HRRR 3km"))
    } else if (42.0..=70.0).contains(&lat) && (-141.0..=-52.0).contains(&lon) {
        Some(("gem_seamless", "ECCC GEM HRDPS 2.5km"))
    } else if (24.0..=46.0).contains(&lat) && (122.0..=148.0).contains(&lon) {
        Some(("jma_seamless", "JMA MSM 5km"))
    } else if (-44.0..=-10.0).contains(&lat) && (112.0..=155.0).contains(&lon) {
        Some(("bom_access_global", "BoM ACCESS"))
    } else {
        None
    }
}

/// Parse Open-Meteo multi-model ensemble response (`ecmwf_ifs` 9km HRES + `gfs_seamless` +
/// `icon_seamless` + optional regional 1–3 km HD model) into per-model `ProviderSample`s,
/// 5-day forecast, and extended convective/upper-air/15-min nowcast telemetry.
pub fn parse_open_meteo_ensemble(json: &str) -> (Vec<ProviderSample>, Vec<DailyForecastDay>) {
    let (s, d, _) = parse_open_meteo_ensemble_full(json, 0.0, 0.0);
    (s, d)
}

pub fn parse_open_meteo_ensemble_full(
    json: &str,
    lat_deg: f64,
    lon_deg: f64,
) -> (Vec<ProviderSample>, Vec<DailyForecastDay>, PointExtraTelemetry) {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return (Vec::new(), Vec::new(), PointExtraTelemetry::default());
    };
    let mut samples = Vec::new();
    let mut extra = PointExtraTelemetry {
        elevation_m: root.get("elevation").and_then(|v| v.as_f64()).map(|x| x as f32),
        ..PointExtraTelemetry::default()
    };

    let mut model_specs: Vec<(&str, &str, &str, f32)> = vec![
        ("ecmwf_ifs", "ECMWF HRES 9km", "ecmwf", 1.35_f32),
        ("ecmwf_ifs025", "Open-Meteo ECMWF", "ecmwf", 1.25_f32),
        ("gfs_seamless", "NOAA GFS Seamless", "gfs", 1.05_f32),
        ("icon_seamless", "DWD ICON Seamless", "icon", 1.15_f32),
    ];
    if let Some((reg_id, reg_label)) = regional_hd_model_for(lat_deg, lon_deg) {
        let grp = if reg_id.starts_with("icon") {
            "icon"
        } else if reg_id.starts_with("gfs") {
            "gfs"
        } else {
            reg_id
        };
        model_specs.insert(0, (reg_id, reg_label, grp, 1.50_f32));
    }

    if let Some(cur) = root.get("current") {
        let mut found_multi = false;
        let mut seen_suffix = std::collections::HashSet::new();
        for (suffix, label, group, weight) in model_specs {
            if !seen_suffix.insert(suffix) {
                continue;
            }
            let get_f = |base: &str| -> Option<f32> {
                cur.get(&format!("{base}_{suffix}"))
                    .and_then(|v| v.as_f64())
                    .map(|x| x as f32)
            };
            let temp = get_f("temperature_2m");
            if temp.is_none() {
                continue;
            }
            found_multi = true;
            if extra.regional_model.is_none()
                && !matches!(suffix, "ecmwf_ifs" | "ecmwf_ifs025" | "gfs_seamless" | "icon_seamless")
            {
                extra.regional_model = Some(label.to_string());
            }
            if extra.cape_jkg.is_none() {
                extra.cape_jkg = get_f("cape");
            }
            if extra.wet_bulb_c.is_none() {
                extra.wet_bulb_c = get_f("wet_bulb_temperature_2m");
            }
            if extra.shortwave_wm2.is_none() {
                extra.shortwave_wm2 = get_f("shortwave_radiation");
            }
            if extra.snow_depth_m.is_none() {
                extra.snow_depth_m = get_f("snow_depth");
            }
            let code = cur
                .get(&format!("weather_code_{suffix}"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            samples.push(ProviderSample {
                provider: label.to_string(),
                is_local_obs: false,
                weight,
                source_group: group.to_string(),
                distance_km: None,
                age_mins: None,
                elevation_m: extra.elevation_m,
                temp_c: temp,
                feels_like_c: get_f("apparent_temperature"),
                dewpoint_c: get_f("dew_point_2m"),
                humidity_pct: get_f("relative_humidity_2m"),
                pressure_hpa: get_f("pressure_msl"),
                wind_speed_mps: get_f("wind_speed_10m").map(|kmh| kmh / 3.6),
                wind_gust_mps: get_f("wind_gusts_10m").map(|kmh| kmh / 3.6),
                wind_dir_deg: get_f("wind_direction_10m"),
                cloud_cover_pct: get_f("cloud_cover"),
                precip_mm_h: get_f("precipitation"),
                precip_is_forecast: false,
                visibility_km: get_f("visibility").map(|m| m / 1000.0),
                visibility_capped: false,
                condition: wmo_code_description(code).to_string(),
            });
        }
        // Fallback single-model format
        if !found_multi {
            if let Some(temp) = cur.get("temperature_2m").and_then(|v| v.as_f64()).map(|x| x as f32) {
                let code = cur.get("weather_code").and_then(|v| v.as_u64()).unwrap_or(0);
                extra.cape_jkg = cur.get("cape").and_then(|v| v.as_f64()).map(|x| x as f32);
                extra.wet_bulb_c = cur.get("wet_bulb_temperature_2m").and_then(|v| v.as_f64()).map(|x| x as f32);
                extra.shortwave_wm2 = cur.get("shortwave_radiation").and_then(|v| v.as_f64()).map(|x| x as f32);
                extra.snow_depth_m = cur.get("snow_depth").and_then(|v| v.as_f64()).map(|x| x as f32);
                samples.push(ProviderSample {
                    provider: "Open-Meteo Best".to_string(),
                    is_local_obs: false,
                    weight: 1.20,
                    source_group: "open_meteo".to_string(),
                    distance_km: None,
                    age_mins: None,
                    elevation_m: extra.elevation_m,
                    temp_c: Some(temp),
                    feels_like_c: cur.get("apparent_temperature").and_then(|v| v.as_f64()).map(|x| x as f32),
                    dewpoint_c: cur.get("dew_point_2m").and_then(|v| v.as_f64()).map(|x| x as f32),
                    humidity_pct: cur.get("relative_humidity_2m").and_then(|v| v.as_f64()).map(|x| x as f32),
                    pressure_hpa: cur.get("pressure_msl").and_then(|v| v.as_f64()).map(|x| x as f32),
                    wind_speed_mps: cur.get("wind_speed_10m").and_then(|v| v.as_f64()).map(|x| (x / 3.6) as f32),
                    wind_gust_mps: cur.get("wind_gusts_10m").and_then(|v| v.as_f64()).map(|x| (x / 3.6) as f32),
                    wind_dir_deg: cur.get("wind_direction_10m").and_then(|v| v.as_f64()).map(|x| x as f32),
                    cloud_cover_pct: cur.get("cloud_cover").and_then(|v| v.as_f64()).map(|x| x as f32),
                    precip_mm_h: cur.get("precipitation").and_then(|v| v.as_f64()).map(|x| x as f32),
                    precip_is_forecast: false,
                    visibility_km: cur.get("visibility").and_then(|v| v.as_f64()).map(|m| (m / 1000.0) as f32),
                    visibility_capped: false,
                    condition: wmo_code_description(code).to_string(),
                });
            }
        }
    }

    // Parse 15-minutely precipitation nowcast (next 15m and next 60m)
    if let Some(m15) = root.get("minutely_15").and_then(|v| v.as_object()) {
        let p_arr = m15
            .iter()
            .find(|(k, _)| k.starts_with("precipitation"))
            .and_then(|(_, v)| v.as_array());
        if let Some(arr) = p_arr {
            if let Some(v0) = arr.first().and_then(|v| v.as_f64()) {
                extra.precip_next_15m_mm = Some(v0.max(0.0) as f32);
            }
            let sum_60: f64 = arr.iter().take(4).filter_map(|v| v.as_f64()).sum();
            if !arr.is_empty() {
                extra.precip_next_60m_mm = Some(sum_60.max(0.0) as f32);
            }
        }
    }

    // Parse upper-air 250 hPa jet stream & freezing level from current UTC hour
    if let Some(hr) = root.get("hourly").and_then(|v| v.as_object()) {
        let first_val = |prefix: &str| -> Option<f32> {
            hr.iter()
                .find(|(k, _)| *k == prefix || k.starts_with(&format!("{prefix}_")))
                .and_then(|(_, v)| v.as_array())
                .and_then(|arr| arr.iter().find_map(|x| x.as_f64()))
                .map(|x| x as f32)
        };
        extra.freezing_level_m = first_val("freezing_level_height");
        extra.jet_250_mps = first_val("wind_speed_250hPa").map(|kmh| kmh / 3.6);
        extra.jet_250_dir_deg = first_val("wind_direction_250hPa");
    }

    let mut daily = Vec::new();
    if let Some(d) = root.get("daily") {
        let times = d.get("time").and_then(|v| v.as_array());
        let get_arr = |k: &str| {
            d.get(&format!("{k}_ecmwf_ifs"))
                .or_else(|| d.get(&format!("{k}_ecmwf_ifs025")))
                .or_else(|| d.get(&format!("{k}_gfs_seamless")))
                .or_else(|| d.get(k))
                .and_then(|v| v.as_array())
        };
        let tmin = get_arr("temperature_2m_min");
        let tmax = get_arr("temperature_2m_max");
        let precip = get_arr("precipitation_sum");
        let pprob = get_arr("precipitation_probability_max");
        let wmax = get_arr("wind_speed_10m_max");
        let wcode = get_arr("weather_code");

        if let Some(ts) = times {
            for i in 0..ts.len().min(5) {
                let date = ts[i].as_str().unwrap_or("").to_string();
                let lo = tmin.and_then(|a| a.get(i)).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let hi = tmax.and_then(|a| a.get(i)).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let pr = precip.and_then(|a| a.get(i)).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let pp = pprob.and_then(|a| a.get(i)).and_then(|v| v.as_u64()).map(|n| n.min(100) as u8);
                let ws = wmax.and_then(|a| a.get(i)).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let wc = wcode.and_then(|a| a.get(i)).and_then(|v| v.as_u64()).unwrap_or(0);
                daily.push(DailyForecastDay {
                    date,
                    temp_min_c: lo,
                    temp_max_c: hi,
                    precip_mm: pr,
                    precip_prob_pct: pp,
                    wind_max_kmh: ws,
                    condition: wmo_code_description(wc).to_string(),
                });
            }
        }
    }

    (samples, daily, extra)
}

/// Parse MET Norway Locationforecast 2.0 compact GeoJSON.
/// Marked under `source_group = "ecmwf"` globally so it does not artificially inflate
/// independent-model confidence alongside ECMWF IFS.
pub fn parse_met_norway(json: &str) -> Option<ProviderSample> {
    let root: Value = serde_json::from_str(json).ok()?;
    let ts_arr = root.get("properties")?.get("timeseries")?.as_array()?;
    let now_ts = Utc::now().timestamp();
    let ts = ts_arr
        .iter()
        .min_by_key(|entry| {
            entry
                .get("time")
                .and_then(|v| v.as_str())
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| (dt.timestamp() - now_ts).abs())
                .unwrap_or(i64::MAX)
        })
        .or_else(|| ts_arr.first())?;
    let data = ts.get("data")?;
    let inst = data.get("instant")?.get("details")?;
    let next1 = data.get("next_1_hours");
    let symbol = next1
        .and_then(|n| n.get("summary"))
        .and_then(|s| s.get("symbol_code"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .replace('_', " ");
    let precip = next1
        .and_then(|n| n.get("details"))
        .and_then(|d| d.get("precipitation_amount"))
        .and_then(|v| v.as_f64())
        .map(|x| x as f32);
    let temp = inst.get("air_temperature").and_then(|v| v.as_f64()).map(|x| x as f32);
    let rh = inst.get("relative_humidity").and_then(|v| v.as_f64()).map(|x| x as f32);
    let dew = temp.zip(rh).map(|(t, h)| dewpoint_from_temp_rh(t, h));

    Some(ProviderSample {
        provider: "MET Norway".to_string(),
        is_local_obs: false,
        weight: 1.15,
        source_group: "ecmwf".to_string(),
        distance_km: None,
        age_mins: None,
        elevation_m: root
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(|c| c.as_array())
            .and_then(|a| a.get(2))
            .and_then(|v| v.as_f64())
            .map(|x| x as f32),
        temp_c: temp,
        feels_like_c: None,
        dewpoint_c: dew,
        humidity_pct: rh,
        pressure_hpa: inst.get("air_pressure_at_sea_level").and_then(|v| v.as_f64()).map(|x| x as f32),
        wind_speed_mps: inst.get("wind_speed").and_then(|v| v.as_f64()).map(|x| x as f32),
        wind_gust_mps: inst.get("wind_speed_of_gust").and_then(|v| v.as_f64()).map(|x| x as f32),
        wind_dir_deg: inst.get("wind_from_direction").and_then(|v| v.as_f64()).map(|x| x as f32),
        cloud_cover_pct: inst.get("cloud_area_fraction").and_then(|v| v.as_f64()).map(|x| x as f32),
        precip_mm_h: precip,
        precip_is_forecast: true,
        visibility_km: None,
        visibility_capped: false,
        condition: symbol,
    })
}

/// Parse Bright Sky (German Weather Service / DWD) local station observation JSON,
/// capturing station distance, elevation, and observation age for OI weighting.
pub fn parse_brightsky_dwd(json: &str) -> Option<ProviderSample> {
    let root: Value = serde_json::from_str(json).ok()?;
    let w = root.get("weather")?;
    let temp = w.get("temperature").and_then(|v| v.as_f64()).map(|x| x as f32)?;
    let src = root.get("sources").and_then(|v| v.as_array()).and_then(|a| a.first());
    let distance_km = src
        .and_then(|s| s.get("distance"))
        .and_then(|v| v.as_f64())
        .map(|m| (m / 1000.0) as f32);
    let elevation_m = src
        .and_then(|s| s.get("height"))
        .and_then(|v| v.as_f64())
        .map(|h| h as f32);
    let age_mins = w
        .get("timestamp")
        .and_then(|v| v.as_str())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| ((Utc::now() - dt.with_timezone(&Utc)).num_seconds().max(0) as f32) / 60.0);

    Some(ProviderSample {
        provider: "DWD Bright Sky (Local)".to_string(),
        is_local_obs: true,
        weight: 1.55,
        source_group: "obs_dwd".to_string(),
        distance_km,
        age_mins,
        elevation_m,
        temp_c: Some(temp),
        feels_like_c: None,
        dewpoint_c: w.get("dew_point").and_then(|v| v.as_f64()).map(|x| x as f32),
        humidity_pct: w.get("relative_humidity").and_then(|v| v.as_f64()).map(|x| x as f32),
        pressure_hpa: w.get("pressure_msl").and_then(|v| v.as_f64()).map(|x| x as f32),
        wind_speed_mps: w.get("wind_speed_10").and_then(|v| v.as_f64()).map(|x| (x / 3.6) as f32),
        wind_gust_mps: w.get("wind_gust_speed_10").and_then(|v| v.as_f64()).map(|x| (x / 3.6) as f32),
        wind_dir_deg: w.get("wind_direction_10").and_then(|v| v.as_f64()).map(|x| x as f32),
        cloud_cover_pct: w.get("cloud_cover").and_then(|v| v.as_f64()).map(|x| x as f32),
        precip_mm_h: w.get("precipitation_60").and_then(|v| v.as_f64()).map(|x| x as f32),
        precip_is_forecast: false,
        visibility_km: w.get("visibility").and_then(|v| v.as_f64()).map(|m| (m / 1000.0) as f32),
        visibility_capped: false,
        condition: w.get("condition").and_then(|v| v.as_str()).unwrap_or("").to_string(),
    })
}

/// Parse Open-Meteo Air Quality JSON (CAMS global + regional pollutants & AOD).
pub fn parse_open_meteo_aq(json: &str) -> AirQualitySnapshot {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return AirQualitySnapshot::default();
    };
    let Some(cur) = root.get("current") else {
        return AirQualitySnapshot::default();
    };
    let f = |k: &str| cur.get(k).and_then(|v| v.as_f64()).map(|x| x as f32);
    AirQualitySnapshot {
        us_aqi: cur.get("us_aqi").and_then(|v| v.as_u64()).map(|n| n as u16),
        eu_aqi: cur.get("european_aqi").and_then(|v| v.as_u64()).map(|n| n as u16),
        pm2_5: f("pm2_5"),
        pm10: f("pm10"),
        uv_index: f("uv_index"),
        no2: f("nitrogen_dioxide"),
        o3: f("ozone"),
        so2: f("sulphur_dioxide"),
        co: f("carbon_monoxide"),
        dust: f("dust"),
        aod: f("aerosol_optical_depth"),
    }
}

/// Parse Open-Meteo Marine Weather JSON.
pub fn parse_open_meteo_marine(json: &str) -> MarineWeatherSnapshot {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return MarineWeatherSnapshot::default();
    };
    let Some(cur) = root.get("current") else {
        return MarineWeatherSnapshot::default();
    };
    MarineWeatherSnapshot {
        wave_height_m: cur.get("wave_height").and_then(|v| v.as_f64()).map(|x| x as f32),
        wave_period_s: cur.get("wave_period").and_then(|v| v.as_f64()).map(|x| x as f32),
        sea_surface_temp_c: cur.get("sea_surface_temperature").and_then(|v| v.as_f64()).map(|x| x as f32),
    }
}

pub fn avwx_metar_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/weather/metar", r.trim_end_matches('/'))
    } else {
        format!(
            "https://aviationweather.gov/api/data/metar?ids={GLOBAL_METAR_STATIONS}&format=json"
        )
    }
}

/// Single-request bulk global METAR cache (~280 KB gzipped -> ~5,500+ global surface stations).
pub fn avwx_metar_cache_url(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/weather/metar-cache", r.trim_end_matches('/'))
    } else {
        "https://aviationweather.gov/data/cache/metars.cache.csv.gz".to_string()
    }
}

/// Zoom-in bounding-box live METAR query via Aviation Weather Center (free, no API key!).
pub fn avwx_metar_bbox_url(
    min_lat: f64,
    min_lon: f64,
    max_lat: f64,
    max_lon: f64,
) -> String {
    format!(
        "https://aviationweather.gov/api/data/metar?bbox={:.2},{:.2},{:.2},{:.2}&format=json",
        min_lat.clamp(-85.0, 85.0),
        min_lon.clamp(-180.0, 180.0),
        max_lat.clamp(-85.0, 85.0),
        max_lon.clamp(-180.0, 180.0),
    )
}

pub fn avwx_metar_bbox_url_with_relay(
    min_lat: f64,
    min_lon: f64,
    max_lat: f64,
    max_lon: f64,
    relay: Option<&str>,
) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/weather/metar-bbox?min_lat={:.2}&min_lon={:.2}&max_lat={:.2}&max_lon={:.2}",
            r.trim_end_matches('/'),
            min_lat.clamp(-85.0, 85.0),
            min_lon.clamp(-180.0, 180.0),
            max_lat.clamp(-85.0, 85.0),
            max_lon.clamp(-180.0, 180.0),
        )
    } else {
        avwx_metar_bbox_url(min_lat, min_lon, max_lat, max_lon)
    }
}

pub fn open_meteo_ensemble_url_with_relay(lat: f64, lon: f64, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/weather/point?kind=ensemble&lat={lat:.4}&lon={lon:.4}",
            r.trim_end_matches('/')
        )
    } else {
        open_meteo_ensemble_url(lat, lon)
    }
}

pub fn open_meteo_aq_url_with_relay(lat: f64, lon: f64, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/weather/point?kind=aq&lat={lat:.4}&lon={lon:.4}",
            r.trim_end_matches('/')
        )
    } else {
        open_meteo_aq_url(lat, lon)
    }
}

pub fn open_meteo_marine_url_with_relay(lat: f64, lon: f64, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/weather/point?kind=marine&lat={lat:.4}&lon={lon:.4}",
            r.trim_end_matches('/')
        )
    } else {
        open_meteo_marine_url(lat, lon)
    }
}

pub fn met_norway_url_with_relay(lat: f64, lon: f64, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/weather/point?kind=metno&lat={lat:.4}&lon={lon:.4}",
            r.trim_end_matches('/')
        )
    } else {
        met_norway_url(lat, lon)
    }
}

pub fn brightsky_url_with_relay(lat: f64, lon: f64, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/weather/point?kind=brightsky&lat={lat:.4}&lon={lon:.4}",
            r.trim_end_matches('/')
        )
    } else {
        brightsky_url(lat, lon)
    }
}

pub fn open_meteo_ensemble_url(lat: f64, lon: f64) -> String {
    let mut models = String::from("ecmwf_ifs,gfs_seamless,icon_seamless");
    if let Some((reg_id, _)) = regional_hd_model_for(lat, lon) {
        models.push(',');
        models.push_str(reg_id);
    }
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,dew_point_2m,relative_humidity_2m,apparent_temperature,wet_bulb_temperature_2m,precipitation,weather_code,cloud_cover,pressure_msl,wind_speed_10m,wind_direction_10m,wind_gusts_10m,visibility,cape,shortwave_radiation,snow_depth&minutely_15=precipitation&hourly=freezing_level_height,wind_speed_250hPa,wind_direction_250hPa&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum,precipitation_probability_max,wind_speed_10m_max&models={models}&forecast_days=5&forecast_minutely_15=8&forecast_hours=3&timezone=UTC"
    )
}

pub fn open_meteo_aq_url(lat: f64, lon: f64) -> String {
    format!(
        "https://air-quality-api.open-meteo.com/v1/air-quality?latitude={lat:.4}&longitude={lon:.4}&current=european_aqi,us_aqi,pm10,pm2_5,uv_index,nitrogen_dioxide,ozone,sulphur_dioxide,carbon_monoxide,dust,aerosol_optical_depth"
    )
}

pub fn open_meteo_marine_url(lat: f64, lon: f64) -> String {
    format!(
        "https://marine-api.open-meteo.com/v1/marine?latitude={lat:.4}&longitude={lon:.4}&current=wave_height,wave_period,sea_surface_temperature"
    )
}

pub fn met_norway_url(lat: f64, lon: f64) -> String {
    format!(
        "https://api.met.no/weatherapi/locationforecast/2.0/compact?lat={lat:.4}&lon={lon:.4}"
    )
}

pub fn brightsky_url(lat: f64, lon: f64) -> String {
    format!(
        "https://api.brightsky.dev/current_weather?lat={lat:.4}&lon={lon:.4}"
    )
}

pub fn in_central_europe(lat: f64, lon: f64) -> bool {
    (44.0..=57.0).contains(&lat) && (2.0..=18.0).contains(&lon)
}

pub fn in_conus(lat: f64, lon: f64) -> bool {
    (24.0..=50.0).contains(&lat) && (-126.0..=-66.0).contains(&lon)
}

/// Iowa Environmental Mesonet high-resolution NEXRAD n0q radar TMS tile (free, unrestricted zoom!).
pub fn iem_nexrad_tile_url(z: u32, x: u32, y: u32, relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/weather/iem-radar?z={z}&x={x}&y={y}",
            r.trim_end_matches('/')
        )
    } else {
        format!(
            "https://mesonet.agron.iastate.edu/cache/tile.py/1.0.0/nexrad-n0q-900913/{z}/{x}/{y}.png"
        )
    }
}

/// Relay URL for the decoded NOAA GFS 0.25° -> 1.0° global atmospheric grid binary wire bundle.
pub fn relay_gfs_grid_url(relay: &str) -> String {
    format!("{}/api/weather/gfs-grid", relay.trim_end_matches('/'))
}

// ============================================================================
// GLOBAL ATMOSPHERIC FIELD GRID (NOAA GFS 0.25°->1.0° / 24x12 Fallback) & GPU TEXTURES
// ============================================================================

pub const GLOBAL_GRID_LON: usize = 24;
pub const GLOBAL_GRID_LAT: usize = 12;
pub const GFS_GRID_LON: usize = 360;
pub const GFS_GRID_LAT: usize = 180;
pub const ATMOS_TEX_W: usize = 360;
pub const ATMOS_TEX_H: usize = 180;
pub const GLOBAL_RADAR_W: usize = 1024;
pub const GLOBAL_RADAR_H: usize = 512;
pub const GLOBAL_SAT_W: usize = 1024;
pub const GLOBAL_SAT_H: usize = 512;
pub const LOCAL_RADAR_W: usize = 1536;
pub const LOCAL_RADAR_H: usize = 1536;

#[derive(Debug, Clone, Copy, Default)]
pub struct GridCell {
    pub temp_c: f32,
    pub cloud_cover: f32,   // 0..100 %
    pub cloud_low: f32,     // 0..100 %
    pub cloud_high: f32,    // 0..100 %
    pub precip_mm: f32,     // mm/h
    pub wind_u_mps: f32,    // eastward m/s (10m surface)
    pub wind_v_mps: f32,    // northward m/s (10m surface)
    pub wind_speed_mps: f32,
    pub visibility_m: f32,  // meters
    pub humidity_pct: f32,  // 0..100 %
    pub fog_density: f32,   // 0..1
    pub us_aqi: f32,        // 0..300+
    pub pressure_msl_hpa: f32, // hPa (from GFS PRMSL)
    pub cape_jkg: f32,      // J/kg convective instability
    pub jet_u_250_mps: f32, // 250 hPa jet stream eastward m/s
    pub jet_v_250_mps: f32, // 250 hPa jet stream northward m/s
}

#[derive(Debug, Clone)]
pub struct RegionalWeatherPoint {
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    /// 0 = Continental/Climatic Zone, 1 = City, 2 = Local Area / District / Suburb
    pub tier: u8,
    pub temp_c: Option<f32>,
    pub wind_speed_mps: Option<f32>,
    pub wind_dir_deg: Option<f32>,
    pub us_aqi: Option<u16>,
    pub precip_mm: Option<f32>,
    pub visibility_km: Option<f32>,
    pub fog_density: f32,
    pub humidity_pct: Option<f32>,
    pub cloud_cover_pct: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct GlobalWeatherGrid {
    pub grid_lon: usize,
    pub grid_lat: usize,
    pub lat_min_deg: f64,
    pub lat_step_deg: f64,
    pub lon_min_deg: f64,
    pub lon_step_deg: f64,
    pub cells: Vec<GridCell>,
    /// 360x180 RGBA8: R=temp[-40..45C], G=fog[0..1], B=aqi[0..300], A=cloud_cover[0..100%]
    pub atmos_tex: Vec<u8>,
    /// 360x180 RGBA8: R=model_precip[0..10mm/h], G=cloud_high, B=wind_speed[0..28m/s], A=cloud_low
    pub aux_tex: Vec<u8>,
    pub zone_badges: Vec<RegionalWeatherPoint>,
    pub source_tag: String,
    pub version: u64,
    pub valid: bool,
}

impl GlobalWeatherGrid {
    pub fn empty() -> Self {
        Self {
            grid_lon: GLOBAL_GRID_LON,
            grid_lat: GLOBAL_GRID_LAT,
            lat_min_deg: -82.5,
            lat_step_deg: 15.0,
            lon_min_deg: -172.5,
            lon_step_deg: 15.0,
            cells: vec![GridCell::default(); GLOBAL_GRID_LON * GLOBAL_GRID_LAT],
            atmos_tex: vec![0u8; ATMOS_TEX_W * ATMOS_TEX_H * 4],
            aux_tex: vec![0u8; ATMOS_TEX_W * ATMOS_TEX_H * 4],
            zone_badges: Vec::new(),
            source_tag: String::new(),
            version: 0,
            valid: false,
        }
    }

    /// Construct a high-resolution global grid (e.g. `360×180` 1.0° from NOAA GFS 0.25° GRIB2)
    /// where `cells` is row-major south-to-north (`lat = -89.5 + iy * 1.0`) and
    /// west-to-east (`lon = -179.5 + ix * 1.0`).
    pub fn from_high_res_cells(
        grid_lon: usize,
        grid_lat: usize,
        cells: Vec<GridCell>,
        source_tag: String,
        prev_version: u64,
    ) -> Self {
        let lon_step = 360.0 / (grid_lon.max(1) as f64);
        let lat_step = 180.0 / (grid_lat.max(1) as f64);
        let mut g = Self {
            grid_lon,
            grid_lat,
            lat_min_deg: -90.0 + lat_step * 0.5,
            lat_step_deg: lat_step,
            lon_min_deg: -180.0 + lon_step * 0.5,
            lon_step_deg: lon_step,
            cells,
            atmos_tex: Vec::new(),
            aux_tex: Vec::new(),
            zone_badges: Vec::new(),
            source_tag,
            version: prev_version,
            valid: true,
        };
        g.rebuild_textures_and_zones();
        g
    }

    pub fn grid_coords() -> (Vec<f64>, Vec<f64>) {
        let mut lats = Vec::with_capacity(GLOBAL_GRID_LON * GLOBAL_GRID_LAT);
        let mut lons = Vec::with_capacity(GLOBAL_GRID_LON * GLOBAL_GRID_LAT);
        for iy in 0..GLOBAL_GRID_LAT {
            let lat = -82.5 + (iy as f64) * 15.0;
            for ix in 0..GLOBAL_GRID_LON {
                let lon = -172.5 + (ix as f64) * 15.0;
                lats.push(lat);
                lons.push(lon);
            }
        }
        (lats, lons)
    }

    /// Bilinear interpolation of any cell at `(lat_deg, lon_deg)`.
    pub fn sample(&self, lat_deg: f64, lon_deg: f64) -> GridCell {
        let w = self.grid_lon;
        let h = self.grid_lat;
        if !self.valid || w == 0 || h == 0 || self.cells.len() != w * h {
            return GridCell::default();
        }
        let fx = (((lon_deg - self.lon_min_deg).rem_euclid(360.0)) / self.lon_step_deg) as f32;
        let fy = (((lat_deg - self.lat_min_deg) / self.lat_step_deg)
            .clamp(0.0, (h - 1) as f64)) as f32;

        let x0 = (fx.floor() as usize) % w;
        let x1 = (x0 + 1) % w;
        let y0 = (fy.floor() as usize).min(h - 1);
        let y1 = (y0 + 1).min(h - 1);
        let tx = fx.fract();
        let ty = fy.fract();

        let c00 = self.cells[y0 * w + x0];
        let c10 = self.cells[y0 * w + x1];
        let c01 = self.cells[y1 * w + x0];
        let c11 = self.cells[y1 * w + x1];

        let bilerp = |a: f32, b: f32, c: f32, d: f32| -> f32 {
            let top = a + (b - a) * tx;
            let bot = c + (d - c) * tx;
            top + (bot - top) * ty
        };

        let u = bilerp(c00.wind_u_mps, c10.wind_u_mps, c01.wind_u_mps, c11.wind_u_mps);
        let v = bilerp(c00.wind_v_mps, c10.wind_v_mps, c01.wind_v_mps, c11.wind_v_mps);

        GridCell {
            temp_c: bilerp(c00.temp_c, c10.temp_c, c01.temp_c, c11.temp_c),
            cloud_cover: bilerp(c00.cloud_cover, c10.cloud_cover, c01.cloud_cover, c11.cloud_cover),
            cloud_low: bilerp(c00.cloud_low, c10.cloud_low, c01.cloud_low, c11.cloud_low),
            cloud_high: bilerp(c00.cloud_high, c10.cloud_high, c01.cloud_high, c11.cloud_high),
            precip_mm: bilerp(c00.precip_mm, c10.precip_mm, c01.precip_mm, c11.precip_mm),
            wind_u_mps: u,
            wind_v_mps: v,
            wind_speed_mps: (u * u + v * v).sqrt(),
            visibility_m: bilerp(c00.visibility_m, c10.visibility_m, c01.visibility_m, c11.visibility_m),
            humidity_pct: bilerp(c00.humidity_pct, c10.humidity_pct, c01.humidity_pct, c11.humidity_pct),
            fog_density: bilerp(c00.fog_density, c10.fog_density, c01.fog_density, c11.fog_density),
            us_aqi: bilerp(c00.us_aqi, c10.us_aqi, c01.us_aqi, c11.us_aqi),
            pressure_msl_hpa: bilerp(c00.pressure_msl_hpa, c10.pressure_msl_hpa, c01.pressure_msl_hpa, c11.pressure_msl_hpa),
            cape_jkg: bilerp(c00.cape_jkg, c10.cape_jkg, c01.cape_jkg, c11.cape_jkg),
            jet_u_250_mps: bilerp(c00.jet_u_250_mps, c10.jet_u_250_mps, c01.jet_u_250_mps, c11.jet_u_250_mps),
            jet_v_250_mps: bilerp(c00.jet_v_250_mps, c10.jet_v_250_mps, c01.jet_v_250_mps, c11.jet_v_250_mps),
        }
    }

    pub fn sample_wind_mps(&self, lat_deg: f64, lon_deg: f64) -> (f32, f32) {
        let c = self.sample(lat_deg, lon_deg);
        (c.wind_u_mps, c.wind_v_mps)
    }

    pub fn sample_jet_250_mps(&self, lat_deg: f64, lon_deg: f64) -> (f32, f32) {
        let c = self.sample(lat_deg, lon_deg);
        (c.jet_u_250_mps, c.jet_v_250_mps)
    }

    /// Overlay 24×12 global AQI cells smoothly onto a high-res GFS grid.
    pub fn apply_aqi_overlay(&mut self, aqi_24x12: &[f32]) {
        if aqi_24x12.len() != GLOBAL_GRID_LON * GLOBAL_GRID_LAT || !self.valid {
            return;
        }
        for iy in 0..self.grid_lat {
            let lat = self.lat_min_deg + (iy as f64) * self.lat_step_deg;
            let fy = (((lat + 82.5) / 15.0).clamp(0.0, (GLOBAL_GRID_LAT - 1) as f64)) as f32;
            let y0 = (fy.floor() as usize).min(GLOBAL_GRID_LAT - 1);
            let y1 = (y0 + 1).min(GLOBAL_GRID_LAT - 1);
            let ty = fy.fract();
            for ix in 0..self.grid_lon {
                let lon = self.lon_min_deg + (ix as f64) * self.lon_step_deg;
                let fx = (((lon + 172.5).rem_euclid(360.0)) / 15.0) as f32;
                let x0 = (fx.floor() as usize) % GLOBAL_GRID_LON;
                let x1 = (x0 + 1) % GLOBAL_GRID_LON;
                let tx = fx.fract();
                let a00 = aqi_24x12[y0 * GLOBAL_GRID_LON + x0];
                let a10 = aqi_24x12[y0 * GLOBAL_GRID_LON + x1];
                let a01 = aqi_24x12[y1 * GLOBAL_GRID_LON + x0];
                let a11 = aqi_24x12[y1 * GLOBAL_GRID_LON + x1];
                let top = a00 + (a10 - a00) * tx;
                let bot = a01 + (a11 - a01) * tx;
                self.cells[iy * self.grid_lon + ix].us_aqi = top + (bot - top) * ty;
            }
        }
        self.rebuild_textures_and_zones();
    }

    /// Sample wind vector `(u_east, v_north)` in m/s, seamlessly blending a zoomed-in regional
    /// 7x7 high-res wind grid when available and valid.
    pub fn sample_wind_blended(
        &self,
        regional: &RegionalWindGrid,
        lat_deg: f64,
        lon_deg: f64,
    ) -> (f32, f32) {
        let g = self.sample_wind_mps(lat_deg, lon_deg);
        if let Some((ru, rv, blend)) = regional.sample_with_blend(lat_deg, lon_deg) {
            (g.0 + (ru - g.0) * blend, g.1 + (rv - g.1) * blend)
        } else {
            g
        }
    }

    pub fn rebuild_textures_and_zones(&mut self) {
        self.atmos_tex.resize(ATMOS_TEX_W * ATMOS_TEX_H * 4, 0);
        self.aux_tex.resize(ATMOS_TEX_W * ATMOS_TEX_H * 4, 0);

        // Texture row 0 = North Pole (+90°), row H-1 = South Pole (-90°) to match shader uv.y = (90 - lat)/180
        for py in 0..ATMOS_TEX_H {
            let lat = 90.0 - ((py as f64 + 0.5) / ATMOS_TEX_H as f64) * 180.0;
            for px in 0..ATMOS_TEX_W {
                let lon = -180.0 + ((px as f64 + 0.5) / ATMOS_TEX_W as f64) * 360.0;
                let s = self.sample(lat, lon);
                let idx = (py * ATMOS_TEX_W + px) * 4;

                let temp_u8 = (((s.temp_c + 40.0) / 85.0).clamp(0.0, 1.0) * 255.0).round() as u8;
                let fog_u8 = (s.fog_density.clamp(0.0, 1.0) * 255.0).round() as u8;
                let aqi_u8 = ((s.us_aqi / 300.0).clamp(0.0, 1.0) * 255.0).round() as u8;
                let cloud_u8 = ((s.cloud_cover / 100.0).clamp(0.0, 1.0) * 255.0).round() as u8;

                self.atmos_tex[idx] = temp_u8;
                self.atmos_tex[idx + 1] = fog_u8;
                self.atmos_tex[idx + 2] = aqi_u8;
                self.atmos_tex[idx + 3] = cloud_u8;

                let precip_u8 = ((s.precip_mm / 10.0).clamp(0.0, 1.0) * 255.0).round() as u8;
                let chigh_u8 = ((s.cloud_high / 100.0).clamp(0.0, 1.0) * 255.0).round() as u8;
                let wind_u8 = ((s.wind_speed_mps / 28.0).clamp(0.0, 1.0) * 255.0).round() as u8;
                let clow_u8 = ((s.cloud_low / 100.0).clamp(0.0, 1.0) * 255.0).round() as u8;

                self.aux_tex[idx] = precip_u8;
                self.aux_tex[idx + 1] = chigh_u8;
                self.aux_tex[idx + 2] = wind_u8;
                self.aux_tex[idx + 3] = clow_u8;
            }
        }

        // Compute 24 continental/regional zone averages for zoomed-out planetary view
        const ZONES: &[(&str, f64, f64)] = &[
            ("UK & IRELAND", 54.0, -2.5),
            ("W. EUROPE", 47.0, 6.0),
            ("NORDICS", 62.5, 16.0),
            ("E. EUROPE", 51.0, 27.0),
            ("MEDITERRANEAN", 38.5, 17.0),
            ("MIDDLE EAST", 27.5, 46.0),
            ("W. RUSSIA", 57.0, 44.0),
            ("SIBERIA", 62.0, 96.0),
            ("CENTRAL ASIA", 43.0, 67.0),
            ("INDIA", 22.0, 79.0),
            ("CHINA", 35.0, 108.0),
            ("JAPAN & KOREA", 36.5, 136.0),
            ("SE ASIA", 12.0, 106.0),
            ("AUSTRALIA", -25.5, 135.0),
            ("NEW ZEALAND", -41.5, 173.0),
            ("N. AFRICA", 25.0, 12.0),
            ("W. AFRICA", 9.0, -2.0),
            ("E. AFRICA", 2.0, 38.0),
            ("S. AFRICA", -28.0, 24.0),
            ("CANADA", 56.0, -104.0),
            ("US WEST", 39.0, -118.0),
            ("US CENTRAL", 39.0, -96.0),
            ("US EAST", 38.5, -78.0),
            ("MEXICO & CARIB", 21.0, -94.0),
            ("AMAZON", -4.0, -61.0),
            ("S. AMERICA S.", -32.0, -64.0),
        ];

        self.zone_badges.clear();
        for &(name, lat, lon) in ZONES {
            // 5-point regional average around zone center (±5° box)
            let offsets = [(0.0, 0.0), (4.5, 0.0), (-4.5, 0.0), (0.0, 5.5), (0.0, -5.5)];
            let mut sum_t = 0.0f32;
            let mut sum_u = 0.0f32;
            let mut sum_v = 0.0f32;
            let mut sum_aqi = 0.0f32;
            let mut sum_pr = 0.0f32;
            let mut sum_vis = 0.0f32;
            let mut sum_fog = 0.0f32;
            let mut sum_hum = 0.0f32;
            let mut sum_cld = 0.0f32;
            for &(dl, dlo) in &offsets {
                let s = self.sample((lat + dl).clamp(-85.0, 85.0), lon + dlo);
                sum_t += s.temp_c;
                sum_u += s.wind_u_mps;
                sum_v += s.wind_v_mps;
                sum_aqi += s.us_aqi;
                sum_pr += s.precip_mm;
                sum_vis += s.visibility_m;
                sum_fog += s.fog_density;
                sum_hum += s.humidity_pct;
                sum_cld += s.cloud_cover;
            }
            let n = offsets.len() as f32;
            let u = sum_u / n;
            let v = sum_v / n;
            let spd = (u * u + v * v).sqrt();
            let dir = (270.0 - v.atan2(u).to_degrees()).rem_euclid(360.0);
            self.zone_badges.push(RegionalWeatherPoint {
                name: name.to_string(),
                lat_deg: lat,
                lon_deg: lon,
                tier: 0,
                temp_c: Some(sum_t / n),
                wind_speed_mps: Some(spd),
                wind_dir_deg: Some(dir),
                us_aqi: Some((sum_aqi / n).round() as u16),
                precip_mm: Some(sum_pr / n),
                visibility_km: Some((sum_vis / n) / 1000.0),
                fog_density: sum_fog / n,
                humidity_pct: Some(sum_hum / n),
                cloud_cover_pct: Some(sum_cld / n),
            });
        }
        self.version = self.version.wrapping_add(1);
    }
}

pub fn fog_density_from_obs(visibility_m: Option<f32>, humidity_pct: Option<f32>) -> f32 {
    let vis_fog = match visibility_m {
        Some(v) if v < 12_000.0 => ((12_000.0 - v) / 11_500.0).clamp(0.0, 1.0).powf(1.6),
        _ => 0.0,
    };
    let hum_boost = match humidity_pct {
        Some(h) if h >= 92.0 => ((h - 92.0) / 8.0).clamp(0.0, 1.0) * 0.45,
        _ => 0.0,
    };
    vis_fog.max(hum_boost).clamp(0.0, 1.0)
}

pub fn open_meteo_global_grid_url_with_relay(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/weather/global-wx", r.trim_end_matches('/'))
    } else {
        open_meteo_global_grid_url()
    }
}

pub fn open_meteo_global_aq_grid_url_with_relay(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/weather/global-aq", r.trim_end_matches('/'))
    } else {
        open_meteo_global_aq_grid_url()
    }
}

pub fn open_meteo_global_grid_url() -> String {
    let (lats, lons) = GlobalWeatherGrid::grid_coords();
    let lat_s: Vec<String> = lats.iter().map(|v| format!("{v:.1}")).collect();
    let lon_s: Vec<String> = lons.iter().map(|v| format!("{v:.1}")).collect();
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=temperature_2m,cloud_cover,cloud_cover_low,cloud_cover_high,precipitation,wind_speed_10m,wind_direction_10m,visibility,relative_humidity_2m&wind_speed_unit=ms&forecast_days=1",
        lat_s.join(","),
        lon_s.join(",")
    )
}

pub fn open_meteo_global_aq_grid_url() -> String {
    let (lats, lons) = GlobalWeatherGrid::grid_coords();
    let lat_s: Vec<String> = lats.iter().map(|v| format!("{v:.1}")).collect();
    let lon_s: Vec<String> = lons.iter().map(|v| format!("{v:.1}")).collect();
    format!(
        "https://air-quality-api.open-meteo.com/v1/air-quality?latitude={}&longitude={}&current=us_aqi&forecast_days=1",
        lat_s.join(","),
        lon_s.join(",")
    )
}

pub fn parse_open_meteo_global_grid(
    wx_json: &str,
    aq_json: Option<&str>,
    prev_version: u64,
) -> Option<GlobalWeatherGrid> {
    let wx_arr: Vec<Value> = serde_json::from_str(wx_json).ok()?;
    let expected = GLOBAL_GRID_LON * GLOBAL_GRID_LAT;
    if wx_arr.len() != expected {
        return None;
    }
    let aq_arr: Option<Vec<Value>> = aq_json.and_then(|s| serde_json::from_str(s).ok());

    let mut cells = Vec::with_capacity(expected);
    for (i, item) in wx_arr.iter().enumerate() {
        let cur = item.get("current");
        let f = |k: &str, def: f32| -> f32 {
            cur.and_then(|c| c.get(k))
                .and_then(|v| v.as_f64())
                .map(|x| x as f32)
                .unwrap_or(def)
        };
        let temp_c = f("temperature_2m", 14.0);
        let cloud_cover = f("cloud_cover", 0.0);
        let cloud_low = f("cloud_cover_low", cloud_cover * 0.5);
        let cloud_high = f("cloud_cover_high", cloud_cover * 0.5);
        let precip_mm = f("precipitation", 0.0).max(0.0);
        let wspd = f("wind_speed_10m", 0.0).max(0.0);
        let wdir_from = f("wind_direction_10m", 0.0);
        // Meteorological wind_direction is direction wind blows FROM (deg CW from North).
        // Convert to flow vector (u = east m/s, v = north m/s) blowing TOWARD:
        let to_rad = (wdir_from + 180.0).to_radians();
        let wind_u_mps = wspd * to_rad.sin();
        let wind_v_mps = wspd * to_rad.cos();
        let vis_opt = cur.and_then(|c| c.get("visibility")).and_then(|v| v.as_f64()).map(|x| x as f32);
        let hum_opt = cur.and_then(|c| c.get("relative_humidity_2m")).and_then(|v| v.as_f64()).map(|x| x as f32);
        let fog_density = fog_density_from_obs(vis_opt, hum_opt);
        let us_aqi = aq_arr
            .as_ref()
            .and_then(|a| a.get(i))
            .and_then(|x| x.get("current"))
            .and_then(|c| c.get("us_aqi"))
            .and_then(|v| v.as_f64())
            .map(|x| x as f32)
            .unwrap_or(20.0);

        cells.push(GridCell {
            temp_c,
            cloud_cover,
            cloud_low,
            cloud_high,
            precip_mm,
            wind_u_mps,
            wind_v_mps,
            wind_speed_mps: wspd,
            visibility_m: vis_opt.unwrap_or(24_000.0),
            humidity_pct: hum_opt.unwrap_or(60.0),
            fog_density,
            us_aqi,
            pressure_msl_hpa: 1013.25,
            cape_jkg: 0.0,
            jet_u_250_mps: 0.0,
            jet_v_250_mps: 0.0,
        });
    }

    let mut grid = GlobalWeatherGrid {
        grid_lon: GLOBAL_GRID_LON,
        grid_lat: GLOBAL_GRID_LAT,
        lat_min_deg: -82.5,
        lat_step_deg: 15.0,
        lon_min_deg: -172.5,
        lon_step_deg: 15.0,
        cells,
        atmos_tex: Vec::new(),
        aux_tex: Vec::new(),
        zone_badges: Vec::new(),
        source_tag: "OPEN-METEO-24x12".to_string(),
        version: prev_version,
        valid: true,
    };
    grid.rebuild_textures_and_zones();
    Some(grid)
}

/// Parse 24×12 Open-Meteo global AQI array into 288 `us_aqi` floats for overlaying onto high-res GFS.
pub fn parse_open_meteo_aqi_24x12(aq_json: &str) -> Option<Vec<f32>> {
    let arr: Vec<Value> = serde_json::from_str(aq_json).ok()?;
    if arr.len() != GLOBAL_GRID_LON * GLOBAL_GRID_LAT {
        return None;
    }
    Some(
        arr.iter()
            .map(|x| {
                x.get("current")
                    .and_then(|c| c.get("us_aqi"))
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32)
                    .unwrap_or(20.0)
            })
            .collect(),
    )
}

const GFS_WIRE_MAGIC: &[u8; 4] = b"TGF1";

/// Compact quantized gzip binary wire codec for `GlobalWeatherGrid` (360×180 × 15 channels -> ~180 KB gzipped!).
/// Works identically on native Desktop, `terra-relay`, and Web/WASM clients.
pub fn encode_gfs_grid_wire(grid: &GlobalWeatherGrid) -> Option<Vec<u8>> {
    use std::io::Write;
    if !grid.valid || grid.cells.len() != grid.grid_lon * grid.grid_lat {
        return None;
    }
    let tag_bytes = grid.source_tag.as_bytes();
    let tag_len = tag_bytes.len().min(64) as u8;
    let mut raw = Vec::with_capacity(16 + tag_len as usize + grid.cells.len() * 15);
    raw.extend_from_slice(GFS_WIRE_MAGIC);
    raw.extend_from_slice(&(grid.grid_lon as u16).to_le_bytes());
    raw.extend_from_slice(&(grid.grid_lat as u16).to_le_bytes());
    raw.push(tag_len);
    raw.extend_from_slice(&tag_bytes[..tag_len as usize]);

    let q_u8 = |v: f32, lo: f32, hi: f32| -> u8 {
        (((v - lo) / (hi - lo)).clamp(0.0, 1.0) * 255.0).round() as u8
    };
    for c in &grid.cells {
        raw.push(q_u8(c.temp_c, -60.0, 55.0));
        raw.push(q_u8(c.cloud_cover, 0.0, 100.0));
        raw.push(q_u8(c.cloud_low, 0.0, 100.0));
        raw.push(q_u8(c.cloud_high, 0.0, 100.0));
        raw.push(q_u8(c.precip_mm, 0.0, 25.0));
        raw.push(q_u8(c.wind_u_mps, -50.0, 50.0));
        raw.push(q_u8(c.wind_v_mps, -50.0, 50.0));
        raw.push(q_u8(c.visibility_m, 0.0, 25_000.0));
        raw.push(q_u8(c.humidity_pct, 0.0, 100.0));
        raw.push(q_u8(c.fog_density, 0.0, 1.0));
        raw.push(q_u8(c.us_aqi, 0.0, 300.0));
        raw.push(q_u8(c.pressure_msl_hpa, 920.0, 1060.0));
        raw.push(q_u8(c.cape_jkg, 0.0, 5000.0));
        raw.push(q_u8(c.jet_u_250_mps, -110.0, 110.0));
        raw.push(q_u8(c.jet_v_250_mps, -110.0, 110.0));
    }

    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(&raw).ok()?;
    enc.finish().ok()
}

pub fn decode_gfs_grid_wire(bytes: &[u8], prev_version: u64) -> Option<GlobalWeatherGrid> {
    use std::io::Read;
    let raw = if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let mut dec = flate2::read::GzDecoder::new(bytes);
        let mut buf = Vec::new();
        dec.read_to_end(&mut buf).ok()?;
        buf
    } else {
        bytes.to_vec()
    };
    if raw.len() < 9 || &raw[0..4] != GFS_WIRE_MAGIC {
        return None;
    }
    let grid_lon = u16::from_le_bytes([raw[4], raw[5]]) as usize;
    let grid_lat = u16::from_le_bytes([raw[6], raw[7]]) as usize;
    let tag_len = raw[8] as usize;
    let hdr_end = 9 + tag_len;
    let expected = grid_lon.checked_mul(grid_lat)?;
    if expected == 0 || expected > 300_000 || raw.len() < hdr_end + expected * 15 {
        return None;
    }
    let source_tag = String::from_utf8_lossy(&raw[9..hdr_end]).to_string();
    let dq = |b: u8, lo: f32, hi: f32| -> f32 { lo + (b as f32 / 255.0) * (hi - lo) };
    let mut cells = Vec::with_capacity(expected);
    for chunk in raw[hdr_end..hdr_end + expected * 15].chunks_exact(15) {
        let u = dq(chunk[5], -50.0, 50.0);
        let v = dq(chunk[6], -50.0, 50.0);
        cells.push(GridCell {
            temp_c: dq(chunk[0], -60.0, 55.0),
            cloud_cover: dq(chunk[1], 0.0, 100.0),
            cloud_low: dq(chunk[2], 0.0, 100.0),
            cloud_high: dq(chunk[3], 0.0, 100.0),
            precip_mm: dq(chunk[4], 0.0, 25.0),
            wind_u_mps: u,
            wind_v_mps: v,
            wind_speed_mps: (u * u + v * v).sqrt(),
            visibility_m: dq(chunk[7], 0.0, 25_000.0),
            humidity_pct: dq(chunk[8], 0.0, 100.0),
            fog_density: dq(chunk[9], 0.0, 1.0),
            us_aqi: dq(chunk[10], 0.0, 300.0),
            pressure_msl_hpa: dq(chunk[11], 920.0, 1060.0),
            cape_jkg: dq(chunk[12], 0.0, 5000.0),
            jet_u_250_mps: dq(chunk[13], -110.0, 110.0),
            jet_v_250_mps: dq(chunk[14], -110.0, 110.0),
        });
    }
    Some(GlobalWeatherGrid::from_high_res_cells(
        grid_lon,
        grid_lat,
        cells,
        source_tag,
        prev_version,
    ))
}

// ============================================================================
// ZOOM-ADAPTIVE 5x5 REGIONAL HIGH-RES WIND GRID (OPEN-METEO BATCH)
// ============================================================================

pub const REGIONAL_WIND_N: usize = 5;

#[derive(Debug, Clone)]
pub struct RegionalWindGrid {
    pub min_lat: f64,
    pub max_lat: f64,
    pub min_lon: f64,
    pub max_lon: f64,
    /// Row-major `7x7` wind vectors `(u_east_mps, v_north_mps)`
    pub uv_mps: Vec<(f32, f32)>,
    pub valid: bool,
}

impl RegionalWindGrid {
    pub fn empty() -> Self {
        Self {
            min_lat: 0.0,
            max_lat: 0.0,
            min_lon: 0.0,
            max_lon: 0.0,
            uv_mps: Vec::new(),
            valid: false,
        }
    }

    /// Build a `7x7` coordinate lattice centered on `(center_lat, center_lon)` scaled to camera altitude.
    pub fn build_grid_coords(
        center_lat: f64,
        center_lon: f64,
        alt_km: f64,
    ) -> (f64, f64, f64, f64, Vec<f64>, Vec<f64>) {
        let half_lat = (alt_km / 145.0).clamp(0.45, 16.0);
        let cos_c = center_lat.to_radians().cos().abs().max(0.28);
        let half_lon = ((half_lat * 1.45) / cos_c).clamp(0.60, 26.0);
        let min_lat = (center_lat - half_lat).clamp(-82.0, 80.0);
        let max_lat = (center_lat + half_lat).clamp(min_lat + 0.4, 82.0);
        let min_lon = center_lon - half_lon;
        let max_lon = center_lon + half_lon;

        let mut lats = Vec::with_capacity(REGIONAL_WIND_N * REGIONAL_WIND_N);
        let mut lons = Vec::with_capacity(REGIONAL_WIND_N * REGIONAL_WIND_N);
        for iy in 0..REGIONAL_WIND_N {
            let fy = iy as f64 / (REGIONAL_WIND_N - 1) as f64;
            let lat = min_lat + fy * (max_lat - min_lat);
            for ix in 0..REGIONAL_WIND_N {
                let fx = ix as f64 / (REGIONAL_WIND_N - 1) as f64;
                let lon = ((min_lon + fx * (max_lon - min_lon) + 180.0).rem_euclid(360.0)) - 180.0;
                lats.push(lat);
                lons.push(lon);
            }
        }
        (min_lat, max_lat, min_lon, max_lon, lats, lons)
    }

    /// Bilinearly sample `(u_mps, v_mps, edge_blend_01)` inside this regional grid with smooth 16%
    /// border feathering so transitions into the global 24x12 grid are completely seamless.
    pub fn sample_with_blend(&self, lat_deg: f64, lon_deg: f64) -> Option<(f32, f32, f32)> {
        if !self.valid || self.uv_mps.len() != REGIONAL_WIND_N * REGIONAL_WIND_N {
            return None;
        }
        let dlat = self.max_lat - self.min_lat;
        let dlon = self.max_lon - self.min_lon;
        if dlat <= 1e-4 || dlon <= 1e-4 {
            return None;
        }
        if lat_deg < self.min_lat || lat_deg > self.max_lat {
            return None;
        }
        // Unwrap lon relative to patch center
        let mid_lon = 0.5 * (self.min_lon + self.max_lon);
        let mut off = lon_deg - mid_lon;
        while off > 180.0 {
            off -= 360.0;
        }
        while off < -180.0 {
            off += 360.0;
        }
        let lon_u = mid_lon + off;
        if lon_u < self.min_lon || lon_u > self.max_lon {
            return None;
        }

        let u_norm = ((lon_u - self.min_lon) / dlon).clamp(0.0, 1.0);
        let v_norm = ((lat_deg - self.min_lat) / dlat).clamp(0.0, 1.0);

        let gx = (u_norm * (REGIONAL_WIND_N - 1) as f64) as f32;
        let gy = (v_norm * (REGIONAL_WIND_N - 1) as f64) as f32;
        let x0 = (gx.floor() as usize).min(REGIONAL_WIND_N - 1);
        let y0 = (gy.floor() as usize).min(REGIONAL_WIND_N - 1);
        let x1 = (x0 + 1).min(REGIONAL_WIND_N - 1);
        let y1 = (y0 + 1).min(REGIONAL_WIND_N - 1);
        let tx = gx.fract();
        let ty = gy.fract();

        let c00 = self.uv_mps[y0 * REGIONAL_WIND_N + x0];
        let c10 = self.uv_mps[y0 * REGIONAL_WIND_N + x1];
        let c01 = self.uv_mps[y1 * REGIONAL_WIND_N + x0];
        let c11 = self.uv_mps[y1 * REGIONAL_WIND_N + x1];

        let u = (c00.0 + (c10.0 - c00.0) * tx) * (1.0 - ty)
            + (c01.0 + (c11.0 - c01.0) * tx) * ty;
        let v = (c00.1 + (c10.1 - c00.1) * tx) * (1.0 - ty)
            + (c01.1 + (c11.1 - c01.1) * tx) * ty;

        let edge = u_norm.min(1.0 - u_norm).min(v_norm).min(1.0 - v_norm) as f32;
        let blend = (edge / 0.16).clamp(0.0, 1.0);
        let smooth_blend = blend * blend * (3.0 - 2.0 * blend);
        Some((u, v, smooth_blend))
    }
}

pub fn open_meteo_regional_wind_url_with_relay(
    lats: &[f64],
    lons: &[f64],
    relay: Option<&str>,
) -> String {
    if let Some(r) = relay {
        let lat_s: Vec<String> = lats.iter().map(|v| format!("{v:.2}")).collect();
        let lon_s: Vec<String> = lons.iter().map(|v| format!("{v:.2}")).collect();
        format!(
            "{}/api/weather/batch?kind=wind&lats={}&lons={}",
            r.trim_end_matches('/'),
            lat_s.join(","),
            lon_s.join(",")
        )
    } else {
        open_meteo_regional_wind_url(lats, lons)
    }
}

pub fn open_meteo_regional_wind_url(lats: &[f64], lons: &[f64]) -> String {
    let lat_s: Vec<String> = lats.iter().map(|v| format!("{v:.3}")).collect();
    let lon_s: Vec<String> = lons.iter().map(|v| format!("{v:.3}")).collect();
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=wind_speed_10m,wind_direction_10m&wind_speed_unit=ms&forecast_days=1",
        lat_s.join(","),
        lon_s.join(",")
    )
}

pub fn parse_open_meteo_regional_wind(
    json: &str,
    min_lat: f64,
    max_lat: f64,
    min_lon: f64,
    max_lon: f64,
) -> Option<RegionalWindGrid> {
    let arr: Vec<Value> = serde_json::from_str(json).ok()?;
    if arr.len() != REGIONAL_WIND_N * REGIONAL_WIND_N {
        return None;
    }
    let mut uv_mps = Vec::with_capacity(arr.len());
    for item in &arr {
        let cur = item.get("current");
        let spd = cur
            .and_then(|c| c.get("wind_speed_10m"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            .max(0.0) as f32;
        let dir_from = cur
            .and_then(|c| c.get("wind_direction_10m"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let to_rad = (dir_from + 180.0).to_radians();
        uv_mps.push((spd * to_rad.sin(), spd * to_rad.cos()));
    }
    Some(RegionalWindGrid {
        min_lat,
        max_lat,
        min_lon,
        max_lon,
        uv_mps,
        valid: true,
    })
}

// ============================================================================
// RAINVIEWER GLOBAL + LOCAL ZOOM-IN DOPPLER PRECIPITATION RADAR
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadarFrameMeta {
    pub path: String,
    pub time: i64,
    pub is_nowcast: bool,
}

#[derive(Debug, Clone)]
pub struct GlobalRadarGrid {
    /// Equirectangular `1024×512` RGBA8 packed scalar field: R=dbz_01, G=snow_01, B=0, A=coverage_01
    pub rgba: Vec<u8>,
    pub host: String,
    pub path: String,
    pub radar_time: i64,
    pub version: u64,
}

impl GlobalRadarGrid {
    pub fn empty() -> Self {
        Self {
            rgba: vec![0u8; GLOBAL_RADAR_W * GLOBAL_RADAR_H * 4],
            host: String::new(),
            path: String::new(),
            radar_time: 0,
            version: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LocalRadarPatch {
    /// Equirectangular `768×768` RGBA8 packed scalar field: R=dbz_01, G=snow_01, B=0, A=coverage_01
    pub rgba: Vec<u8>,
    /// `[min_lat, max_lat, min_lon, max_lon]` in degrees
    pub bounds: [f32; 4],
    pub zoom: u32,
    pub radar_time: i64,
    pub version: u64,
    pub valid: bool,
}

impl LocalRadarPatch {
    pub fn empty() -> Self {
        Self {
            rgba: vec![0u8; LOCAL_RADAR_W * LOCAL_RADAR_H * 4],
            bounds: [0.0, 0.0, 0.0, 0.0],
            zoom: 5,
            radar_time: 0,
            version: 0,
            valid: false,
        }
    }

    /// Returns `true` if this patch contains visible precipitation echoes (not an empty non-radar region).
    pub fn has_signal(&self) -> bool {
        if !self.valid || self.rgba.len() < 4 {
            return false;
        }
        // Fast strided scan across alpha channel (every 16th pixel)
        self.rgba
            .chunks_exact(4)
            .step_by(16)
            .any(|px| px[3] > 14 && px[0] > 8)
    }
}

pub fn rainviewer_maps_url_with_relay(relay: Option<&str>) -> String {
    if let Some(r) = relay {
        format!("{}/api/weather/rainviewer-manifest", r.trim_end_matches('/'))
    } else {
        rainviewer_maps_url().to_string()
    }
}

pub fn rainviewer_maps_url() -> &'static str {
    "https://api.rainviewer.com/public/weather-maps.json"
}

/// Adaptive local radar zoom level based on camera altitude above WGS-84 surface.
pub fn local_radar_zoom_for_altitude(alt_km: f64) -> u32 {
    if alt_km < 420.0 {
        7
    } else if alt_km < 1_150.0 {
        6
    } else {
        5
    }
}

// ============================================================================
// GLOBAL SATELLITE PRECIPITATION & CLOUDS (NASA GIBS IMERG/GEO-IR + OPTIONAL OWM)
// ============================================================================

/// Equirectangular `1024×512` RGBA8 global satellite weather composite texture:
/// - `R`: Global satellite precipitation intensity (`0..255`, NASA GIBS `IMERG_Precipitation_Rate_30min`, zero key!)
/// - `G`: Global satellite IR / cloud top brightness (`0..255`, NASA GIBS GOES/Himawari IR or OWM `clouds_new`)
/// - `B`: Optional OpenWeatherMap `precipitation_new` (`0..255`, fills high latitudes & sharpens rain when key provided)
/// - `A`: Satellite cloud coverage mask (`0..255`)
#[derive(Debug, Clone)]
pub struct GlobalSatWeatherGrid {
    pub rgba: Vec<u8>,
    pub has_imerg: bool,
    pub has_sat_clouds: bool,
    pub has_owm: bool,
    pub version: u64,
}

impl GlobalSatWeatherGrid {
    pub fn empty() -> Self {
        Self {
            rgba: vec![0u8; GLOBAL_SAT_W * GLOBAL_SAT_H * 4],
            has_imerg: false,
            has_sat_clouds: false,
            has_owm: false,
            version: 0,
        }
    }

    pub fn apply_imerg_channel(&mut self, imerg_r: &[u8]) {
        if imerg_r.len() != GLOBAL_SAT_W * GLOBAL_SAT_H {
            return;
        }
        if self.rgba.len() != GLOBAL_SAT_W * GLOBAL_SAT_H * 4 {
            self.rgba.resize(GLOBAL_SAT_W * GLOBAL_SAT_H * 4, 0);
        }
        for (i, &val) in imerg_r.iter().enumerate() {
            self.rgba[i * 4] = val;
        }
        self.has_imerg = true;
        self.version = self.version.wrapping_add(1);
    }

    pub fn apply_sat_clouds_channel(&mut self, cloud_g: &[u8], owm_source: bool) {
        if cloud_g.len() != GLOBAL_SAT_W * GLOBAL_SAT_H {
            return;
        }
        if self.rgba.len() != GLOBAL_SAT_W * GLOBAL_SAT_H * 4 {
            self.rgba.resize(GLOBAL_SAT_W * GLOBAL_SAT_H * 4, 0);
        }
        for (i, &val) in cloud_g.iter().enumerate() {
            let idx = i * 4;
            if owm_source {
                self.rgba[idx + 1] = val;
                self.rgba[idx + 3] = val;
            } else {
                // Blend geostationary IR with existing cloud data without clobbering OWM if present
                self.rgba[idx + 1] = self.rgba[idx + 1].max(val);
                self.rgba[idx + 3] = self.rgba[idx + 3].max(val);
            }
        }
        self.has_sat_clouds = true;
        if owm_source {
            self.has_owm = true;
        }
        self.version = self.version.wrapping_add(1);
    }

    pub fn apply_owm_precip_channel(&mut self, precip_b: &[u8]) {
        if precip_b.len() != GLOBAL_SAT_W * GLOBAL_SAT_H {
            return;
        }
        if self.rgba.len() != GLOBAL_SAT_W * GLOBAL_SAT_H * 4 {
            self.rgba.resize(GLOBAL_SAT_W * GLOBAL_SAT_H * 4, 0);
        }
        for (i, &val) in precip_b.iter().enumerate() {
            self.rgba[i * 4 + 2] = val;
        }
        self.has_owm = true;
        self.version = self.version.wrapping_add(1);
    }
}

/// NASA GIBS EPSG:4326 `2km` tile URL (zero API key, global NRT).
pub fn gibs_2km_tile_url_with_relay(
    layer: &str,
    z: u32,
    row: u32,
    col: u32,
    relay: Option<&str>,
) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/weather/gibs-tile?layer={layer}&z={z}&row={row}&col={col}",
            r.trim_end_matches('/')
        )
    } else {
        gibs_2km_tile_url(layer, z, row, col)
    }
}

pub fn gibs_2km_tile_url(layer: &str, z: u32, row: u32, col: u32) -> String {
    format!(
        "https://gibs.earthdata.nasa.gov/wmts/epsg4326/best/{layer}/default/default/2km/{z}/{row}/{col}.png"
    )
}

/// Optional OpenWeatherMap global multi-zoom raster map tile URL (requires user's free OWM API key).
pub fn owm_tile_url(layer: &str, z: u32, x: u32, y: u32, api_key: &str) -> String {
    format!(
        "https://tile.openweathermap.org/map/{layer}/{z}/{x}/{y}.png?appid={}",
        api_key.trim()
    )
}

/// Decode a NASA GIBS `IMERG_Precipitation_Rate_30min` RGBA pixel into monotonic rain intensity `0..1`.
pub fn decode_gibs_imerg_pixel(r: u8, g: u8, b: u8, a: u8) -> f32 {
    if a <= 12 {
        return 0.0;
    }
    let rf = r as f32;
    let gf = g as f32;
    let af = a as f32 / 255.0;

    // 1. Light rain: pale cyan -> medium sky/cobalt blue (b > r && b >= 140)
    if b > r && b >= 140 && g >= 80 {
        let t = ((255.0 - rf) / 185.0).clamp(0.0, 1.0);
        return (0.12 + 0.22 * t) * af;
    }
    // 2. Moderate rain: deep green -> lime green (g > r && g >= 110 && b < 140)
    if g >= 110 && g > b && r < 185 {
        let t = (rf / 185.0).clamp(0.0, 1.0);
        return (0.34 + 0.24 * t) * af;
    }
    // 3. Heavy rain: yellow -> vivid amber-orange (r >= 185 && g >= 110 && b < 90)
    if r >= 185 && g >= 110 && b < 90 {
        let t = ((245.0 - gf) / 135.0).clamp(0.0, 1.0);
        return (0.58 + 0.22 * t) * af;
    }
    // 4. Intense convective core: red -> magenta (r >= 150 && g < 110)
    if r >= 150 && g < 110 {
        let t = ((110.0 - gf) / 110.0).clamp(0.0, 1.0);
        return (0.80 + 0.20 * t) * af;
    }
    (0.18 * af).clamp(0.0, 1.0)
}

/// Decode a NASA GIBS geostationary Band 13 Clean Infrared pixel into cloud density `0..1`.
pub fn decode_gibs_ir_cloud_pixel(r: u8, g: u8, b: u8, a: u8) -> f32 {
    if a <= 32 {
        return 0.0;
    }
    let af = a as f32 / 255.0;
    let lum = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
    // Cold cloud tops are bright white/gray or vivid colorized IR enhancement bands; warm clear surface is dark
    let max_c = r.max(g).max(b) as f32 / 255.0;
    let min_c = r.min(g).min(b) as f32 / 255.0;
    let sat = max_c - min_c;
    // Ignore dark warm-surface browns/blacks; capture bright clouds & colorized deep convective tops
    let raw = if sat > 0.35 && max_c > 0.48 {
        (0.55 + 0.45 * max_c).clamp(0.0, 1.0)
    } else {
        ((lum - 0.38) / 0.58).clamp(0.0, 1.0)
    };
    (raw * af).clamp(0.0, 1.0)
}

/// Reproject NASA GIBS EPSG:4326 `2km` Level 1 (`3 cols × 2 rows`, each `144° × 144°`, `512×512`)
/// PNG tiles into a `1024×512` single-channel global equirectangular raster using `decode_px`.
pub fn reproject_gibs_level1_scalar<F>(tiles: &[(u32, u32, Vec<u8>)], decode_px: F) -> Vec<u8>
where
    F: Fn(u8, u8, u8, u8) -> f32,
{
    let mut decoded: Vec<Option<(usize, usize, Vec<u8>)>> = vec![None; 6];
    for (row, col, bytes) in tiles {
        if *row < 2 && *col < 3 {
            if let Ok(img) = image::load_from_memory_with_format(bytes, image::ImageFormat::Png) {
                let rgba = img.to_rgba8();
                let w = rgba.width() as usize;
                let h = rgba.height() as usize;
                if w > 0 && h > 0 {
                    let mut vals = Vec::with_capacity(w * h);
                    for px in rgba.as_raw().chunks_exact(4) {
                        let v = decode_px(px[0], px[1], px[2], px[3]);
                        vals.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
                    }
                    decoded[(*row * 3 + *col) as usize] = Some((w, h, vals));
                }
            }
        }
    }

    let mut out = vec![0u8; GLOBAL_SAT_W * GLOBAL_SAT_H];
    let deg_per_tile = 144.0_f64; // EPSG:4326 2km Level 1 = 0.28125 deg/px * 512 px
    for py in 0..GLOBAL_SAT_H {
        let lat = 90.0 - ((py as f64 + 0.5) / GLOBAL_SAT_H as f64) * 180.0;
        let fy = (90.0 - lat) / deg_per_tile;
        let row = (fy.floor() as isize).clamp(0, 1) as usize;
        let v_frac = (fy - row as f64).clamp(0.0, 0.9999);
        for px in 0..GLOBAL_SAT_W {
            let lon = -180.0 + ((px as f64 + 0.5) / GLOBAL_SAT_W as f64) * 360.0;
            let fx = (lon + 180.0) / deg_per_tile;
            let col = (fx.floor() as isize).clamp(0, 2) as usize;
            let u_frac = (fx - col as f64).clamp(0.0, 0.9999);
            if let Some((tw, th, ref vals)) = decoded[row * 3 + col] {
                let gx = (u_frac * (tw - 1) as f64) as usize;
                let gy = (v_frac * (th - 1) as f64) as usize;
                out[py * GLOBAL_SAT_W + px] = vals[gy * tw + gx];
            }
        }
    }
    out
}

/// Reproject a `2×2` or `3×3` NASA GIBS `IMERG_Precipitation_Rate_30min` zoom-in patch (`z=3` or `z=4`)
/// into a `LocalRadarPatch` so non-RainViewer regions (Africa, Russia, South America, oceans) gain
/// finer precipitation detail when scrolling in!
pub fn reproject_gibs_imerg_local(
    z: u32,
    center_row: u32,
    center_col: u32,
    tiles: &[(u32, u32, Vec<u8>)],
    prev_version: u64,
) -> LocalRadarPatch {
    // EPSG:4326 2km deg_per_tile = 288.0 / 2^z (z=3 -> 36°, z=4 -> 18°, z=5 -> 9°)
    let deg_per_tile = 288.0_f64 / (1u32 << z) as f64;
    let max_cols = ((360.0 / deg_per_tile).ceil() as u32).max(1);
    let max_rows = ((180.0 / deg_per_tile).ceil() as u32).max(1);

    let min_col = center_col.saturating_sub(1);
    let max_col = (center_col + 1).min(max_cols - 1);
    let min_row = center_row.saturating_sub(1);
    let max_row = (center_row + 1).min(max_rows - 1);

    let min_lon = (-180.0 + min_col as f64 * deg_per_tile).clamp(-180.0, 180.0);
    let max_lon = (-180.0 + (max_col + 1) as f64 * deg_per_tile).clamp(-180.0, 180.0);
    let max_lat = (90.0 - min_row as f64 * deg_per_tile).clamp(-85.0, 85.0);
    let min_lat = (90.0 - (max_row + 1) as f64 * deg_per_tile).clamp(-85.0, 85.0);

    let mut decoded: Vec<(u32, u32, usize, usize, Vec<u8>)> = Vec::new();
    for (r, c, bytes) in tiles {
        if let Ok(img) = image::load_from_memory_with_format(bytes, image::ImageFormat::Png) {
            let rgba = img.to_rgba8();
            let w = rgba.width() as usize;
            let h = rgba.height() as usize;
            if w > 0 && h > 0 {
                let mut vals = Vec::with_capacity(w * h);
                for px in rgba.as_raw().chunks_exact(4) {
                    let v = decode_gibs_imerg_pixel(px[0], px[1], px[2], px[3]);
                    vals.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
                decoded.push((*r, *c, w, h, vals));
            }
        }
    }

    let mut out = vec![0u8; LOCAL_RADAR_W * LOCAL_RADAR_H * 4];
    let mut non_empty = false;
    if !decoded.is_empty() && max_lat > min_lat && max_lon > min_lon {
        for py in 0..LOCAL_RADAR_H {
            let lat = max_lat - ((py as f64 + 0.5) / LOCAL_RADAR_H as f64) * (max_lat - min_lat);
            let fy = (90.0 - lat) / deg_per_tile;
            let row = fy.floor().max(0.0) as u32;
            let vf = (fy - row as f64).clamp(0.0, 0.9999);
            for px in 0..LOCAL_RADAR_W {
                let lon = min_lon + ((px as f64 + 0.5) / LOCAL_RADAR_W as f64) * (max_lon - min_lon);
                let fx = (lon + 180.0) / deg_per_tile;
                let col = fx.floor().max(0.0) as u32;
                let uf = (fx - col as f64).clamp(0.0, 0.9999);
                if let Some((_, _, tw, th, vals)) =
                    decoded.iter().find(|(r, c, _, _, _)| *r == row && *c == col)
                {
                    // Bilinear interpolation eliminates blocky pixels on zoomed-in satellite precipitation!
                    let gx_f = (uf * (*tw as f64) - 0.5).clamp(0.0, (*tw - 1) as f64);
                    let gy_f = (vf * (*th as f64) - 0.5).clamp(0.0, (*th - 1) as f64);
                    let x0 = gx_f.floor() as usize;
                    let y0 = gy_f.floor() as usize;
                    let x1 = (x0 + 1).min(*tw - 1);
                    let y1 = (y0 + 1).min(*th - 1);
                    let wx = (gx_f - x0 as f64) as f32;
                    let wy = (gy_f - y0 as f64) as f32;
                    let v00 = vals[y0 * *tw + x0] as f32;
                    let v10 = vals[y0 * *tw + x1] as f32;
                    let v01 = vals[y1 * *tw + x0] as f32;
                    let v11 = vals[y1 * *tw + x1] as f32;
                    let v_f = (v00 * (1.0 - wx) + v10 * wx) * (1.0 - wy)
                        + (v01 * (1.0 - wx) + v11 * wx) * wy;
                    let v = v_f.clamp(0.0, 255.0).round() as u8;
                    if v > 4 {
                        non_empty = true;
                        let idx = (py * LOCAL_RADAR_W + px) * 4;
                        out[idx] = v;
                        out[idx + 1] = 0;
                        out[idx + 2] = 0;
                        out[idx + 3] = (v.saturating_add(45)).min(220);
                    }
                }
            }
        }
    }

    LocalRadarPatch {
        rgba: out,
        bounds: [min_lat as f32, max_lat as f32, min_lon as f32, max_lon as f32],
        zoom: z + 2, // maps GIBS z=3..4 cleanly into z5..z6 visual readout
        radar_time: Utc::now().timestamp(),
        version: prev_version.wrapping_add(1),
        valid: non_empty,
    }
}

/// Reproject OpenWeatherMap `z=2` (`4×4` Web Mercator) PNG tiles into a `1024×512` single-channel
/// global equirectangular raster using pixel alpha/intensity.
pub fn reproject_owm_z2_scalar(tiles: &[(u32, u32, Vec<u8>)], is_clouds: bool) -> Vec<u8> {
    let mut decoded: Vec<Option<(usize, usize, Vec<u8>)>> = vec![None; 16];
    for (tx, ty, bytes) in tiles {
        if *tx < 4 && *ty < 4 {
            if let Ok(img) = image::load_from_memory_with_format(bytes, image::ImageFormat::Png) {
                let rgba = img.to_rgba8();
                let w = rgba.width() as usize;
                let h = rgba.height() as usize;
                if w > 0 && h > 0 {
                    let mut vals = Vec::with_capacity(w * h);
                    for px in rgba.as_raw().chunks_exact(4) {
                        let a = px[3] as f32 / 255.0;
                        let v = if is_clouds {
                            a
                        } else {
                            // OWM precipitation_new encodes heavier rain via both alpha and color saturation
                            let max_c = px[0].max(px[1]).max(px[2]) as f32 / 255.0;
                            (a * (0.45 + 0.55 * max_c)).clamp(0.0, 1.0)
                        };
                        vals.push((v * 255.0).round() as u8);
                    }
                    decoded[(*ty * 4 + *tx) as usize] = Some((w, h, vals));
                }
            }
        }
    }

    let mut out = vec![0u8; GLOBAL_SAT_W * GLOBAL_SAT_H];
    for py in 0..GLOBAL_SAT_H {
        let lat = 90.0 - ((py as f64 + 0.5) / GLOBAL_SAT_H as f64) * 180.0;
        if lat.abs() > 85.0 {
            continue;
        }
        for px in 0..GLOBAL_SAT_W {
            let lon = -180.0 + ((px as f64 + 0.5) / GLOBAL_SAT_W as f64) * 360.0;
            let (fx, fy) = lat_lon_to_mercator_tile_f(lat, lon, 2);
            let tx = (fx.floor() as usize) % 4;
            let ty = (fy.floor() as usize).min(3);
            if let Some((tw, th, ref vals)) = decoded[ty * 4 + tx] {
                let gx = ((fx.fract() * (tw - 1) as f64) as usize).min(tw - 1);
                let gy = ((fy.fract() * (th - 1) as f64) as usize).min(th - 1);
                out[py * GLOBAL_SAT_W + px] = vals[gy * tw + gx];
            }
        }
    }
    out
}

/// Parse RainViewer `weather-maps.json` into `(host, frames)` with up to the last 7 `past` frames
/// plus up to 2 `nowcast` frames (chronologically ordered).
pub fn parse_rainviewer_radar_timeline(json: &str) -> Option<(String, Vec<RadarFrameMeta>)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let host = root.get("host")?.as_str()?.trim_end_matches('/').to_string();
    let radar = root.get("radar")?;
    let mut frames = Vec::new();
    if let Some(past) = radar.get("past").and_then(|v| v.as_array()) {
        let start = past.len().saturating_sub(7);
        for item in &past[start..] {
            if let Some(path) = item.get("path").and_then(|v| v.as_str()) {
                let time = item.get("time").and_then(|v| v.as_i64()).unwrap_or(0);
                frames.push(RadarFrameMeta {
                    path: path.to_string(),
                    time,
                    is_nowcast: false,
                });
            }
        }
    }
    if let Some(nowcast) = radar.get("nowcast").and_then(|v| v.as_array()) {
        for item in nowcast.iter().take(2) {
            if let Some(path) = item.get("path").and_then(|v| v.as_str()) {
                let time = item.get("time").and_then(|v| v.as_i64()).unwrap_or(0);
                frames.push(RadarFrameMeta {
                    path: path.to_string(),
                    time,
                    is_nowcast: true,
                });
            }
        }
    }
    if frames.is_empty() {
        return None;
    }
    Some((host, frames))
}

/// Returns `(host, latest_past_radar_path, unix_timestamp)` from RainViewer `weather-maps.json`.
pub fn parse_rainviewer_latest_radar(json: &str) -> Option<(String, String, i64)> {
    let (host, frames) = parse_rainviewer_radar_timeline(json)?;
    let latest = frames
        .iter()
        .rev()
        .find(|f| !f.is_nowcast)
        .or_else(|| frames.last())?;
    Some((host, latest.path.clone(), latest.time))
}

pub fn rainviewer_tile_url_sized_with_relay(
    host: &str,
    path: &str,
    tile_size_px: u32,
    z: u32,
    x: u32,
    y: u32,
    relay: Option<&str>,
) -> String {
    if let Some(r) = relay {
        format!(
            "{}/api/weather/rainviewer-tile?path={path}&size={tile_size_px}&z={z}&x={x}&y={y}",
            r.trim_end_matches('/')
        )
    } else {
        rainviewer_tile_url_sized(host, path, tile_size_px, z, x, y)
    }
}

pub fn rainviewer_tile_url_sized(
    host: &str,
    path: &str,
    tile_size_px: u32,
    z: u32,
    x: u32,
    y: u32,
) -> String {
    format!("{host}{path}/{tile_size_px}/{z}/{x}/{y}/2/1_1.png")
}

pub fn rainviewer_tile_url(host: &str, path: &str, z: u32, x: u32, y: u32) -> String {
    rainviewer_tile_url_sized(host, path, 512, z, x, y)
}

/// Decode a RainViewer Universal Blue (scheme 2) RGBA pixel into monotonic normalized scalar
/// meteorological fields `(dbz_01, snow_01, cov_01)` so downstream bilinear resampling and GPU
/// filtering NEVER generate pink/pastel edge halo fringes or false cross-ramp hues.
pub fn decode_rainviewer_universal_blue(r: u8, g: u8, b: u8, a: u8) -> (f32, f32, f32) {
    if a <= 6 {
        return (0.0, 0.0, 0.0);
    }
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;
    let af = a as f32 / 255.0;

    // 1. Trace / outer drizzle halo in Universal Blue: semi-transparent warm beige/gray
    //    (e.g., (218,204,147,180), (146,136,113,100)) — strictly low intensity, NEVER red!
    let is_beige_drizzle = (a < 245 && b >= 85)
        || (r >= 105 && g >= 95 && b >= 85 && r >= b && (r as i32 - b as i32) <= 95 && g >= b);
    if is_beige_drizzle {
        let t = (a as f32 / 245.0).clamp(0.0, 1.0);
        return (0.04 + 0.11 * t, 0.0, 0.10 + 0.42 * t);
    }

    // 2. Snow / icy mixed precipitation (pale icy blue/lavender with high R, G, B)
    if a >= 235 && b >= 190 && r >= 145 && g >= 165 {
        let t = ((255.0 - gf) / 90.0).clamp(0.0, 1.0);
        return (0.20 + 0.18 * t, 1.0, af * 0.82);
    }

    // 3. Light rain: pale cyan-sky (136,221,238) -> bright sky blue (27,174,226)
    if b > r && r >= 12 {
        let t = (1.0 - (rf - 12.0) / 130.0).clamp(0.0, 1.0);
        return (0.16 + 0.18 * t, 0.0, af * (0.66 + 0.26 * t));
    }

    // 4. Moderate rain: pure cerulean (0,163,224) -> deep royal blue (0,71,104)
    if b >= g && r < 12 {
        let t = ((224.0 - bf) / 128.0).clamp(0.0, 1.0);
        return (0.34 + 0.24 * t, 0.0, af * (0.90 + 0.10 * t));
    }

    // 5. Heavy convective rain: bright yellow (255,238,0) -> orange (255,125,0)
    if r >= 210 && b <= 75 && g >= 115 {
        let t = ((240.0 - gf) / 125.0).clamp(0.0, 1.0);
        return (0.58 + 0.18 * t, 0.0, af);
    }

    // 6. Intense storm core: red-orange (255,68,0) -> deep crimson (143,0,0)
    if r >= 110 && g < 115 && b <= 75 {
        let t = (((115.0 - gf) / 115.0) * 0.60 + ((255.0 - rf) / 130.0).clamp(0.0, 1.0) * 0.40)
            .clamp(0.0, 1.0);
        return (0.76 + 0.18 * t, 0.0, af);
    }

    // 7. Extreme hail / purple-magenta core
    if r >= 100 && b > 75 && g < 110 {
        let t = ((bf - 75.0) / 180.0).clamp(0.0, 1.0);
        return (0.94 + 0.06 * t, 0.0, af);
    }

    // Fallback for any rare anti-aliased edge pixel: keep cleanly in light-rain range
    (0.08 + 0.14 * af, 0.0, af * 0.55)
}

/// Decoded scalar radar tile (`dbz`, `snow`, `cov` packed per pixel in `[u8; 3]`).
struct DecodedRadarTile {
    w: usize,
    h: usize,
    data: Vec<[u8; 3]>,
}

impl DecodedRadarTile {
    fn from_png_bytes(bytes: &[u8]) -> Option<Self> {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
        let rgba = img.to_rgba8();
        let w = rgba.width() as usize;
        let h = rgba.height() as usize;
        if w == 0 || h == 0 {
            return None;
        }
        let raw = rgba.as_raw();
        let mut data = Vec::with_capacity(w * h);
        for chunk in raw.chunks_exact(4) {
            let (dbz, snow, cov) =
                decode_rainviewer_universal_blue(chunk[0], chunk[1], chunk[2], chunk[3]);
            data.push([
                (dbz.clamp(0.0, 1.0) * 255.0).round() as u8,
                (snow.clamp(0.0, 1.0) * 255.0).round() as u8,
                (cov.clamp(0.0, 1.0) * 255.0).round() as u8,
            ]);
        }
        Some(Self { w, h, data })
    }

    #[inline]
    fn get(&self, x: usize, y: usize) -> [f32; 3] {
        let px = x.min(self.w - 1);
        let py = y.min(self.h - 1);
        let p = self.data[py * self.w + px];
        [p[0] as f32, p[1] as f32, p[2] as f32]
    }
}

/// Bilinear sampler across a tile grid in continuous Mercator tile space `(fx, fy)` at zoom `z`.
fn sample_decoded_grid_bilinear<'a, F>(
    fx: f64,
    fy: f64,
    n_tiles: u32,
    tile_size: usize,
    get_tile: &F,
) -> [u8; 4]
where
    F: Fn(u32, u32) -> Option<&'a DecodedRadarTile>,
{
    let ts = tile_size as f64;
    let total_px = (n_tiles as usize * tile_size) as f64;
    let gx = (fx * ts - 0.5).rem_euclid(total_px);
    let gy = (fy * ts - 0.5).clamp(0.0, total_px - 1.0);

    let x0 = gx.floor() as usize;
    let y0 = gy.floor() as usize;
    let x1 = (x0 + 1) % (n_tiles as usize * tile_size);
    let y1 = (y0 + 1).min(n_tiles as usize * tile_size - 1);
    let wx = (gx - x0 as f64) as f32;
    let wy = (gy - y0 as f64) as f32;

    let sample_at = |px: usize, py: usize| -> [f32; 3] {
        let tx = (px / tile_size) as u32;
        let ty = (py / tile_size) as u32;
        if let Some(tile) = get_tile(tx, ty) {
            let lx = ((px % tile_size) * tile.w) / tile_size;
            let ly = ((py % tile_size) * tile.h) / tile_size;
            tile.get(lx, ly)
        } else {
            [0.0, 0.0, 0.0]
        }
    };

    let c00 = sample_at(x0, y0);
    let c10 = sample_at(x1, y0);
    let c01 = sample_at(x0, y1);
    let c11 = sample_at(x1, y1);

    let w00 = (1.0 - wx) * (1.0 - wy);
    let w10 = wx * (1.0 - wy);
    let w01 = (1.0 - wx) * wy;
    let w11 = wx * wy;

    let dbz = c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11;
    let snow = c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11;
    let cov = c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11;

    if cov < 2.0 {
        return [0, 0, 0, 0];
    }
    [
        dbz.clamp(0.0, 255.0).round() as u8,
        snow.clamp(0.0, 255.0).round() as u8,
        0,
        cov.clamp(0.0, 255.0).round() as u8,
    ]
}

/// Convert WGS-84 `(lat_deg, lon_deg)` to Web Mercator fractional tile coordinates at zoom `z`.
pub fn lat_lon_to_mercator_tile_f(lat_deg: f64, lon_deg: f64, z: u32) -> (f64, f64) {
    let n = (1u32 << z) as f64;
    let x = ((lon_deg + 180.0) / 360.0) * n;
    let lat_rad = lat_deg.clamp(-85.0511, 85.0511).to_radians();
    let y = (1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / std::f64::consts::PI) * 0.5 * n;
    (x, y)
}

pub fn mercator_tile_y_to_lat_deg(ty: f64, z: u32) -> f64 {
    let n = (1u32 << z) as f64;
    let rad = (std::f64::consts::PI * (1.0 - 2.0 * ty / n)).sinh().atan();
    rad.to_degrees()
}

/// Bilinearly reproject a `z=2` (`4x4`) array of RainViewer PNG tiles (512px or 256px) into a
/// `1024×512` equirectangular packed scalar radar buffer (row 0 = +90°N, row H-1 = -90°S).
pub fn reproject_rainviewer_z2_global(tiles: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut decoded: Vec<Option<DecodedRadarTile>> = (0..16).map(|_| None).collect();
    let mut tile_size = 512usize;
    for (tx, ty, bytes) in tiles {
        if *tx < 4 && *ty < 4 {
            if let Some(t) = DecodedRadarTile::from_png_bytes(bytes) {
                tile_size = t.w.max(64);
                decoded[(*ty * 4 + *tx) as usize] = Some(t);
            }
        }
    }

    let mut out = vec![0u8; GLOBAL_RADAR_W * GLOBAL_RADAR_H * 4];
    let lookup = |tx: u32, ty: u32| -> Option<&DecodedRadarTile> {
        if tx < 4 && ty < 4 {
            decoded[(ty * 4 + tx) as usize].as_ref()
        } else {
            None
        }
    };

    for py in 0..GLOBAL_RADAR_H {
        let lat = 90.0 - ((py as f64 + 0.5) / GLOBAL_RADAR_H as f64) * 180.0;
        if lat.abs() > 85.0 {
            continue;
        }
        for px in 0..GLOBAL_RADAR_W {
            let lon = -180.0 + ((px as f64 + 0.5) / GLOBAL_RADAR_W as f64) * 360.0;
            let (fx, fy) = lat_lon_to_mercator_tile_f(lat, lon, 2);
            let p = sample_decoded_grid_bilinear(fx, fy, 4, tile_size, &lookup);
            if p[3] > 2 {
                let idx = (py * GLOBAL_RADAR_W + px) * 4;
                out[idx..idx + 4].copy_from_slice(&p);
            }
        }
    }
    out
}

/// Bilinearly reproject a `3x3` local grid of RainViewer tiles at zoom `z` (`z=5..7`) centered on
/// `(center_tx, center_ty)` into a sharp `768×768` equirectangular packed scalar radar patch.
pub fn reproject_rainviewer_local(
    z: u32,
    center_tx: u32,
    center_ty: u32,
    tiles: &[(u32, u32, Vec<u8>)],
    radar_time: i64,
    prev_version: u64,
) -> LocalRadarPatch {
    let n = 1u32 << z;
    let min_tx = center_tx as i32 - 1;
    let min_ty = (center_ty as i32 - 1).clamp(0, (n.saturating_sub(3)) as i32);
    let max_ty = min_ty + 3;

    let min_lon = (min_tx as f64 / n as f64) * 360.0 - 180.0;
    let max_lon = ((min_tx + 3) as f64 / n as f64) * 360.0 - 180.0;
    let max_lat = mercator_tile_y_to_lat_deg(min_ty as f64, z);
    let min_lat = mercator_tile_y_to_lat_deg(max_ty as f64, z);

    let mut decoded: Vec<(u32, u32, DecodedRadarTile)> = Vec::with_capacity(9);
    let mut tile_size = 512usize;
    for (tx, ty, bytes) in tiles {
        if let Some(t) = DecodedRadarTile::from_png_bytes(bytes) {
            tile_size = t.w.max(64);
            decoded.push((*tx, *ty, t));
        }
    }

    let lookup = |tx: u32, ty: u32| -> Option<&DecodedRadarTile> {
        decoded
            .iter()
            .find(|(x, y, _)| *x == tx && *y == ty)
            .map(|(_, _, t)| t)
    };

    let mut out = vec![0u8; LOCAL_RADAR_W * LOCAL_RADAR_H * 4];
    for py in 0..LOCAL_RADAR_H {
        let lat = max_lat - ((py as f64 + 0.5) / LOCAL_RADAR_H as f64) * (max_lat - min_lat);
        for px in 0..LOCAL_RADAR_W {
            let lon = min_lon + ((px as f64 + 0.5) / LOCAL_RADAR_W as f64) * (max_lon - min_lon);
            let lon_wrapped = ((lon + 180.0).rem_euclid(360.0)) - 180.0;
            let (fx, fy) = lat_lon_to_mercator_tile_f(lat, lon_wrapped, z);
            let p = sample_decoded_grid_bilinear(fx, fy, n, tile_size, &lookup);
            if p[3] > 2 {
                let idx = (py * LOCAL_RADAR_W + px) * 4;
                out[idx..idx + 4].copy_from_slice(&p);
            }
        }
    }

    LocalRadarPatch {
        rgba: out,
        bounds: [min_lat as f32, max_lat as f32, min_lon as f32, max_lon as f32],
        zoom: z,
        radar_time,
        version: prev_version.wrapping_add(1),
        valid: !decoded.is_empty(),
    }
}

/// Backward-compatible wrapper for `z=5` local radar reprojection.
pub fn reproject_rainviewer_z5_local(
    center_tx: u32,
    center_ty: u32,
    tiles: &[(u32, u32, Vec<u8>)],
    prev_version: u64,
) -> LocalRadarPatch {
    reproject_rainviewer_local(5, center_tx, center_ty, tiles, 0, prev_version)
}

// ============================================================================
// ZOOM-ADAPTIVE CITY & LOCAL-AREA WEATHER GAZETTEER + BATCH PARSER
// ============================================================================

/// Curated global & regional cities (~155) for crisp mid-zoom weather badges (`IMG_1818.png` style).
pub const WORLD_WEATHER_CITIES: &[(&str, f64, f64)] = &[
    // United Kingdom & Ireland (dense regional coverage)
    ("London", 51.507, -0.128), ("Sheffield", 53.381, -1.470), ("Leeds", 53.801, -1.549),
    ("Manchester", 53.481, -2.243), ("Birmingham", 52.486, -1.890), ("Liverpool", 53.408, -2.992),
    ("Nottingham", 52.955, -1.158), ("Newcastle", 54.978, -1.618), ("Edinburgh", 55.953, -3.188),
    ("Glasgow", 55.864, -4.252), ("Bristol", 51.454, -2.588), ("Cardiff", 51.482, -3.179),
    ("Belfast", 54.597, -5.930), ("Dublin", 53.350, -6.260), ("York", 53.960, -1.087),
    ("Middlesbrough", 54.574, -1.235), ("Durham", 54.775, -1.585), ("Harrogate", 53.992, -1.542),
    ("Blackburn", 53.749, -2.482), ("Chester", 53.193, -2.893), ("Stoke-on-Trent", 53.003, -2.179),
    ("Leicester", 52.637, -1.139), ("Lincoln", 53.231, -0.541), ("Peterborough", 52.570, -0.241),
    ("Cambridge", 52.205, 0.122), ("Oxford", 51.752, -1.258), ("Milton Keynes", 52.041, -0.759),
    ("Northampton", 52.241, -0.903), ("Southampton", 50.910, -1.404), ("Brighton", 50.823, -0.137),
    ("Norwich", 52.631, 1.297), ("Plymouth", 50.376, -4.143), ("Aberdeen", 57.150, -2.094),
    ("Inverness", 57.478, -4.225), ("Cork", 51.898, -8.476),
    // Continental Europe
    ("Paris", 48.857, 2.352), ("Lyon", 45.764, 4.836), ("Marseille", 43.296, 5.370),
    ("Bordeaux", 44.838, -0.579), ("Brussels", 50.850, 4.352), ("Amsterdam", 52.368, 4.904),
    ("Berlin", 52.520, 13.405), ("Munich", 48.135, 11.582), ("Frankfurt", 50.111, 8.682),
    ("Hamburg", 53.551, 9.994), ("Zurich", 47.377, 8.542), ("Vienna", 48.208, 16.374),
    ("Madrid", 40.417, -3.704), ("Barcelona", 41.387, 2.169), ("Lisbon", 38.722, -9.139),
    ("Rome", 41.903, 12.496), ("Milan", 45.464, 9.190), ("Naples", 40.852, 14.268),
    ("Athens", 37.984, 23.728), ("Istanbul", 41.008, 28.978), ("Prague", 50.076, 14.438),
    ("Warsaw", 52.230, 21.012), ("Budapest", 47.498, 19.040), ("Bucharest", 44.427, 26.103),
    ("Kyiv", 50.450, 30.523), ("Copenhagen", 55.676, 12.568), ("Oslo", 59.914, 10.752),
    ("Stockholm", 59.329, 18.069), ("Helsinki", 60.170, 24.938), ("Reykjavik", 64.147, -21.943),
    ("Moscow", 55.756, 37.617), ("St Petersburg", 59.934, 30.335),
    // North America
    ("New York", 40.713, -74.006), ("Boston", 42.360, -71.059), ("Washington DC", 38.907, -77.037),
    ("Miami", 25.762, -80.192), ("Atlanta", 33.749, -84.388), ("Chicago", 41.878, -87.630),
    ("Detroit", 42.331, -83.046), ("Minneapolis", 44.978, -93.265), ("Dallas", 32.777, -96.797),
    ("Houston", 29.760, -95.370), ("Denver", 39.739, -104.990), ("Phoenix", 33.448, -112.074),
    ("Los Angeles", 34.052, -118.244), ("San Francisco", 37.775, -122.419), ("Seattle", 47.606, -122.332),
    ("Las Vegas", 36.169, -115.140), ("Anchorage", 61.218, -149.900), ("Honolulu", 21.307, -157.858),
    ("Toronto", 43.653, -79.383), ("Montreal", 45.502, -73.567), ("Vancouver", 49.283, -123.121),
    ("Calgary", 51.045, -114.072), ("Mexico City", 19.433, -99.133), ("Guadalajara", 20.660, -103.350),
    ("Havana", 23.114, -82.367), ("Panama City", 8.982, -79.519),
    // South America
    ("Bogota", 4.711, -74.072), ("Medellin", 6.244, -75.581), ("Lima", -12.046, -77.043),
    ("Santiago", -33.449, -70.669), ("Buenos Aires", -34.604, -58.382), ("Cordoba", -31.420, -64.189),
    ("Mendoza", -32.890, -68.845), ("Ushuaia", -54.802, -68.303), ("Montevideo", -34.901, -56.165),
    ("Asuncion", -25.264, -57.576), ("La Paz", -16.490, -68.119), ("Sao Paulo", -23.551, -46.633),
    ("Rio de Janeiro", -22.907, -43.173), ("Brasilia", -15.794, -47.883), ("Manaus", -3.119, -60.022),
    ("Salvador", -12.971, -38.501), ("Recife", -8.048, -34.877), ("Fortaleza", -3.732, -38.527),
    ("Caracas", 10.481, -66.904), ("Quito", -0.181, -78.468), ("Guayaquil", -2.171, -79.922),
    // Middle East & Africa (dense pan-continental coverage)
    ("Cairo", 30.044, 31.236), ("Alexandria", 31.200, 29.919), ("Casablanca", 33.573, -7.590),
    ("Algiers", 36.754, 3.059), ("Tunis", 36.807, 10.182), ("Tripoli", 32.887, 13.191),
    ("Dakar", 14.717, -17.468), ("Bamako", 12.639, -8.003), ("Abidjan", 5.360, -4.008),
    ("Lagos", 6.524, 3.379), ("Abuja", 9.077, 7.399), ("Accra", 5.604, -0.187),
    ("Douala", 4.051, 9.768), ("Kinshasa", -4.442, 15.266), ("Luanda", -8.839, 13.289),
    ("Nairobi", -1.292, 36.822), ("Kampala", 0.348, 32.583), ("Dar es Salaam", -6.792, 39.208),
    ("Addis Ababa", 9.032, 38.747), ("Khartoum", 15.501, 32.560), ("Kigali", -1.944, 30.062),
    ("Antananarivo", -18.879, 47.508), ("Port Louis", -20.161, 57.501), ("Harare", -17.825, 31.034),
    ("Lusaka", -15.388, 28.323), ("Maputo", -25.969, 32.573), ("Windhoek", -22.561, 17.066),
    ("Johannesburg", -26.204, 28.047), ("Durban", -29.859, 31.022), ("Cape Town", -33.925, 18.424),
    ("Riyadh", 24.714, 46.675), ("Jeddah", 21.486, 39.193), ("Dubai", 25.205, 55.271),
    ("Muscat", 23.588, 58.383), ("Doha", 25.285, 51.531), ("Kuwait City", 29.376, 47.977),
    ("Amman", 31.954, 35.911), ("Tel Aviv", 32.085, 34.782), ("Beirut", 33.894, 35.502),
    ("Tehran", 35.689, 51.389), ("Baghdad", 33.315, 44.366), ("Baku", 40.409, 49.867),
    ("Tbilisi", 41.715, 44.827), ("Tashkent", 41.299, 69.240), ("Astana", 51.169, 71.449),
    ("Kabul", 34.555, 69.208), ("Yekaterinburg", 56.839, 60.606), ("Krasnoyarsk", 56.015, 92.893),
    ("Irkutsk", 52.287, 104.305), ("Yakutsk", 62.035, 129.675), ("Khabarovsk", 48.480, 135.072),
    // Asia & Oceania
    ("Mumbai", 19.076, 72.878), ("Delhi", 28.614, 77.209), ("Bengaluru", 12.972, 77.595),
    ("Chennai", 13.083, 80.271), ("Hyderabad", 17.385, 78.487), ("Kolkata", 22.573, 88.364),
    ("Colombo", 6.927, 79.861), ("Kathmandu", 27.717, 85.324), ("Lahore", 31.520, 74.359),
    ("Karachi", 24.861, 67.001), ("Dhaka", 23.810, 90.413), ("Yangon", 16.841, 96.174),
    ("Bangkok", 13.756, 100.502), ("Singapore", 1.352, 103.820), ("Kuala Lumpur", 3.139, 101.687),
    ("Jakarta", -6.209, 106.846), ("Surabaya", -7.258, 112.752), ("Denpasar", -8.671, 115.213),
    ("Manila", 14.600, 120.984), ("Cebu", 10.316, 123.885), ("Ho Chi Minh", 10.823, 106.630),
    ("Hanoi", 21.029, 105.854), ("Hong Kong", 22.319, 114.169), ("Taipei", 25.033, 121.565),
    ("Shanghai", 31.230, 121.474), ("Beijing", 39.904, 116.407), ("Shenzhen", 22.543, 114.058),
    ("Guangzhou", 23.129, 113.264), ("Chengdu", 30.573, 104.067), ("Wuhan", 30.593, 114.305),
    ("Xi'an", 34.342, 108.940), ("Urumqi", 43.826, 87.617), ("Harbin", 45.803, 126.535),
    ("Seoul", 37.567, 126.978), ("Busan", 35.180, 129.076), ("Tokyo", 35.676, 139.650),
    ("Osaka", 34.694, 135.502), ("Fukuoka", 33.590, 130.402), ("Sapporo", 43.062, 141.354),
    ("Ulaanbaatar", 47.886, 106.906), ("Almaty", 43.222, 76.851), ("Novosibirsk", 55.008, 82.936),
    ("Vladivostok", 43.116, 131.885), ("Perth", -31.951, 115.861), ("Adelaide", -34.929, 138.601),
    ("Darwin", -12.463, 130.846), ("Sydney", -33.869, 151.209), ("Melbourne", -37.814, 144.963),
    ("Brisbane", -27.470, 153.025), ("Cairns", -16.919, 145.778), ("Auckland", -36.849, 174.763),
    ("Wellington", -41.287, 174.776), ("Christchurch", -43.532, 172.636), ("Suva", -18.142, 178.441),
    ("Port Moresby", -9.444, 147.180), ("Papeete", -17.552, -149.558),
    // Extra Canada & Arctic/Atlantic
    ("Ottawa", 45.422, -75.697), ("Winnipeg", 49.895, -97.138), ("Edmonton", 53.546, -113.494),
    ("Halifax", 44.649, -63.575), ("Yellowknife", 62.454, -114.372), ("Nuuk", 64.181, -51.722),
    ("Tromso", 69.649, 18.955), ("Murmansk", 68.959, 33.083),
];

/// Pick up to `max_count` cities near `(center_lat, center_lon)` scaled to camera altitude.
pub fn select_visible_cities(
    center_lat: f64,
    center_lon: f64,
    alt_km: f64,
    max_count: usize,
) -> Vec<(String, f64, f64)> {
    let half_span_deg = (alt_km / 220.0).clamp(2.0, 42.0);
    let cos_lat = center_lat.to_radians().cos().abs().max(0.25);
    let mut scored: Vec<(f64, &str, f64, f64)> = WORLD_WEATHER_CITIES
        .iter()
        .filter_map(|&(name, lat, lon)| {
            let dlat = lat - center_lat;
            let mut dlon = lon - center_lon;
            if dlon > 180.0 { dlon -= 360.0; }
            if dlon < -180.0 { dlon += 360.0; }
            if dlat.abs() <= half_span_deg && (dlon * cos_lat).abs() <= half_span_deg * 1.45 {
                let d2 = dlat * dlat + (dlon * cos_lat) * (dlon * cos_lat);
                Some((d2, name, lat, lon))
            } else {
                None
            }
        })
        .collect();
    scored.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    scored
        .into_iter()
        .take(max_count)
        .map(|(_, n, la, lo)| (n.to_string(), la, lo))
        .collect()
}

pub fn open_meteo_batch_url_with_relay(
    coords: &[(String, f64, f64)],
    relay: Option<&str>,
) -> String {
    if let Some(r) = relay {
        let lats: Vec<String> = coords.iter().map(|c| format!("{:.2}", c.1)).collect();
        let lons: Vec<String> = coords.iter().map(|c| format!("{:.2}", c.2)).collect();
        format!(
            "{}/api/weather/batch?kind=wx&lats={}&lons={}",
            r.trim_end_matches('/'),
            lats.join(","),
            lons.join(",")
        )
    } else {
        open_meteo_batch_url(coords)
    }
}

pub fn open_meteo_aq_batch_url_with_relay(
    coords: &[(String, f64, f64)],
    relay: Option<&str>,
) -> String {
    if let Some(r) = relay {
        let lats: Vec<String> = coords.iter().map(|c| format!("{:.2}", c.1)).collect();
        let lons: Vec<String> = coords.iter().map(|c| format!("{:.2}", c.2)).collect();
        format!(
            "{}/api/weather/batch?kind=aq&lats={}&lons={}",
            r.trim_end_matches('/'),
            lats.join(","),
            lons.join(",")
        )
    } else {
        open_meteo_aq_batch_url(coords)
    }
}

pub fn open_meteo_batch_url(coords: &[(String, f64, f64)]) -> String {
    let lats: Vec<String> = coords.iter().map(|c| format!("{:.4}", c.1)).collect();
    let lons: Vec<String> = coords.iter().map(|c| format!("{:.4}", c.2)).collect();
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=temperature_2m,cloud_cover,precipitation,wind_speed_10m,wind_direction_10m,visibility,relative_humidity_2m&wind_speed_unit=ms&forecast_days=1",
        lats.join(","),
        lons.join(",")
    )
}

pub fn open_meteo_aq_batch_url(coords: &[(String, f64, f64)]) -> String {
    let lats: Vec<String> = coords.iter().map(|c| format!("{:.4}", c.1)).collect();
    let lons: Vec<String> = coords.iter().map(|c| format!("{:.4}", c.2)).collect();
    format!(
        "https://air-quality-api.open-meteo.com/v1/air-quality?latitude={}&longitude={}&current=us_aqi&forecast_days=1",
        lats.join(","),
        lons.join(",")
    )
}

/// Synthesize immediate zoomed-in regional weather badges from live METAR surface stations and
/// (when available) bilinear interpolation of the global atmospheric grid — zero Open-Meteo calls!
/// Ensures zooming in ALWAYS displays rich local telemetry even if Open-Meteo is rate-limited.
pub fn synthesize_regional_badges_fallback(
    center_lat: f64,
    center_lon: f64,
    alt_km: f64,
    stations: &[WeatherStation],
    global_grid: &GlobalWeatherGrid,
) -> Vec<RegionalWeatherPoint> {
    let half_span = (alt_km / 200.0).clamp(1.8, 36.0);
    let cos_c = center_lat.to_radians().cos().abs().max(0.25);
    let mut out = Vec::new();

    // 1. Live ground-truth METAR surface stations inside the visible region (zero API quota!)
    let mut nearby_metars: Vec<(f64, &WeatherStation)> = stations
        .iter()
        .filter(|s| s.temp_c.is_some() || s.wind_speed_kt.is_some())
        .filter_map(|s| {
            let dlat = s.lat_deg - center_lat;
            let mut dlon = s.lon_deg - center_lon;
            if dlon > 180.0 { dlon -= 360.0; }
            if dlon < -180.0 { dlon += 360.0; }
            if dlat.abs() <= half_span && (dlon * cos_c).abs() <= half_span * 1.5 {
                Some((dlat * dlat + (dlon * cos_c) * (dlon * cos_c), s))
            } else {
                None
            }
        })
        .collect();
    nearby_metars.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for (_, st) in nearby_metars.into_iter().take(24) {
        let short_name = st
            .name
            .split(&[',', '/', '('][..])
            .next()
            .unwrap_or(&st.icao_id)
            .trim()
            .to_string();
        let label = if short_name.len() >= 3 { short_name } else { st.icao_id.clone() };
        let vis_m = st.visibility_km.map(|km| km * 1000.0);
        out.push(RegionalWeatherPoint {
            name: label,
            lat_deg: st.lat_deg,
            lon_deg: st.lon_deg,
            tier: 1,
            temp_c: st.temp_c,
            wind_speed_mps: st.wind_speed_kt.map(|kt| kt * 0.514_444),
            wind_dir_deg: st.wind_dir_deg,
            us_aqi: if global_grid.valid {
                Some(global_grid.sample(st.lat_deg, st.lon_deg).us_aqi.round() as u16)
            } else {
                None
            },
            precip_mm: None,
            visibility_km: st.visibility_km,
            fog_density: fog_density_from_obs(vis_m, None),
            humidity_pct: None,
            cloud_cover_pct: None,
        });
    }

    // 2. Supplement with visible world cities sampled from global_grid if valid
    if global_grid.valid {
        for (name, lat, lon) in select_visible_cities(center_lat, center_lon, alt_km, 22) {
            if out.len() >= 30 {
                break;
            }
            if out.iter().any(|p| (p.lat_deg - lat).abs() < 0.35 && (p.lon_deg - lon).abs() < 0.35) {
                continue;
            }
            let s = global_grid.sample(lat, lon);
            let dir = (270.0 - s.wind_v_mps.atan2(s.wind_u_mps).to_degrees()).rem_euclid(360.0);
            out.push(RegionalWeatherPoint {
                name,
                lat_deg: lat,
                lon_deg: lon,
                tier: 1,
                temp_c: Some(s.temp_c),
                wind_speed_mps: Some(s.wind_speed_mps),
                wind_dir_deg: Some(dir),
                us_aqi: Some(s.us_aqi.round() as u16),
                precip_mm: Some(s.precip_mm),
                visibility_km: Some(s.visibility_m / 1000.0),
                fog_density: s.fog_density,
                humidity_pct: Some(s.humidity_pct),
                cloud_cover_pct: Some(s.cloud_cover),
            });
        }
    }
    out
}

/// Parse Open-Meteo multi-coordinate (or single-coordinate) batch Forecast + AQI JSON into `RegionalWeatherPoint`s.
pub fn parse_open_meteo_batch(
    coords: &[(String, f64, f64)],
    tier: u8,
    wx_json: &str,
    aq_json: Option<&str>,
) -> Vec<RegionalWeatherPoint> {
    let wx_root: Value = match serde_json::from_str(wx_json) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let wx_items: Vec<&Value> = if let Some(arr) = wx_root.as_array() {
        arr.iter().collect()
    } else if wx_root.is_object() {
        vec![&wx_root]
    } else {
        return Vec::new();
    };

    let aq_root: Option<Value> = aq_json.and_then(|s| serde_json::from_str(s).ok());
    let aq_items: Vec<&Value> = match aq_root.as_ref() {
        Some(Value::Array(arr)) => arr.iter().collect(),
        Some(v) if v.is_object() => vec![v],
        _ => Vec::new(),
    };

    let mut out = Vec::with_capacity(coords.len());
    for (i, (name, lat, lon)) in coords.iter().enumerate() {
        let Some(item) = wx_items.get(i) else { break };
        let Some(cur) = item.get("current") else { continue };
        let f = |k: &str| cur.get(k).and_then(|v| v.as_f64()).map(|x| x as f32);
        let vis_m = f("visibility");
        let hum = f("relative_humidity_2m");
        let aqi = aq_items
            .get(i)
            .and_then(|v| v.get("current"))
            .and_then(|c| c.get("us_aqi"))
            .and_then(|v| v.as_u64())
            .map(|n| n as u16);

        out.push(RegionalWeatherPoint {
            name: name.clone(),
            lat_deg: *lat,
            lon_deg: *lon,
            tier,
            temp_c: f("temperature_2m"),
            wind_speed_mps: f("wind_speed_10m"),
            wind_dir_deg: f("wind_direction_10m"),
            us_aqi: aqi,
            precip_mm: f("precipitation"),
            visibility_km: vis_m.map(|m| m / 1000.0),
            fog_density: fog_density_from_obs(vis_m, hum),
            humidity_pct: hum,
            cloud_cover_pct: f("cloud_cover"),
        });
    }
    out
}

/// Extract distinct local neighborhoods, districts, suburbs, and towns from Photon reverse-geocode GeoJSON
/// (e.g. `"Parson Cross"`, `"Hillsborough"`, `"Chaucer"`, `"Rotherham"`).
pub fn parse_photon_local_places(json: &str) -> Vec<(String, f64, f64)> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(feats) = root.get("features").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for feat in feats {
        let Some(coords) = feat
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(|c| c.as_array())
        else {
            continue;
        };
        if coords.len() < 2 {
            continue;
        }
        let (Some(lon), Some(lat)) = (coords[0].as_f64(), coords[1].as_f64()) else {
            continue;
        };
        let Some(props) = feat.get("properties") else {
            continue;
        };
        // Prefer district / locality / city / county / name for local weather areas
        let candidate = props
            .get("district")
            .and_then(|v| v.as_str())
            .or_else(|| props.get("locality").and_then(|v| v.as_str()))
            .or_else(|| props.get("city").and_then(|v| v.as_str()))
            .or_else(|| props.get("name").and_then(|v| v.as_str()))
            .map(str::trim)
            .unwrap_or("");
        if candidate.is_empty() || out.iter().any(|(n, _, _): &(String, f64, f64)| n.eq_ignore_ascii_case(candidate)) {
            continue;
        }
        out.push((candidate.to_string(), lat, lon));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_multiple_weather_providers_with_spread_and_confidence() {
        let s1 = ProviderSample {
            provider: "ECMWF HRES 9km".into(),
            is_local_obs: false,
            weight: 1.35,
            source_group: "ecmwf".into(),
            distance_km: None,
            age_mins: None,
            elevation_m: Some(25.0),
            temp_c: Some(12.0),
            feels_like_c: Some(10.5),
            dewpoint_c: Some(7.2),
            humidity_pct: Some(72.0),
            pressure_hpa: Some(1014.0),
            wind_speed_mps: Some(5.0),
            wind_gust_mps: Some(8.0),
            wind_dir_deg: Some(350.0),
            cloud_cover_pct: Some(60.0),
            precip_mm_h: Some(0.0),
            precip_is_forecast: false,
            visibility_km: Some(24.0),
            visibility_capped: false,
            condition: "Partly Cloudy".into(),
        };
        let s2 = ProviderSample {
            provider: "METAR EGLL (Local)".into(),
            is_local_obs: true,
            weight: 1.55,
            source_group: "obs_metar".into(),
            distance_km: Some(8.0),
            age_mins: Some(10.0),
            elevation_m: Some(25.0),
            temp_c: Some(13.0),
            feels_like_c: None,
            dewpoint_c: Some(8.0),
            humidity_pct: None,
            pressure_hpa: Some(1015.0),
            wind_speed_mps: Some(6.0),
            wind_gust_mps: None,
            wind_dir_deg: Some(10.0),
            cloud_cover_pct: Some(19.0),
            precip_mm_h: None,
            precip_is_forecast: false,
            visibility_km: Some(16.0),
            visibility_capped: true,
            condition: "Clear".into(),
        };
        let agg = aggregate_weather_samples(
            "London".into(),
            51.51,
            -0.13,
            vec![s1, s2],
            AirQualitySnapshot { us_aqi: Some(28), eu_aqi: Some(22), pm2_5: Some(6.4), pm10: Some(12.0), uv_index: Some(1.2), ..Default::default() },
            MarineWeatherSnapshot::default(),
            vec![],
        );
        // Fresh close METAR anchors current temp via OI increment blending (~12.6..12.9°C)
        assert!(agg.temp_c.unwrap() > 12.5 && agg.temp_c.unwrap() < 12.95, "got {:?}", agg.temp_c);
        assert!((agg.temp_spread_c.unwrap() - 0.5).abs() < 1e-4);
        // Vector average of 350° and 10° wraps cleanly near 0°/360°!
        let wd = agg.wind_dir_deg.unwrap();
        assert!(wd < 8.0 || wd > 352.0, "got {wd}");
        // Capped "10+" SM METAR visibility does not drag down 24 km model visibility
        assert!(agg.visibility_km.unwrap() >= 23.0, "got {:?}", agg.visibility_km);
        assert!(agg.confidence_pct >= 65);
    }

    #[test]
    fn parses_bulk_metar_csv_and_gfs_wire_roundtrip() {
        let csv = "raw_text,station_id,observation_time,latitude,longitude,temp_c,dewpoint_c,wind_dir_degrees,wind_speed_kt,wind_gust_kt,visibility_statute_mi,altim_in_hg,sea_level_pressure_mb,corrected,auto,auto_station,maintenance_indicator_on,no_signal,lightning_sensor_off,freezing_rain_sensor_off,present_weather_sensor_off,wx_string,sky_cover,cloud_base_ft_agl,sky_cover,cloud_base_ft_agl,sky_cover,cloud_base_ft_agl,sky_cover,cloud_base_ft_agl,flight_category,three_hr_pressure_tendency_mb,maxT_c,minT_c,maxT24hr_c,minT24hr_c,precip_in,pcp3hr_in,pcp6hr_in,pcp24hr_in,snow_in,vert_vis_ft,metar_type,elevation_m\n\
\"METAR EGCC 210020Z 22011KT 9999 BKN020 09/06 Q1014\",EGCC,2026-12-21T00:20:00Z,53.3537,-2.2750,9,6,220,11,,10+,29.94,1014.2,,,,,,,,,RA,BKN,2000,,,,,,,VFR,-1.2,,,,,0.04,,,,,,METAR,78\n";
        let sts = parse_avwx_metars_csv(csv);
        assert_eq!(sts.len(), 1);
        assert_eq!(sts[0].icao_id, "EGCC");
        assert!(sts[0].pressure_is_slp);
        assert!((sts[0].pressure_hpa.unwrap() - 1014.2).abs() < 0.05);
        assert_eq!(sts[0].elevation_m, Some(78.0));
        assert_eq!(sts[0].cloud_cover_pct, Some(75.0));
        assert!(sts[0].visibility_capped);

        // Verify regional HD selector picks UKMO UKV 2km for Sheffield!
        assert_eq!(regional_hd_model_for(53.3811, -1.4701).unwrap().0, "ukmo_seamless");
        assert_eq!(regional_hd_model_for(40.7128, -74.0060).unwrap().0, "gfs_hrrr");

        // Verify GFS compact binary wire codec roundtrip
        let mut sample_cells = vec![GridCell::default(); 36 * 18];
        sample_cells[0].temp_c = 15.5;
        sample_cells[0].pressure_msl_hpa = 1018.0;
        sample_cells[0].jet_u_250_mps = 48.0;
        let grid = GlobalWeatherGrid::from_high_res_cells(36, 18, sample_cells, "GFS-TEST".into(), 0);
        let wire = encode_gfs_grid_wire(&grid).expect("encode wire");
        let decoded = decode_gfs_grid_wire(&wire, 1).expect("decode wire");
        assert_eq!(decoded.grid_lon, 36);
        assert_eq!(decoded.grid_lat, 18);
        assert!((decoded.cells[0].temp_c - 15.5).abs() < 0.6);
        assert!((decoded.cells[0].pressure_msl_hpa - 1018.0).abs() < 1.0);
        assert!((decoded.cells[0].jet_u_250_mps - 48.0).abs() < 1.5);
    }

    #[test]
    fn parses_avwx_metar_and_brightsky() {
        let metar = r#"[{"icaoId":"EGLL","name":"London Heathrow","lat":51.4775,"lon":-0.4614,"temp":8,"dewp":7,"wdir":70,"wspd":7,"visib":"10+","altim":1012.5,"fltCat":"VFR","rawOb":"EGLL 191950Z 07007KT 9999 FEW025 08/07 Q1012"}]"#;
        let sts = parse_avwx_metars(metar);
        assert_eq!(sts.len(), 1);
        assert_eq!(sts[0].icao_id, "EGLL");
        assert_eq!(sts[0].temp_c, Some(8.0));
        assert_eq!(sts[0].flight_cat, "VFR");

        let bs = r#"{"weather":{"temperature":6.4,"dew_point":3.9,"relative_humidity":84,"pressure_msl":1018.2,"wind_speed_10":14.4,"wind_direction_10":240,"cloud_cover":88,"condition":"dry","visibility":12000}}"#;
        let sample = parse_brightsky_dwd(bs).unwrap();
        assert!(sample.is_local_obs);
        assert_eq!(sample.temp_c, Some(6.4));
        assert!((sample.wind_speed_mps.unwrap() - 4.0).abs() < 0.01);
    }

    #[test]
    fn parses_rainviewer_mercator_batch_weather_and_local_places() {
        let rv = r#"{"host":"https://tilecache.rainviewer.com","radar":{"past":[{"time":1700,"path":"/v2/radar/abc"}]}}"#;
        let (host, path, ts) = parse_rainviewer_latest_radar(rv).unwrap();
        assert_eq!(host, "https://tilecache.rainviewer.com");
        assert_eq!(path, "/v2/radar/abc");
        assert_eq!(ts, 1700);

        let (tx, ty) = lat_lon_to_mercator_tile_f(53.381, -1.470, 5);
        assert!((tx - 15.869).abs() < 0.05);
        let lat_back = mercator_tile_y_to_lat_deg(ty, 5);
        assert!((lat_back - 53.381).abs() < 1e-4);

        let cities = select_visible_cities(53.381, -1.470, 900.0, 8);
        assert!(cities.iter().any(|c| c.0 == "Sheffield"));
        assert!(cities.iter().any(|c| c.0 == "Leeds"));

        let wx = r#"[{"current":{"temperature_2m":5.2,"cloud_cover":80,"precipitation":0.4,"wind_speed_10m":6.0,"wind_direction_10m":210,"visibility":3000,"relative_humidity_2m":93}}]"#;
        let aq = r#"[{"current":{"us_aqi":24}}]"#;
        let pts = parse_open_meteo_batch(&[("Sheffield".into(), 53.381, -1.470)], 1, wx, Some(aq));
        assert_eq!(pts.len(), 1);
        assert_eq!(pts[0].temp_c, Some(5.2));
        assert_eq!(pts[0].us_aqi, Some(24));
        assert!(pts[0].fog_density > 0.5);

        let photon = r#"{"features":[{"geometry":{"coordinates":[-1.482,53.428]},"properties":{"district":"Parson Cross","locality":"Chaucer","name":"Deerlands Close"}}]}"#;
        let places = parse_photon_local_places(photon);
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].0, "Parson Cross");
    }

    #[test]
    fn decodes_rainviewer_universal_blue_monotonically_without_beige_edge_fringe() {
        // Trace beige drizzle edge pixel MUST decode to low dBZ (never heavy red!)
        let (dbz_trace, snow_trace, cov_trace) = decode_rainviewer_universal_blue(218, 204, 147, 180);
        assert!(dbz_trace < 0.16, "beige drizzle must be low dBZ, got {dbz_trace}");
        assert_eq!(snow_trace, 0.0);
        assert!(cov_trace > 0.1 && cov_trace < 0.6);

        // Light sky-blue rain
        let (dbz_light, _, _) = decode_rainviewer_universal_blue(136, 221, 238, 255);
        // Moderate cerulean/deep blue rain
        let (dbz_mod, _, _) = decode_rainviewer_universal_blue(0, 119, 170, 255);
        // Heavy yellow rain
        let (dbz_heavy, _, _) = decode_rainviewer_universal_blue(255, 224, 0, 255);
        // Severe red core
        let (dbz_sev, _, _) = decode_rainviewer_universal_blue(217, 27, 0, 255);

        assert!(dbz_trace < dbz_light);
        assert!(dbz_light < dbz_mod);
        assert!(dbz_mod < dbz_heavy);
        assert!(dbz_heavy < dbz_sev);
        assert!(dbz_sev > 0.75);

        // Adaptive zoom tiers
        assert_eq!(local_radar_zoom_for_altitude(1800.0), 5);
        assert_eq!(local_radar_zoom_for_altitude(800.0), 6);
        assert_eq!(local_radar_zoom_for_altitude(200.0), 7);

        // NASA GIBS IMERG monotonic rain rate decoding
        let im_light = decode_gibs_imerg_pixel(129, 217, 236, 255);
        let im_mod = decode_gibs_imerg_pixel(45, 184, 0, 255);
        let im_heavy = decode_gibs_imerg_pixel(255, 185, 4, 255);
        let im_core = decode_gibs_imerg_pixel(255, 13, 13, 255);
        assert!(im_light > 0.1 && im_light < im_mod);
        assert!(im_mod < im_heavy && im_heavy < im_core);
        assert_eq!(decode_gibs_imerg_pixel(0, 0, 0, 0), 0.0);

        // Timeline parsing (past + nowcast)
        let tl_json = r#"{"host":"https://tilecache.rainviewer.com","radar":{"past":[{"time":100,"path":"/p1"},{"time":200,"path":"/p2"}],"nowcast":[{"time":300,"path":"/n1"}]}}"#;
        let (host, frames) = parse_rainviewer_radar_timeline(tl_json).unwrap();
        assert_eq!(host, "https://tilecache.rainviewer.com");
        assert_eq!(frames.len(), 3);
        assert!(!frames[0].is_nowcast && !frames[1].is_nowcast && frames[2].is_nowcast);
    }

    #[test]
    fn regional_wind_grid_samples_bilinearly_and_feathers_at_edges() {
        let (min_lat, max_lat, min_lon, max_lon, lats, lons) =
            RegionalWindGrid::build_grid_coords(53.0, -1.5, 900.0);
        assert_eq!(lats.len(), REGIONAL_WIND_N * REGIONAL_WIND_N);
        assert_eq!(lons.len(), REGIONAL_WIND_N * REGIONAL_WIND_N);
        let grid = RegionalWindGrid {
            min_lat,
            max_lat,
            min_lon,
            max_lon,
            uv_mps: vec![(10.0, 5.0); REGIONAL_WIND_N * REGIONAL_WIND_N],
            valid: true,
        };
        // Center sample has full blend = 1.0
        let (u, v, b_center) = grid.sample_with_blend(53.0, -1.5).unwrap();
        assert!((u - 10.0).abs() < 1e-4 && (v - 5.0).abs() < 1e-4);
        assert!((b_center - 1.0).abs() < 1e-4);
        // Very near edge smoothly feathers toward 0.0
        let (_, _, b_edge) = grid.sample_with_blend(min_lat + 0.01, -1.5).unwrap();
        assert!(b_edge < 0.25);
        // Outside returns None
        assert!(grid.sample_with_blend(min_lat - 1.0, -1.5).is_none());
    }
}
