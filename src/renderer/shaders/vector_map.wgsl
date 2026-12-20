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
    // [bldg_3d_alpha (0..1), is_hybrid (0/1), rail_alpha (0..1), 0.0]
    building_params: vec4<f32>,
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

    // Clip segments behind or straddling the camera near plane so oblique flight views never
    // produce wild stretched road spikes across the horizon!
    if (ca.w <= 0.0002 || cb.w <= 0.0002) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.v_cross = 2.0;
        out.kind = inst.kind;
        return out;
    }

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
    let ndc_a = ca.xy / ca.w;
    let ndc_b = cb.xy / cb.w;
    let scr_d = (ndc_b - ndc_a) * vp * 0.5;
    let len = length(scr_d);
    let dir = select(vec2<f32>(1.0, 0.0), scr_d / len, len > 0.0001);
    let perp = vec2<f32>(-dir.y, dir.x);

    // Add extra casing margin for motorways/primary/secondary roads so dark casings frame crisp cores
    let has_casing = inst.kind <= 2u;
    let casing_pad = select(0.0, 0.75, has_casing);
    let hw = max(inst.half_width_px * vm.params.z, 0.48) + 0.55 + casing_pad;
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
    let ax = abs(in.v_cross);
    let aa = smoothstep(1.0, 0.52, ax);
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
        // High-detail MVT Rail tracks — crisp amber-gold rail accent gated by rail_alpha
        let rail_a = vm.building_params.z;
        if (rail_a < 0.02) {
            discard;
        }
        let core = smoothstep(0.68, 0.25, ax);
        let rail_rgb = mix(vm.secondary_col.rgb * 0.55, vm.runway_col.rgb * 0.92 + vec3<f32>(0.16, 0.09, 0.01), core);
        col = vec4<f32>(rail_rgb, clamp(0.76 * rail_a, 0.0, 0.92));
    } else if (in.kind == 5u) {
        // Airport Runway — crisp center brightening without white blowout
        let core = smoothstep(0.60, 0.14, ax);
        col = vec4<f32>(mix(vm.runway_col.rgb, vm.runway_col.rgb * 1.45, core * 0.40), vm.runway_col.a);
    } else if (in.kind == 6u) {
        // Airport Taxiway / Apron Outline
        col = vec4<f32>(vm.runway_col.rgb * 0.68, vm.runway_col.a * 0.72);
    } else if (in.kind == 7u) {
        // Waterway
        col = vec4<f32>(vm.water_col.rgb * 1.65 + vec3<f32>(0.008, 0.024, 0.036), 0.84);
    } else if (in.kind == 8u) {
        // Building architectural CAD hairline outline
        col = vm.outline_col;
    }

    // Dark cartographic road casing on motorways/primary/secondary so dense grids separate cleanly
    if (in.kind <= 2u) {
        let core_mask = smoothstep(0.70, 0.46, ax);
        let casing_rgb = vm.water_col.rgb * 0.45 + vec3<f32>(0.002, 0.005, 0.004);
        let rgb = mix(casing_rgb, col.rgb, core_mask);
        let a = mix(col.a * 0.82, col.a, core_mask);
        return vec4<f32>(rgb, a * aa * vm.params.x);
    }

    return vec4<f32>(col.rgb, col.a * aa * vm.params.x);
}

// ----------------------------------------------------------------------------
// PASS C: Depth-Tested 3D Extruded Buildings (Sun-Lit Massing + Base AO + Roof Rim)
// ----------------------------------------------------------------------------

struct BuildingIn {
    @location(0) pos_globe: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) pos_flat: vec2<f32>,
    @location(3) shade: f32,
};

struct BuildingOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) shade: f32,
};

@vertex
fn vs_vec_building(in: BuildingIn) -> BuildingOut {
    var out: BuildingOut;
    let morph = frame.camera_right.w;
    let flat_pos = vec3<f32>(in.pos_flat.x, in.pos_flat.y, 0.00097);
    let world = mix(in.pos_globe, flat_pos, morph);
    out.clip_pos = frame.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.normal = in.normal;
    out.shade = in.shade;
    return out;
}

@fragment
fn fs_vec_building(in: BuildingOut) -> @location(0) vec4<f32> {
    let b_alpha = vm.building_params.x * (1.0 - smoothstep(0.0, 0.25, frame.camera_right.w));
    if (vm.params.w < 0.5 || b_alpha < 0.01) {
        discard;
    }

    let n = normalize(in.normal);
    let up = normalize(in.world_pos);
    let v_dir = normalize(frame.camera_pos.xyz - in.world_pos);

    // Compute reliable directional architectural key light:
    // uses real solar direction during day, blending smoothly to a cool high-angle key at night/off
    // so 3D city skylines always exhibit clean sunlit vs shadowed facade separation!
    let up_ref = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(up.y) > 0.985);
    let east = normalize(cross(up_ref, up));
    let north = normalize(cross(up, east));
    let fallback_key = normalize(up * 0.72 + east * 0.52 + north * 0.46);

    let sun_raw = normalize(frame.sun_dir.xyz);
    let sun_elev = dot(up, sun_raw);
    let use_sun = select(0.0, smoothstep(-0.08, 0.22, sun_elev), frame.sun_dir.w > 0.5);
    let key_dir = normalize(mix(fallback_key, sun_raw, use_sun));
    let ndotl = max(dot(n, key_dir), 0.0);
    let back_fill = max(dot(n, -key_dir), 0.0) * 0.14;

    let is_hybrid = vm.building_params.y > 0.5;
    // Theme-harmonized architectural base albedo (strictly below Y > 0.54 bloom threshold!)
    let theme_base = vm.building_col.rgb * 1.45 + vm.outline_col.rgb * 0.18;
    let hybrid_base = vec3<f32>(0.045, 0.056, 0.072);
    let base_albedo = select(theme_base, mix(hybrid_base, theme_base, 0.35), is_hybrid);
    let rim_tint = vm.primary_col.rgb * 0.45 + vec3<f32>(0.05, 0.07, 0.09);

    var rgb: vec3<f32>;
    if (in.shade > 1.0) {
        // Architectural roof: crisp sky-lit surface with subtle Fresnel roof rim highlight (zero wireframe moire!)
        let fresnel = pow(1.0 - clamp(dot(n, v_dir), 0.0, 1.0), 3.0);
        let roof_lit = 0.88 + 0.56 * ndotl;
        rgb = base_albedo * roof_lit * 1.18 + rim_tint * (fresnel * 0.14);
    } else {
        // Extruded exterior facade: vertical street-to-eave AO + strong sunlit/shadowed facade contrast
        let ao = clamp(in.shade, 0.35, 0.92);
        let wall_lit = (0.42 + 0.84 * ndotl + back_fill) * ao;
        let eave_accent = smoothstep(0.80, 0.88, in.shade) * 0.07;
        rgb = base_albedo * wall_lit + rim_tint * eave_accent;
    }

    // Clamp peak linear brightness safely below selective bloom threshold
    rgb = min(rgb, vec3<f32>(0.46));
    let final_alpha = clamp(select(b_alpha, b_alpha * 0.78, is_hybrid), 0.0, 1.0);
    return vec4<f32>(rgb, final_alpha);
}
