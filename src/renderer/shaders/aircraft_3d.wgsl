// Photorealistic Cook-Torrance GGX PBR-lite Aircraft Renderer (HDR scene pass, globe perspective).
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    camera_right: vec4<f32>,
    camera_up: vec4<f32>,
    sun_dir: vec4<f32>,
    viewport: vec4<f32>,
    fx_params: vec4<f32>,
};

struct AircraftLiveryUniforms {
    upper: vec4<f32>,
    belly: vec4<f32>,
    tail: vec4<f32>,
    cowl: vec4<f32>,
    stripe: vec4<f32>,
};

struct Aircraft3DUniforms {
    model: mat4x4<f32>,
    // [P[3].z * WGS84_A_M, style_flags, length_m, span_m]
    projection: vec4<f32>,
    livery: AircraftLiveryUniforms,
    pivot_cos: array<vec4<f32>, 4>,
    axis_sin: array<vec4<f32>, 4>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(1) @binding(0) var<uniform> aircraft: Aircraft3DUniforms;

struct Vertex {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) ao: f32,
    @location(4) mat_id: u32,
    @location(5) spin_id: u32,
};

struct Surface {
    @builtin(position) clip: vec4<f32>,
    @location(0) relative: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) ao: f32,
    @location(4) @interpolate(flat) mat_id: u32,
};

const PI: f32 = 3.14159265359;
const TAU: f32 = 6.28318530718;

fn rotate(v: vec3<f32>, axis: vec4<f32>, c: f32) -> vec3<f32> {
    return v * c + cross(axis.xyz, v) * axis.w + axis.xyz * dot(axis.xyz, v) * (1.0 - c);
}

@vertex
fn vs_main(input: Vertex) -> Surface {
    var p = input.pos;
    var n = input.normal;
    if input.spin_id != 0u {
        let i = input.spin_id - 1u;
        let pivot = aircraft.pivot_cos[i];
        let axis = aircraft.axis_sin[i];
        p = pivot.xyz + rotate(p - pivot.xyz, axis, pivot.w);
        n = rotate(n, axis, pivot.w);
    }

    var out: Surface;
    out.relative = (aircraft.model * vec4<f32>(p, 1.0)).xyz;
    out.normal = (aircraft.model * vec4<f32>(n, 0.0)).xyz;
    out.uv = input.uv;
    out.ao = input.ao;
    out.mat_id = input.mat_id;
    // w=0 drops absolute ECEF translation; restore only P[3].z in metres.
    out.clip = frame.view_proj * vec4<f32>(out.relative, 0.0)
             + vec4<f32>(0.0, 0.0, aircraft.projection.x, 0.0);
    return out;
}

// Distance-filtered procedural panel seam line (returns 0.0 on panel, 1.0 inside seam).
fn seam_mask(coord: f32, half_width: f32) -> f32 {
    let fw = max(fwidth(coord), 0.0005);
    let dist = abs(fract(coord + 0.5) - 0.5);
    let aa = max(fw * 1.35, 0.004);
    let fade = 1.0 - smoothstep(0.18, 0.45, fw);
    return (1.0 - smoothstep(half_width, half_width + aa, dist)) * fade;
}

fn single_line_mask(val: f32, center_pos: f32, half_width: f32) -> f32 {
    let fw = max(fwidth(val), 0.0004);
    let dist = abs(val - center_pos);
    let fade = 1.0 - smoothstep(0.06, 0.18, fw);
    return (1.0 - smoothstep(half_width, half_width + fw * 1.4, dist)) * fade;
}

fn hash11(p: f32) -> f32 {
    return fract(sin(p * 127.1 + 311.7) * 43758.5453);
}

