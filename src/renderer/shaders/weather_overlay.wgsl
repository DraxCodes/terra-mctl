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
    /// Local z=5 radar patch bounds: [min_lat, max_lat, min_lon, max_lon] in degrees
    local_bounds: vec4<f32>,
    /// x = local_radar_valid, y = grid_valid, z = global_radar_valid, w = unused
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

/// Stylize a RainViewer Universal Blue RGBA sample into TERRA-MCTL tactical Doppler colors
/// (translucent cerulean light rain -> rich royal blue moderate -> vivid crimson heavy -> gold storm core).
fn stylize_radar(sample: vec4<f32>) -> vec4<f32> {
    let a = sample.a;
    if (a < 0.04) {
        return vec4<f32>(0.0);
    }
    let r = sample.r;
    let g = sample.g;
    let b = sample.b;

    // In RainViewer Universal Blue (scheme 2):
    // - Light rain has high b & high g (pale sky blue) -> r <= b
    // - Moderate rain has high b & lower g/r (rich deep blue) -> r < b
    // - Heavy rain shifts to magenta/red/orange -> r > b!
    // - Extreme storm core is bright yellow/orange -> high r, high g, very low b!
    let mod_depth = smoothstep(0.75, 0.25, g) * smoothstep(0.25, 0.70, b);
    let heavy = smoothstep(0.06, 0.55, r - b);
    let core = smoothstep(0.42, 0.85, r - b) * smoothstep(0.38, 0.82, g);

    let col_light = hex_rgb(48.0, 146.0, 255.0) * 0.65;
    let col_mod   = hex_rgb(56.0, 88.0, 248.0) * 0.78;
    let col_heavy = hex_rgb(240.0, 44.0, 74.0) * 0.92;
    let col_core  = hex_rgb(255.0, 184.0, 42.0) * 1.05;

    var col = mix(col_light, col_mod, mod_depth);
    col = mix(col, col_heavy, heavy);
    col = mix(col, col_core, core);

    let alpha = clamp(a * (0.58 + 0.26 * max(mod_depth, heavy)), 0.0, 0.84);
    return vec4<f32>(col, alpha);
}

