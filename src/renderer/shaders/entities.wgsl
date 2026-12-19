// TERRA-MCTL Instanced Procedural SDF Entity & Event Markers (Linear RGB, Semantic Color Grammar):
//   0 = Aircraft (swept-wing directional dart, #F5DF79, ENU-projected heading)
//   1 = Ship (pointed bow, flat stern hull, #39EED0, ENU-projected heading)
//   2 = Satellite (central bus + solar bars, dimmed 30% so stars & ISS stay clear)
//   3 = ISS / Priority Station (double solar-array truss silhouette + pulsing target ring)
//   4 = Cable Landing Station (hollow circle)
//   5 = Tier-1 IXP Hub (hollow diamond + center dot)
//   6 = Selected Target Corner Brackets
//   7 = NDBC Ocean Weather Buoy (hollow circle + mast, #70D9FF)
//   8 = DART Deep-Ocean Tsunami Station (double-ring buoy + center dot, #38D7EF)
//   9 = Argo Robotic Diving Ocean Float (narrow capsule + depth chevron, #8C9FFF)
//  10 = USGS Earthquake Seismic Wave Ripples (magnitude-scaled concentric rings + crosshair!)
//  11 = Real-Time Lightning Flash / 5-Segment Jagged Bolt / Decay Ring (#F3FCFF -> #A7CAFF -> #719CFF)
//  12 = Wildfire / Thermal Hotspot (flame silhouette #FF702D / filled square #FF963B)
//  13 = Volcano (triangle + plume #FF6150)
//  14 = Cyclone / Severe Weather / Tornado (spiral eye #74CFFF or tornado funnel #FF49B2)
//  15 = Conflict / Reported Explosion (eight-point burst #FF5265 / split diamond #F47D72)
//  16 = Internet Disruption / IODA Outage (broken hexagon with diagonal slash #B394FF)
//  17 = GPS/GNSS Electronic Warfare Jamming Zone (EW hex ring #FF6448)
//  18 = NASA Deep Space Network Ground Complex (dish reticle #52E4FF)
//  19 = Orbital Rocket Launch Pad (upward rocket chevron + pulsing pad ring #6CFFBA)
//  20 = NOAA Tsunami Bulletin (triple wave crest + pulsing oceanic ring #38F0FF)
//  21 = Military Aircraft (crimson-amber delta-wing tactical silhouette #FF5E42)
//  22 = Military / Naval Vessel (warship hull + tactical radar halo #FF5A4E)
//  23 = Fishing Vessel (emerald-lime trawler hull #4EFF9A)
//  24 = Live Surface Weather Station (METAR circle + flight category color)
//  25 = Geolocated News / Military Dispatch (broadcast diamond: gold #FFD86B or crimson #FF6E54)
//  26 = Animated Live Wind Streamline Particle (sleek tapered directional wind streak)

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

struct EntityInstance {
    @location(0) pos_globe: vec3<f32>,
    @location(1) pos_flat: vec2<f32>,
    /// Heading angle (rad) for vehicles, OR event age / magnitude / secondary parameter for events
    @location(2) param0: f32,
    /// Size in physical pixels
    @location(3) size_px: f32,
    /// Entity / event kind (0..18)
    @location(4) kind: u32,
    /// Emphasis / seed / severity / age parameter
    @location(5) param1: f32,
};

struct EntityOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_uv: vec2<f32>,
    @location(1) @interpolate(flat) kind: u32,
    @location(2) param0: f32,
    @location(3) param1: f32,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn hex_rgb(r: f32, g: f32, b: f32) -> vec3<f32> {
    return srgb_to_linear(vec3<f32>(r, g, b) / 255.0);
}

fn rot2d(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-5), 0.0, 1.0);
    return length(pa - ba * h);
}