// Rounded-rectangle procedural cabin window row evaluator.
// Returns vec2(window_interior_mask, cabin_lit_factor).
fn eval_window_row(
    u: f32,
    side_y: f32,
    u_min: f32,
    u_max: f32,
    y_center: f32,
    y_half: f32,
    pitch_count: f32,
    row_seed: f32,
) -> vec2<f32> {
    if u < u_min || u > u_max {
        return vec2<f32>(0.0, 0.0);
    }
    let y_rel = (side_y - y_center) / max(y_half, 0.01);
    if abs(y_rel) > 1.35 {
        return vec2<f32>(0.0, 0.0);
    }

    // Realistic passenger cabin door gaps (forward L1/R1, overwing exit, aft exit)
    let door_gap = (abs(u - 0.195) < 0.014)
                || (abs(u - 0.505) < 0.014)
                || (abs(u - 0.775) < 0.014);
    if door_gap {
        return vec2<f32>(0.0, 0.0);
    }

    let u_scaled = u * pitch_count;
    let cell_id = floor(u_scaled);
    let cell_u = fract(u_scaled) - 0.5;

    // Anti-alias & fade out smoothly at extreme distance to prevent moire
    let fw_u = fwidth(u_scaled);
    let fw_y = fwidth(y_rel);
    let dist_fade = (1.0 - smoothstep(0.28, 0.65, fw_u)) * (1.0 - smoothstep(0.35, 0.85, fw_y));
    if dist_fade <= 0.01 {
        return vec2<f32>(0.0, 0.0);
    }

    // Rounded vertical oval-rectangle window SDF
    let q = abs(vec2<f32>(cell_u / 0.25, y_rel / 0.72)) - vec2<f32>(0.42, 0.46);
    let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - 0.42;
    let aa = max(max(fw_u * 2.2, fw_y * 1.2), 0.04);
    let mask = (1.0 - smoothstep(-aa, aa, d)) * dist_fade;

    // Per-window shade variation for natural nighttime cabin lighting
    let rnd = hash11(cell_id + row_seed * 73.0);
    let lit = select(0.18, 0.72 + 0.28 * hash11(cell_id * 1.7 + row_seed), rnd > 0.24);
    return vec2<f32>(mask, lit);
}

// Analytic physical sky + atmospheric horizon band + earth/cloud bounce IBL.
fn env_radiance(dir: vec3<f32>, up: vec3<f32>, sun: vec3<f32>, day: f32, roughness: f32) -> vec3<f32> {
    let elev = clamp(dot(dir, up), -1.0, 1.0);
    let day_zenith = vec3<f32>(0.24, 0.42, 0.74);
    let day_horizon = vec3<f32>(0.76, 0.83, 0.90);
    let day_ground = vec3<f32>(0.28, 0.30, 0.33);

    let night_zenith = vec3<f32>(0.035, 0.055, 0.095);
    let night_horizon = vec3<f32>(0.11, 0.145, 0.20);
    let night_ground = vec3<f32>(0.065, 0.072, 0.085);

    let zenith = mix(night_zenith, day_zenith, day);
    let horizon = mix(night_horizon, day_horizon, day);
    let ground = mix(night_ground, day_ground, day);

    // Broaden horizon transition softly with roughness (analytic mip convolution)
    let sky_band = smoothstep(0.0, 0.42 + roughness * 0.48, max(elev, 0.0));
    let upper_env = mix(horizon, zenith, sky_band);
    let gnd_band = smoothstep(0.0, 0.32 + roughness * 0.45, max(-elev, 0.0));
    let lower_env = mix(horizon * 0.72, ground, gnd_band);
    var env = select(lower_env, upper_env, elev >= 0.0);

    // Soft solar scattering halo in sky dome (gives realistic backlit rim sheen)
    let sun_align = max(dot(dir, sun), 0.0);
    let halo_pow = mix(28.0, 4.0, roughness);
    let halo_amp = mix(0.65, 0.16, roughness) * day;
    env += vec3<f32>(1.15, 1.02, 0.86) * pow(sun_align, halo_pow) * halo_amp;
    return env;
}

// Cook-Torrance GGX distribution, Smith geometry, and Schlick Fresnel.
fn d_ggx(ndoth: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = ndoth * ndoth * (a2 - 1.0) + 1.0;
    return a2 / max(PI * d * d, 0.00001);
}

fn g_schlick_ggx(ndotx: f32, k: f32) -> f32 {
    return ndotx / max(ndotx * (1.0 - k) + k, 0.00001);
}

fn g_smith(ndotv: f32, ndotl: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) * 0.125;
    return g_schlick_ggx(ndotv, k) * g_schlick_ggx(ndotl, k);
}

