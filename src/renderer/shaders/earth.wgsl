// TERRA-MCTL Earth Surface (WGS-84 Ocean + Triangulated Continents + Tight Atmosphere Shell)
// Calibrated to GPT 6.3 Astra's Phase 2 spec:
// - Clean native-DPI MCTL Phosphor palette (zero sine scanline hatch!)
// - Restrained daylight/night separation across all 6 themes
// - Smooth opacity-faded atmosphere during 3D <-> 2D projection morph

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,      // xyz = eye world pos, w = camera distance (Earth radii)
    camera_right: vec4<f32>,    // xyz = right basis, w = morph (0=3D, 1=2D)
    camera_up: vec4<f32>,       // xyz = up basis, w = time_sec
    sun_dir: vec4<f32>,         // xyz = unit sun direction in ECEF, w = day_night_enabled (0/1)
    viewport: vec4<f32>,        // xy = width, height, z = theme_id (0..5), w = cable_pulse_speed
    fx_params: vec4<f32>,       // x = crt_enabled, y = crt_intensity, z = bloom_strength, w = suppress_city_lights
};

@group(0) @binding(0)
var<uniform> u: FrameUniforms;

struct SurfaceIn {
    @location(0) pos_globe: vec3<f32>,
    @location(1) normal_globe: vec3<f32>,
    @location(2) pos_flat: vec2<f32>,
    @location(3) lon_lat: vec2<f32>,
    @location(4) surface_kind: f32,
};

struct SurfaceOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal_globe: vec3<f32>,
    @location(2) lon_lat: vec2<f32>,
    @location(3) surface_kind: f32,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn hex_rgb(r: f32, g: f32, b: f32) -> vec3<f32> {
    return srgb_to_linear(vec3<f32>(r, g, b) / 255.0);
}

fn phosphor(s: f32, amber: bool) -> vec3<f32> {
    let x = clamp(s, 0.0, 1.0);
    let core = select(
        vec3<f32>(0.0395, 1.0000, 0.2542),
        vec3<f32>(1.0000, 0.4452, 0.0252),
        amber
    );
    let hot = select(
        vec3<f32>(0.63, 1.00, 0.79),
        vec3<f32>(1.00, 0.86, 0.49),
        amber
    );
    return mix(core, hot, smoothstep(0.78, 1.0, x)) * pow(x, 1.32);
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var amp = 0.5;
    var freq = p;
    for (var i = 0; i < 4; i = i + 1) {
        v += amp * value_noise(freq);
        freq *= 2.07;
        amp *= 0.5;
    }
    return v;
}

@vertex
fn vs_surface(in: SurfaceIn) -> SurfaceOut {
    let morph = u.camera_right.w;
    let z_flat = select(0.0, 0.0008, in.surface_kind > 0.5);
    let flat_pos = vec3<f32>(in.pos_flat.x, in.pos_flat.y, z_flat);
    let world = mix(in.pos_globe, flat_pos, morph);

    var out: SurfaceOut;
    out.clip_pos = u.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.normal_globe = normalize(in.normal_globe);
    out.lon_lat = in.lon_lat;
    out.surface_kind = in.surface_kind;
    return out;
}