@vertex
fn vs_entity(
    @builtin(vertex_index) vid: u32,
    inst: EntityInstance,
) -> EntityOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let corner = corners[vid];
    let morph = u.camera_right.w;

    var z_flat = 0.0045;
    if (inst.kind == 4u || inst.kind == 7u || inst.kind == 9u) { z_flat = 0.0032; }
    else if (inst.kind == 5u || inst.kind == 8u || inst.kind == 17u) { z_flat = 0.0036; }
    else if (inst.kind == 1u) { z_flat = 0.0038; }
    else if (inst.kind == 0u) { z_flat = 0.0044; }
    else if (inst.kind == 26u) { z_flat = 0.0026; }
    else if (inst.kind >= 10u) { z_flat = 0.0052; }
    else if (inst.kind == 2u || inst.kind == 3u || inst.kind == 6u) { z_flat = 0.0058; }

    let flat_pos = vec3<f32>(inst.pos_flat.x, inst.pos_flat.y, z_flat);
    let world = mix(inst.pos_globe, flat_pos, morph);
    let clip_center = u.view_proj * vec4<f32>(world, 1.0);

    let ndc_offset = (corner * inst.size_px * 2.0) / max(u.viewport.xy, vec2<f32>(1.0));
    var clip = clip_center;
    clip.x += ndc_offset.x * clip_center.w;
    clip.y += ndc_offset.y * clip_center.w;
    // Slight camera-facing depth pull so wide earthquake wave rings & lightning bursts never slice into Earth's curvature
    if (inst.kind >= 7u) {
        clip.z = max(0.0, clip.z - 0.0035 * clip_center.w);
    }

    var out: EntityOut;
    out.clip_pos = clip;
    out.local_uv = corner;
    out.kind = inst.kind;
    out.param0 = inst.param0;
    out.param1 = inst.param1;
    return out;
}

