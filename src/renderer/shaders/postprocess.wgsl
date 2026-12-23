// TERRA-MCTL Pass 2 Full-Screen Post-Processing & Multiresolution Dual-Filter Kawase Bloom Shader:
// - 3-level half/quarter/eighth-resolution Dual-Filter Kawase bloom pyramid:
//   fs_bloom_extract (Y > 0.54 soft knee) -> fs_bloom_down (2x) -> fs_bloom_up (2x additive) -> 1 tap in fs_post
// - GPT 6.3 Astra CRT sweet-spot: zero chromatic aberration, razor-sharp 1px coastlines,
//   2px scanlines (6% max), 3px aperture grille (2.5% max), 8% corner vignette.
// - Single ACES tonemap + conditional linear-to-sRGB output (fs_post_linear for sRGB surfaces,
//   fs_post_srgb for unorm/linear surfaces — zero double-encoding!).

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,      // w = distance
    camera_right: vec4<f32>,    // w = morph
    camera_up: vec4<f32>,       // w = time_sec
    sun_dir: vec4<f32>,
    viewport: vec4<f32>,        // xy = width, height, z = theme_id, w = pulse_speed
    fx_params: vec4<f32>,       // x = crt_enabled, y = crt_intensity, z = bloom_strength, w = pixel_scale
};

@group(0) @binding(0)
var<uniform> u: FrameUniforms;

@group(1) @binding(0)
var scene_tex: texture_2d<f32>;

@group(1) @binding(1)
var scene_sampler: sampler;

@group(1) @binding(2)
var bloom_tex: texture_2d<f32>;

struct PostOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_post(@builtin(vertex_index) vid: u32) -> PostOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>( 3.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let p = pos[vid];
    var out: PostOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 1.0 - (p.y * 0.5 + 0.5));
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped * 12.92;
    let hi = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, clamped <= vec3<f32>(0.0031308));
}

fn hex_rgb(r: f32, g: f32, b: f32) -> vec3<f32> {
    return srgb_to_linear(vec3<f32>(r, g, b) / 255.0);
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(234.34, 435.345));
    q += dot(q, q + 34.23);
    return fract(q.x * q.y);
}

fn starfield(uv: vec2<f32>, theme: i32) -> vec3<f32> {
    // Master deep-space foundation (Y = 0.001 - 0.004 linear)
    var bg = hex_rgb(1.0, 6.0, 4.0);
    if (theme == 1)      { bg = hex_rgb(9.0, 5.0, 1.0); }
    else if (theme == 2) { bg = hex_rgb(0.0, 4.0, 2.0); }
    else if (theme == 3) { bg = hex_rgb(5.0, 9.0, 18.0); }
    else if (theme == 4) { bg = hex_rgb(1.0, 3.0, 10.0); }
    else if (theme == 5) { bg = hex_rgb(2.0, 10.0, 16.0); }
    else if (theme == 6) { bg = hex_rgb(2.0, 6.0, 13.0); }

    // Sparse crisp static starfield (zero animated noise!)
    let aspect = u.viewport.x / max(u.viewport.y, 1.0);
    let grid = floor(uv * vec2<f32>(220.0 * aspect, 220.0));
    let cell = fract(uv * vec2<f32>(220.0 * aspect, 220.0)) - 0.5;
    let rnd = hash21(grid);
    if (rnd > 0.9935) {
        let jitter = (vec2<f32>(hash21(grid + 1.1), hash21(grid + 2.7)) - 0.5) * 0.55;
        let star_r = length(cell - jitter);
        let mag = 0.35 + 0.65 * fract(rnd * 97.13);
        let star_i = smoothstep(0.22, 0.02, star_r) * mag;
        let star_gain = select(0.10, 0.38, theme == 4);
        var tint = vec3<f32>(0.78, 0.88, 1.0);
        if (theme == 0)      { tint = hex_rgb(56.0, 255.0, 138.0); }
        else if (theme == 1) { tint = hex_rgb(255.0, 178.0, 44.0); }
        else if (theme == 2) { tint = hex_rgb(0.0, 255.0, 90.0); }
        bg += tint * star_i * star_gain;
    }

    return bg;
}

fn crt_barrel(uv: vec2<f32>, k: f32) -> vec2<f32> {
    let p = uv * 2.0 - 1.0;
    let warped = p * (1.0 + k * dot(p, p));
    return warped * 0.5 + 0.5;
}

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