@vertex
fn vs_weather(in: SurfaceIn) -> WeatherOut {
    let morph = u.camera_right.w;
    let globe_pos = in.pos_globe + in.normal_globe * 0.0022;
    let flat_pos = vec3<f32>(in.pos_flat.x, in.pos_flat.y, 0.0014);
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
    let radar_on = wx.flags.x > 0.5;
    let clouds_on = wx.flags.y > 0.5;
    let fog_on = wx.flags.z > 0.5;
    let heatmap_mode = i32(wx.flags.w + 0.5);

    if (!radar_on && !clouds_on && !fog_on && heatmap_mode == 0) {
        discard;
    }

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

    // 2. Live Global Cloud Coverage (Open-Meteo multi-layer clouds — dark-mode translucent satellite mist)
    if (grid_ok && clouds_on) {
        let cov = atmos.a;
        let clow = aux.a;
        let chigh = aux.g;
        let drift = vec2<f32>(time * 0.006, time * 0.002);
        let n1 = fbm3(vec2<f32>(lon * 0.22, lat * 0.22) + drift);
        let n2 = fbm3(vec2<f32>(lon * 0.65, lat * 0.65) - drift * 1.4);
        let wispy = mix(n1, n2, 0.48);
        let cloud_mask = smoothstep(0.24, 0.92, cov * (0.48 + 0.82 * wispy));
        let dense_boost = smoothstep(0.55, 0.96, max(clow, chigh * 0.85)) * 0.09;
        let c_alpha = clamp(cloud_mask * 0.26 + dense_boost * cloud_mask, 0.0, 0.34);

        var c_tint = hex_rgb(96.0, 154.0, 134.0) * 0.55; // MCTL Green subtle phosphor mist
        if (theme == 1) { c_tint = hex_rgb(172.0, 128.0, 78.0) * 0.52; } // MCTL Amber
        else if (theme == 2) { c_tint = hex_rgb(64.0, 168.0, 108.0) * 0.48; } // Matrix
        else if (theme == 3 || theme == 4) { c_tint = hex_rgb(142.0, 158.0, 178.0) * 0.54; } // Modern / Orbital
        else if (theme == 5) { c_tint = hex_rgb(94.0, 158.0, 176.0) * 0.52; } // Nostromo

        let shade = 0.70 + 0.45 * n2;
        let c_col = c_tint * shade;
        let a_new = out_a + c_alpha * (1.0 - out_a);
        if (a_new > 0.001) {
            out_col = (out_col * out_a + c_col * c_alpha * (1.0 - out_a)) / a_new;
            out_a = a_new;
        }
    }

    // 3. Live Fog & Low-Visibility Density (subtle misty ground veil — never washes out map)
    if (grid_ok && fog_on) {
        let fog = atmos.g;
        let mist = fbm3(vec2<f32>(lon * 0.38, lat * 0.38) + vec2<f32>(time * 0.004, -time * 0.003));
        let fog_a = smoothstep(0.18, 0.88, fog * (0.65 + 0.50 * mist)) * 0.26;
        if (fog_a > 0.01) {
            let fog_col = hex_rgb(168.0, 152.0, 124.0) * (0.48 + 0.22 * mist);
            let a_new = out_a + fog_a * (1.0 - out_a);
            out_col = (out_col * out_a + fog_col * fog_a * (1.0 - out_a)) / max(a_new, 0.001);
            out_a = a_new;
        }
    }

    // 4. Live Doppler Precipitation Radar (Sharp local z=5 patch -> global z=2 -> ocean model precip)
    if (radar_on) {
        var rad = vec4<f32>(0.0);
        let min_lat = wx.local_bounds.x;
        let max_lat = wx.local_bounds.y;
        let min_lon = wx.local_bounds.z;
        let max_lon = wx.local_bounds.w;

        let in_local = wx.status.x > 0.5
            && lat >= min_lat && lat <= max_lat
            && lon >= min_lon && lon <= max_lon
            && (max_lat - min_lat) > 0.1
            && (max_lon - min_lon) > 0.1;

        if (in_local) {
            let lu = clamp((lon - min_lon) / (max_lon - min_lon), 0.002, 0.998);
            let lv = clamp((max_lat - lat) / (max_lat - min_lat), 0.002, 0.998);
            let local_raw = textureSampleLevel(local_radar_tex, wx_sampler, vec2<f32>(lu, lv), 0.0);
            rad = stylize_radar(local_raw);
        } else if (wx.status.z > 0.5) {
            let glob_raw = textureSampleLevel(global_radar_tex, wx_sampler, uv, 0.0);
            rad = stylize_radar(glob_raw);
        }

        // Supplement ocean/polar areas outside Doppler ground radar with live Open-Meteo precipitation
        if (rad.a < 0.05 && grid_ok) {
            let mp = aux.r;
            if (mp > 0.03) {
                let p_n = fbm3(vec2<f32>(lon * 0.55, lat * 0.55) + vec2<f32>(time * 0.008, 0.0));
                let p_int = clamp(mp * (0.75 + 0.55 * p_n), 0.0, 1.0);
                let p_col = mix(
                    hex_rgb(56.0, 154.0, 248.0),
                    hex_rgb(232.0, 74.0, 118.0),
                    smoothstep(0.20, 0.85, p_int)
                );
                let p_a = smoothstep(0.03, 0.55, p_int) * 0.52;
                rad = vec4<f32>(p_col, p_a);
            }
        }

        if (rad.a > 0.01) {
            let a_new = out_a + rad.a * (1.0 - out_a);
            out_col = (out_col * out_a + rad.rgb * rad.a) / max(a_new, 0.001);
            out_a = a_new;
        }
    }

    if (out_a < 0.015) {
        discard;
    }
    return vec4<f32>(out_col, out_a);
}
