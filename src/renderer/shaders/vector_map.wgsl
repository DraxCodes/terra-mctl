// Native GPU Vector Map Shader (MVT / PMTiles) for TERRA-MCTL.
// Renders razor-sharp, infinite-zoom, theme-harmonized vector cartography directly on the GPU:
// 1. Triangulated vector polygons: water, subtle dark parks, airport aprons, architectural buildings
// 2. Instanced screen-space anti-aliased vector segments: motorways, primary/secondary/minor streets,
//    airport runways & taxiways, rail, waterways, and hairline CAD building outlines!

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    camera_right: vec4<f32>,
    camera_up: vec4<f32>,
    sun_dir: vec4<f32>,
    viewport: vec4<f32>,
    fx_params: vec4<f32>,
};

struct VectorMapUniforms {
    // [opacity, theme_id, pixel_scale, valid]
    params: vec4<f32>,
    water_col: vec4<f32>,
    park_col: vec4<f32>,
    apron_col: vec4<f32>,
    building_col: vec4<f32>,
    motorway_col: vec4<f32>,
    primary_col: vec4<f32>,
    secondary_col: vec4<f32>,
    minor_col: vec4<f32>,
    runway_col: vec4<f32>,
    outline_col: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(1) @binding(0) var<uniform> vm: VectorMapUniforms;

// ----------------------------------------------------------------------------
// PASS A: Triangulated Vector Polygons (Water, Parks, Airport Aprons, Buildings)
// ----------------------------------------------------------------------------

struct PolyIn {
    @location(0) pos_globe: vec3<f32>,
    @location(1) pos_flat: vec2<f32>,
    @location(2) kind: u32,
};

struct PolyOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) @interpolate(flat) kind: u32,
};

@vertex
fn vs_vec_poly(in: PolyIn) -> PolyOut {
    var out: PolyOut;
    let morph = frame.camera_right.w;
    var z_flat: f32 = 0.00088;
    if (in.kind == 0u) {
        z_flat = 0.00090; // Water
    } else if (in.kind == 1u) {
        z_flat = 0.00086; // Parks
    } else if (in.kind == 2u) {
        z_flat = 0.00092; // Airport aprons
    } else {
        z_flat = 0.00096; // Building footprints
    }
    let pos = mix(in.pos_globe, vec3<f32>(in.pos_flat.x, in.pos_flat.y, z_flat), morph);
    out.clip_pos = frame.view_proj * vec4<f32>(pos, 1.0);
    out.kind = in.kind;
    return out;
}

@fragment
fn fs_vec_poly(in: PolyOut) -> @location(0) vec4<f32> {
    if (vm.params.w < 0.5 || vm.params.x < 0.01) {
        discard;
    }
    var col = vm.building_col;
    if (in.kind == 0u) {
        col = vm.water_col;
    } else if (in.kind == 1u) {
        col = vm.park_col;
    } else if (in.kind == 2u) {
        col = vm.apron_col;
    }
    return vec4<f32>(col.rgb, col.a * vm.params.x);
}

// ----------------------------------------------------------------------------
// PASS B: Instanced Screen-Space Anti-Aliased Variable-Width Vector Roads & CAD Outlines
// ----------------------------------------------------------------------------

struct SegInst {
    @location(0) pos_globe_a: vec3<f32>,
    @location(1) pos_globe_b: vec3<f32>,
    @location(2) pos_flat_a: vec2<f32>,
    @location(3) pos_flat_b: vec2<f32>,
    @location(4) kind: u32,
    @location(5) half_width_px: f32,
};

struct SegOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) v_cross: f32,
    @location(1) @interpolate(flat) kind: u32,
};

