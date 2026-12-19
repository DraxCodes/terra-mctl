// TERRA-MCTL Curved Flowing Wind Streamline Ribbon Shader
// Renders RK2-integrated multi-segment screen-space expanded anti-aliased ribbons with
// fading tails, luminous tapered heads, subtle directional head chevron, and meteorological
// wind-speed color coding across 3D WGS-84 Globe and 2D MCTL projections.

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,      // w = camera distance
    camera_right: vec4<f32>,    // w = morph
    camera_up: vec4<f32>,       // w = time_sec
    sun_dir: vec4<f32>,
    viewport: vec4<f32>,        // xy = width, height, z = theme_id
    fx_params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: FrameUniforms;

struct WindSegInstance {
    @location(0) pos_globe_a: vec3<f32>,
    @location(1) pos_globe_b: vec3<f32>,
    @location(2) pos_flat_a: vec2<f32>,
    @location(3) pos_flat_b: vec2<f32>,
    /// x = t0 (0=tail..1=head), y = t1
    @location(4) t_range: vec2<f32>,
    /// x = width_px, y = speed_norm (0..1 -> 0..24 m/s), z = life_fade (0..1)
    @location(5) params: vec3<f32>,
};

struct WindOut {
    @builtin(position) clip_pos: vec4<f32>,
    /// x = across (-1..1), y = along_seg (0..1)
    @location(0) local_uv: vec2<f32>,
    /// Global streamline parameter t (0 = tail, 1 = head)
    @location(1) t_along: f32,
    @location(2) speed_norm: f32,
    @location(3) life_fade: f32,
    @location(4) is_head_seg: f32,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn hex_rgb(r: f32, g: f32, b: f32) -> vec3<f32> {
    return srgb_to_linear(vec3<f32>(r, g, b) / 255.0);
}

@vertex
fn vs_wind_ribbon(
    @builtin(vertex_index) vid: u32,
    inst: WindSegInstance,
) -> WindOut {
    // 2 triangles spanning along_seg in [0, 1] and across in [-1, 1]
    var along_arr = array<f32, 6>(0.0, 1.0, 1.0, 0.0, 1.0, 0.0);
    var across_arr = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    let along = along_arr[vid];
    let across = across_arr[vid];

    let morph = u.camera_right.w;
    let z_flat = 0.0029;
    let world_a = mix(inst.pos_globe_a, vec3<f32>(inst.pos_flat_a, z_flat), morph);
    let world_b = mix(inst.pos_globe_b, vec3<f32>(inst.pos_flat_b, z_flat), morph);

    let clip_a = u.view_proj * vec4<f32>(world_a, 1.0);
    let clip_b = u.view_proj * vec4<f32>(world_b, 1.0);

    let vp = max(u.viewport.xy, vec2<f32>(1.0));
    let ndc_a = clip_a.xy / max(clip_a.w, 1e-4);
    let ndc_b = clip_b.xy / max(clip_b.w, 1e-4);
    let scr_a = (ndc_a * 0.5 + 0.5) * vp;
    let scr_b = (ndc_b * 0.5 + 0.5) * vp;

    let delta = scr_b - scr_a;
    let seg_len = max(length(delta), 1e-3);
    let dir = delta / seg_len;
    let perp = vec2<f32>(-dir.y, dir.x);

    let t_here = mix(inst.t_range.x, inst.t_range.y, along);
    let is_head = select(0.0, 1.0, inst.t_range.y > 0.96);

    // Taper smoothly from slender tail up to crisp head; widen head segment slightly for directional tip chevron
    let base_half_w = inst.params.x * mix(0.32, 1.0, pow(t_here, 0.65));
    let head_expand = select(1.0, 2.15, is_head > 0.5);
    let half_w = base_half_w * head_expand;

    // Tiny 0.55px end-cap overlap seals curved bends cleanly with zero gaps
    let ext_px = select(-0.55, 0.55, along > 0.5);
    let base_clip = mix(clip_a, clip_b, along);
    let px_offset = perp * (across * half_w) + dir * ext_px;
    let ndc_offset = (px_offset * 2.0) / vp;

    var clip = base_clip;
    clip.x += ndc_offset.x * base_clip.w;
    clip.y += ndc_offset.y * base_clip.w;
    // Slight camera-facing depth pull so streamlines float smoothly above coastlines & clouds
    clip.z = max(0.0, clip.z - 0.0018 * base_clip.w);

    var out: WindOut;
    out.clip_pos = clip;
    out.local_uv = vec2<f32>(across, along);
    out.t_along = t_here;
    out.speed_norm = inst.params.y;
    out.life_fade = inst.params.z;
    out.is_head_seg = is_head;
    return out;
}

fn wind_speed_color(spd: f32, theme: i32) -> vec3<f32> {
    // Meteorological wind speed palette:
    //   calm (<5 m/s)     -> soft pale ice-mist
    //   moderate (5-11)   -> luminous cyan
    //   strong (11-18)    -> electric azure-blue
    //   gale (>18 m/s)    -> vivid amber-gold / gale magenta
    var c_calm = hex_rgb(168.0, 218.0, 232.0) * 0.84;
    var c_mod  = hex_rgb(94.0, 236.0, 255.0) * 0.96;
    var c_str  = hex_rgb(108.0, 178.0, 255.0) * 1.08;
    var c_gale = hex_rgb(255.0, 192.0, 82.0) * 1.18;
    var c_extr = hex_rgb(255.0, 108.0, 212.0) * 1.24;

    if (theme == 1) {
        // MCTL Amber harmony
        c_calm = hex_rgb(218.0, 186.0, 128.0) * 0.80;
        c_mod  = hex_rgb(255.0, 218.0, 134.0) * 0.94;
        c_str  = hex_rgb(255.0, 172.0, 74.0) * 1.05;
        c_gale = hex_rgb(255.0, 118.0, 72.0) * 1.15;
    } else if (theme == 2) {
        // Matrix harmony
        c_calm = hex_rgb(104.0, 220.0, 158.0) * 0.80;
        c_mod  = hex_rgb(92.0, 255.0, 196.0) * 0.94;
        c_str  = hex_rgb(122.0, 244.0, 255.0) * 1.04;
        c_gale = hex_rgb(255.0, 212.0, 88.0) * 1.14;
    }

    if (spd < 0.30) {
        return mix(c_calm, c_mod, spd / 0.30);
    }
    if (spd < 0.62) {
        return mix(c_mod, c_str, (spd - 0.30) / 0.32);
    }
    if (spd < 0.86) {
        return mix(c_str, c_gale, (spd - 0.62) / 0.24);
    }
    return mix(c_gale, c_extr, clamp((spd - 0.86) / 0.14, 0.0, 1.0));
}

@fragment
fn fs_wind_ribbon(in: WindOut) -> @location(0) vec4<f32> {
    let theme = i32(u.viewport.z + 0.5);
    let ax = abs(in.local_uv.x);
    let ay = in.local_uv.y;

    var profile = 0.0;
    if (in.is_head_seg > 0.5) {
        // Main ribbon stem (scaled inside expanded quad: stem lives within |x| < 0.46)
        let stem_w = mix(0.46, 0.24, smoothstep(0.35, 0.98, ay));
        let stem = smoothstep(stem_w + 0.14, stem_w * 0.35, ax) * smoothstep(1.0, 0.88, ay);

        // Crisp subtle directional arrowhead chevron near tip (ay in 0.32..0.96)
        let arrow_t = clamp((ay - 0.30) / 0.66, 0.0, 1.0);
        let arrow_half = (1.0 - arrow_t) * 0.88;
        let chev_edge = abs(ax - arrow_half);
        let chevron = smoothstep(0.24, 0.05, chev_edge)
            * smoothstep(0.26, 0.40, ay)
            * smoothstep(0.98, 0.86, ay);
        let tip_core = smoothstep(0.36, 0.08, length(vec2<f32>(ax * 1.25, (ay - 0.82) * 2.2)));
        profile = max(stem, max(chevron * 0.92, tip_core * 0.95));
    } else {
        // Silky anti-aliased curved ribbon core
        profile = smoothstep(1.0, 0.22, ax);
    }

    // Exponential tail fade -> luminous head
    let tail_fade = pow(clamp(in.t_along, 0.0, 1.0), 1.45);
    let speed_gain = 0.48 + 0.52 * clamp(in.speed_norm, 0.0, 1.0);
    let head_boost = mix(1.0, 1.32, smoothstep(0.76, 1.0, in.t_along));

    let alpha = profile * tail_fade * in.life_fade * speed_gain * 0.78;
    if (alpha < 0.015) {
        discard;
    }

    let col = wind_speed_color(in.speed_norm, theme) * head_boost;
    return vec4<f32>(col, clamp(alpha, 0.0, 0.92));
}
