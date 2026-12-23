// TERRA-MCTL Crisp Vector Lines Shader (Linear RGB, Horizon-Faded Surface Overlays):
// - Kind 0/1: Minor/Major Graticule
// - Kind 2/3: Country Borders & Pixel-Perfect Coastlines
// - Kind 4: Maritime Shipping Lanes (continuous dashed)
// - Kind 5: TeleGeography Submarine Cables (restrained 20% body + 10% staggered optical pulses)
// - Kind 6/7/8/9: Secondary Orbits, ISS Priority Orbit, Footprint Ring, Altitude Stalk
// - Kind 10/11: NASA Deep Space Network Uplink (#52E4FF outward ticks) & Downlink (#DCA5FF inward ticks)
// - Kind 12: NOAA NWS Severe / Tornado Warning Polygon Perimeters (#FF49B2)
// - Kind 13: Global Mainline Railway Corridors (Natural Earth 1:10m Public Domain, crisp tie-cadence track)

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    camera_right: vec4<f32>,    // w = morph
    camera_up: vec4<f32>,       // w = time_sec
    sun_dir: vec4<f32>,
    viewport: vec4<f32>,        // z = theme_id, w = cable_pulse_speed
    fx_params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: FrameUniforms;

struct LineIn {
    @location(0) pos_globe: vec3<f32>,
    @location(1) pos_flat: vec2<f32>,
    @location(2) phase: f32,
    @location(3) kind: u32,
    @location(4) seed: f32,
};

