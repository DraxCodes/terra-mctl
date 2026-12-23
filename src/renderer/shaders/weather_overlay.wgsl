// TERRA-MCTL Global-to-Hyperlocal GPU Atmospheric & Doppler Radar Overlay
// Renders live RainViewer Doppler radar (global z=2 + zoom-in z=5 high-res patch),
// Open-Meteo multi-layer cloud cover, fog/low-visibility density, and optional Temp/AQI/Wind heatmaps.

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,      // w = camera distance
    camera_right: vec4<f32>,    // w = morph
    camera_up: vec4<f32>,       // w = time_sec
    sun_dir: vec4<f32>,
    viewport: vec4<f32>,        // xy = width, height, z = theme_id
    fx_params: vec4<f32>,
};

struct WeatherUniforms {
    /// x = radar_on, y = clouds_on, z = fog_on, w = heatmap_mode (0=off,1=temp,2=aqi,3=wind)
    flags: vec4<f32>,
    /// Local z=5..7 radar patch bounds: [min_lat, max_lat, min_lon, max_lon] in degrees
    local_bounds: vec4<f32>,
    /// x = local_radar_blend (0..1 smooth altitude fade), y = grid_valid, z = global_radar_valid, w = zoom_01
    status: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: FrameUniforms;

@group(1) @binding(0)
var<uniform> wx: WeatherUniforms;
@group(1) @binding(1)
var atmos_tex: texture_2d<f32>;
@group(1) @binding(2)
var aux_tex: texture_2d<f32>;
@group(1) @binding(3)
var global_radar_tex: texture_2d<f32>;
@group(1) @binding(4)
var local_radar_tex: texture_2d<f32>;
@group(1) @binding(5)
var wx_sampler: sampler;
@group(1) @binding(6)
var global_sat_tex: texture_2d<f32>;

struct SurfaceIn {
    @location(0) pos_globe: vec3<f32>,
    @location(1) normal_globe: vec3<f32>,
    @location(2) pos_flat: vec2<f32>,
    @location(3) lon_lat: vec2<f32>,
    @location(4) surface_kind: f32,
};

struct WeatherOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) lon_lat: vec2<f32>,
    @location(1) world_pos: vec3<f32>,
    @location(2) normal_globe: vec3<f32>,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn hex_rgb(r: f32, g: f32, b: f32) -> vec3<f32> {
    return srgb_to_linear(vec3<f32>(r, g, b) / 255.0);
}

fn hash21(p: vec2<f32>) -> f32 {
    let p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    let d = dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * d);
}

fn noise2d(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u2 = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u2.x), mix(c, d, u2.x), u2.y);
}

fn fbm3(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.52;
    var q = p;
    for (var i = 0; i < 3; i = i + 1) {
        v += a * noise2d(q);
        q = q * 2.07 + vec2<f32>(17.3, 9.1);
        a *= 0.48;
    }
    return v;
}

fn temp_ramp(t01: f32) -> vec3<f32> {
    // t01 maps [-40C .. +45C]
    let c0 = hex_rgb(98.0, 62.0, 210.0);   // -40C deep polar violet
    let c1 = hex_rgb(48.0, 134.0, 255.0);  // -10C cold blue
    let c2 = hex_rgb(56.0, 224.0, 232.0);  // 0C freezing cyan
    let c3 = hex_rgb(64.0, 232.0, 138.0);  // 14C mild emerald
    let c4 = hex_rgb(255.0, 198.0, 64.0);  // 26C warm gold
    let c5 = hex_rgb(255.0, 74.0, 74.0);   // 40C+ extreme crimson
    if (t01 < 0.30) { return mix(c0, c1, t01 / 0.30); }
    if (t01 < 0.47) { return mix(c1, c2, (t01 - 0.30) / 0.17); }
    if (t01 < 0.64) { return mix(c2, c3, (t01 - 0.47) / 0.17); }
    if (t01 < 0.80) { return mix(c3, c4, (t01 - 0.64) / 0.16); }
    return mix(c4, c5, clamp((t01 - 0.80) / 0.20, 0.0, 1.0));
}

