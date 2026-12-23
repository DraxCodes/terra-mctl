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
//  27 = Nuclear Power Plant / Reactor (3-blade radioactive trefoil emblem inside containment ring)
//  28 = Megascale Power Station (high-voltage lightning bolt inside fuel-coded power hexagon)
//  29 = Ionizing Radiation Monitor (Safecast Geiger reticle + radial ticks, dose-coded)
//  30 = Global Financial Hub (Stock Exchange OPEN/CLOSED pulse or Central Bank gold crest)
//  31 = PeeringDB Tier-1 Datacenter (3-blade server-rack silhouette)
//  32 = Subsea Cable Fault / Maintenance Alert (warning triangle + broken link)
//  33 = Air Quality Sensor (OpenAQ v3 / Sensor.Community atmospheric ring, PM2.5 color-coded)
//  34 = Near-Earth Asteroid (NASA NeoWs / JPL Sentry faceted asteroid + orbital halo)
//  35 = Live Train / Locomotive (directional railcar capsule + headlight nose, category-coded)
//  36 = SondeHub Weather Balloon / Radiosonde (balloon canopy + tether + sonde payload)
//  37 = FAA NAS Airport Delay / Ground Stop (pulsing amber/crimson delay ring + runway bar)
//  38 = IOC Coastal Sea-Level Tide Gauge (tidal crest reticle)
//  39 = IMF PortWatch Maritime Chokepoint (strait gate chevrons)
//  40 = Open-Meteo River Flood Gauge (hydrological surge diamond)
//  41 = Regional Grid / Gas / BGP Routing Node (Energinet, UKPN fault, ENTSOG, RIPE RIS)
//  42 = Deep-Space Event (JPL Bolide Fireball, LIGO/Virgo GW Quadrupole, Fink Transient)
//  43 = Humanitarian / Outbreak Alert (IFRC GO emergency / WHO Disease Outbreak News)
//  44 = Ground Mobility / City / Biosphere Sighting (CBP, GBFS, EV/Fuel, City, iNat/GBIF/OBIS/BirdWeather)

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

fn sd_box(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-5), 0.0, 1.0);
    return length(pa - ba * h);
}

/// Tapered swept-wing pair symmetric across X = 0
fn sd_swept_wings(p: vec2<f32>, root_y: f32, tip_x: f32, sweep_y: f32, chord_root: f32, chord_tip: f32) -> f32 {
    let ax = abs(p.x);
    let t = clamp(ax / max(tip_x, 0.01), 0.0, 1.0);
    let center_y = mix(root_y, root_y - sweep_y, t);
    let half_c = mix(chord_root, chord_tip, t) * 0.5;
    let dy = abs(p.y - center_y) - half_c;
    let dx = ax - tip_x;
    return max(dx, dy);
}