@fragment
fn fs_surface(in: SurfaceOut) -> @location(0) vec4<f32> {
    let theme = i32(u.viewport.z + 0.5);
    let time = u.camera_up.w;
    let morph = u.camera_right.w;
    let is_land = in.surface_kind > 0.5;
    let day_night_on = u.sun_dir.w > 0.5;

    let n = normalize(in.normal_globe);
    let v_dir = normalize(u.camera_pos.xyz - in.world_pos);
    let sun_dir = normalize(u.sun_dir.xyz);
    let mu = dot(n, sun_dir);

    let day = select(0.85, smoothstep(-0.12, 0.16, mu), day_night_on);
    let t_sun = (mu + 0.035) / 0.072;
    let sunset = select(0.0, exp(-t_sun * t_sun), day_night_on);
    let night = select(0.0, 1.0 - smoothstep(-0.18, -0.035, mu), day_night_on);

    let nv = clamp(dot(n, v_dir), 0.0, 1.0);
    let geo_uv = in.lon_lat * vec2<f32>(0.11, 0.11);
    let topo = fbm(geo_uv);
    let subtle_var = 0.95 + 0.10 * topo; // restrained ±5% land/ocean texture
    let grain = 0.97 + 0.06 * value_noise(in.lon_lat * 1.9);
    let polar_ice = smoothstep(66.0, 82.0, abs(in.lon_lat.y) + (topo - 0.5) * 8.0);

    var col = vec3<f32>(0.0);

    if (theme == 0) {
        // MCTL Phosphor Green — Astra Phase 2 exact day/night separation, ZERO artificial hatch!
        let ocean_day   = hex_rgb(8.0, 39.0, 30.0);    // #08271E
        let ocean_night = hex_rgb(4.0, 22.0, 16.0);    // #041610
        let land_day    = hex_rgb(22.0, 75.0, 50.0);   // #164B32
        let land_night  = hex_rgb(12.0, 48.0, 33.0);   // #0C3021

        let ocean = mix(ocean_night, ocean_day, day) * (0.96 + 0.08 * topo);
        let land  = mix(land_night, land_day, day) * subtle_var;
        col = select(ocean, land, is_land);

        col += phosphor(0.18, false) * sunset * 0.05;
        let rim = pow(1.0 - nv, 4.4) * (1.0 - morph);
        col += phosphor(0.32, false) * rim * 0.22;
    } else if (theme == 1) {
        // MCTL Amber Terminal — crisp native DPI amber cartography
        let ocean_day   = hex_rgb(42.0, 25.0, 8.0);
        let ocean_night = hex_rgb(22.0, 12.0, 4.0);
        let land_day    = hex_rgb(76.0, 48.0, 18.0);
        let land_night  = hex_rgb(46.0, 28.0, 10.0);

        let ocean = mix(ocean_night, ocean_day, day) * (0.96 + 0.08 * topo);
        let land  = mix(land_night, land_day, day) * subtle_var;
        col = select(ocean, land, is_land);

        col += phosphor(0.18, true) * sunset * 0.05;
        let rim = pow(1.0 - nv, 4.4) * (1.0 - morph);
        col += phosphor(0.32, true) * rim * 0.22;
    } else if (theme == 2) {
        // Matrix — cohesive deep emerald land with smooth anti-aliased data rain columns
        let ocean = hex_rgb(3.0, 17.0, 12.0) * mix(0.65, 1.05, day) * grain;
        let land_base = hex_rgb(12.0, 54.0, 30.0) * mix(0.58, 1.08, day) * subtle_var;

        let altitude_km = max(200.0, (u.camera_pos.w - 1.0) * 6378.137);
        let zoom = clamp(log(15000.0 / altitude_km) / log(75.0), 0.0, 1.0);
        let cell_deg = mix(0.55, 0.08, zoom);

        let cell = vec2<f32>(in.lon_lat.x, -in.lon_lat.y) / cell_deg;
        let column = floor(cell.x);
        let seed = hash21(vec2<f32>(column, 17.3));
        let speed = 1.8 + 2.4 * seed;
        let age = fract((time * speed - cell.y) / 32.0 + seed);
        let trail = exp(-9.0 * age);
        let head = 1.0 - smoothstep(0.0, 0.025, age);
        let resolved = 1.0 - smoothstep(0.45, 1.2, fwidth(cell.x));
        let col_active = step(0.88, hash21(vec2<f32>(column, 5.1)));
        let glyph = 0.45 + 0.55 * step(0.28, hash21(floor(cell)));

        let rain = col_active * resolved * glyph * (
            vec3<f32>(0.006, 0.105, 0.026) * trail +
            vec3<f32>(0.085, 0.280, 0.120) * head
        );

        col = select(ocean, land_base + rain, is_land);
        let rim = pow(1.0 - nv, 4.6) * (1.0 - morph);
        col += vec3<f32>(0.015, 0.20, 0.070) * rim;
    } else if (theme == 3) {
        // CrispModern — razor-sharp dark slate analytical cartography
        let ocean_day   = hex_rgb(16.0, 31.0, 50.0);
        let ocean_night = hex_rgb(8.0, 15.0, 32.0);
        let land_day    = hex_rgb(41.0, 59.0, 80.0);
        let land_night  = hex_rgb(23.0, 35.0, 56.0);
        let twilight_c  = hex_rgb(52.0, 70.0, 116.0);
        let sunset_rgb  = hex_rgb(233.0, 157.0, 104.0);
        let day_sky     = hex_rgb(117.0, 191.0, 255.0);
        let night_sky   = hex_rgb(41.0, 58.0, 105.0);

        let nh = max(dot(n, normalize(sun_dir + v_dir)), 0.0);
        let spec = (0.030 * pow(nh, 34.0) + 0.18 * pow(nh, 180.0))
                 * smoothstep(0.0, 0.20, mu) * (1.0 - morph) * 0.12;

        let ocean = mix(ocean_night, ocean_day, day) * grain + hex_rgb(255.0, 243.0, 214.0) * spec;
        let land  = mix(land_night, land_day, day) * subtle_var;
        col = select(ocean, land, is_land);

        col += twilight_c * sunset * 0.04;
        col += sunset_rgb * sunset * 0.012;
        let rim = pow(1.0 - nv, 5.5) * (1.0 - morph);
        col += mix(night_sky, day_sky, day) * rim * 0.14;
    } else if (theme == 4) {
        // UltraOrbital — physically inspired orbital Earth (restrained glint, suppressed synthetic city lights if thermal/lightning active)
        let deep_ocean    = hex_rgb(9.0, 39.0, 68.0);
        let shallow_ocean = hex_rgb(16.0, 93.0, 114.0);
        let ocean_night   = hex_rgb(3.0, 9.0, 27.0);
        let ocean_albedo  = mix(deep_ocean, shallow_ocean, topo * 0.45) * grain;

        let forest = hex_rgb(44.0, 82.0, 56.0);
        let desert = hex_rgb(138.0, 118.0, 82.0);
        let tundra = hex_rgb(78.0, 84.0, 74.0);
        let ice    = hex_rgb(196.0, 210.0, 224.0);
        let land_night = hex_rgb(16.0, 22.0, 49.0);

        let arid = exp(-pow((abs(in.lon_lat.y) - 24.0) / 14.0, 2.0)) * smoothstep(0.42, 0.72, topo);
        let high_lat = smoothstep(48.0, 68.0, abs(in.lon_lat.y));
        var land_albedo = mix(forest, desert, arid);
        land_albedo = mix(land_albedo, tundra, high_lat * 0.65);
        land_albedo = mix(land_albedo, ice, polar_ice);
        land_albedo *= (0.88 + 0.24 * topo);

        // Dual-lobe Blinn-Phong sun glint reduced by 35% per Astra audit
        let nh = max(dot(n, normalize(sun_dir + v_dir)), 0.0);
        let spec = (0.028 * pow(nh, 36.0) + 0.20 * pow(nh, 190.0))
                 * smoothstep(0.0, 0.22, mu) * (1.0 - morph) * select(0.0, 1.0, day_night_on);
        let spec_col = hex_rgb(255.0, 243.0, 214.0);

        let allow_city = select(1.0, 0.15, u.fx_params.w > 0.5);
        // Fade procedural night city blobs cleanly when zooming below ~3,500 km so close-up views stay crisp
        let city_zoom_fade = smoothstep(1.22, 1.75, u.camera_pos.w);
        let pop_belt = exp(-pow((abs(in.lon_lat.y) - 35.0) / 18.0, 2.0)) * (1.0 - polar_ice);
        let city_n = pow(value_noise(in.lon_lat * 1.8) * value_noise(in.lon_lat * 5.2), 3.6);
        let city_emit = hex_rgb(255.0, 186.0, 99.0) * smoothstep(0.20, 0.44, city_n) * pop_belt * night * 0.34 * allow_city * city_zoom_fade;

        let lit_ocean = mix(ocean_night, ocean_albedo * (0.28 + 0.85 * max(mu, 0.0)), day) + spec_col * spec;
        let lit_land  = mix(land_night, land_albedo * (0.25 + 0.88 * max(mu, 0.0)), day) + city_emit;
        col = select(lit_ocean, lit_land, is_land);

        let twilight_c = hex_rgb(48.0, 53.0, 120.0);
        let sunset_rgb = hex_rgb(255.0, 134.0, 60.0);
        let day_sky    = hex_rgb(100.0, 185.0, 255.0);
        let night_sky  = hex_rgb(40.0, 61.0, 130.0);

        let dusk_edge = sunset * smoothstep(-0.08, 0.10, mu);
        col += twilight_c * sunset * 0.06;
        col += sunset_rgb * dusk_edge * 0.048;
        let rim = pow(1.0 - nv, 4.2) * (1.0 - morph);
        col += mix(night_sky, day_sky, day) * rim * 0.44;
    } else {
        // NostromoBlueprint — technical cyan drafting cartography
        let ocean = hex_rgb(7.0, 31.0, 43.0) * mix(0.65, 1.05, day);
        let land  = hex_rgb(10.0, 53.0, 68.0) * mix(0.62, 1.08, day) * subtle_var;
        col = select(ocean, land, is_land);
    }

    return vec4<f32>(col, 1.0);
}

