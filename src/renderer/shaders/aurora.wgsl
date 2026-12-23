// TERRA-MCTL Live NOAA SWPC OVATION Aurora Borealis & Australis Shader
// Driven strictly by the live 360x181 OVATION probability R8Unorm GPU texture!
// - Renders multi-layered 3D ellipsoidal curtain shells at real physical altitudes (115 km -> 215 km):
//     115 km: 557.7 nm mint-green oxygen base (#63FFAB) + faint lower violet nitrogen accent (#A38CFF)
//     155 km: emerald oxygen mid-curtain (#26E98A)
//     205 km: 630.0 nm crimson upper oxygen fringe (#ED547D)
// - Coherent gently drifting magnetic curtain rays multiplied strictly by live OVATION activity
// - Smoothly crossfades to a crisp surface probability overlay in 2D MCTL Flat mode

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,      // w = distance
    camera_right: vec4<f32>,    // w = morph
    camera_up: vec4<f32>,       // w = time_sec
    sun_dir: vec4<f32>,         // w = day_night_enabled
    viewport: vec4<f32>,        // z = theme_id
    fx_params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: FrameUniforms;

@group(1) @binding(0)
var ovation_tex: texture_2d<f32>;

@group(1) @binding(1)
var ovation_sampler: sampler;

struct SurfaceIn {
    @location(0) pos_globe: vec3<f32>,
    @location(1) normal_globe: vec3<f32>,
    @location(2) pos_flat: vec2<f32>,
    @location(3) lon_lat: vec2<f32>,
    @location(4) surface_kind: f32,
};

struct AuroraOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal_globe: vec3<f32>,
    @location(2) lon_lat: vec2<f32>,
    @location(3) shell_t: f32, // 0.0 = 115 km base, 0.5 = 155 km mid, 1.0 = 205 km upper crimson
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
    var q = fract(p * vec2<f32>(127.1, 311.7));
    q += dot(q, q + 34.5);
    return fract(q.x * q.y);
}

fn smooth_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

@vertex
fn vs_aurora(
    in: SurfaceIn,
    @builtin(instance_index) inst_idx: u32,
) -> AuroraOut {
    let morph = u.camera_right.w;
    // 5 physical altitude curtain layers from 112 km (1.0176) to 215 km (1.0337)
    let shell_t = f32(inst_idx) / 4.0;
    let alt_km = mix(112.0, 215.0, shell_t);
    let scale = 1.0 + alt_km / 6378.137;
    let globe_p = in.pos_globe * scale;
    let flat_p = vec3<f32>(in.pos_flat.x, in.pos_flat.y, 0.0014 + shell_t * 0.0001);
    let world = mix(globe_p, flat_p, morph);

    var out: AuroraOut;
    out.clip_pos = u.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.normal_globe = normalize(in.normal_globe);
    out.lon_lat = in.lon_lat;
    out.shell_t = shell_t;
    return out;
}

@fragment
fn fs_aurora(in: AuroraOut) -> @location(0) vec4<f32> {
    let morph = u.camera_right.w;
    let time = u.camera_up.w;
    let day_night_on = u.sun_dir.w > 0.5;

    // In 2D flat mode render only the base shell cleanly as a crisp probability overlay
    if (morph > 0.7 && in.shell_t > 0.1) {
        discard;
    }

    // Exact NOAA OVATION 360x181 texture lookup (lon 0..359, lat 90..-90)
    let lon_pos = in.lon_lat.x - 360.0 * floor(in.lon_lat.x / 360.0);
    let uv = vec2<f32>(
        fract((lon_pos + 0.5) / 360.0),
        clamp((90.5 - in.lon_lat.y) / 181.0, 0.002, 0.998)
    );
    let p = textureSample(ovation_tex, ovation_sampler, uv).r;
    // Silky organic fade at low probability (zero blocky texel staircase!)
    let soft_mask = smoothstep(0.015, 0.15, p);
    if (soft_mask < 0.003) {
        discard;
    }

    // Real OVATION probability power curve — never artificially normalized to frame max!
    let activity = soft_mask * pow(p, 0.62);

    // Subtle darkness boost on the night hemisphere (still softly visible at dusk/day so forecast footprint stays truthful)
    let n = normalize(in.normal_globe);
    let sun_dir = normalize(u.sun_dir.xyz);
    let darkness = select(1.0, 0.38 + 0.62 * (1.0 - smoothstep(-0.16, 0.08, dot(n, sun_dir))), day_night_on);

    // Vertically coherent magnetic-latitude curtain rays (30-100 km spacing, gentle 0.035 cycles/s drift, ±12% shimmer)
    let lon_rad = in.lon_lat.x * 0.01745329;
    let ray_coord = vec2<f32>(sin(lon_rad) * 18.0 + cos(lon_rad) * 18.0 + time * 0.18, in.lon_lat.y * 0.45);
    let curtain_wave = smooth_noise(ray_coord) * 0.65 + smooth_noise(ray_coord * 2.3 - vec2<f32>(time * 0.12, 0.0)) * 0.35;
    let curtain = mix(0.82 + 0.32 * curtain_wave, 1.0, morph);

    // Physical emission spectrum by altitude (Astra spec / NASA auroral spectroscopy):
    // 112-125 km: #63FFAB (557.7 nm O) + faint #A38CFF lower N2 violet fringe
    // 125-170 km: #26E98A emerald
    // 170-215 km: #ED547D (630.0 nm upper O crimson)
    let mint_green  = hex_rgb(99.0, 255.0, 171.0);
    let emerald     = hex_rgb(38.0, 233.0, 138.0);
    let crimson     = hex_rgb(237.0, 84.0, 125.0);
    let violet      = hex_rgb(163.0, 140.0, 255.0);

    var emit_col = mint_green;
    var layer_weight = 1.0;
    if (in.shell_t < 0.20) {
        // Lower base: bright mint-green with subtle violet fringe where probability is strongest
        emit_col = mix(mint_green, violet, smoothstep(0.55, 0.95, p) * 0.26);
        layer_weight = 0.42;
    } else if (in.shell_t < 0.55) {
        emit_col = mix(mint_green, emerald, (in.shell_t - 0.20) / 0.35);
        layer_weight = 0.30;
    } else if (in.shell_t < 0.80) {
        emit_col = mix(emerald, crimson, (in.shell_t - 0.55) / 0.25);
        layer_weight = 0.17;
    } else {
        emit_col = crimson;
        layer_weight = 0.11;
    }

    // Grazing-angle limb enhancement in 3D makes curtain walls glow naturally near the horizon!
    let v_dir = normalize(u.camera_pos.xyz - in.world_pos);
    let nv = abs(dot(n, v_dir));
    let curtain_view = mix(0.75 + 0.95 * pow(1.0 - nv, 1.6), 1.0, morph);

    let flat_weight = select(layer_weight, 0.42, morph > 0.7);
    let strength = activity * darkness * curtain * curtain_view * flat_weight * select(1.15, 0.13, u.viewport.z == 6.0);

    return vec4<f32>(emit_col * strength, clamp(strength, 0.0, 0.85));
}