// ----------------------------------------------------------------------------
// MULTIRESOLUTION DUAL-FILTER KAWASE BLOOM PYRAMID (1/2 -> 1/4 -> 1/8 -> 1/4 -> 1/2)
// ----------------------------------------------------------------------------

fn bloom_threshold(rgb: vec3<f32>) -> vec3<f32> {
    // Selective linear luminance threshold (Y > 0.54, soft knee to 0.78) so ISS, optical pulses,
    // lightning, and selected beacons glow smoothly without blurring coastlines or vector streets!
    let y = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let k = smoothstep(0.54, 0.78, y);
    return min(rgb * k, vec3<f32>(4.0));
}

@fragment
fn fs_bloom_extract(in: PostOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / max(vec2<f32>(textureDimensions(scene_tex)), vec2<f32>(1.0));
    let uv = in.uv;
    let c  = bloom_threshold(textureSample(scene_tex, scene_sampler, uv).rgb) * 4.0;
    let tl = bloom_threshold(textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>(-texel.x, -texel.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb);
    let tr = bloom_threshold(textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>( texel.x, -texel.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb);
    let bl = bloom_threshold(textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>(-texel.x,  texel.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb);
    let br = bloom_threshold(textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>( texel.x,  texel.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb);
    return vec4<f32>((c + tl + tr + bl + br) * 0.125, 1.0);
}

@fragment
fn fs_bloom_down(in: PostOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / max(vec2<f32>(textureDimensions(scene_tex)), vec2<f32>(1.0));
    let uv = in.uv;
    let c  = textureSample(scene_tex, scene_sampler, uv).rgb * 4.0;
    let tl = textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>(-texel.x, -texel.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    let tr = textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>( texel.x, -texel.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    let bl = textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>(-texel.x,  texel.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    let br = textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>( texel.x,  texel.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    return vec4<f32>((c + tl + tr + bl + br) * 0.125, 1.0);
}

@fragment
fn fs_bloom_up(in: PostOut) -> @location(0) vec4<f32> {
    let hp = 0.5 / max(vec2<f32>(textureDimensions(scene_tex)), vec2<f32>(1.0));
    let uv = in.uv;
    var sum = vec3<f32>(0.0);
    sum += textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>(-hp.x * 2.0, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    sum += textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>( hp.x * 2.0, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    sum += textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>(0.0, -hp.y * 2.0), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    sum += textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>(0.0,  hp.y * 2.0), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    sum += textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>(-hp.x, -hp.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb * 2.0;
    sum += textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>( hp.x, -hp.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb * 2.0;
    sum += textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>(-hp.x,  hp.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb * 2.0;
    sum += textureSample(scene_tex, scene_sampler, clamp(uv + vec2<f32>( hp.x,  hp.y), vec2<f32>(0.0), vec2<f32>(1.0))).rgb * 2.0;
    return vec4<f32>((sum / 12.0) * 0.65, 1.0);
}

// ----------------------------------------------------------------------------
// FINAL COMPOSITE (SINGLE BLOOM SAMPLE + STARFIELD/SKY + CRT + ACES TONEMAP)
// ----------------------------------------------------------------------------

fn post_composite_linear(in: PostOut) -> vec3<f32> {
    let theme = i32(u.viewport.z + 0.5);
    let crt_on = u.fx_params.x > 0.5 && theme < 3;
    let base_crt_amt = select(u.fx_params.y, min(u.fx_params.y, 0.35), theme == 2);
    let crt_amt = select(0.0, base_crt_amt, crt_on);
    let bloom_amt = select(u.fx_params.z, u.fx_params.z * 0.35, theme == 3 || theme == 5 || theme == 6);

    // Subtle glass curvature that keeps 1px coastlines ultra-crisp
    let uv = crt_barrel(in.uv, 0.012 * crt_amt);
    let uv_clamped = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let scene = textureSample(scene_tex, scene_sampler, uv_clamped);
    let bloom = textureSample(bloom_tex, scene_sampler, uv_clamped).rgb * step(0.01, bloom_amt);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        return vec3<f32>(0.0);
    }

    var bg = starfield(uv, theme);

    // Atmospheric horizon sky dome for Cockpit / Chase / low-altitude 3D views (< ~160 km):
    // Transitions cleanly from a warm/atmospheric horizon band -> deep stratosphere navy -> dark starry zenith
    // so overhead satellites & ISS remain 100% crisp and legible!
    let atmo_blend = (1.0 - smoothstep(1.004, 1.028, u.camera_pos.w)) * (1.0 - u.camera_right.w);
    if (atmo_blend > 0.005) {
        let up_local = normalize(u.camera_pos.xyz);
        let cam_r = normalize(u.camera_right.xyz);
        let cam_u = normalize(u.camera_up.xyz);
        let cam_f = normalize(cross(cam_u, cam_r));
        let aspect = u.viewport.x / max(u.viewport.y, 1.0);
        let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        // Derive exact tan(fov_y / 2) from view_proj row 1 magnitude (matches 42°/52°/68° seamlessly!)
        let inv_tan_half = length(vec3<f32>(u.view_proj[0].y, u.view_proj[1].y, u.view_proj[2].y));
        let tan_half = clamp(1.0 / max(inv_tan_half, 0.5), 0.25, 1.20);
        let ray = normalize(cam_f + cam_r * (ndc.x * aspect * tan_half) + cam_u * (ndc.y * tan_half));
        let elev = dot(ray, up_local);

        let sun_dot = dot(up_local, normalize(u.sun_dir.xyz));
        let day = select(0.75, smoothstep(-0.18, 0.20, sun_dot), u.sun_dir.w > 0.5);

        let zenith_col = hex_rgb(6.0, 12.0, 24.0);
        let mid_sky = mix(hex_rgb(14.0, 24.0, 44.0), hex_rgb(24.0, 48.0, 82.0), day * 0.65);
        var horizon_glow = mix(hex_rgb(96.0, 56.0, 42.0), hex_rgb(168.0, 108.0, 74.0), day);
        if (theme == 0) {
            horizon_glow = mix(horizon_glow, hex_rgb(48.0, 118.0, 86.0), 0.25);
        } else if (theme == 1) {
            horizon_glow = mix(horizon_glow, hex_rgb(185.0, 112.0, 44.0), 0.45);
        }

        // Smooth vertical sky gradient: glowing horizon band around elev = -0.05..+0.08 -> mid-sky -> dark zenith
        let band = exp(-pow((elev + 0.015) / 0.085, 2.0));
        let sky_grad = mix(mid_sky, zenith_col, smoothstep(0.02, 0.36, elev));
        let sky_col = sky_grad + horizon_glow * band * 0.62;
        // Preserve subtle stars high in the zenith while smoothly replacing space near the horizon
        let star_keep = smoothstep(0.14, 0.42, elev);
        bg = mix(bg, sky_col + bg * star_keep * 0.55, atmo_blend);
    }

    var col = mix(bg, scene.rgb, clamp(scene.a, 0.0, 1.0)) + bloom * (0.24 * bloom_amt);

    // Authentic calibrated CRT mask (zero chromatic aberration, 6% max scanline, 2.5% aperture grille)
    if (crt_amt > 0.01) {
        let row = floor(in.clip_pos.y);
        let col_px = floor(in.clip_pos.x);
        let scan = 0.97 + 0.03 * cos(3.14159265 * row);
        let grille = 0.9875 + 0.0125 * cos(2.0943951 * col_px);
        let mask = mix(1.0, scan * grille, crt_amt);
        col *= mask;

        // 8% max corner vignette
        let c = uv * 2.0 - 1.0;
        let vig = 1.0 - 0.08 * crt_amt * clamp(dot(c, c) * 0.5, 0.0, 1.0);
        col *= vig;
    } else {
        let c = uv * 2.0 - 1.0;
        col *= (1.0 - 0.06 * clamp(dot(c, c) * 0.5, 0.0, 1.0));
    }

    // ACES Filmic tonemap (outputs calibrated linear display light in [0, 1])
    return aces_tonemap(col * 1.18);
}

/// Entry point for sRGB swapchain formats (hardware automatically performs linear -> sRGB encode).
@fragment
fn fs_post_linear(in: PostOut) -> @location(0) vec4<f32> {
    return vec4<f32>(post_composite_linear(in), 1.0);
}

/// Entry point for non-sRGB swapchain formats (shader performs exact linear -> sRGB encode once).
@fragment
fn fs_post_srgb(in: PostOut) -> @location(0) vec4<f32> {
    return vec4<f32>(linear_to_srgb(post_composite_linear(in)), 1.0);
}