fn aqi_ramp(a01: f32) -> vec3<f32> {
    // a01 maps [0 .. 300 US AQI]
    let c0 = hex_rgb(48.0, 224.0, 132.0);  // 0-50 Good
    let c1 = hex_rgb(245.0, 218.0, 72.0);  // 50-100 Moderate
    let c2 = hex_rgb(255.0, 138.0, 48.0);  // 100-150 USG
    let c3 = hex_rgb(248.0, 62.0, 82.0);   // 150-200 Unhealthy
    let c4 = hex_rgb(184.0, 78.0, 255.0);  // 200+ Very Unhealthy/Hazardous
    if (a01 < 0.18) { return mix(c0, c1, a01 / 0.18); }
    if (a01 < 0.35) { return mix(c1, c2, (a01 - 0.18) / 0.17); }
    if (a01 < 0.55) { return mix(c2, c3, (a01 - 0.35) / 0.20); }
    return mix(c3, c4, clamp((a01 - 0.55) / 0.45, 0.0, 1.0));
}

fn wind_ramp(w01: f32) -> vec3<f32> {
    let c0 = hex_rgb(26.0, 128.0, 162.0);
    let c1 = hex_rgb(56.0, 222.0, 240.0);
    let c2 = hex_rgb(104.0, 138.0, 255.0);
    let c3 = hex_rgb(236.0, 84.0, 212.0);
    let c4 = hex_rgb(255.0, 198.0, 72.0);
    if (w01 < 0.25) { return mix(c0, c1, w01 / 0.25); }
    if (w01 < 0.52) { return mix(c1, c2, (w01 - 0.25) / 0.27); }
    if (w01 < 0.78) { return mix(c2, c3, (w01 - 0.52) / 0.26); }
    return mix(c3, c4, clamp((w01 - 0.78) / 0.22, 0.0, 1.0));
}

/// Stylize a packed scalar Doppler radar sample (R = monotonic dBZ_01, G = snow_01, A = coverage_01)
/// into crisp meteorological TERRA-MCTL tactical colors with ZERO edge-fringe artifacts.
fn stylize_radar_dbz(sample: vec4<f32>) -> vec4<f32> {
    let cov = sample.a;
    let dbz = sample.r;
    if (cov < 0.025 || dbz < 0.02) {
        return vec4<f32>(0.0);
    }
    let snow = sample.g;

    // Smooth monotonic meteorological Doppler palette:
    //   0.00..0.16 trace mist    (#52A6E8, low alpha)
    //   0.16..0.36 light rain    (#36A8FF cerulean)
    //   0.36..0.58 moderate rain (#2E6BFF -> #5852FF rich cobalt)
    //   0.58..0.76 heavy rain    (#FFB82E vivid amber-gold)
    //   0.76..0.92 storm core    (#F43454 intense crimson)
    //   0.92..1.00 extreme hail  (#FF7EE8 hot magenta-white)
    let c_trace = hex_rgb(76.0, 168.0, 236.0) * 0.62;
    let c_light = hex_rgb(54.0, 174.0, 255.0) * 0.76;
    let c_mod   = hex_rgb(48.0, 102.0, 255.0) * 0.86;
    let c_heavy = hex_rgb(255.0, 186.0, 44.0) * 0.98;
    let c_core  = hex_rgb(244.0, 46.0, 76.0) * 1.06;
    let c_hail  = hex_rgb(255.0, 134.0, 236.0) * 1.12;

    var col = c_trace;
    if (dbz < 0.16) {
        col = mix(c_trace, c_light, smoothstep(0.03, 0.16, dbz));
    } else if (dbz < 0.36) {
        col = mix(c_light, c_mod, (dbz - 0.16) / 0.20);
    } else if (dbz < 0.58) {
        let t = (dbz - 0.36) / 0.22;
        let c_deep = hex_rgb(86.0, 78.0, 255.0) * 0.90;
        col = mix(c_mod, c_deep, smoothstep(0.0, 0.72, t));
        col = mix(col, c_heavy, smoothstep(0.72, 1.0, t));
    } else if (dbz < 0.76) {
        col = mix(c_heavy, c_core, smoothstep(0.0, 1.0, (dbz - 0.58) / 0.18));
    } else if (dbz < 0.92) {
        col = mix(c_core, c_hail, smoothstep(0.45, 1.0, (dbz - 0.76) / 0.16));
    } else {
        col = c_hail;
    }

    // Crisp glacial icy-cyan tint for snow / wintry mix
    if (snow > 0.15) {
        let c_snow = hex_rgb(164.0, 234.0, 255.0) * 0.82;
        col = mix(col, c_snow, smoothstep(0.15, 0.75, snow) * 0.82);
    }

    // Gently temper peak saturation (~15%) & edge alpha so coastlines, cities, and labels remain legible underneath
    let luma = dot(col, vec3<f32>(0.2126, 0.7152, 0.0722));
    col = mix(vec3<f32>(luma), col, 0.85) * 0.92;

    // Softly ramp alpha from delicate mist at trace drizzle up to readable storm cores (capped at 0.68)
    let edge_cov = smoothstep(0.025, 0.28, cov) * cov;
    let intensity_a = smoothstep(0.03, 0.26, dbz) * 0.28 + smoothstep(0.24, 0.84, dbz) * 0.24;
    let alpha = clamp(edge_cov * (0.22 + intensity_a), 0.0, 0.68);
    return vec4<f32>(col, alpha);
}