struct LineOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) horizon_fade: f32,
    @location(1) phase: f32,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) seed: f32,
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
fn vs_line(in: LineIn) -> LineOut {
    let morph = u.camera_right.w;
    var z_flat = 0.0015;
    if (in.kind == 0u || in.kind == 1u) { z_flat = 0.0012; }
    else if (in.kind == 2u) { z_flat = 0.0018; }
    else if (in.kind == 4u) { z_flat = 0.0020; }
    else if (in.kind == 3u) { z_flat = 0.0024; }
    else if (in.kind == 5u) { z_flat = 0.0028; }
    else if (in.kind == 13u) { z_flat = 0.0029; }
    else if (in.kind == 12u) { z_flat = 0.0033; }
    else if (in.kind >= 6u) { z_flat = 0.0040; }

    let flat_pos = vec3<f32>(in.pos_flat.x, in.pos_flat.y, z_flat);
    let world = mix(in.pos_globe, flat_pos, morph);

    let n = normalize(in.pos_globe);
    let v_dir = normalize(u.camera_pos.xyz - in.pos_globe);
    let ndotv = dot(n, v_dir);
    let limb_fade = mix(smoothstep(0.02, 0.16, ndotv), 1.0, morph);

    var out: LineOut;
    out.clip_pos = u.view_proj * vec4<f32>(world, 1.0);
    out.horizon_fade = select(limb_fade, 1.0, in.kind == 3u || in.kind >= 6u);
    out.phase = in.phase;
    out.kind = in.kind;
    out.seed = in.seed;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    let theme = i32(u.viewport.z + 0.5);
    let time = u.camera_up.w;
    let pulse_speed = u.viewport.w;

    var col = vec3<f32>(0.2, 1.0, 0.5);
    var alpha = 0.85;

    if (in.kind == 0u) {
        // Minor graticule (quiet 7% reference grid)
        if (theme == 0)      { col = hex_rgb(56.0, 255.0, 138.0) * 0.50; alpha = 0.07; }
        else if (theme == 1) { col = hex_rgb(255.0, 178.0, 44.0) * 0.50; alpha = 0.07; }
        else if (theme == 2) { col = hex_rgb(0.0, 255.0, 90.0) * 0.42;   alpha = 0.07; }
        else if (theme == 3) { col = hex_rgb(96.0, 198.0, 255.0) * 0.48; alpha = 0.07; }
        else if (theme == 4 || theme == 6) { col = hex_rgb(120.0, 200.0, 255.0) * 0.42; alpha = 0.06; }
        else                 { col = hex_rgb(64.0, 232.0, 232.0) * 0.62; alpha = 0.13; }
    } else if (in.kind == 1u) {
        // Major graticule (Equator / Prime Meridian)
        if (theme == 0)      { col = hex_rgb(56.0, 255.0, 138.0) * 0.68; alpha = 0.18; }
        else if (theme == 1) { col = hex_rgb(255.0, 178.0, 44.0) * 0.68; alpha = 0.18; }
        else if (theme == 2) { col = hex_rgb(0.0, 255.0, 90.0) * 0.62;   alpha = 0.16; }
        else if (theme == 3) { col = hex_rgb(96.0, 198.0, 255.0) * 0.62; alpha = 0.16; }
        else if (theme == 4 || theme == 6) { col = hex_rgb(120.0, 200.0, 255.0) * 0.56; alpha = 0.14; }
        else                 { col = hex_rgb(64.0, 232.0, 232.0) * 0.80; alpha = 0.26; }
    } else if (in.kind == 2u) {
        // Country borders (#32C77A @ 24% in MCTL)
        if (theme == 0)      { col = hex_rgb(50.0, 199.0, 122.0) * 0.62; alpha = 0.24; }
        else if (theme == 1) { col = hex_rgb(225.0, 152.0, 38.0) * 0.62; alpha = 0.24; }
        else if (theme == 2) { col = hex_rgb(14.0, 210.0, 82.0) * 0.55;  alpha = 0.22; }
        else if (theme == 3) { col = hex_rgb(126.0, 162.0, 198.0) * 0.62; alpha = 0.26; }
        else if (theme == 4 || theme == 6) { col = hex_rgb(170.0, 198.0, 222.0) * 0.52; alpha = 0.18; }
        else                 { col = hex_rgb(64.0, 216.0, 224.0) * 0.68; alpha = 0.28; }
    } else if (in.kind == 3u) {
        // Pixel-perfect coastlines — crisp separation over Doppler radar & cloud veils across all themes
        if (theme == 0)      { col = hex_rgb(64.0, 255.0, 146.0) * 0.84; alpha = 0.78; }
        else if (theme == 1) { col = hex_rgb(255.0, 184.0, 56.0) * 0.84; alpha = 0.78; }
        else if (theme == 2) { col = hex_rgb(16.0, 255.0, 102.0) * 0.82; alpha = 0.78; }
        else if (theme == 3) { col = hex_rgb(112.0, 210.0, 255.0) * 0.84; alpha = 0.80; }
        else if (theme == 4 || theme == 6) { col = hex_rgb(138.0, 212.0, 255.0) * 0.66; alpha = 0.44; }
        else                 { col = hex_rgb(76.0, 240.0, 240.0) * 0.86; alpha = 0.82; }
    } else if (in.kind == 4u) {
        // Maritime shipping corridors (clean 4-on / 7-off dashes)
        let dash_cycle = fract(in.phase * 1.35 - time * 0.08 + in.seed * 3.0);
        let dash = smoothstep(0.0, 0.05, dash_cycle) * (1.0 - smoothstep(0.36, 0.42, dash_cycle));
        if (dash < 0.04) {
            discard;
        }
        if (theme == 0)      { col = hex_rgb(44.0, 210.0, 174.0) * 0.45; alpha = 0.22 * dash; }
        else if (theme == 1) { col = hex_rgb(245.0, 146.0, 56.0) * 0.45; alpha = 0.22 * dash; }
        else if (theme == 2) { col = hex_rgb(18.0, 210.0, 132.0) * 0.42; alpha = 0.20 * dash; }
        else if (theme == 3) { col = hex_rgb(60.0, 212.0, 196.0) * 0.50; alpha = 0.22 * dash; }
        else if (theme == 4 || theme == 6) { col = hex_rgb(76.0, 224.0, 206.0) * 0.50; alpha = 0.22 * dash; }
        else                 { col = hex_rgb(92.0, 238.0, 208.0) * 0.50; alpha = 0.24 * dash; }
    } else if (in.kind == 5u) {
        // TeleGeography Submarine Cables — capacity-weighted optical throughput (in.seed = 0.12..1.0 normalized Tbps!)
        let cap_w = clamp(in.seed, 0.12, 1.0);
        let speed_scale = 0.55 + cap_w * 0.95;
        let active_slot = fract(cap_w * 13.37 + floor(time * (0.07 + 0.08 * cap_w)) * 0.19);
        // High-capacity 150-400 Tbps trunks pulse much more frequently than low-capacity spurs
        let active_thresh = mix(0.88, 0.42, cap_w);
        let pulse_active = smoothstep(active_thresh, min(active_thresh + 0.08, 0.98), active_slot);

        let q_fwd = fract(in.phase * (0.50 + 0.45 * cap_w) - time * 0.22 * speed_scale * pulse_speed + cap_w * 5.13);
        let d_fwd = min(q_fwd, 1.0 - q_fwd);
        let p_fwd = exp(-1000.0 * d_fwd * d_fwd);

        let q_rev = fract(-in.phase * (0.45 + 0.35 * cap_w) - time * 0.16 * speed_scale * pulse_speed + cap_w * 2.89);
        let d_rev = min(q_rev, 1.0 - q_rev);
        let p_rev = exp(-1200.0 * d_rev * d_rev) * (0.30 + 0.35 * cap_w);

        let packet = clamp((p_fwd + p_rev) * pulse_active, 0.0, 1.0);

        var base_c = hex_rgb(37.0, 218.0, 177.0);
        var head_c = hex_rgb(210.0, 255.0, 240.0);
        if (theme == 1) {
            base_c = hex_rgb(255.0, 147.0, 64.0);
            head_c = hex_rgb(255.0, 241.0, 194.0);
        } else if (theme == 2) {
            base_c = hex_rgb(0.0, 233.0, 145.0);
            head_c = hex_rgb(216.0, 255.0, 228.0);
        } else if (theme == 3) {
            base_c = hex_rgb(73.0, 202.0, 255.0);
            head_c = hex_rgb(225.0, 248.0, 255.0);
        } else if (theme == 4 || theme == 6) {
            base_c = hex_rgb(57.0, 206.0, 255.0);
            head_c = hex_rgb(230.0, 250.0, 255.0);
        } else if (theme == 5) {
            base_c = hex_rgb(221.0, 135.0, 255.0);
            head_c = hex_rgb(255.0, 224.0, 255.0);
        }

        col = base_c * (0.22 + 0.26 * cap_w) + head_c * packet * (0.85 + 0.55 * cap_w);
        alpha = clamp(0.16 + 0.16 * cap_w + 0.70 * packet, 0.0, 1.0);
    } else if (in.kind == 6u) {
        // Secondary satellite orbits (quiet)
        let fade = smoothstep(0.0, 0.15, in.phase) * (1.0 - smoothstep(0.82, 1.0, in.phase));
        col = hex_rgb(130.0, 235.0, 185.0) * 0.45;
        if (theme == 1) { col = hex_rgb(255.0, 192.0, 74.0) * 0.45; }
        else if (theme >= 3) { col = hex_rgb(165.0, 208.0, 255.0) * 0.45; }
        alpha = 0.16 * fade;
    } else if (in.kind == 7u) {
        // ISS / Selected spacecraft priority orbit track
        let pulse = 0.90 + 0.10 * sin(in.phase * 24.0 - time * 2.5);
        col = hex_rgb(255.0, 241.0, 166.0) * 1.08 * pulse;
        if (theme == 5) { col = hex_rgb(255.0, 136.0, 186.0) * 1.15 * pulse; }
        if (theme == 6) { col = hex_rgb(255.0, 183.0, 63.0) * pulse; }
        alpha = 0.90;
    } else if (in.kind == 8u) {
        // Horizon visibility footprint ring
        col = hex_rgb(255.0, 230.0, 130.0) * 0.82;
        if (theme == 5) { col = hex_rgb(255.0, 136.0, 186.0) * 0.88; }
        alpha = 0.56;
    } else if (in.kind == 9u) {
        // Nadir altitude drop stalk
        col = hex_rgb(255.0, 240.0, 175.0) * 0.90;
        alpha = 0.75;
    } else if (in.kind == 10u) {
        // NASA Deep Space Network UPLINK beam (#52E4FF outward-moving carrier ticks)
        let tick = fract(in.phase * 8.0 - time * 1.8 + in.seed);
        let carrier = pow(max(0.0, 1.0 - abs(tick - 0.5) * 2.0), 6.0);
        let tip_fade = 1.0 - smoothstep(0.75, 1.0, in.phase);
        col = hex_rgb(82.0, 228.0, 255.0) * (0.65 + 1.10 * carrier);
        alpha = (0.35 + 0.60 * carrier) * tip_fade;
    } else if (in.kind == 11u) {
        // NASA Deep Space Network DOWNLINK beam (#DCA5FF inward-moving carrier ticks)
        let tick = fract(in.phase * 8.0 + time * 1.6 + in.seed);
        let carrier = pow(max(0.0, 1.0 - abs(tick - 0.5) * 2.0), 6.0);
        let tip_fade = 1.0 - smoothstep(0.75, 1.0, in.phase);
        col = hex_rgb(220.0, 165.0, 255.0) * (0.65 + 1.10 * carrier);
        alpha = (0.35 + 0.60 * carrier) * tip_fade;
    } else if (in.kind == 13u) {
        // Global Mainline Railway Corridors — subtle continuous railbed with sleeper cadence
        let tie = smoothstep(0.0, 0.12, fract(in.phase * 14.0)) * (1.0 - smoothstep(0.55, 0.68, fract(in.phase * 14.0)));
        let cadence = 0.58 + 0.42 * tie;
        if (theme == 0)      { col = hex_rgb(248.0, 198.0, 88.0) * 0.72; alpha = 0.42 * cadence; }
        else if (theme == 1) { col = hex_rgb(255.0, 214.0, 118.0) * 0.78; alpha = 0.44 * cadence; }
        else if (theme == 2) { col = hex_rgb(108.0, 255.0, 168.0) * 0.68; alpha = 0.40 * cadence; }
        else if (theme == 3) { col = hex_rgb(255.0, 186.0, 92.0) * 0.76; alpha = 0.46 * cadence; }
        else if (theme == 4 || theme == 6) { col = hex_rgb(255.0, 196.0, 108.0) * 0.72; alpha = 0.42 * cadence; }
        else                 { col = hex_rgb(255.0, 188.0, 104.0) * 0.78; alpha = 0.48 * cadence; }
    } else if (in.kind == 12u) {
        // NOAA NWS Severe / Tornado Warning Polygon Perimeter (#FF49B2)
        let pulse = 0.82 + 0.18 * sin(time * 3.5 + in.seed * 6.28);
        col = hex_rgb(255.0, 73.0, 178.0) * 1.05 * pulse;
        alpha = 0.88;
    } else if (in.kind == 14u) {
        // WSPR.live Global HF Radio Propagation Arcs — restrained translucent filament + subtle RF packet pulse
        let q = fract(in.phase * 1.2 - time * 0.28 + in.seed * 4.3);
        let d = min(q, 1.0 - q);
        let pkt = exp(-260.0 * d * d);
        let arc_fade = smoothstep(0.0, 0.12, in.phase) * (1.0 - smoothstep(0.88, 1.0, in.phase));
        col = mix(hex_rgb(64.0, 210.0, 255.0) * 0.55, hex_rgb(255.0, 212.0, 110.0) * 0.85, step(0.5, in.seed))
            + hex_rgb(220.0, 250.0, 255.0) * pkt * 0.65;
        alpha = (0.14 + 0.34 * pkt) * arc_fade;
    } else {
        col = hex_rgb(255.0, 190.0, 92.0) * 0.70;
        alpha = 0.45;
    }

    let final_alpha = alpha * in.horizon_fade;
    if (final_alpha < 0.01) {
        discard;
    }
    return vec4<f32>(col, final_alpha);
}
