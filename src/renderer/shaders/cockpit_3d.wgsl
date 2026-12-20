// Dedicated 0.04m near-plane 3D Cockpit Interior Pass (opaque structure + translucent glass/HUD combiner).
struct CockpitUniforms {
    view_proj: mat4x4<f32>,
    // xyz = sun direction in cockpit-local space (+X fwd, +Y up, +Z right), w = day factor [0..1]
    sun_local: vec4<f32>,
    // rgb = active StyleTheme accent (linear), a = HUD/EFIS glow intensity
    theme_accent: vec4<f32>,
    // rgb = cockpit interior ambient fill (linear), a = time_sec
    ambient_time: vec4<f32>,
    // x = pitch_rad, y = roll_rad, z = family_id (0..3), w = glass_alpha_scale
    flight_params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> cockpit: CockpitUniforms;

struct Vertex {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) ao: f32,
    @location(4) mat_id: u32,
};

struct Surface {
    @builtin(position) clip: vec4<f32>,
    @location(0) local_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) ao: f32,
    @location(4) @interpolate(flat) mat_id: u32,
};

// Material IDs (keep in sync with src/renderer/cockpit.rs):
// 0 = Matte carbon / charcoal windshield pillar & structural frame
// 1 = Sculpted glare shield / soft-touch dark leather-composite coaming
// 2 = Brushed dark anodized aluminum trim / fastener bezel
// 3 = Recessed EFIS / PFD glass cockpit display (theme-harmonized!)
// 4 = Subtle overhead annunciator / MCP backlit strip (theme-harmonized!)
// 5 = Translucent windshield perimeter glazing (subtle Fresnel corner sheen only)
// 6 = Translucent Fighter HUD combiner glass (green-tinted holographic optical pane)

@vertex
fn vs_main(input: Vertex) -> Surface {
    var out: Surface;
    out.clip = cockpit.view_proj * vec4<f32>(input.pos, 1.0);
    out.local_pos = input.pos;
    out.normal = input.normal;
    out.uv = input.uv;
    out.ao = input.ao;
    out.mat_id = input.mat_id;
    return out;
}

fn efis_display(uv: vec2<f32>, accent: vec3<f32>, pitch: f32, roll: f32) -> vec3<f32> {
    // Clean recessed dark glass avionics screen with subtle artificial horizon,
    // compass arc & altitude/speed tape bars harmonized to the active StyleTheme.
    let p = uv * 2.0 - vec2<f32>(1.0);
    let edge = max(abs(p.x), abs(p.y));
    if edge > 0.94 {
        return vec3<f32>(0.014, 0.016, 0.020);
    }

    // Subtle dark recessed CRT/OLED backdrop
    var col = vec3<f32>(0.010, 0.015, 0.020) + accent * 0.018;

    // Subtle rotated attitude horizon inside central display region
    let sr = sin(-roll);
    let cr = cos(-roll);
    let rp = vec2<f32>(p.x * cr - p.y * sr, p.x * sr + p.y * cr);
    let pitch_off = clamp(pitch * 1.4, -0.45, 0.45);
    let hy = rp.y + pitch_off;

    let in_att = step(abs(p.x), 0.56) * step(abs(p.y - 0.08), 0.52);
    let sky_tint = accent * 0.055 + vec3<f32>(0.008, 0.018, 0.032);
    let gnd_tint = vec3<f32>(0.028, 0.020, 0.014) + accent * 0.012;
    col = mix(col, select(gnd_tint, sky_tint, hy > 0.0), in_att * 0.85);

    // Horizon hairline & center boresight tick
    let h_line = (1.0 - smoothstep(0.008, 0.022, abs(hy))) * in_att;
    let c_tick = (1.0 - smoothstep(0.012, 0.026, abs(p.y - 0.08)))
               * step(abs(p.x), 0.16)
               * step(0.04, abs(p.x));
    col += accent * (h_line * 0.42 + c_tick * 0.60);

    // Flanking speed & altitude tape vertical rails + soft tick marks
    let tape_l = (1.0 - smoothstep(0.006, 0.018, abs(p.x + 0.68))) * step(abs(p.y), 0.66);
    let tape_r = (1.0 - smoothstep(0.006, 0.018, abs(p.x - 0.68))) * step(abs(p.y), 0.66);
    let ticks = (1.0 - smoothstep(0.04, 0.12, abs(fract(uv.y * 10.0) - 0.5)))
              * step(0.68, abs(p.x))
              * step(abs(p.x), 0.84)
              * step(abs(p.y), 0.64);
    col += accent * (tape_l + tape_r) * 0.34;
    col += accent * ticks * 0.24;

    // Bottom horizontal HSI compass arc
    let arc_c = vec2<f32>(0.0, -0.82);
    let arc_d = abs(length(p - arc_c) - 0.34);
    let arc = (1.0 - smoothstep(0.008, 0.020, arc_d)) * step(-0.78, p.y) * step(p.y, -0.44);
    col += accent * arc * 0.40;

    // Fine bezel border frame
    let border = smoothstep(0.89, 0.93, edge) * (1.0 - smoothstep(0.93, 0.95, edge));
    col += accent * border * 0.18;

    return col * cockpit.theme_accent.a;
}