// Tight exterior Rayleigh atmosphere shell — cleanly opacity-faded during 3D <-> 2D morph
struct AtmoOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal_globe: vec3<f32>,
};

@vertex
fn vs_atmosphere(in: SurfaceIn) -> AtmoOut {
    let theme = i32(u.viewport.z + 0.5);
    var shell_scale = 1.010;
    if (theme == 4) { shell_scale = 1.015; }
    else if (theme == 3) { shell_scale = 1.006; }

    let scaled = in.pos_globe * shell_scale;
    var out: AtmoOut;
    out.clip_pos = u.view_proj * vec4<f32>(scaled, 1.0);
    out.world_pos = scaled;
    out.normal_globe = normalize(in.normal_globe);
    return out;
}

@fragment
fn fs_atmosphere(in: AtmoOut) -> @location(0) vec4<f32> {
    let morph = u.camera_right.w;
    let theme = i32(u.viewport.z + 0.5);
    let fade = 1.0 - smoothstep(0.0, 0.35, morph);
    if (fade <= 0.005 || theme == 5) {
        discard;
    }

    let n = normalize(in.normal_globe);
    let v_dir = normalize(u.camera_pos.xyz - in.world_pos);
    let sun_dir = normalize(u.sun_dir.xyz);
    let day = select(0.75, smoothstep(-0.25, 0.35, dot(n, sun_dir)), u.sun_dir.w > 0.5);

    let rim = pow(clamp(1.0 - abs(dot(n, v_dir)), 0.0, 1.0), 3.8);
    var halo_col = hex_rgb(56.0, 255.0, 138.0) * 0.28;
    if (theme == 1)      { halo_col = hex_rgb(255.0, 178.0, 44.0) * 0.28; }
    else if (theme == 2) { halo_col = hex_rgb(0.0, 255.0, 90.0) * 0.24; }
    else if (theme == 3) { halo_col = mix(hex_rgb(41.0, 58.0, 105.0), hex_rgb(117.0, 191.0, 255.0), day) * 0.38; }
    else if (theme == 4) { halo_col = mix(hex_rgb(40.0, 61.0, 130.0), hex_rgb(100.0, 185.0, 255.0), day) * 0.72; }

    let alpha = rim * (0.22 + 0.55 * day) * fade;
    return vec4<f32>(halo_col * alpha, alpha);
}