@fragment
fn fs_entity(in: EntityOut) -> @location(0) vec4<f32> {
    let theme = i32(u.viewport.z + 0.5);
    let time = u.camera_up.w;
    let p = in.local_uv;
    let r = length(p);
    let outline_dark = vec3<f32>(0.004, 0.007, 0.010);

    var fill_col = vec3<f32>(1.0);
    var fill_mask = 0.0;
    var outline_mask = 0.0;

    switch (in.kind) {
    case 0u: {
        // Aircraft: swept-wing directional dart (#F5DF79 — semantic gold preserved even in Matrix!)
        let rp = rot2d(p, in.param0);
        let tip_y = 0.72 - abs(rp.x) * 1.12;
        let tail_y = -0.34 - abs(rp.x) * 0.42;
        let d_shape = max(max(rp.y - tip_y, tail_y - rp.y), abs(rp.x) - 0.68);
        fill_mask = smoothstep(0.06, -0.04, d_shape);
        outline_mask = smoothstep(0.24, 0.06, d_shape);
        fill_col = hex_rgb(245.0, 223.0, 121.0) * 0.80;
        if (theme == 1) { fill_col = hex_rgb(255.0, 224.0, 130.0) * 0.80; }
    }
    case 1u: {
        // Ship: pointed bow, flat stern hull (#39EED0)
        let rp = rot2d(p, in.param0);
        let bow = rp.y - (0.76 - abs(rp.x) * 1.45);
        let stern = -0.56 - rp.y;
        let beam = abs(rp.x) - 0.42;
        let d_hull = max(max(bow, stern), beam);
        fill_mask = smoothstep(0.06, -0.04, d_hull);
        outline_mask = smoothstep(0.24, 0.06, d_hull);
        fill_col = hex_rgb(57.0, 238.0, 208.0) * 0.74;
        if (theme == 1) { fill_col = hex_rgb(255.0, 162.0, 72.0) * 0.75; }
    }
    case 2u: {
        // Satellite: central body + horizontal solar bars, color-coded by mission category (param1)
        let body = abs(p.x) + abs(p.y) - 0.30;
        let wings = max(abs(p.y) - 0.12, max(abs(p.x) - 0.82, 0.28 - abs(p.x)));
        let d_sat = min(body, wings);
        fill_mask = smoothstep(0.06, -0.03, d_sat) * 0.78;
        outline_mask = smoothstep(0.20, 0.06, d_sat) * 0.72;
        let cat = i32(in.param1 + 0.5);
        fill_col = hex_rgb(156.0, 238.0, 205.0) * 0.68;
        if (cat == 2)      { fill_col = hex_rgb(76.0, 236.0, 255.0) * 0.85; } // Science (cyan)
        else if (cat == 3) { fill_col = hex_rgb(255.0, 96.0, 82.0) * 0.96; }  // Military (crimson)
        else if (cat == 4) { fill_col = hex_rgb(122.0, 198.0, 255.0) * 0.82; } // Weather (sky)
        else if (cat == 5) { fill_col = hex_rgb(186.0, 148.0, 255.0) * 0.82; } // Comms (violet)
        else if (cat == 6) { fill_col = hex_rgb(255.0, 214.0, 108.0) * 0.82; } // GNSS (gold)
        else if (cat == 7) { fill_col = hex_rgb(92.0, 244.0, 162.0) * 0.82; }  // Earth Obs (mint)
        else if (theme >= 3) { fill_col = hex_rgb(192.0, 222.0, 252.0) * 0.68; }
    }
    case 3u: {
        // ISS / Priority Station: double solar-array truss silhouette + pulsing target ring
        let pulse = 0.85 + 0.15 * sin(time * 3.8);
        let truss = max(abs(p.y) - 0.07, abs(p.x) - 0.56);
        let module_core = max(abs(p.x) - 0.14, abs(p.y) - 0.22);
        let arr_outer = max(abs(abs(p.x) - 0.44) - 0.08, abs(p.y) - 0.38);
        let arr_inner = max(abs(abs(p.x) - 0.26) - 0.06, abs(p.y) - 0.30);
        let d_iss = min(min(truss, module_core), min(arr_outer, arr_inner));
        let ring = abs(r - 0.78) - 0.045;
        let d_all = min(d_iss, ring);
        fill_mask = smoothstep(0.045, -0.025, d_all);
        outline_mask = smoothstep(0.16, 0.045, d_all);
        fill_col = hex_rgb(255.0, 241.0, 166.0) * 1.45 * pulse;
        if (theme == 5) { fill_col = hex_rgb(255.0, 136.0, 186.0) * 1.48 * pulse; }
    }
    case 4u: {
        // Cable Landing Station: hollow circle
        let d_ring = abs(r - 0.56) - 0.16;
        fill_mask = smoothstep(0.10, -0.06, d_ring) * 0.55;
        outline_mask = smoothstep(0.24, 0.10, d_ring) * 0.40;
        fill_col = hex_rgb(37.0, 218.0, 177.0) * 0.55;
        if (theme == 3 || theme == 4) { fill_col = hex_rgb(73.0, 202.0, 255.0) * 0.58; }
    }
    case 5u: {
        // Tier-1 IXP Hub: diamond + center dot
        let d_diam = abs((abs(p.x) + abs(p.y)) - 0.68) - 0.09;
        let d_dot = r - 0.24;
        let d_ixp = min(d_diam, d_dot);
        fill_mask = smoothstep(0.07, -0.03, d_ixp);
        outline_mask = smoothstep(0.20, 0.07, d_ixp);
        fill_col = hex_rgb(56.0, 255.0, 210.0) * 0.85;
        if (theme == 3 || theme == 4) { fill_col = hex_rgb(96.0, 210.0, 255.0) * 0.85; }
    }
    case 6u: {
        // Selected target tactical corner brackets
        let ax = abs(p.x);
        let ay = abs(p.y);
        let outer = max(ax, ay);
        let corner_mask = step(0.46, min(ax, ay));
        fill_mask = smoothstep(0.09, 0.025, abs(outer - 0.84)) * corner_mask;
        outline_mask = smoothstep(0.18, 0.08, abs(outer - 0.84)) * corner_mask;
        fill_col = hex_rgb(255.0, 245.0, 185.0) * 1.25;
    }
    case 7u: {
        // NDBC Ocean Weather Buoy: hollow circle + vertical antenna mast (#70D9FF)
        let ring = abs(r - 0.44) - 0.11;
        let mast = sd_segment(p, vec2<f32>(0.0, 0.44), vec2<f32>(0.0, 0.86)) - 0.08;
        let d = min(ring, mast);
        fill_mask = smoothstep(0.08, -0.04, d) * 0.85;
        outline_mask = smoothstep(0.22, 0.08, d) * 0.65;
        fill_col = hex_rgb(112.0, 217.0, 255.0) * 0.78;
    }
    case 8u: {
        // DART Deep-Ocean Tsunami Station: double-ring buoy + center dot (#38D7EF)
        let r_out = abs(r - 0.76) - 0.07;
        let r_in  = abs(r - 0.44) - 0.07;
        let dot_c = r - 0.16;
        let d = min(min(r_out, r_in), dot_c);
        fill_mask = smoothstep(0.07, -0.03, d) * 0.94;
        outline_mask = smoothstep(0.19, 0.07, d) * 0.75;
        fill_col = hex_rgb(56.0, 215.0, 239.0) * 0.95;
    }
    case 9u: {
        // Argo Robotic Diving Ocean Float: narrow capsule + downward depth chevron (#8C9FFF)
        let cap = sd_segment(p, vec2<f32>(0.0, -0.22), vec2<f32>(0.0, 0.56)) - 0.18;
        let chev_l = sd_segment(p, vec2<f32>(-0.34, -0.34), vec2<f32>(0.0, -0.68)) - 0.07;
        let chev_r = sd_segment(p, vec2<f32>( 0.34, -0.34), vec2<f32>(0.0, -0.68)) - 0.07;
        let d = min(cap, min(chev_l, chev_r));
        fill_mask = smoothstep(0.08, -0.04, d) * 0.82;
        outline_mask = smoothstep(0.22, 0.08, d) * 0.60;
        fill_col = hex_rgb(140.0, 159.0, 255.0) * 0.80;
    }
    case 10u: {
        // USGS Earthquake: magnitude-scaled expanding concentric seismic waves + center crosshair!
        // param0 = magnitude (e.g. 2.5..8.5), param1 = stable phase seed (0..1)
        let mag = in.param0;
        let seed = in.param1;
        var qcol = hex_rgb(121.0, 201.0, 191.0); // M2.5-3.9 #79C9BF
        var ring_count = 1;
        if (mag >= 7.0)      { qcol = hex_rgb(255.0, 64.0, 88.0);  ring_count = 4; }
        else if (mag >= 6.0) { qcol = hex_rgb(255.0, 112.0, 73.0); ring_count = 3; }
        else if (mag >= 5.0) { qcol = hex_rgb(255.0, 174.0, 67.0); ring_count = 3; }
        else if (mag >= 4.0) { qcol = hex_rgb(241.0, 213.0, 116.0); ring_count = 2; }

        // Expanding rings staggered by 0.55s over a 3.2s cycle
        var rings_alpha = 0.0;
        for (var i = 0; i < 4; i = i + 1) {
            if (i >= ring_count) { break; }
            let phase = fract((time + seed * 3.2 - f32(i) * 0.55) / 3.2);
            let ring_r = 0.14 + phase * 0.80;
            let ring_w = mix(0.055, 0.025, phase);
            let ring_m = smoothstep(ring_w, 0.008, abs(r - ring_r));
            let fade = (1.0 - phase) * (1.0 - phase);
            rings_alpha = max(rings_alpha, ring_m * fade * 0.92);
        }

        // Epicenter crosshair + depth-coded inner disc
        let core = smoothstep(0.16, 0.09, r);
        let ch_h = smoothstep(0.045, 0.015, abs(p.y)) * smoothstep(0.32, 0.24, abs(p.x));
        let ch_v = smoothstep(0.045, 0.015, abs(p.x)) * smoothstep(0.32, 0.24, abs(p.y));
        let epi = max(core, max(ch_h, ch_v) * 0.85);
        fill_mask = clamp(max(rings_alpha, epi), 0.0, 1.0);
        outline_mask = smoothstep(0.24, 0.14, r) * 0.7;
        fill_col = qcol * select(0.95, 1.38, mag >= 5.5);
    }
    case 11u: {
        // Real-Time Lightning Strike (Blitzortung):
        // param0 = age_sec (0..1.5s), param1 = strike seed (0..1)
        let age = max(0.0, in.param0);
        let seed = in.param1;
        let flash = exp(-age * 20.0);
        let ring_r = 0.16 + 0.76 * (1.0 - exp(-2.6 * age));
        let ring_a = 0.72 * exp(-2.0 * age);

        // Starburst core (0-65ms brightest)
        let star_rays = pow(max(0.0, 1.0 - abs(p.x) * 4.5), 2.0) * smoothstep(0.85, 0.0, abs(p.y))
                      + pow(max(0.0, 1.0 - abs(p.y) * 4.5), 2.0) * smoothstep(0.85, 0.0, abs(p.x));
        let starburst = (smoothstep(0.28, 0.04, r) + star_rays * 0.55) * (0.25 + 0.95 * flash);

        // Deterministic 5-segment jagged electric bolt (visible 0..450ms)
        let jitter = (seed - 0.5) * 0.45;
        let b0 = vec2<f32>( jitter * 0.5,  0.82);
        let b1 = vec2<f32>(-0.22 + jitter,  0.42);
        let b2 = vec2<f32>( 0.24 + jitter * 0.5,  0.10);
        let b3 = vec2<f32>(-0.18 - jitter * 0.4, -0.26);
        let b4 = vec2<f32>( 0.14, -0.58);
        let b5 = vec2<f32>( 0.00, -0.86);
        var db = sd_segment(p, b0, b1);
        db = min(db, sd_segment(p, b1, b2));
        db = min(db, sd_segment(p, b2, b3));
        db = min(db, sd_segment(p, b3, b4));
        db = min(db, sd_segment(p, b4, b5));
        let bolt_vis = exp(-max(0.0, age - 0.05) * 4.5);
        let bolt = smoothstep(0.085, 0.025, db) * bolt_vis;

        // Expanding phosphor decay ring
        let ring = smoothstep(0.07, 0.015, abs(r - ring_r)) * ring_a;

        let flash_col = hex_rgb(243.0, 252.0, 255.0) * 1.65;
        let bolt_col  = hex_rgb(167.0, 202.0, 255.0) * 1.35;
        let ring_col  = hex_rgb(113.0, 156.0, 255.0) * 0.95;

        let w_sum = starburst + bolt + ring;
        if (w_sum < 0.02) {
            discard;
        }
        fill_col = (flash_col * starburst + bolt_col * bolt + ring_col * ring) / max(w_sum, 0.001);
        fill_mask = clamp(max(max(starburst, bolt), ring), 0.0, 1.0);
        outline_mask = 0.0;
    }
    case 12u: {
        // Wildfire (flame silhouette #FF702D) or FIRMS thermal hotspot (filled square #FF963B if param1 > 0.5)
        if (in.param1 > 0.5) {
            let sq = max(abs(p.x), abs(p.y)) - 0.52;
            fill_mask = smoothstep(0.08, -0.04, sq);
            outline_mask = smoothstep(0.24, 0.08, sq);
            fill_col = hex_rgb(255.0, 150.0, 59.0) * 0.95;
        } else {
            // Crisp teardrop flame silhouette
            let fy = p.y * 0.85 + 0.15;
            let width_at_y = 0.55 * sqrt(clamp(1.0 - fy, 0.0, 1.0)) * smoothstep(-0.85, -0.25, p.y);
            let d_flame = abs(p.x) - width_at_y;
            fill_mask = smoothstep(0.08, -0.04, d_flame) * smoothstep(0.85, 0.70, p.y) * smoothstep(-0.78, -0.60, p.y);
            outline_mask = smoothstep(0.22, 0.06, d_flame) * smoothstep(0.92, 0.72, p.y) * smoothstep(-0.86, -0.60, p.y);
            fill_col = hex_rgb(255.0, 112.0, 45.0) * 1.10;
        }
    }
    case 13u: {
        // Volcano: triangle cone + top plume dot (#FF6150)
        let tri = max(max(p.y + 0.45 - (0.95 - abs(p.x) * 1.45), -0.65 - p.y), abs(p.x) - 0.72);
        let plume = length(p - vec2<f32>(0.0, 0.68)) - 0.16;
        let d = min(tri, plume);
        fill_mask = smoothstep(0.07, -0.03, d);
        outline_mask = smoothstep(0.22, 0.07, d);
        fill_col = hex_rgb(255.0, 97.0, 80.0) * 1.15;
    }
    case 14u: {
        // Cyclone (two-arm spiral #74CFFF) or Tornado/Severe Warning (funnel #FF49B2 if param1 > 0.5)
        if (in.param1 > 0.5) {
            // Tornado funnel
            let w_f = mix(0.14, 0.62, clamp((p.y + 0.75) / 1.45, 0.0, 1.0));
            let d_f = max(abs(p.x) - w_f, abs(p.y) - 0.72);
            fill_mask = smoothstep(0.07, -0.03, d_f);
            outline_mask = smoothstep(0.22, 0.07, d_f);
            fill_col = hex_rgb(255.0, 73.0, 178.0) * 1.25;
        } else {
            // Two-arm rotating cyclone spiral + hollow eye
            let ang = atan2(p.y, p.x) + time * 1.6;
            let spiral = sin(2.0 * ang - r * 7.0);
            let arms = smoothstep(0.35, 0.75, spiral) * smoothstep(0.90, 0.35, r) * smoothstep(0.18, 0.32, r);
            let eye_ring = smoothstep(0.09, 0.02, abs(r - 0.28));
            fill_mask = clamp(max(arms * 0.9, eye_ring), 0.0, 1.0);
            outline_mask = smoothstep(0.92, 0.65, r) * 0.35;
            fill_col = hex_rgb(116.0, 207.0, 255.0) * 1.15;
        }
    }
    case 15u: {
        // Conflict / Explosion: eight-point hollow burst (#FF5265)
        let ang = atan2(p.y, p.x);
        let spikes = 0.56 + 0.24 * cos(8.0 * ang);
        let d_burst = abs(r - spikes) - 0.08;
        let core = r - 0.16;
        let d = min(d_burst, core);
        fill_mask = smoothstep(0.07, -0.03, d);
        outline_mask = smoothstep(0.20, 0.07, d);
        fill_col = hex_rgb(255.0, 82.0, 101.0) * 1.32;
    }
    case 16u: {
        // Internet Disruption / IODA Outage: broken hexagon with diagonal slash (#B394FF)
        let q = abs(p);
        let hex_d = max(q.x * 0.866025 + q.y * 0.5, q.y) - 0.68;
        let hex_ring = abs(hex_d) - 0.09;
        let slash = sd_segment(p, vec2<f32>(-0.52, -0.52), vec2<f32>(0.52, 0.52)) - 0.08;
        let d = min(hex_ring, slash);
        fill_mask = smoothstep(0.07, -0.03, d);
        outline_mask = smoothstep(0.20, 0.07, d);
        fill_col = hex_rgb(179.0, 148.0, 255.0) * 1.15;
    }
    case 17u: {
        // GPS/GNSS Electronic Warfare Jamming Zone: subtle pulsing hex ring (#FF6448)
        let q = abs(p);
        let hex_d = max(q.x * 0.866025 + q.y * 0.5, q.y) - 0.72;
        let ring = abs(hex_d) - 0.12;
        let fill_in = smoothstep(0.05, -0.15, hex_d) * 0.22;
        fill_mask = clamp(max(smoothstep(0.08, -0.03, ring) * 0.72, fill_in), 0.0, 1.0);
        outline_mask = 0.0;
        fill_col = hex_rgb(255.0, 100.0, 72.0) * (0.75 + 0.25 * in.param1);
    }
    case 18u: {
        // NASA Deep Space Network Ground Complex Dish Reticle (#52E4FF)
        let pulse = 0.85 + 0.15 * sin(time * 3.0);
        let ring = abs(r - 0.72) - 0.08;
        let dish = abs(r - 0.34) - 0.08;
        let dot_c = r - 0.14;
        let d = min(min(ring, dish), dot_c);
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.18, 0.06, d);
        fill_col = hex_rgb(82.0, 228.0, 255.0) * 1.25 * pulse;
    }
    case 19u: {
        // Orbital Rocket Launch Pad: crisp upward rocket chevron + pad ring (#6CFFBA)
        let pulse = 0.86 + 0.14 * sin(time * 3.2);
        let nose = max(max(p.y - (0.76 - abs(p.x) * 1.75), -0.45 - p.y), abs(p.x) - 0.34);
        let fins = max(max(p.y - (-0.08 - abs(p.x) * 0.55), -0.58 - p.y), abs(p.x) - 0.58);
        let ring = abs(r - 0.82) - 0.06;
        let d = min(min(nose, fins), ring);
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.19, 0.06, d);
        fill_col = hex_rgb(108.0, 255.0, 186.0) * 1.25 * pulse;
    }
    case 20u: {
        // NOAA Tsunami Bulletin: pulsing double wave crest + warning ring (#38F0FF)
        let phase = fract(time * 0.45);
        let wave_ring = smoothstep(0.06, 0.015, abs(r - (0.25 + phase * 0.68))) * (1.0 - phase);
        let crest1 = abs(p.y - (0.12 + 0.14 * sin(p.x * 6.5))) - 0.08;
        let crest2 = abs(p.y - (-0.22 + 0.14 * sin(p.x * 6.5 + 1.2))) - 0.08;
        let crests = max(min(crest1, crest2), abs(p.x) - 0.60);
        let crest_m = smoothstep(0.06, -0.03, crests);
        fill_mask = clamp(max(crest_m, wave_ring), 0.0, 1.0);
        outline_mask = smoothstep(0.18, 0.06, crests) * 0.7;
        fill_col = select(hex_rgb(56.0, 240.0, 255.0) * 1.25, hex_rgb(255.0, 104.0, 96.0) * 1.45, in.param1 > 0.5);
    }
    case 21u: {
        // Military Aircraft: crisp delta-wing fighter/tactical silhouette + sharp crimson-amber glow (#FF5E42)
        let rp = rot2d(p, in.param0);
        let delta = max(max(rp.y - (0.82 - abs(rp.x) * 1.42), -0.52 - rp.y), abs(rp.x) - 0.72);
        let tail_notch = max(abs(rp.x) - 0.16, rp.y + 0.34);
        let d_mil = max(delta, -tail_notch);
        let halo = abs(r - 0.88) - 0.05;
        let d = min(d_mil, halo);
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.22, 0.06, d_mil);
        fill_col = hex_rgb(255.0, 94.0, 66.0) * 1.18;
    }
    case 22u: {
        // Military / Naval Vessel: angular warship hull + tactical radar halo (#FF5A4E)
        let rp = rot2d(p, in.param0);
        let bow = rp.y - (0.82 - abs(rp.x) * 1.75);
        let stern = -0.62 - rp.y;
        let beam = abs(rp.x) - 0.36;
        let d_hull = max(max(bow, stern), beam);
        let ring = abs(r - 0.86) - 0.055;
        let d = min(d_hull, ring);
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.22, 0.06, d_hull);
        fill_col = hex_rgb(255.0, 90.0, 78.0) * 1.15;
    }
    case 23u: {
        // Fishing Vessel: compact trawler hull + vivid emerald-lime marker (#4EFF9A)
        let rp = rot2d(p, in.param0);
        let bow = rp.y - (0.72 - abs(rp.x) * 1.35);
        let stern = -0.52 - rp.y;
        let beam = abs(rp.x) - 0.44;
        let d_hull = max(max(bow, stern), beam);
        fill_mask = smoothstep(0.06, -0.04, d_hull);
        outline_mask = smoothstep(0.24, 0.06, d_hull);
        fill_col = hex_rgb(78.0, 255.0, 154.0) * 0.94;
    }
    case 24u: {
        // Live Surface Weather Station (METAR): hollow ring + center barometer dot
        // param1: 0=VFR (emerald), 1=MVFR (sky), 2=IFR (amber), 3=LIFR (magenta)
        let ring = abs(r - 0.62) - 0.12;
        let core = r - 0.22;
        let d = min(ring, core);
        fill_mask = smoothstep(0.07, -0.03, d) * 0.88;
        outline_mask = smoothstep(0.22, 0.07, d) * 0.65;
        let cat = i32(in.param1 + 0.5);
        fill_col = hex_rgb(88.0, 242.0, 154.0) * 0.85;
        if (cat == 1)      { fill_col = hex_rgb(104.0, 200.0, 255.0) * 0.92; }
        else if (cat == 2) { fill_col = hex_rgb(255.0, 184.0, 74.0) * 1.05; }
        else if (cat >= 3) { fill_col = hex_rgb(255.0, 92.0, 200.0) * 1.15; }
    }
    case 25u: {
        // kind == 25u: Geolocated News / Military Dispatch (broadcast diamond + inner pulse)
        let pulse = 0.86 + 0.14 * sin(time * 2.8);
        let diam = abs((abs(p.x) + abs(p.y)) - 0.66) - 0.10;
        let inner = (abs(p.x) + abs(p.y)) - 0.28;
        let d = min(diam, inner);
        fill_mask = smoothstep(0.07, -0.03, d) * 0.94;
        outline_mask = smoothstep(0.22, 0.07, d) * 0.72;
        fill_col = select(
            hex_rgb(255.0, 216.0, 107.0) * 1.02 * pulse,
            hex_rgb(255.0, 110.0, 84.0) * 1.24 * pulse,
            in.param1 > 0.5
        );
    }
    default: {
        // kind == 26u: Animated Live Wind Streamline Streak (Zoom Earth style in TERRA-MCTL palette)
        // param0 = screen-space rotation angle (rad), param1 = speed_norm * life_fade (0..1)
        let rp = rot2d(p, in.param0);
        // Tapered streak pointing toward +Y (wind direction) with soft glowing tail toward -Y
        let along = clamp((rp.y + 0.85) / 1.70, 0.0, 1.0); // 0 = tail, 1 = head
        let width = mix(0.04, 0.14, along);
        let core = smoothstep(width, 0.015, abs(rp.x))
                 * smoothstep(-0.88, -0.10, rp.y)
                 * smoothstep(0.90, 0.62, rp.y);
        let alpha_w = core * along * in.param1 * 0.76;
        if (alpha_w < 0.02) {
            discard;
        }
        var wcol = hex_rgb(214.0, 246.0, 255.0) * 1.08;
        if (theme == 1) { wcol = hex_rgb(255.0, 224.0, 168.0) * 1.02; }
        else if (theme == 2) { wcol = hex_rgb(138.0, 255.0, 198.0) * 1.05; }
        return vec4<f32>(wcol, alpha_w);
    }
    }

    let alpha = clamp(max(fill_mask, outline_mask * 0.72), 0.0, 1.0);
    if (alpha < 0.02) {
        discard;
    }
    let final_col = mix(outline_dark, fill_col, clamp(fill_mask / max(alpha, 0.001), 0.0, 1.0));
    return vec4<f32>(final_col, alpha);
}