@vertex
fn vs_vec_seg(
    @builtin(vertex_index) vidx: u32,
    inst: SegInst,
) -> SegOut {
    var out: SegOut;
    let morph = frame.camera_right.w;

    var z_flat: f32 = 0.00102;
    if (inst.kind == 0u) {
        z_flat = 0.00110; // Motorway on top
    } else if (inst.kind == 1u) {
        z_flat = 0.00108; // Trunk/Primary
    } else if (inst.kind == 5u) {
        z_flat = 0.00109; // Airport Runway
    } else if (inst.kind == 2u || inst.kind == 6u) {
        z_flat = 0.00105; // Secondary / Taxiway
    } else if (inst.kind == 8u) {
        z_flat = 0.00099; // Building CAD outline
    }

    let pa = mix(inst.pos_globe_a, vec3<f32>(inst.pos_flat_a.x, inst.pos_flat_a.y, z_flat), morph);
    let pb = mix(inst.pos_globe_b, vec3<f32>(inst.pos_flat_b.x, inst.pos_flat_b.y, z_flat), morph);

    let ca = frame.view_proj * vec4<f32>(pa, 1.0);
    let cb = frame.view_proj * vec4<f32>(pb, 1.0);

    // Quad topology: 2 triangles (6 vertices) per segment
    var end_t: f32 = 0.0;
    var side: f32 = -1.0;
    switch vidx {
        case 0u: { end_t = 0.0; side = -1.0; }
        case 1u: { end_t = 0.0; side = 1.0; }
        case 2u: { end_t = 1.0; side = -1.0; }
        case 3u: { end_t = 1.0; side = -1.0; }
        case 4u: { end_t = 0.0; side = 1.0; }
        default: { end_t = 1.0; side = 1.0; }
    }

    let clip_base = mix(ca, cb, end_t);
    let vp = max(frame.viewport.xy, vec2<f32>(1.0, 1.0));
    let ndc_a = ca.xy / max(abs(ca.w), 0.0001);
    let ndc_b = cb.xy / max(abs(cb.w), 0.0001);
    let scr_d = (ndc_b - ndc_a) * vp * 0.5;
    let len = length(scr_d);
    let dir = select(vec2<f32>(1.0, 0.0), scr_d / len, len > 0.0001);
    let perp = vec2<f32>(-dir.y, dir.x);

    // Smooth anti-aliased padding (+0.65px AA feather) + small endcap overlap so joints look seamless
    let hw = max(inst.half_width_px * vm.params.z, 0.55) + 0.65;
    let ext = select(-0.35, 0.35, end_t > 0.5);
    let px_offset = perp * (side * hw) + dir * (ext * min(hw, 1.4));
    let ndc_offset = (px_offset / (vp * 0.5)) * clip_base.w;

    out.clip_pos = vec4<f32>(clip_base.xy + ndc_offset, clip_base.z, clip_base.w);
    out.v_cross = side;
    out.kind = inst.kind;
    return out;
}

@fragment
fn fs_vec_seg(in: SegOut) -> @location(0) vec4<f32> {
    if (vm.params.w < 0.5 || vm.params.x < 0.01) {
        discard;
    }
    let aa = smoothstep(1.0, 0.42, abs(in.v_cross));
    if (aa < 0.02) {
        discard;
    }

    var col = vm.minor_col;
    if (in.kind == 0u) {
        col = vm.motorway_col;
    } else if (in.kind == 1u) {
        col = vm.primary_col;
    } else if (in.kind == 2u) {
        col = vm.secondary_col;
    } else if (in.kind == 3u) {
        col = vm.minor_col;
    } else if (in.kind == 4u) {
        // Rail
        col = vec4<f32>(vm.secondary_col.rgb * 0.72, 0.62);
    } else if (in.kind == 5u) {
        // Airport Runway — crisp center brightening!
        let core = smoothstep(0.65, 0.15, abs(in.v_cross));
        col = vec4<f32>(mix(vm.runway_col.rgb, vec3<f32>(0.96, 0.99, 1.0), core * 0.35), vm.runway_col.a);
    } else if (in.kind == 6u) {
        // Airport Taxiway / Apron Outline
        col = vec4<f32>(vm.runway_col.rgb * 0.80, 0.78);
    } else if (in.kind == 7u) {
        // Waterway
        col = vec4<f32>(vm.water_col.rgb * 1.45 + vec3<f32>(0.02, 0.06, 0.09), 0.88);
    } else if (in.kind == 8u) {
        // Building architectural CAD hairline outline
        col = vm.outline_col;
    }

    return vec4<f32>(col.rgb, col.a * aa * vm.params.x);
}