@fragment
fn fs_opaque(input: Surface) -> @location(0) vec4<f32> {
    let n = normalize(input.normal);
    let view = normalize(-input.local_pos);
    let sun = normalize(cockpit.sun_local.xyz);
    let day = cockpit.sun_local.w;
    let ao = clamp(input.ao, 0.18, 1.0);
    let accent = cockpit.theme_accent.rgb;

    if input.mat_id == 3u {
        let disp = efis_display(input.uv, accent, cockpit.flight_params.x, cockpit.flight_params.y);
        // Slight subtle ambient reflection across display glass
        let ndotv = max(dot(n, view), 0.001);
        let fres = 0.02 + 0.14 * pow(1.0 - ndotv, 4.0);
        let sky_glint = vec3<f32>(0.18, 0.24, 0.32) * (0.20 + 0.80 * day) * fres;
        return vec4<f32>(disp + sky_glint, 1.0);
    }

    if input.mat_id == 4u {
        // Subtle softly backlit overhead/MCP instrument legend bar
        let seg = smoothstep(0.14, 0.22, fract(input.uv.x * 8.0))
                * (1.0 - smoothstep(0.78, 0.86, fract(input.uv.x * 8.0)));
        let band = smoothstep(0.24, 0.36, input.uv.y) * (1.0 - smoothstep(0.64, 0.76, input.uv.y));
        let glow = accent * (0.20 + 0.36 * seg * band) * cockpit.theme_accent.a;
        return vec4<f32>(vec3<f32>(0.015, 0.018, 0.022) + glow, 1.0);
    }

    var base = vec3<f32>(0.030, 0.033, 0.038);
    var rough = 0.62;
    var f0 = 0.035;

    if input.mat_id == 1u {
        // Sculpted glare shield / textured matte carbon-leather coaming
        let micro = sin(input.uv.x * 160.0) * sin(input.uv.y * 160.0) * 0.004;
        base = vec3<f32>(0.024, 0.026, 0.030) + vec3<f32>(micro);
        rough = 0.72;
        f0 = 0.028;
    } else if input.mat_id == 2u {
        // Brushed dark anodized aerospace aluminum trim / canopy frame edge
        base = vec3<f32>(0.095, 0.105, 0.118);
        rough = 0.34;
        f0 = 0.18;
    }

    let ndotv = max(dot(n, view), 0.001);
    let ndotl = max(dot(n, sun), 0.0);
    let h_raw = view + sun;
    let h = h_raw * inverseSqrt(max(dot(h_raw, h_raw), 0.000001));
    let ndoth = max(dot(n, h), 0.0);

    // Soft calibrated Blinn-GGX interior lighting (matte, grounded, never shiny plastic!)
    let spec_pow = mix(96.0, 12.0, rough);
    let fres = f0 + (1.0 - f0) * pow(1.0 - ndotv, 5.0);
    let spec = pow(ndoth, spec_pow) * fres * (0.22 + 0.55 * (1.0 - rough));

    // Sky-through-windshield bounce + subtle theme-colored EFIS uplight on glare shield brow
    let up_hemi = n.y * 0.5 + 0.5;
    let sky_fill = mix(vec3<f32>(0.055, 0.062, 0.072), vec3<f32>(0.22, 0.27, 0.34), up_hemi)
                 * (0.48 + 0.52 * day);
    let rim_glow = pow(1.0 - ndotv, 3.0) * vec3<f32>(0.045, 0.055, 0.068) * (0.45 + 0.55 * day);
    let panel_bounce = accent * (max(-n.y, 0.0) * 0.055 + max(n.y, 0.0) * 0.015) * cockpit.theme_accent.a;

    let sun_col = vec3<f32>(0.95, 0.90, 0.82) * day;
    let color = (base * (sky_fill + cockpit.ambient_time.rgb * 0.55 + sun_col * ndotl * 0.55)
                + sun_col * spec * ndotl
                + rim_glow
                + panel_bounce) * mix(0.40, 1.0, ao);

    return vec4<f32>(color, 1.0);
}

@fragment
fn fs_glass(input: Surface) -> @location(0) vec4<f32> {
    let n = normalize(input.normal);
    let view = normalize(-input.local_pos);
    let ndotv = abs(dot(n, view));
    let day = cockpit.sun_local.w;
    let accent = cockpit.theme_accent.rgb;

    if input.mat_id == 6u {
        // Fighter holographic HUD combiner glass: crisp beveled edge glow + ultra-clean green-accent optical tint
        let edge_x = min(input.uv.x, 1.0 - input.uv.x);
        let edge_y = min(input.uv.y, 1.0 - input.uv.y);
        let border = 1.0 - smoothstep(0.015, 0.045, min(edge_x, edge_y));
        let fres = 0.03 + 0.16 * pow(1.0 - ndotv, 3.0);
        let tint = mix(vec3<f32>(0.10, 0.42, 0.24), accent, 0.35);
        let col = tint * (0.35 + 1.15 * border) + vec3<f32>(0.25, 0.36, 0.32) * fres * (0.3 + 0.7 * day);
        let alpha = clamp((0.055 + 0.18 * border + fres * 0.22) * cockpit.flight_params.w, 0.0, 0.38);
        return vec4<f32>(col, alpha);
    }

    // Translucent windshield perimeter glazing: ZERO haze in center, subtle Fresnel corner sheen only!
    let radial = length((input.uv - vec2<f32>(0.5)) * vec2<f32>(1.9, 1.9));
    let corner_mask = smoothstep(0.62, 1.25, radial);
    let fres = pow(1.0 - ndotv, 4.0);
    let sky_sheen = mix(vec3<f32>(0.14, 0.20, 0.30), vec3<f32>(0.52, 0.64, 0.78), day);
    let alpha = clamp((0.018 + 0.11 * fres) * corner_mask * cockpit.flight_params.w, 0.0, 0.16);
    return vec4<f32>(sky_sheen, alpha);
}
