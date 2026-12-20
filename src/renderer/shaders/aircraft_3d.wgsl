// Selected aircraft, opaque HDR scene pass. Globe perspective only.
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
    @location(2) mat_id: u32,
    @location(3) spin_id: u32,
};

struct Surface {
    @builtin(position) clip: vec4<f32>,
    @location(0) relative: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) mat_id: u32,
};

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
    out.mat_id = input.mat_id;
    // w=0 drops the absolute ECEF translation. Restore only P[3].z
    // in metres. All four clip components now share the same scale.
    out.clip = frame.view_proj * vec4<f32>(out.relative, 0.0)
             + vec4<f32>(0.0, 0.0, aircraft.projection.x, 0.0);
    return out;
}

@fragment
fn fs_main(input: Surface) -> @location(0) vec4<f32> {
    let id = input.mat_id;
    let paint = aircraft.livery;
    var base = paint.upper.rgb;
    var gloss = 0.20;
    var exponent = 42.0;
    switch id {
        case 1u: { base = paint.belly.rgb; }
        case 2u: { base = paint.tail.rgb; }
        case 3u: { base = mix(paint.upper.rgb, paint.belly.rgb, 0.44) * 0.84; }
        case 4u: { base = paint.cowl.rgb; gloss = 0.42; exponent = 72.0; }
        case 5u: { base = vec3<f32>(0.043, 0.052, 0.063); gloss = 0.32; }
        case 6u: { base = vec3<f32>(0.009, 0.029, 0.052); gloss = 1.3; exponent = 118.0; }
        case 7u: { base = paint.stripe.rgb; }
        case 8u: { return vec4<f32>(4.4, 0.018, 0.007, 1.0); }
        case 9u: { return vec4<f32>(0.012, 3.7, 0.17, 1.0); }
        case 10u: {
            let phase = fract(frame.camera_up.w * 0.87);
            let flash = phase < 0.045 || (phase > 0.135 && phase < 0.18);
            return vec4<f32>(vec3<f32>(select(0.17, 8.0, flash)), 1.0);
        }
        case 11u: { base = vec3<f32>(0.039, 0.046, 0.051); gloss = 0.065; }
        default: {}
    }

    let n = normalize(input.normal);
    let view = normalize(-input.relative);
    let sun = normalize(frame.sun_dir.xyz);
    let up = normalize(frame.camera_pos.xyz);
    let day = mix(1.0, smoothstep(-0.09, 0.08, dot(up, sun)), frame.sun_dir.w);
    let ground = vec3<f32>(0.15, 0.135, 0.12);
    let sky = vec3<f32>(0.37, 0.47, 0.62);
    let hemi = mix(ground, sky, dot(n, up) * 0.5 + 0.5);
    let lambert = max(dot(n, sun), 0.0);
    let h = view + sun;
    let halfway = h * inverseSqrt(max(dot(h, h), 0.000001));
    let spec = gloss * pow(max(dot(n, halfway), 0.0), exponent);
    let sunlight = vec3<f32>(1.42, 1.35, 1.23) * day * lambert;
    var color = base * hemi * (0.13 + 0.87 * day) + (base + vec3<f32>(spec)) * sunlight;
    if id == 6u {
        let fresnel = 0.06 + 0.94 * pow(1.0 - clamp(dot(n, view), 0.0, 1.0), 5.0);
        let reflection = mix(ground, sky, smoothstep(-0.12, 0.16, dot(reflect(-view, n), up)));
        color += reflection * fresnel * (0.16 + 0.84 * day);
    }
    // Linear radiance. The existing postprocess handles bloom, ACES and sRGB.
    return vec4<f32>(color, 1.0);
}