fn f_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn f_schlick_roughness(cos_theta: f32, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    let max_f = max(vec3<f32>(1.0 - roughness), f0);
    return f0 + (max_f - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

@fragment
fn fs_main(input: Surface) -> @location(0) vec4<f32> {
    let id = input.mat_id;
    let time_s = frame.camera_up.w;

    // HDR Emissive aviation lighting (bypass PBR shading)
    if id == 8u {
        return vec4<f32>(4.8, 0.025, 0.012, 1.0); // Port wingtip Red nav
    }
    if id == 9u {
        return vec4<f32>(0.018, 4.2, 0.20, 1.0); // Starboard wingtip Green nav
    }
    if id == 10u {
        let phase = fract(time_s * 0.87);
        let flash = phase < 0.045 || (phase > 0.135 && phase < 0.18);
        return vec4<f32>(vec3<f32>(select(0.22, 8.6, flash)), 1.0); // Double-flash white strobe
    }
    if id == 14u {
        let phase = fract(time_s * 0.87 + 0.52);
        let pulse = smoothstep(0.0, 0.03, phase) * (1.0 - smoothstep(0.08, 0.16, phase));
        let col = mix(vec3<f32>(0.24, 0.015, 0.01), vec3<f32>(6.4, 0.05, 0.02), pulse);
        return vec4<f32>(col, 1.0); // Alternating crimson anti-collision beacon
    }
    if id == 15u {
        return vec4<f32>(5.4, 4.7, 3.6, 1.0); // Warm HDR landing/taxi light
    }

    let style_flags = u32(aircraft.projection.y + 0.5);
    let has_windows = (style_flags & 1u) != 0u;
    let is_double_deck = (style_flags & 2u) != 0u;
    let is_military_matte = (style_flags & 4u) != 0u;
    let is_747_hump = (style_flags & 8u) != 0u;
    let airframe_len = max(aircraft.projection.z, 8.0);

    let paint = aircraft.livery;
    let uv = input.uv;
    let ao = clamp(input.ao, 0.15, 1.0);

    let n = normalize(input.normal);
    let view = normalize(-input.relative);
    let sun = normalize(frame.sun_dir.xyz);
    let up = normalize(frame.camera_pos.xyz);
    let day = mix(1.0, smoothstep(-0.10, 0.10, dot(up, sun)), frame.sun_dir.w);

    // Base PBR material properties per Zone
    var base = paint.upper.rgb;
    var roughness = select(0.34, 0.64, is_military_matte);
    var metallic = 0.0;
    var f0_dielectric = select(0.040, 0.026, is_military_matte);
    var emissive = vec3<f32>(0.0);
    var seam = 0.0;

    switch id {
        case 0u: {
            // Fuselage upper paint + micro-panel lines & circumferential frames
            base = paint.upper.rgb;
            let frame_s = seam_mask(uv.x * (airframe_len / 1.9), 0.024);
            let stringer_s = seam_mask(uv.y * 16.0, 0.018);
            seam = max(frame_s, stringer_s * 0.72);
        }
        case 1u: {
            // Fuselage belly & fairings
            base = paint.belly.rgb;
            roughness = select(0.37, 0.66, is_military_matte);
            let frame_s = seam_mask(uv.x * (airframe_len / 2.1), 0.024);
            let stringer_s = seam_mask(uv.y * 12.0, 0.018);
            seam = max(frame_s, stringer_s * 0.65);
        }
        case 2u: {
            // Vertical fin / winglet livery paint + rudder seam + subtle livery accent band
            base = paint.tail.rgb;
            roughness = select(0.32, 0.62, is_military_matte);
            if !is_military_matte {
                let diag = uv.x * 0.65 + uv.y * 0.45;
                let band = smoothstep(0.56, 0.59, diag) * (1.0 - smoothstep(0.70, 0.73, diag));
                base = mix(base, paint.stripe.rgb, band * 0.55);
            }
            seam = max(
                single_line_mask(uv.y, 0.72, 0.008),
                seam_mask(uv.x * 5.0, 0.018) * 0.55
            );
        }
        case 3u: {
            // Wing & horizontal tailplane: satin aerospace aluminum-grey/white with slats & flaps
            base = mix(paint.upper.rgb, paint.belly.rgb, 0.36) * 0.88;
            roughness = select(0.38, 0.65, is_military_matte);
            let slat = single_line_mask(uv.y, 0.14, 0.008);
            let flap = single_line_mask(uv.y, 0.75, 0.009);
            let ribs = seam_mask(uv.x * 14.0, 0.020) * 0.62;
            seam = max(max(slat, flap), ribs);
        }
        case 4u: {
            // Engine nacelle cowl
            base = paint.cowl.rgb;
            roughness = select(0.30, 0.60, is_military_matte);
            seam = max(
                single_line_mask(uv.x, 0.44, 0.012),
                seam_mask(uv.y * 6.0, 0.016) * 0.55
            );
        }
        case 5u: {
            // Polished bare metal (intake lips, spinners, leading edges, landing struts)
            base = vec3<f32>(0.76, 0.79, 0.83);
            metallic = 0.88;
            roughness = 0.18;
        }
        case 6u: {
            // Cockpit glazing: dark interior tint + crisp Fresnel sky reflection + mullion posts
            base = vec3<f32>(0.012, 0.024, 0.038);
            metallic = 0.0;
            roughness = 0.07;
            f0_dielectric = 0.065;
            let mullion = seam_mask(uv.y * 12.0, 0.045);
            base = mix(base, vec3<f32>(0.05, 0.055, 0.065), mullion * 0.75);
            roughness = mix(roughness, 0.42, mullion * 0.75);
        }
        case 7u: {
            // Cheatline / livery accent stripe
            base = paint.stripe.rgb;
            roughness = select(0.30, 0.62, is_military_matte);
            seam = seam_mask(uv.x * (airframe_len / 1.9), 0.024);
        }
        case 11u: {
            // Rotor / propeller blades (matte carbon composite with subtle tip stripe)
            base = vec3<f32>(0.048, 0.054, 0.060);
            roughness = 0.56;
            let tip_band = smoothstep(0.88, 0.91, uv.x) * (1.0 - smoothstep(0.95, 0.97, uv.x));
            base = mix(base, vec3<f32>(0.68, 0.54, 0.12), tip_band);
        }
        case 12u: {
            // Hot titanium exhaust cones & jet afterburner nozzles with heat-tarnish tint
            let heat = smoothstep(0.15, 0.88, uv.x);
            let straw = vec3<f32>(0.44, 0.39, 0.33);
            let tempered = vec3<f32>(0.29, 0.33, 0.43);
            base = mix(straw, tempered, heat);
            metallic = 0.78;
            roughness = 0.38;
            seam = seam_mask(uv.y * 16.0, 0.035) * 0.65;
        }
        case 13u: {
            // Recessed turbofan compressor fan blades
            let blades = sin(uv.y * TAU * 22.0) * 0.5 + 0.5;
            let radial = smoothstep(0.20, 0.95, uv.x);
            base = mix(vec3<f32>(0.028, 0.032, 0.038), vec3<f32>(0.13, 0.145, 0.165), blades * radial);
            metallic = 0.68;
            roughness = 0.34;
        }
        case 16u: {
            // Dark acoustic throat liner, rubber tires, radome trim
            base = vec3<f32>(0.042, 0.046, 0.052);
            metallic = 0.04;
            roughness = 0.68;
        }
        default: {}
    }

    // Apply crisp anti-aliased panel seam shading (never muddy or flat)
    let seam_strength = select(0.085, 0.055, is_military_matte);
    base *= (1.0 - seam * seam_strength);
    roughness = clamp(roughness + seam * 0.12, 0.05, 0.96);

    // Procedural Commercial Cabin Window Rows along fuselage sides
    if has_windows && (id == 0u || id == 1u || id == 7u) {
        let side_y = cos(uv.y * TAU);
        let side_z = abs(sin(uv.y * TAU));
        if side_z > 0.45 {
            let pitch = clamp(airframe_len / 0.62, 24.0, 96.0);
            var win = vec2<f32>(0.0, 0.0);
            if is_double_deck {
                // A380 full-length lower + upper deck window rows
                let low = eval_window_row(uv.x, side_y, 0.14, 0.80, -0.05, 0.072, pitch, 1.0);
                let high = eval_window_row(uv.x, side_y, 0.16, 0.78, 0.29, 0.068, pitch * 0.96, 2.0);
                win = select(low, high, high.x > low.x);
            } else if is_747_hump {
                // 747 main deck + iconic forward upper-deck hump windows
                let main_d = eval_window_row(uv.x, side_y, 0.11, 0.80, 0.04, 0.068, pitch, 1.0);
                let hump = eval_window_row(uv.x, side_y, 0.15, 0.37, 0.45, 0.064, pitch * 0.92, 3.0);
                win = select(main_d, hump, hump.x > main_d.x);
            } else {
                // Single-deck commercial / regional / bizjet cabin window beltline
                let w_pitch = select(pitch, clamp(airframe_len / 1.05, 16.0, 32.0), airframe_len < 32.0);
                win = eval_window_row(uv.x, side_y, 0.16, 0.79, 0.14, 0.082, w_pitch, 1.0);
            }
            if win.x > 0.01 {
                let glass_col = vec3<f32>(0.014, 0.024, 0.038);
                base = mix(base, glass_col, win.x);
                roughness = mix(roughness, 0.08, win.x);
                f0_dielectric = mix(f0_dielectric, 0.06, win.x);
                // Subtle warm amber cabin glow at dusk & night
                let night_glow = (1.0 - smoothstep(0.15, 0.72, day)) * win.x * win.y;
                emissive += vec3<f32>(1.15, 0.78, 0.34) * night_glow * 0.85;
            }
        }
    }

    // Cook-Torrance GGX Direct Sun Lighting
    let ndotv = max(dot(n, view), 0.001);
    let ndotl = max(dot(n, sun), 0.0);
    let h_raw = view + sun;
    let h = h_raw * inverseSqrt(max(dot(h_raw, h_raw), 0.000001));
    let ndoth = max(dot(n, h), 0.0);
    let vdoth = max(dot(view, h), 0.0);

    let f0 = mix(vec3<f32>(f0_dielectric), base, metallic);
    let d_term = d_ggx(ndoth, roughness);
    let g_term = g_smith(ndotv, ndotl, roughness);
    let f_direct = f_schlick(vdoth, f0);

    let specular_direct = (d_term * g_term * f_direct) / max(4.0 * ndotv * ndotl, 0.001);
    let kd_direct = (vec3<f32>(1.0) - f_direct) * (1.0 - metallic);
    let sun_irradiance = vec3<f32>(2.30, 2.18, 1.98) * day;
    let direct = (kd_direct * base / PI + specular_direct) * sun_irradiance * ndotl;

    // Balanced Analytic Sky + Horizon + Earth-Bounce IBL (prevents dark backlit silhouettes!)
    let diff_env = env_radiance(n, up, sun, day, 0.92);
    // Soft earth/cloud-deck fill bounce from opposite sun so backlit shadow sides stay rich & 3D
    let fill_dir = normalize(-sun * 0.55 + up * 0.45);
    let fill_ndl = max(dot(n, fill_dir), 0.0);
    let sky_fill = vec3<f32>(0.22, 0.28, 0.36) * (0.28 + 0.72 * day) * fill_ndl;

    let refl = reflect(-view, n);
    let spec_env = env_radiance(refl, up, sun, day, roughness);
    let f_ibl = f_schlick_roughness(ndotv, f0, roughness);
    let kd_ibl = (vec3<f32>(1.0) - f_ibl) * (1.0 - metallic);

    let diffuse_ao = mix(0.24, 1.0, ao);
    let spec_ao = clamp(pow(ndotv + ao, exp2(-16.0 * roughness - 1.0)) - 1.0 + ao, 0.18, 1.0);
    // Scale specular IBL subtly with smoothness so painted fuselages stay realistic enamel, not chrome
    let spec_env_weight = mix(0.88, 0.22, roughness);

    let ambient = kd_ibl * base * (diff_env * 0.95 + sky_fill) * diffuse_ao
                + f_ibl * spec_env * spec_env_weight * spec_ao;

    // Subtle atmospheric aerial sheen at grazing view angles on high-altitude aircraft
    let color = direct * mix(0.45, 1.0, ao) + ambient + emissive;
    // Linear HDR radiance; postprocess.wgsl handles selective bloom, ACES tonemap & sRGB.
    return vec4<f32>(color, 1.0);
}