/// Crisp Kelvin V-wake trailing behind a moving ship stern (y < stern_y)
fn ship_wake_alpha(rp: vec2<f32>, stern_y: f32, wake_len: f32, strength: f32) -> f32 {
    if (strength <= 0.02 || rp.y > stern_y) {
        return 0.0;
    }
    let back = stern_y - rp.y;
    if (back > wake_len) {
        return 0.0;
    }
    let t = clamp(back / max(wake_len, 0.01), 0.0, 1.0);
    let arm_x = 0.08 + t * 0.34;
    let d_arm = abs(abs(rp.x) - arm_x);
    let arm = smoothstep(0.085, 0.018, d_arm);
    let wash = smoothstep(arm_x + 0.03, 0.0, abs(rp.x)) * 0.24;
    let fade = (1.0 - t) * (1.0 - t) * smoothstep(0.0, 0.14, t);
    return clamp((arm * 0.72 + wash) * fade * strength, 0.0, 0.78);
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
    // Smooth close-zoom cue (0 above ~2,900 km, 1 below ~750 km) for velocity leaders & ship wakes
    let zoom_cue = smoothstep(1.46, 1.12, u.camera_pos.w);

    var fill_col = vec3<f32>(1.0);
    var fill_mask = 0.0;
    var outline_mask = 0.0;
    var extra_col = vec3<f32>(0.0);
    var extra_mask = 0.0;

    switch (in.kind) {
    case 0u: {
        // Civil Aircraft: refined high-DPI multi-part airliner SDF
        // param1 = subtype (0=narrowbody, 1=heavy widebody, 2=light/regional/rotor) + fract = alt_norm (0.05..0.95)
        let rp = rot2d(p, in.param0);
        let subtype = i32(floor(in.param1 + 0.01));
        let alt_norm = fract(in.param1);

        var d_shape = 1.0;
        if (subtype == 2) {
            // Light / Regional / Rotorcraft: compact slender fuselage + straighter mid-wing + tail
            let fuse = sd_segment(rp, vec2<f32>(0.0, -0.34), vec2<f32>(0.0, 0.42)) - 0.075;
            let wing = sd_swept_wings(rp, 0.08, 0.48, 0.08, 0.14, 0.08);
            let tail = sd_swept_wings(rp, -0.28, 0.21, 0.05, 0.09, 0.055);
            d_shape = min(fuse, min(wing, tail));
        } else if (subtype == 1) {
            // Heavy Widebody Airliner: long fuselage + broad swept wings + subtle twin nacelles + tailplane
            let fuse = sd_segment(rp, vec2<f32>(0.0, -0.46), vec2<f32>(0.0, 0.50)) - 0.085;
            let wing = sd_swept_wings(rp, 0.16, 0.64, 0.28, 0.20, 0.08);
            let tail = sd_swept_wings(rp, -0.36, 0.28, 0.12, 0.11, 0.055);
            let eng = sd_box(vec2<f32>(abs(rp.x) - 0.24, rp.y - 0.02), vec2<f32>(0.038, 0.085));
            d_shape = min(min(fuse, wing), min(tail, eng));
        } else {
            // Commercial Narrowbody Airliner: crisp swept-wing fuselage + horizontal stabilizer
            let fuse = sd_segment(rp, vec2<f32>(0.0, -0.42), vec2<f32>(0.0, 0.48)) - 0.078;
            let wing = sd_swept_wings(rp, 0.14, 0.56, 0.24, 0.17, 0.075);
            let tail = sd_swept_wings(rp, -0.33, 0.24, 0.10, 0.095, 0.05);
            d_shape = min(fuse, min(wing, tail));
        }

        fill_mask = smoothstep(0.055, -0.035, d_shape);
        outline_mask = smoothstep(0.19, 0.045, d_shape);

        // Altitude-graded luminous gold hierarchy (high cruise pops cleanly over low regional traffic)
        let col_low = hex_rgb(216.0, 180.0, 88.0) * 0.72;
        let col_hi  = hex_rgb(255.0, 238.0, 148.0) * 0.94;
        fill_col = mix(col_low, col_hi, smoothstep(0.10, 0.85, alt_norm));
        if (subtype == 1) {
            fill_col = mix(fill_col, hex_rgb(255.0, 246.0, 182.0) * 0.98, 0.35);
        } else if (subtype == 2) {
            fill_col = hex_rgb(232.0, 198.0, 112.0) * 0.76;
        }
        if (theme == 1) {
            fill_col = mix(hex_rgb(235.0, 184.0, 88.0) * 0.76, hex_rgb(255.0, 234.0, 148.0) * 0.94, alt_norm);
        }

        // Subtle close-zoom heading leader tick ahead of nose
        if (zoom_cue > 0.05 && alt_norm > 0.08) {
            let lead_len = 0.26 * zoom_cue * (0.55 + 0.45 * alt_norm);
            let d_lead = sd_segment(rp, vec2<f32>(0.0, 0.56), vec2<f32>(0.0, 0.56 + lead_len)) - 0.024;
            extra_mask = smoothstep(0.04, 0.0, d_lead) * 0.62 * zoom_cue;
            extra_col = fill_col * 1.10;
        }
    }
    case 1u: {
        // Commercial Ship: tapered cargo/container hull + stern bridge deck + close-zoom V-wake
        // param1 = subtype (0=cargo/tanker, 1=passenger/ferry) + fract = sog_norm (0..0.95)
        let rp = rot2d(p, in.param0);
        let subtype = i32(floor(in.param1 + 0.01));
        let sog_norm = fract(in.param1);

        let bow = rp.y - (0.58 - abs(rp.x) * 1.75);
        let stern = -0.36 - rp.y;
        let beam = abs(rp.x) - select(0.24, 0.27, subtype == 1);
        let d_hull = max(max(bow, stern), beam);
        // Stern bridge / superstructure highlight
        let bridge = sd_box(rp - vec2<f32>(0.0, -0.18), vec2<f32>(0.15, 0.075));

        fill_mask = smoothstep(0.05, -0.035, d_hull);
        outline_mask = smoothstep(0.18, 0.045, d_hull);
        let base_ship = select(
            hex_rgb(56.0, 232.0, 204.0) * 0.80,
            hex_rgb(116.0, 246.0, 232.0) * 0.88,
            subtype == 1
        );
        let bridge_m = smoothstep(0.035, -0.02, bridge);
        fill_col = mix(base_ship, hex_rgb(220.0, 255.0, 248.0) * 0.98, bridge_m * 0.52);
        if (theme == 1) {
            fill_col = mix(hex_rgb(255.0, 166.0, 74.0) * 0.78, hex_rgb(255.0, 224.0, 154.0), bridge_m * 0.45);
        }

        // Tapered Kelvin V-wake behind moving vessels at close zoom (sog > 2 kt)
        if (zoom_cue > 0.05 && sog_norm > 0.09) {
            let wake_len = 0.22 + 0.36 * sog_norm;
            let wake_a = ship_wake_alpha(rp, -0.36, wake_len, zoom_cue * (0.45 + 0.55 * sog_norm));
            extra_mask = wake_a;
            extra_col = mix(base_ship, hex_rgb(206.0, 248.0, 255.0), 0.55);
        }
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
        if (theme == 6) { fill_col = hex_rgb(255.0, 183.0, 63.0) * 1.45 * pulse; }
    }
    case 4u: {
        // Cable Landing Station: hollow circle
        let d_ring = abs(r - 0.56) - 0.16;
        fill_mask = smoothstep(0.10, -0.06, d_ring) * 0.55;
        outline_mask = smoothstep(0.24, 0.10, d_ring) * 0.40;
        fill_col = hex_rgb(37.0, 218.0, 177.0) * 0.55;
        if (theme == 3 || theme == 4 || theme == 6) { fill_col = hex_rgb(73.0, 202.0, 255.0) * 0.58; }
    }
    case 5u: {
        // Tier-1 IXP Hub: diamond + center dot
        let d_diam = abs((abs(p.x) + abs(p.y)) - 0.68) - 0.09;
        let d_dot = r - 0.24;
        let d_ixp = min(d_diam, d_dot);
        fill_mask = smoothstep(0.07, -0.03, d_ixp);
        outline_mask = smoothstep(0.20, 0.07, d_ixp);
        fill_col = hex_rgb(56.0, 255.0, 210.0) * 0.85;
        if (theme == 3 || theme == 4 || theme == 6) { fill_col = hex_rgb(96.0, 210.0, 255.0) * 0.85; }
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
        if (theme == 6) { fill_col = hex_rgb(255.0, 183.0, 63.0); }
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
        // Military Aircraft: tactical fighter delta-wing (sub 0) vs heavy military tanker/airlifter (sub 1)
        // Restrained crimson-amber tactical halo + close-zoom heading leader tick
        let rp = rot2d(p, in.param0);
        let subtype = i32(floor(in.param1 + 0.01));
        let alt_norm = fract(in.param1);

        var d_mil = 1.0;
        if (subtype >= 1) {
            // Heavy military transport / tanker / ISR airframe (swept wings + high T-tail)
            let fuse = sd_segment(rp, vec2<f32>(0.0, -0.46), vec2<f32>(0.0, 0.50)) - 0.09;
            let wing = sd_swept_wings(rp, 0.14, 0.62, 0.22, 0.20, 0.09);
            let t_tail = sd_swept_wings(rp, -0.40, 0.30, 0.08, 0.10, 0.06);
            d_mil = min(fuse, min(wing, t_tail));
        } else {
            // Tactical fighter / recon delta-wing silhouette
            let fuse = sd_segment(rp, vec2<f32>(0.0, -0.42), vec2<f32>(0.0, 0.56)) - 0.075;
            let delta = max(max(rp.y - (0.34 - abs(rp.x) * 1.15), -0.34 - rp.y), abs(rp.x) - 0.56);
            let tail = sd_swept_wings(rp, -0.34, 0.26, 0.10, 0.11, 0.06);
            d_mil = min(fuse, min(delta, tail));
        }

        let halo = abs(r - 0.78) - 0.04;
        fill_mask = max(smoothstep(0.055, -0.03, d_mil), smoothstep(0.055, -0.02, halo) * 0.64);
        outline_mask = smoothstep(0.19, 0.045, d_mil);
        fill_col = hex_rgb(255.0, 96.0, 68.0) * 1.06;

        if (zoom_cue > 0.05 && alt_norm > 0.06) {
            let lead_len = 0.28 * zoom_cue;
            let d_lead = sd_segment(rp, vec2<f32>(0.0, 0.60), vec2<f32>(0.0, 0.60 + lead_len)) - 0.025;
            extra_mask = smoothstep(0.04, 0.0, d_lead) * 0.72 * zoom_cue;
            extra_col = hex_rgb(255.0, 148.0, 108.0);
        }
    }
    case 22u: {
        // Military / Naval Warship: angular narrow destroyer hull + superstructure diamond + radar ring + wake
        let rp = rot2d(p, in.param0);
        let sog_norm = fract(in.param1);
        let bow = rp.y - (0.64 - abs(rp.x) * 2.15);
        let stern = -0.40 - rp.y;
        let beam = abs(rp.x) - 0.22;
        let d_hull = max(max(bow, stern), beam);
        let super_d = (abs(rp.x) + abs(rp.y - 0.02)) - 0.16;
        let ring = abs(r - 0.78) - 0.042;
        let hull_m = smoothstep(0.05, -0.03, d_hull);
        let ring_m = smoothstep(0.055, -0.02, ring) * 0.66;
        fill_mask = max(hull_m, ring_m);
        outline_mask = smoothstep(0.18, 0.045, d_hull);
        let super_m = smoothstep(0.035, -0.02, super_d);
        fill_col = mix(hex_rgb(255.0, 88.0, 76.0) * 1.04, hex_rgb(255.0, 214.0, 186.0), super_m * 0.45);

        if (zoom_cue > 0.05 && sog_norm > 0.09) {
            let wake_len = 0.24 + 0.34 * sog_norm;
            extra_mask = ship_wake_alpha(rp, -0.40, wake_len, zoom_cue * (0.48 + 0.52 * sog_norm));
            extra_col = hex_rgb(255.0, 162.0, 144.0);
        }
    }
    case 23u: {
        // Fishing Trawler: compact wide-beam hull + forward wheelhouse + emerald-lime marker + wake
        let rp = rot2d(p, in.param0);
        let sog_norm = fract(in.param1);
        let bow = rp.y - (0.50 - abs(rp.x) * 1.45);
        let stern = -0.34 - rp.y;
        let beam = abs(rp.x) - 0.29;
        let d_hull = max(max(bow, stern), beam);
        let cabin = sd_box(rp - vec2<f32>(0.0, 0.06), vec2<f32>(0.15, 0.09));
        fill_mask = smoothstep(0.05, -0.035, d_hull);
        outline_mask = smoothstep(0.18, 0.045, d_hull);
        let cab_m = smoothstep(0.035, -0.02, cabin);
        let base_fish = hex_rgb(76.0, 248.0, 152.0) * 0.88;
        fill_col = mix(base_fish, hex_rgb(212.0, 255.0, 228.0), cab_m * 0.45);

        if (zoom_cue > 0.05 && sog_norm > 0.09) {
            let wake_len = 0.20 + 0.30 * sog_norm;
            extra_mask = ship_wake_alpha(rp, -0.34, wake_len, zoom_cue * (0.42 + 0.50 * sog_norm));
            extra_col = hex_rgb(168.0, 255.0, 212.0);
        }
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
    case 27u: {
        // Nuclear Power Plant / Reactor: authentic 3-blade radioactive trefoil inside containment ring!
        // param1: 0 = Operating (#BEFF3B), 1 = Construction/Commissioning (#FFB838), 2 = Shutdown/Floating (#64E4FF)
        let ang = atan2(p.y, p.x);
        // 3 symmetrical 60-degree blades centered at 30°, 150°, 270°
        let sector = sin(3.0 * ang);
        let blade_band = smoothstep(0.23, 0.28, r) * smoothstep(0.70, 0.64, r);
        let blades = smoothstep(0.18, 0.42, sector) * blade_band;
        let core = smoothstep(0.18, 0.11, r);
        let ring = smoothstep(0.06, 0.015, abs(r - 0.84));
        let d_outline = min(abs(r - 0.84), r - 0.72);
        fill_mask = clamp(max(max(blades, core), ring * 0.92), 0.0, 1.0);
        outline_mask = smoothstep(0.16, 0.02, d_outline) * 0.85;
        let pulse = 0.90 + 0.10 * sin(time * 2.6 + in.param0 * 6.28);
        let mode = i32(in.param1 + 0.5);
        if (mode == 1) {
            fill_col = hex_rgb(255.0, 188.0, 56.0) * 1.15 * pulse;
        } else if (mode >= 2) {
            fill_col = hex_rgb(98.0, 224.0, 255.0) * 1.05 * pulse;
        } else {
            fill_col = hex_rgb(190.0, 255.0, 59.0) * 1.15 * pulse;
        }
    }
    case 28u: {
        // Megascale Power Station: crisp high-voltage lightning bolt inside a fuel-coded hexagon!
        // param1: 1=Hydro (#3AE8FF), 2=Solar (#FFD84A), 3=Wind (#58FF9C), 4=LNG/Gas (#FF9442)
        let q = abs(p);
        let hex_d = max(q.x * 0.866025 + q.y * 0.5, q.y) - 0.78;
        let hex_ring = abs(hex_d) - 0.075;
        // 3-segment crisp lightning bolt
        var db = sd_segment(p, vec2<f32>(0.12, 0.48), vec2<f32>(-0.22, 0.02));
        db = min(db, sd_segment(p, vec2<f32>(-0.22, 0.02), vec2<f32>(0.20, 0.02)));
        db = min(db, sd_segment(p, vec2<f32>(0.20, 0.02), vec2<f32>(-0.14, -0.48)));
        let bolt_d = db - 0.085;
        let d_all = min(hex_ring, bolt_d);
        fill_mask = smoothstep(0.06, -0.025, d_all);
        outline_mask = smoothstep(0.18, 0.04, min(hex_d, bolt_d)) * 0.82;
        let fkind = i32(in.param1 + 0.5);
        if (fkind == 1) {
            fill_col = hex_rgb(58.0, 232.0, 255.0) * 1.05;
        } else if (fkind == 2) {
            fill_col = hex_rgb(255.0, 216.0, 74.0) * 1.10;
        } else if (fkind == 3) {
            fill_col = hex_rgb(88.0, 255.0, 156.0) * 1.05;
        } else {
            fill_col = hex_rgb(255.0, 148.0, 66.0) * 1.08;
        }
    }
    case 29u: {
        // Safecast Ionizing Radiation Sensor: Geiger reticle + 3 radial 120-deg ticks
        // param1: dose norm (0..1 -> 0..1.0 uSv/h)
        let ring = abs(r - 0.62) - 0.08;
        let core = r - 0.20;
        let ang = atan2(p.y, p.x);
        let ticks = smoothstep(0.75, 0.94, cos(3.0 * ang))
            * smoothstep(0.62, 0.70, r)
            * smoothstep(0.95, 0.86, r);
        let d = min(ring, core);
        fill_mask = clamp(max(smoothstep(0.06, -0.025, d) * 0.90, ticks * 0.88), 0.0, 1.0);
        outline_mask = smoothstep(0.18, 0.05, d) * 0.72;
        let dose = clamp(in.param1, 0.0, 1.0);
        if (dose < 0.35) {
            fill_col = hex_rgb(88.0, 245.0, 156.0) * 0.96;
        } else if (dose < 0.70) {
            fill_col = hex_rgb(255.0, 216.0, 74.0) * 1.12;
        } else {
            fill_col = hex_rgb(255.0, 78.0, 104.0) * 1.32;
        }
    }
    case 30u: {
        // Global Financial Hub: Stock Exchange (OPEN emerald pulse / CLOSED slate) or Central Bank (gold crest)
        // param1: 0 = Exchange CLOSED, 1 = Exchange OPEN, 2 = Central Bank
        let q = abs(p);
        let oct = max(max(q.x, q.y), (q.x + q.y) * 0.7071) - 0.74;
        let oct_ring = abs(oct) - 0.085;
        let inner = (q.x + q.y) - 0.34;
        let mode = i32(in.param1 + 0.5);
        if (mode >= 2) {
            // Central Bank: gold octagonal vault + twin horizontal currency bars
            let bar1 = sd_box(p - vec2<f32>(0.0, 0.14), vec2<f32>(0.34, 0.06));
            let bar2 = sd_box(p - vec2<f32>(0.0, -0.14), vec2<f32>(0.34, 0.06));
            let d = min(oct_ring, min(bar1, bar2));
            fill_mask = smoothstep(0.06, -0.025, d);
            outline_mask = smoothstep(0.18, 0.04, oct) * 0.85;
            fill_col = hex_rgb(255.0, 214.0, 88.0) * 1.14;
        } else {
            let d = min(oct_ring, inner);
            let pulse = select(1.0, 0.86 + 0.14 * sin(time * 3.4), mode == 1);
            fill_mask = smoothstep(0.06, -0.025, d);
            outline_mask = smoothstep(0.18, 0.04, oct) * 0.82;
            fill_col = select(
                hex_rgb(112.0, 168.0, 198.0) * 0.86,
                hex_rgb(72.0, 255.0, 148.0) * 1.18 * pulse,
                mode == 1
            );
        }
    }
    case 31u: {
        // PeeringDB Tier-1 Datacenter / IXP Facility: 3-blade server-rack silhouette!
        let b1 = sd_box(p - vec2<f32>(0.0, 0.44), vec2<f32>(0.56, 0.13));
        let b2 = sd_box(p, vec2<f32>(0.56, 0.13));
        let b3 = sd_box(p - vec2<f32>(0.0, -0.44), vec2<f32>(0.56, 0.13));
        let d_rack = min(b1, min(b2, b3));
        fill_mask = smoothstep(0.06, -0.025, d_rack) * 0.90;
        outline_mask = smoothstep(0.18, 0.04, d_rack) * 0.72;
        // Mega peering hubs (param1 > 0.5) glow vibrant cyber-violet, regional hubs cool cyan
        fill_col = mix(
            hex_rgb(68.0, 224.0, 255.0) * 0.90,
            hex_rgb(172.0, 134.0, 255.0) * 1.12,
            clamp(in.param1, 0.0, 1.0)
        );
    }
    case 32u: {
        // Subsea Cable Fault / Maintenance Alert: crisp warning triangle + horizontal fault bar
        let tri = max(max(p.y + 0.48 - (0.98 - abs(p.x) * 1.48), -0.64 - p.y), abs(p.x) - 0.74);
        let tri_ring = abs(tri) - 0.09;
        let bar = sd_box(p - vec2<f32>(0.0, -0.14), vec2<f32>(0.26, 0.08));
        let d = min(tri_ring, bar);
        fill_mask = smoothstep(0.06, -0.025, d);
        outline_mask = smoothstep(0.18, 0.04, tri) * 0.80;
        fill_col = hex_rgb(255.0, 108.0, 158.0) * 1.18;
    }
    case 33u: {
        // OpenAQ Air Quality Station: clean atmospheric ring + inner molecule dot
        let ring = abs(r - 0.64) - 0.10;
        let dot_c = r - 0.22;
        let d = min(ring, dot_c);
        fill_mask = smoothstep(0.07, -0.03, d) * 0.88;
        outline_mask = smoothstep(0.20, 0.06, d) * 0.65;
        let pm = clamp(in.param1, 0.0, 1.0);
        if (pm < 0.30)      { fill_col = hex_rgb(74.0, 232.0, 142.0) * 0.92; }
        else if (pm < 0.65) { fill_col = hex_rgb(245.0, 218.0, 72.0) * 1.02; }
        else                { fill_col = hex_rgb(255.0, 104.0, 72.0) * 1.14; }
    }
    case 34u: {
        // Near-Earth Asteroid (NASA NeoWs): tumbling faceted asteroid + orbital warning halo
        let rp = rot2d(p, time * 0.8 + in.param0 * 6.28);
        let ang = atan2(rp.y, rp.x);
        let rock_r = 0.42 + 0.11 * sin(5.0 * ang) + 0.07 * cos(3.0 * ang);
        let d_rock = r - rock_r;
        let halo = abs(r - 0.82) - 0.05;
        let is_haz = in.param1 > 0.5;
        let pulse = select(1.0, 0.84 + 0.16 * sin(time * 4.0), is_haz);
        fill_mask = max(smoothstep(0.06, -0.03, d_rock), smoothstep(0.06, -0.02, halo) * 0.72);
        outline_mask = smoothstep(0.18, 0.05, d_rock) * 0.80;
        fill_col = select(
            hex_rgb(255.0, 178.0, 92.0) * 1.08,
            hex_rgb(255.0, 86.0, 138.0) * 1.32 * pulse,
            is_haz
        );
    }
    case 35u: {
        // Live Train / Locomotive: sleek directional railcar capsule + illuminated headlight nose
        // param0 = screen-space heading (rad), param1 = category (0=HighSpeed,1=InterCity,2=Regional,3=Commuter,4=Metro,5=Freight) + fract delay_flag
        let rp = rot2d(p, in.param0);
        let cat = i32(floor(in.param1 + 0.01));
        let body = sd_box(rp, vec2<f32>(0.22, 0.56)) - 0.08;
        let nose = length(rp - vec2<f32>(0.0, 0.52)) - 0.14;
        let d_train = min(body, nose);
        fill_mask = smoothstep(0.06, -0.03, d_train);
        outline_mask = smoothstep(0.20, 0.04, d_train);
        if (cat == 0)      { fill_col = hex_rgb(86.0, 236.0, 255.0) * 1.12; }  // High-Speed electric cyan
        else if (cat == 1) { fill_col = hex_rgb(255.0, 204.0, 96.0) * 1.08; }  // InterCity luminous amber
        else if (cat == 2) { fill_col = hex_rgb(245.0, 176.0, 86.0) * 0.96; }  // Regional warm gold
        else if (cat == 3) { fill_col = hex_rgb(102.0, 245.0, 168.0) * 1.02; } // Commuter rail mint
        else if (cat == 4) { fill_col = hex_rgb(168.0, 148.0, 255.0) * 1.05; } // Metro/Tram violet
        else               { fill_col = hex_rgb(232.0, 142.0, 92.0) * 0.96; }  // Freight copper
        // Crisp headlight glint at nose (+Y), close-zoom forward velocity tick, plus pulsing amber ring if delayed >= 5 min
        let is_delayed = fract(in.param1) >= 0.4;
        let d_lamp = length(rp - vec2<f32>(0.0, 0.50)) - 0.08;
        let lamp_m = smoothstep(0.05, -0.02, d_lamp) * 0.95;
        let d_leader = sd_segment(rp, vec2<f32>(0.0, 0.64), vec2<f32>(0.0, 0.94)) - 0.045;
        let leader_m = smoothstep(0.04, -0.02, d_leader) * 0.55;
        let delay_ring = select(0.0, smoothstep(0.08, 0.0, abs(r - 0.78) - 0.05) * (0.55 + 0.35 * sin(time * 3.8)), is_delayed);
        extra_mask = max(max(lamp_m, leader_m), delay_ring);
        extra_col = select(hex_rgb(255.0, 252.0, 232.0) * 1.30, hex_rgb(255.0, 178.0, 64.0) * 1.18, delay_ring > max(lamp_m, leader_m));
    }
    case 36u: {
        // SondeHub Weather Balloon (Radiosonde): high-altitude canopy + tether + sonde payload
        // param1 > 0.5 = descending (post-burst), else ascending
        let canopy = length(p - vec2<f32>(0.0, 0.24)) - 0.36;
        let tether = sd_segment(p, vec2<f32>(0.0, -0.10), vec2<f32>(0.0, -0.52)) - 0.04;
        let sonde = sd_box(p - vec2<f32>(0.0, -0.60), vec2<f32>(0.12, 0.09));
        let d = min(canopy, min(tether, sonde));
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.20, 0.05, d) * 0.85;
        let desc = in.param1 > 0.5;
        fill_col = select(
            hex_rgb(122.0, 244.0, 255.0) * 1.15,
            hex_rgb(255.0, 174.0, 96.0) * 1.12,
            desc
        );
    }
    case 37u: {
        // FAA NAS Airport Delay / Ground Stop: pulsing delay ring + runway bar
        let ring = abs(r - 0.72) - 0.11;
        let bar = sd_box(rot2d(p, 0.785), vec2<f32>(0.42, 0.08));
        let d = min(ring, bar);
        let severe = in.param1 > 0.5;
        let pulse = 0.82 + 0.18 * sin(time * 4.2 + in.param0);
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.18, 0.05, d) * 0.85;
        fill_col = select(
            hex_rgb(255.0, 198.0, 74.0) * 1.15 * pulse,
            hex_rgb(255.0, 82.0, 96.0) * 1.30 * pulse,
            severe
        );
    }
    case 38u: {
        // IOC Coastal Sea-Level Tide Gauge: crisp tidal crest inside coastal reticle
        let ring = abs(r - 0.66) - 0.09;
        let wave_y = 0.14 * sin(p.x * 7.5);
        let wave = abs(p.y - wave_y) - 0.075;
        let wave_clip = max(wave, r - 0.54);
        let d = min(ring, wave_clip);
        fill_mask = smoothstep(0.06, -0.03, d) * 0.92;
        outline_mask = smoothstep(0.18, 0.05, d) * 0.72;
        fill_col = hex_rgb(66.0, 232.0, 255.0) * 1.08;
    }
    case 39u: {
        // IMF PortWatch Maritime Chokepoint: twin inward strait gate chevrons
        let g1 = sd_segment(p, vec2<f32>(-0.62, 0.44), vec2<f32>(-0.18, 0.0)) - 0.08;
        let g2 = sd_segment(p, vec2<f32>(-0.62, -0.44), vec2<f32>(-0.18, 0.0)) - 0.08;
        let g3 = sd_segment(p, vec2<f32>(0.62, 0.44), vec2<f32>(0.18, 0.0)) - 0.08;
        let g4 = sd_segment(p, vec2<f32>(0.62, -0.44), vec2<f32>(0.18, 0.0)) - 0.08;
        let d = min(min(g1, g2), min(g3, g4));
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.18, 0.05, d) * 0.85;
        let stress = clamp(in.param1, 0.0, 1.0);
        fill_col = mix(
            hex_rgb(76.0, 242.0, 198.0) * 1.05,
            hex_rgb(255.0, 134.0, 76.0) * 1.22,
            stress
        );
    }
    case 40u: {
        // Open-Meteo River Flood Gauge: hydro diamond + surge ring
        let diam = (abs(p.x) + abs(p.y)) - 0.62;
        let ring = abs(diam) - 0.09;
        let core = length(p) - 0.22;
        let d = min(ring, core);
        let sev = clamp(in.param1, 0.0, 1.0);
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.18, 0.05, d) * 0.80;
        fill_col = mix(
            hex_rgb(76.0, 206.0, 255.0) * 1.02,
            hex_rgb(255.0, 102.0, 82.0) * 1.24,
            sev
        );
    }
    case 41u: {
        // Regional Grid / Gas / BGP Routing Node (0=Energinet, 1=UKPN fault, 2=ENTSOG gas, 3=RIPE RIS BGP)
        let sub = i32(floor(in.param1 + 0.01));
        let hex = max(abs(p.x) * 0.866 + abs(p.y) * 0.5, abs(p.y)) - 0.62;
        let ring = abs(hex) - 0.10;
        let dot_c = r - 0.22;
        let d = min(ring, dot_c);
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.18, 0.05, d) * 0.82;
        if (sub == 0)      { fill_col = hex_rgb(82.0, 246.0, 152.0) * 1.10; } // Energinet live grid
        else if (sub == 1) { fill_col = hex_rgb(255.0, 96.0, 86.0) * 1.22; }  // UKPN fault
        else if (sub == 2) { fill_col = hex_rgb(92.0, 218.0, 255.0) * 1.08; } // ENTSOG gas flow
        else               { fill_col = hex_rgb(196.0, 134.0, 255.0) * 1.18; }// RIPE RIS BGP churn
    }
    case 42u: {
        // Deep-Space Event (0=JPL Fireball bolide, 1=LIGO/Virgo GW ripple, 2=Fink optical transient)
        let sub = i32(floor(in.param1 + 0.01));
        let star_h = sd_box(p, vec2<f32>(0.68, 0.07));
        let star_v = sd_box(p, vec2<f32>(0.07, 0.68));
        let core = r - 0.24;
        let wave = abs(r - (0.48 + 0.28 * fract(time * 0.6 + in.param0))) - 0.06;
        let d = select(min(min(star_h, star_v), core), min(core, wave), sub == 1);
        let retracted_dim = select(1.0, 0.35, in.param0 < -0.5);
        fill_mask = smoothstep(0.06, -0.03, d) * retracted_dim;
        outline_mask = smoothstep(0.18, 0.05, core) * 0.80 * retracted_dim;
        if (sub == 0)      { fill_col = hex_rgb(255.0, 182.0, 74.0) * 1.28; }  // Bolide fireball
        else if (sub == 1) { fill_col = hex_rgb(174.0, 146.0, 255.0) * 1.24; } // Gravitational wave
        else               { fill_col = hex_rgb(122.0, 242.0, 255.0) * 1.22; } // Fink transient
    }
    case 43u: {
        // Humanitarian / Public Health Alert (IFRC GO / WHO DON): medical cross inside soft ring
        let ring = abs(r - 0.70) - 0.09;
        let hbar = sd_box(p, vec2<f32>(0.36, 0.11));
        let vbar = sd_box(p, vec2<f32>(0.11, 0.36));
        let d = min(ring, min(hbar, vbar));
        fill_mask = smoothstep(0.06, -0.03, d);
        outline_mask = smoothstep(0.18, 0.05, d) * 0.85;
        let is_who = in.param1 > 0.5;
        fill_col = select(
            hex_rgb(255.0, 152.0, 76.0) * 1.15,
            hex_rgb(255.0, 102.0, 128.0) * 1.20,
            is_who
        );
    }
    case 44u: {
        // Ground Mobility / City / Biosphere (0=Border, 1=GBFS/EV/Fuel, 2=City/911, 3=Biosphere)
        let sub = i32(floor(in.param1 + 0.01));
        let ring = abs(r - 0.58) - 0.11;
        let dot_c = r - 0.20;
        let d = min(ring, dot_c);
        fill_mask = smoothstep(0.06, -0.03, d) * 0.90;
        outline_mask = smoothstep(0.18, 0.05, d) * 0.72;
        if (sub == 0)      { fill_col = hex_rgb(255.0, 212.0, 96.0) * 1.10; } // CBP Border crossing
        else if (sub == 1) { fill_col = hex_rgb(92.0, 236.0, 198.0) * 1.04; } // GBFS / EV / Fuel
        else if (sub == 2) { fill_col = hex_rgb(255.0, 126.0, 92.0) * 1.14; } // Seattle 911 / Melbourne
        else               { fill_col = hex_rgb(122.0, 246.0, 126.0) * 1.06; }// Biosphere sighting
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

    let body_alpha = clamp(max(fill_mask, outline_mask * 0.74), 0.0, 1.0);
    let alpha = clamp(max(body_alpha, extra_mask), 0.0, 1.0);
    if (alpha < 0.02) {
        discard;
    }
    let body_col = mix(outline_dark, fill_col, clamp(fill_mask / max(body_alpha, 0.001), 0.0, 1.0));
    let final_col = mix(extra_col, body_col, clamp(body_alpha / max(alpha, 0.001), 0.0, 1.0));
    return vec4<f32>(final_col, alpha);
}