@vertex
fn vs_weather(in: SurfaceIn) -> WeatherOut {
    let morph = u.camera_right.w;
    // 6.7 km shell (0.00105 Earth radii): clears both the 3.2 km land mesh (0.00050) AND the
    // 1.9 km chord sagitta of the 128x64 ocean_vb mesh (0.00030) with zero z-fighting or parallax!
    let globe_pos = in.pos_globe + in.normal_globe * 0.00105;
    let flat_pos = vec3<f32>(in.pos_flat.x, in.pos_flat.y, 0.0011);
    let world = mix(globe_pos, flat_pos, morph);

    var out: WeatherOut;
    out.clip_pos = u.view_proj * vec4<f32>(world, 1.0);
    out.lon_lat = in.lon_lat;
    out.world_pos = world;
    out.normal_globe = in.normal_globe;
    return out;
}

@fragment
fn fs_weather(in: WeatherOut) -> @location(0) vec4<f32> {
    let radar_weight = clamp(wx.flags.x, 0.0, 1.0);
    let cloud_weight = clamp(wx.flags.y, 0.0, 1.0);
    let fog_weight = clamp(wx.flags.z, 0.0, 1.0);
    let radar_on = radar_weight > 0.01;
    let clouds_on = cloud_weight > 0.01;
    let fog_on = fog_weight > 0.01;
    let heatmap_mode = i32(wx.flags.w + 0.5);

    if (!radar_on && !clouds_on && !fog_on && heatmap_mode == 0) {
        discard;
    }

    // Softly dissolve weather shell right around the aircraft when flying through the cloud deck
    let cam_dist_km = length(u.camera_pos.xyz - in.world_pos) * 6378.137;
    let near_fade = select(1.0, smoothstep(1.5, 14.0, cam_dist_km), u.camera_right.w < 0.2);

    let theme = i32(u.viewport.z + 0.5);
    let time = u.camera_up.w;
    let lon = in.lon_lat.x;
    let lat = in.lon_lat.y;

    let uv = vec2<f32>(
        fract((lon + 180.0) / 360.0),
        clamp((90.0 - lat) / 180.0, 0.002, 0.998)
    );

    let atmos = textureSampleLevel(atmos_tex, wx_sampler, uv, 0.0);
    let aux = textureSampleLevel(aux_tex, wx_sampler, uv, 0.0);
    let sat = textureSampleLevel(global_sat_tex, wx_sampler, uv, 0.0);
    let grid_ok = wx.status.y > 0.5;

    var out_col = vec3<f32>(0.0);
    var out_a = 0.0;

    // 1. Optional Smooth Planetary Heatmap (Temperature / AQI / Wind Speed)
    if (grid_ok && heatmap_mode > 0) {
        var hcol = vec3<f32>(0.0);
        var ha = 0.0;
        if (heatmap_mode == 1) {
            hcol = temp_ramp(atmos.r);
            ha = 0.30;
        } else if (heatmap_mode == 2) {
            hcol = aqi_ramp(atmos.b);
            ha = mix(0.14, 0.44, smoothstep(0.12, 0.65, atmos.b));
        } else if (heatmap_mode == 3) {
            hcol = wind_ramp(aux.b);
            ha = mix(0.12, 0.38, smoothstep(0.10, 0.70, aux.b));
        }
        out_col = hcol;
        out_a = ha;
    }

    // 2. Live Global Cloud Coverage (Satellite IR / OWM clouds_new + Open-Meteo multi-layer clouds)
    // Works across the ENTIRE globe even if Open-Meteo is rate-limited whenever satellite/OWM clouds are loaded!
    let zoom_01 = clamp(wx.status.w, 0.0, 1.0);
    let sat_cloud = sat.a;
    if (clouds_on && (grid_ok || sat_cloud > 0.02)) {
        let om_cov = select(0.0, atmos.a, grid_ok);
        let clow = select(0.0, aux.a, grid_ok);
        let chigh = select(0.0, aux.g, grid_ok);
        let drift = vec2<f32>(time * 0.005, time * 0.0018);
        let n1 = fbm3(vec2<f32>(lon * 0.24, lat * 0.24) + drift);
        let n2 = fbm3(vec2<f32>(lon * 0.72, lat * 0.72) - drift * 1.35);
        let wispy = mix(n1, n2, 0.52);

        let om_mask = smoothstep(0.24, 0.92, om_cov * (0.48 + 0.84 * wispy));
        let sat_mask = smoothstep(0.06, 0.88, sat_cloud * (0.82 + 0.30 * n2));
        let cloud_mask = max(om_mask, sat_mask);
        let dense_boost = smoothstep(0.55, 0.95, max(max(clow, chigh * 0.85), sat.g)) * 0.08;
        let zoom_atten = mix(1.0, 0.54, smoothstep(0.35, 0.85, zoom_01));
        let radar_atten = select(1.0, 0.86, radar_on);
        let c_alpha = clamp((cloud_mask * 0.30 + dense_boost * cloud_mask) * zoom_atten * radar_atten, 0.0, 0.36) * cloud_weight * near_fade;

        var c_tint = hex_rgb(108.0, 186.0, 158.0) * 0.62; // MCTL Green crisp satellite mist
        if (theme == 1) { c_tint = hex_rgb(196.0, 146.0, 88.0) * 0.58; } // MCTL Amber
        else if (theme == 2) { c_tint = hex_rgb(68.0, 192.0, 122.0) * 0.56; } // Matrix
        else if (theme == 3) { c_tint = hex_rgb(162.0, 188.0, 222.0) * 0.56; } // Crisp Modern
        else if (theme == 4 || theme == 6) { c_tint = hex_rgb(188.0, 208.0, 232.0) * 0.66; } // Ultra Orbital
        else if (theme == 5) { c_tint = hex_rgb(104.0, 182.0, 208.0) * 0.58; } // Nostromo

        let shade = 0.72 + 0.44 * mix(n2, sat.g, step(0.05, sat_cloud) * 0.65);
        let c_col = c_tint * shade;
        let a_new = out_a + c_alpha * (1.0 - out_a);
        if (a_new > 0.001) {
            out_col = (out_col * out_a + c_col * c_alpha * (1.0 - out_a)) / a_new;
            out_a = a_new;
        }
    }

    // 3. Live Fog & Low-Visibility Density (delicate ground mist veil — never washes out coastlines)
    if (grid_ok && fog_on) {
        let fog = atmos.g;
        let mist = fbm3(vec2<f32>(lon * 0.42, lat * 0.42) + vec2<f32>(time * 0.004, -time * 0.003));
        let fog_a = smoothstep(0.24, 0.90, fog * (0.62 + 0.52 * mist)) * 0.19 * fog_weight * near_fade;
        if (fog_a > 0.01) {
            let fog_col = hex_rgb(176.0, 158.0, 128.0) * (0.44 + 0.22 * mist);
            let a_new = out_a + fog_a * (1.0 - out_a);
            out_col = (out_col * out_a + fog_col * fog_a * (1.0 - out_a)) / max(a_new, 0.001);
            out_a = a_new;
        }
    }

    // 4. Live Doppler Precipitation Radar (Smooth feathered local z=5..7 <-> global z=2 <-> ocean precip)
    if (radar_on) {
        let local_blend_alt = clamp(wx.status.x, 0.0, 1.0);
        let glob_ok = wx.status.z > 0.5;
        let min_lat = wx.local_bounds.x;
        let max_lat = wx.local_bounds.y;
        let min_lon = wx.local_bounds.z;
        let max_lon = wx.local_bounds.w;

        var glob_raw = vec4<f32>(0.0);
        if (glob_ok) {
            glob_raw = textureSampleLevel(global_radar_tex, wx_sampler, uv, 0.0);
        }

        var radar_scalar = glob_raw;
        let valid_bounds = (max_lat - min_lat) > 0.05 && (max_lon - min_lon) > 0.05;
        if (local_blend_alt > 0.005 && valid_bounds
            && lat >= min_lat && lat <= max_lat
            && lon >= min_lon && lon <= max_lon)
        {
            let lu = clamp((lon - min_lon) / (max_lon - min_lon), 0.001, 0.999);
            let lv = clamp((max_lat - lat) / (max_lat - min_lat), 0.001, 0.999);
            let local_raw = textureSampleLevel(local_radar_tex, wx_sampler, vec2<f32>(lu, lv), 0.0);
            // Smooth 8% feathered perimeter around local patch eliminates hard patch seams!
            let edge_d = min(min(lu, 1.0 - lu), min(lv, 1.0 - lv));
            let edge_feather = smoothstep(0.0, 0.08, edge_d);
            let w_loc = local_blend_alt * edge_feather;
            radar_scalar = mix(glob_raw, local_raw, w_loc);
        }

        var rad = stylize_radar_dbz(radar_scalar);

        // Global Satellite Precipitation composite (NASA GIBS IMERG 30-min + optional OWM precipitation_new):
        // Fills ALL oceans, Africa, Russia, South America, Asia & Middle East outside ground Doppler radar!
        if (rad.a < 0.04) {
            let sat_precip = max(sat.r, sat.b);
            if (sat_precip > 0.035) {
                let sat_cov = smoothstep(0.03, 0.20, sat_precip) * 0.80;
                rad = stylize_radar_dbz(vec4<f32>(sat_precip, 0.0, 0.0, sat_cov));
            } else if (grid_ok) {
                let mp = aux.r;
                if (mp > 0.035) {
                    let p_n = fbm3(vec2<f32>(lon * 0.55, lat * 0.55) + vec2<f32>(time * 0.006, 0.0));
                    let p_int = clamp(mp * (0.72 + 0.55 * p_n), 0.0, 1.0);
                    let p_col = mix(
                        hex_rgb(54.0, 162.0, 248.0) * 0.72,
                        hex_rgb(242.0, 168.0, 62.0) * 0.90,
                        smoothstep(0.28, 0.85, p_int)
                    );
                    let p_a = smoothstep(0.035, 0.55, p_int) * 0.44;
                    rad = vec4<f32>(p_col, p_a);
                }
            }
        }

        rad.a *= radar_weight * near_fade;
        if (rad.a > 0.01) {
            let a_new = out_a + rad.a * (1.0 - out_a);
            out_col = (out_col * out_a + rad.rgb * rad.a * (1.0 - out_a * 0.35)) / max(a_new, 0.001);
            out_a = a_new;
        }
    }

    if (out_a < 0.015) {
        discard;
    }
    return vec4<f32>(out_col, out_a);
}
