// TERRA-MCTL Earth Surface (WGS-84 Ocean + Triangulated Continents + Tight Atmosphere Shell)
// Calibrated to GPT 6.3 Astra's Phase 2 spec:
// - Clean native-DPI MCTL Phosphor palette (zero sine scanline hatch!)
// - Restrained daylight/night separation across all 7 themes
// - Smooth opacity-faded atmosphere during 3D <-> 2D projection morph

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,      // xyz = eye world pos, w = camera distance (Earth radii)
    camera_right: vec4<f32>,    // xyz = right basis, w = morph (0=3D, 1=2D)
    camera_up: vec4<f32>,       // xyz = up basis, w = time_sec
    sun_dir: vec4<f32>,         // xyz = unit sun direction in ECEF, w = day_night_enabled (0/1)
    viewport: vec4<f32>,        // xy = width, height, z = theme_id (0..6), w = cable_pulse_speed
    fx_params: vec4<f32>,       // x = crt_enabled, y = crt_intensity, z = bloom_strength, w = suppress_city_lights
};

@group(0) @binding(0)
var<uniform> u: FrameUniforms;

struct SatTileUniforms {
    // [sat_blend (0..1), max_zoom_loaded, is_hybrid (0/1), is_flight_view (0/1)]
    params: vec4<f32>,
    // Open-addressing hash table: [x, y, z, layer_plus_1] (layer_plus_1 == 0 -> empty)
    table: array<vec4<u32>, 512>,
};

@group(1) @binding(0)
var<uniform> sat: SatTileUniforms;
@group(1) @binding(1)
var sat_tex: texture_2d_array<f32>;
@group(1) @binding(2)
var sat_sampler: sampler;

const PI_F: f32 = 3.14159265359;

fn sat_tile_hash(z: u32, x: u32, y: u32) -> u32 {
    var h = (z * 73856093u) ^ (x * 19349663u) ^ (y * 83492791u);
    h = h ^ (h >> 13u);
    h = h * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    return h & 511u;
}

fn lookup_sat_tile(z: u32, x: u32, y: u32) -> i32 {
    let start = sat_tile_hash(z, x, y);
    for (var probe: u32 = 0u; probe < 24u; probe = probe + 1u) {
        let idx = (start + probe) & 511u;
        let entry = sat.table[idx];
        if (entry.w == 0u) {
            return -1;
        }
        if (entry.x == x && entry.y == y && entry.z == z) {
            return i32(entry.w - 1u);
        }
    }
    return -1;
}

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

fn ridged_fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var amp = 0.54;
    var freq = p;
    for (var i = 0; i < 3; i = i + 1) {
        let n = 1.0 - abs(value_noise(freq) * 2.0 - 1.0);
        v += amp * n * n;
        freq = freq * 2.13 + vec2<f32>(11.7, 5.3);
        amp *= 0.48;
    }
    return v;
}

fn terrain_height(lon_lat: vec2<f32>) -> f32 {
    let base = fbm(lon_lat * vec2<f32>(0.16, 0.16));
    let ridge = ridged_fbm(lon_lat * vec2<f32>(0.34, 0.34) + vec2<f32>(3.1, 7.4));
    return base * 0.58 + ridge * 0.42;
}

@vertex
fn vs_surface(in: SurfaceIn) -> SurfaceOut {
    let morph = u.camera_right.w;
    let z_flat = select(0.0, 0.0008, in.surface_kind > 0.5);
    let flat_pos = vec3<f32>(in.pos_flat.x, in.pos_flat.y, z_flat);
    let n_globe = normalize(in.normal_globe);
    // In Satellite / Hybrid mode (once global tiles load), raise the seamless continuous WGS-84
    // surface sphere to the 3,430m datum (25m beneath hybrid roads/runways & 55m beneath landed planes)
    // so satellite coastlines & runways align with zero parallax and zero 110m land-mesh cliff edges!
    let sat_lift = select(0.0, 0.0005378, sat.params.x > 0.5 && sat.params.y >= 2.0 && in.surface_kind < 0.5);
    let globe_pos = in.pos_globe + n_globe * sat_lift;
    let world = mix(globe_pos, flat_pos, morph);

    var out: SurfaceOut;
    out.clip_pos = u.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.normal_globe = n_globe;
    out.lon_lat = in.lon_lat;
    out.surface_kind = in.surface_kind;
    return out;
}

// Geodetic stippling, anchored to the map rather than the screen. Jitter stays
// inside each cell so a single distance sample resolves an entire dot.
fn survey_sample(uv: vec2<f32>, cells: f32, footprint: f32) -> f32 {
    let grid = uv * cells;
    let cell = floor(grid);
    let seed = hash21(cell);
    let offset = vec2<f32>(seed, hash21(cell.yx + 17.0)) - 0.5;
    let d = length(fract(grid) - 0.5 - offset * 0.48);
    let aa = clamp(footprint * cells * 0.52, 0.035, 0.22);
    return (1.0 - smoothstep(0.135 - aa, 0.135 + aa, d)) * (0.14 + 0.86 * seed * seed);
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
    let bathy_ridge = ridged_fbm(in.lon_lat * vec2<f32>(0.14, 0.14) + vec2<f32>(19.2, 4.7));
    let bathy_trench = smoothstep(0.68, 0.94, ridged_fbm(in.lon_lat * vec2<f32>(0.085, 0.085) + vec2<f32>(41.5, 13.8)));
    let bathy_shelf = smoothstep(0.46, 0.78, topo);
    let subtle_var = 0.94 + 0.12 * topo; // restrained land/ocean texture
    let grain = 0.97 + 0.06 * value_noise(in.lon_lat * 1.9);
    let polar_ice = smoothstep(66.0, 82.0, abs(in.lon_lat.y) + (topo - 0.5) * 8.0);
    let is_flight = sat.params.w > 0.5;
    let sat_blend = clamp(sat.params.x, 0.0, 1.0);

    // Precompute screen-space geodetic derivative in uniform control flow for alias-free relief & ocean waves
    let deg_px = length(fwidth(in.lon_lat));
    let relief_fade = (1.0 - smoothstep(0.08, 0.72, deg_px)) * (1.0 - sat_blend * 0.92);
    let wave_fade = (1.0 - smoothstep(0.015, 0.24, deg_px)) * (1.0 - morph) * (1.0 - sat_blend * 0.92);

    // Local geodetic East/North tangent frame for topographic hillshade & dual-wave ocean normal perturbation
    let up_ref = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.985);
    let t_east = normalize(cross(up_ref, n));
    let t_north = normalize(cross(n, t_east));

    // Topographic hillshade normal perturbation on land continents (sculptural relief without noise)
    let h_eps = 0.22;
    let h_c = terrain_height(in.lon_lat);
    let h_e = terrain_height(in.lon_lat + vec2<f32>(h_eps, 0.0));
    let h_n = terrain_height(in.lon_lat + vec2<f32>(0.0, h_eps));
    let dh_e = (h_e - h_c) / h_eps;
    let dh_n = (h_n - h_c) / h_eps;
    let hill_strength = 0.34 * relief_fade;
    let n_land = normalize(n - (t_east * dh_e + t_north * dh_n) * hill_strength);
    let mu_land = dot(n_land, sun_dir);
    let hillshade = clamp(1.0 + (mu_land - mu) * 0.95 * mix(0.45, 1.0, day), 0.78, 1.24);

    // Animated frequency-faded dual-wave ocean normal perturbation (silky moving sun glint, zero shimmer!)
    let w_uv1 = in.lon_lat * vec2<f32>(2.4, 2.4) + vec2<f32>(time * 0.09, time * 0.055);
    let w_uv2 = in.lon_lat * vec2<f32>(4.7, 4.7) + vec2<f32>(-time * 0.065, time * 0.11);
    let w_dx = (value_noise(w_uv1 + vec2<f32>(0.18, 0.0)) - value_noise(w_uv1 - vec2<f32>(0.18, 0.0))) * 0.65
             + (value_noise(w_uv2 + vec2<f32>(0.18, 0.0)) - value_noise(w_uv2 - vec2<f32>(0.18, 0.0))) * 0.35;
    let w_dy = (value_noise(w_uv1 + vec2<f32>(0.0, 0.18)) - value_noise(w_uv1 - vec2<f32>(0.0, 0.18))) * 0.65
             + (value_noise(w_uv2 + vec2<f32>(0.0, 0.18)) - value_noise(w_uv2 - vec2<f32>(0.0, 0.18))) * 0.35;
    let n_ocean = normalize(n + (t_east * w_dx + t_north * w_dy) * (0.095 * wave_fade));

    // Rayleigh/Mie forward-scatter dusk alignment
    let mie_fwd = pow(max(dot(-v_dir, sun_dir), 0.0), 4.0) * (1.0 - morph);

    // Precompute exact WGS-84 geodetic lon/lat per pixel in 3D mode (eliminates chord interpolation warp!)
    var sample_lon = in.lon_lat.x;
    var sample_lat = in.lon_lat.y;
    if (morph < 0.01) {
        let wp = in.world_pos;
        let horiz = max(length(vec2<f32>(wp.x, wp.z)), 1e-6);
        sample_lon = atan2(-wp.z, wp.x) * (180.0 / PI_F);
        sample_lat = atan2(wp.y / 0.99330562, horiz) * (180.0 / PI_F);
    }
    let lon_m = clamp(sample_lon, -180.0, 180.0);
    let lat_m = clamp(sample_lat, -85.0511, 85.0511);
    let lat_rad = lat_m * (PI_F / 180.0);
    let merc_u = (lon_m + 180.0) / 360.0;
    let merc_v = (1.0 - log(tan(lat_rad) + 1.0 / cos(lat_rad)) / PI_F) * 0.5;
    let merc_uv = vec2<f32>(merc_u, merc_v);
    let dux = dpdx(merc_uv);
    let duy = dpdy(merc_uv);

    var col = vec3<f32>(0.0);

    if (theme == 0) {
        // MCTL Phosphor Green — Astra Phase 2 exact day/night separation, subtle bathymetry & crisp hillshade
        let ocean_deep  = hex_rgb(6.0, 30.0, 24.0);
        let ocean_day   = hex_rgb(10.0, 46.0, 36.0);
        let ocean_night = hex_rgb(4.0, 22.0, 16.0);    // #041610
        let land_day    = hex_rgb(22.0, 75.0, 50.0);   // #164B32
        let land_night  = hex_rgb(12.0, 48.0, 33.0);   // #0C3021

        let bathy_day = mix(ocean_deep, ocean_day, bathy_shelf * 0.65 + bathy_ridge * 0.25)
                      * (1.0 - bathy_trench * 0.16);
        let ocean = mix(ocean_night, bathy_day, day) * (0.96 + 0.08 * topo);
        let land  = mix(land_night, land_day, day) * subtle_var * mix(1.0, hillshade, 0.72);
        col = select(ocean, land, is_land);

        col += phosphor(0.18, false) * sunset * (0.05 + 0.03 * mie_fwd);
        let rim = pow(1.0 - nv, 4.4) * (1.0 - morph);
        col += phosphor(0.32, false) * rim * 0.22;
    } else if (theme == 1) {
        // MCTL Amber Terminal — crisp native DPI amber cartography with subtle relief
        let ocean_deep  = hex_rgb(32.0, 18.0, 6.0);
        let ocean_day   = hex_rgb(46.0, 28.0, 10.0);
        let ocean_night = hex_rgb(22.0, 12.0, 4.0);
        let land_day    = hex_rgb(76.0, 48.0, 18.0);
        let land_night  = hex_rgb(46.0, 28.0, 10.0);

        let bathy_day = mix(ocean_deep, ocean_day, bathy_shelf * 0.60 + bathy_ridge * 0.22)
                      * (1.0 - bathy_trench * 0.14);
        let ocean = mix(ocean_night, bathy_day, day) * (0.96 + 0.08 * topo);
        let land  = mix(land_night, land_day, day) * subtle_var * mix(1.0, hillshade, 0.52);
        col = select(ocean, land, is_land);

        col += phosphor(0.18, true) * sunset * (0.05 + 0.03 * mie_fwd);
        let rim = pow(1.0 - nv, 4.4) * (1.0 - morph);
        col += phosphor(0.32, true) * rim * 0.22;
    } else if (theme == 2) {
        // Matrix — cohesive deep emerald land with smooth anti-aliased data rain columns
        let ocean = hex_rgb(3.0, 17.0, 12.0) * mix(0.65, 1.05, day) * grain * (0.92 + 0.14 * bathy_ridge);
        let land_base = hex_rgb(12.0, 54.0, 30.0) * mix(0.58, 1.08, day) * subtle_var * mix(1.0, hillshade, 0.42);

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
        // CrispModern — dark slate analytical cartography with bathymetric depth, wave glint & terrain hillshade
        let abyss_ocean = hex_rgb(10.0, 21.0, 38.0);
        let ocean_day   = hex_rgb(18.0, 38.0, 62.0);
        let shelf_ocean = hex_rgb(24.0, 56.0, 82.0);
        let ocean_night = hex_rgb(8.0, 15.0, 32.0);
        let land_day    = hex_rgb(41.0, 59.0, 80.0);
        let land_night  = hex_rgb(23.0, 35.0, 56.0);
        let twilight_c  = hex_rgb(52.0, 70.0, 116.0);
        let sunset_rgb  = hex_rgb(238.0, 152.0, 96.0);
        let day_sky     = hex_rgb(117.0, 191.0, 255.0);
        let night_sky   = hex_rgb(41.0, 58.0, 105.0);

        let bathy_day = mix(
            mix(abyss_ocean, ocean_day, 0.35 + 0.50 * bathy_ridge),
            shelf_ocean,
            bathy_shelf * 0.42
        ) * (1.0 - bathy_trench * 0.18);

        let half_v = normalize(sun_dir + v_dir);
        let nh_wave = max(dot(n_ocean, half_v), 0.0);
        let spec = (0.032 * pow(nh_wave, 30.0) + 0.20 * pow(nh_wave, 160.0))
                 * smoothstep(0.0, 0.20, mu) * (1.0 - morph) * 0.14 * select(0.45, 1.0, day_night_on);

        let ocean = mix(ocean_night, bathy_day, day) * grain + hex_rgb(255.0, 243.0, 214.0) * spec;
        let land  = mix(land_night, land_day, day) * subtle_var * mix(1.0, hillshade, 0.85);
        col = select(ocean, land, is_land);

        col += twilight_c * sunset * 0.045;
        col += sunset_rgb * sunset * (0.018 + 0.025 * mie_fwd);
        let rim = pow(1.0 - nv, 5.2) * (1.0 - morph);
        let limb_tint = mix(mix(night_sky, day_sky, day), sunset_rgb, sunset * 0.42);
        col += limb_tint * rim * 0.16;
    } else if (theme == 4) {
        // UltraOrbital — physically inspired orbital Earth with bathymetric shelves, trenches/ridges,
        // frequency-faded dual-wave sun glint, topographic hillshade & Rayleigh/Mie sunset limb glow!
        let abyss_ocean   = hex_rgb(5.0, 24.0, 48.0);
        let deep_ocean    = hex_rgb(10.0, 44.0, 76.0);
        let shelf_ocean   = hex_rgb(18.0, 106.0, 126.0);
        let ocean_night   = hex_rgb(3.0, 9.0, 27.0);

        let ridge_mix = clamp(0.28 + 0.52 * bathy_ridge, 0.0, 1.0);
        var ocean_albedo = mix(abyss_ocean, deep_ocean, ridge_mix);
        ocean_albedo = mix(ocean_albedo, shelf_ocean, bathy_shelf * 0.50);
        ocean_albedo *= (1.0 - bathy_trench * 0.22) * grain;

        let forest = hex_rgb(44.0, 82.0, 56.0);
        let desert = hex_rgb(138.0, 118.0, 82.0);
        let tundra = hex_rgb(78.0, 84.0, 74.0);
        let alpine = hex_rgb(112.0, 108.0, 102.0);
        let ice    = hex_rgb(196.0, 210.0, 224.0);
        let land_night = hex_rgb(16.0, 22.0, 49.0);

        let arid = exp(-pow((abs(in.lon_lat.y) - 24.0) / 14.0, 2.0)) * smoothstep(0.42, 0.72, topo);
        let high_lat = smoothstep(48.0, 68.0, abs(in.lon_lat.y));
        let mountain_mask = smoothstep(0.62, 0.88, h_c) * (1.0 - polar_ice);
        var land_albedo = mix(forest, desert, arid);
        land_albedo = mix(land_albedo, tundra, high_lat * 0.65);
        land_albedo = mix(land_albedo, alpine, mountain_mask * 0.45);
        land_albedo = mix(land_albedo, ice, polar_ice);
        land_albedo *= (0.86 + 0.24 * topo);

        // Frequency-faded animated dual-wave Blinn-Phong sun glint (alive on water, zero shimmer!)
        let half_v = normalize(sun_dir + v_dir);
        let nh_wave = max(dot(n_ocean, half_v), 0.0);
        let spec = (0.030 * pow(nh_wave, 32.0) + 0.22 * pow(nh_wave, 175.0))
                 * smoothstep(0.0, 0.22, mu) * (1.0 - morph) * select(0.0, 1.0, day_night_on);
        let spec_col = hex_rgb(255.0, 240.0, 208.0);

        let allow_city = select(1.0, 0.15, u.fx_params.w > 0.5);
        // Fade procedural night city blobs cleanly when zooming below ~3,500 km so close-up views stay crisp
        let city_zoom_fade = smoothstep(1.22, 1.75, u.camera_pos.w);
        let pop_belt = exp(-pow((abs(in.lon_lat.y) - 35.0) / 18.0, 2.0)) * (1.0 - polar_ice);
        let city_n = pow(value_noise(in.lon_lat * 1.8) * value_noise(in.lon_lat * 5.2), 3.6);
        let city_emit = hex_rgb(255.0, 186.0, 99.0) * smoothstep(0.20, 0.44, city_n) * pop_belt * night * 0.34 * allow_city * city_zoom_fade;

        let land_diffuse = 0.24 + 0.88 * max(mu_land, 0.0);
        let lit_ocean = mix(ocean_night, ocean_albedo * (0.28 + 0.85 * max(mu, 0.0)), day) + spec_col * spec;
        let lit_land  = mix(land_night, land_albedo * land_diffuse * mix(1.0, hillshade, 0.65), day) + city_emit;
        col = select(lit_ocean, lit_land, is_land);

        let twilight_c = hex_rgb(48.0, 56.0, 126.0);
        let sunset_rgb = hex_rgb(255.0, 132.0, 56.0);
        let day_sky    = hex_rgb(96.0, 184.0, 255.0);
        let night_sky  = hex_rgb(38.0, 58.0, 128.0);

        let dusk_edge = sunset * smoothstep(-0.10, 0.12, mu);
        col += twilight_c * sunset * 0.065;
        col += sunset_rgb * dusk_edge * (0.055 + 0.055 * mie_fwd);
        let rim = pow(1.0 - nv, 4.0) * (1.0 - morph);
        let rayleigh_mie_limb = mix(mix(night_sky, day_sky, day), sunset_rgb, clamp(sunset * 0.68 + mie_fwd * 0.25, 0.0, 0.82));
        col += rayleigh_mie_limb * rim * 0.48;
    } else if (theme == 6) {
        // Crossfade power-of-two survey grids as the camera zooms. At the
        // limb and polar caps fade unresolved samples into the blue relief.
        let footprint = max(max(length(dux), length(duy)), 0.000001);
        let lod = clamp(log2(0.18 / footprint), 5.0, 16.0);
        let cells = exp2(floor(lod));
        let dots = mix(survey_sample(merc_uv, cells, footprint),
                       survey_sample(merc_uv, cells * 2.0, footprint),
                       smoothstep(0.0, 1.0, fract(lod)));
        let resolved = (1.0 - smoothstep(0.006, 0.016, footprint))
                     * (1.0 - smoothstep(81.0, 85.0, abs(in.lon_lat.y)));
        let ocean = hex_rgb(3.0, 12.0, 25.0) * (0.65 + 0.65 * bathy_ridge);
        let land = hex_rgb(9.0, 36.0, 62.0) * (0.55 + topo) * hillshade
                 + hex_rgb(97.0, 196.0, 255.0) * dots * resolved * (0.40 + h_c);
        col = select(ocean, land, is_land) * mix(0.58, 1.0, day);
        col += hex_rgb(48.0, 148.0, 255.0) * pow(1.0 - nv, 5.0) * (1.0 - morph) * 0.76;
    } else {
        // NostromoBlueprint — technical cyan drafting cartography with crisp bathymetry & relief
        let ocean = hex_rgb(7.0, 31.0, 43.0) * mix(0.65, 1.05, day) * (0.90 + 0.18 * bathy_ridge);
        let land  = hex_rgb(10.0, 53.0, 68.0) * mix(0.62, 1.08, day) * subtle_var * mix(1.0, hillshade, 0.55);
        col = select(ocean, land, is_land);
    }

    // In Vector cockpit/chase view, deepen flat land contrast & add subtle multi-scale relief
    // so distant ground ahead of the aircraft reads like sleek dark tactical terrain instead of flat green!
    if (is_flight && sat_blend < 0.05) {
        let fine_topo = fbm(in.lon_lat * vec2<f32>(4.2, 4.2));
        let micro_grid = 0.92 + 0.16 * fine_topo;
        if (is_land) {
            col *= (0.48 * micro_grid);
        } else {
            col *= (0.58 * (0.94 + 0.12 * fine_topo));
        }
    }

    // Photorealistic Satellite / Hybrid Surface Sampling (O(1) multi-zoom atlas with parent-chain fallback!)
    // abs(sat.params.y) allows already-resident tiles to draw even before all 16 z=2 global tiles complete!
    let loaded_max_z = abs(sat.params.y);
    if (sat_blend > 0.01 && loaded_max_z >= 1.5) {
        let max_z = min(i32(loaded_max_z + 0.5), 16);
        var best_layer: i32 = -1;
        var best_uv = vec2<f32>(0.5, 0.5);
        var best_scale: f32 = 4.0;
        for (var z: i32 = max_z; z >= 2; z = z - 1) {
            let n_u = 1u << u32(z);
            let n_f = f32(n_u);
            let tx = min(u32(floor(merc_u * n_f)), n_u - 1u);
            let ty = min(u32(floor(merc_v * n_f)), n_u - 1u);
            let layer = lookup_sat_tile(u32(z), tx, ty);
            if (layer >= 0) {
                best_layer = layer;
                let lu = merc_u * n_f - f32(tx);
                let lv = merc_v * n_f - f32(ty);
                best_uv = clamp(vec2<f32>(lu, lv), vec2<f32>(0.002), vec2<f32>(0.998));
                best_scale = n_f;
                break;
            }
        }
        if (best_layer >= 0) {
            let sat_rgb = textureSampleGrad(
                sat_tex,
                sat_sampler,
                best_uv,
                best_layer,
                dux * best_scale,
                duy * best_scale,
            ).rgb;
            // Restrained physically-balanced solar lighting keeping bright clouds/deserts below HDR bloom,
            // while preserving rich terrain legibility during twilight/night in cockpit & chase views!
            let night_floor = select(0.32, 0.62, is_flight);
            let sat_light = select(0.92, mix(night_floor, 1.04, day), day_night_on);
            var sat_col = sat_rgb * sat_light;
            // Subtle warm golden sunset cast near the terminator
            sat_col += hex_rgb(255.0, 146.0, 78.0) * sunset * 0.035;
            if (theme == 6) {
                let luminance = dot(sat_col, vec3<f32>(0.2126, 0.7152, 0.0722));
                sat_col = hex_rgb(82.0, 171.0, 240.0) * luminance;
            }
            col = mix(col, sat_col, sat_blend * select(1.0, 0.38, theme == 6));
        }
    }

    // Physical Beer-Lambert distance-based aerial perspective haze in Cockpit / Chase / low-alt 3D views:
    // keeps foreground 0..40 km razor-sharp & photorealistic while blending far 180..400 km horizon into sky!
    if ((is_flight || u.camera_pos.w < 1.04) && morph < 0.1) {
        let low_alt_w = select(1.0 - smoothstep(1.006, 1.04, u.camera_pos.w), 1.0, is_flight);
        let dist_km = length(u.camera_pos.xyz - in.world_pos) * 6378.137;
        let haze = (1.0 - exp(-max(dist_km - 36.0, 0.0) / 220.0)) * low_alt_w;
        let haze_warm = hex_rgb(138.0, 92.0, 66.0) * mix(0.38, 0.85, day);
        let haze_cool = hex_rgb(48.0, 78.0, 114.0) * mix(0.34, 0.76, day);
        let sat_haze = mix(haze_cool, haze_warm, 0.45 + 0.40 * sunset);
        var vec_haze = hex_rgb(82.0, 62.0, 48.0) * 0.65;
        if (theme == 0) { vec_haze = mix(hex_rgb(24.0, 62.0, 48.0), hex_rgb(112.0, 74.0, 52.0), 0.55) * 0.62; }
        else if (theme == 1) { vec_haze = hex_rgb(122.0, 74.0, 36.0) * 0.62; }
        else if (theme == 3) { vec_haze = mix(hex_rgb(42.0, 64.0, 96.0), hex_rgb(122.0, 82.0, 58.0), 0.48) * 0.65; }
        let final_haze = mix(vec_haze, sat_haze, sat_blend);
        col = mix(col, final_haze, clamp(haze * 0.78, 0.0, 0.78));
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
    if (theme == 4 || theme == 6) { shell_scale = 1.015; }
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
    let fade = (1.0 - smoothstep(0.0, 0.35, morph)) * smoothstep(1.012, 1.028, u.camera_pos.w);
    if (fade <= 0.005 || theme == 5) {
        discard;
    }

    let n = normalize(in.normal_globe);
    let v_dir = normalize(u.camera_pos.xyz - in.world_pos);
    let sun_dir = normalize(u.sun_dir.xyz);
    let mu = dot(n, sun_dir);
    let day = select(0.75, smoothstep(-0.25, 0.35, mu), u.sun_dir.w > 0.5);
    let t_dusk = (mu + 0.03) / 0.11;
    let sunset = select(0.0, exp(-t_dusk * t_dusk), u.sun_dir.w > 0.5);
    let mie_fwd = pow(max(dot(-v_dir, sun_dir), 0.0), 4.0);

    let rim = pow(clamp(1.0 - abs(dot(n, v_dir)), 0.0, 1.0), 3.6);
    var halo_col = hex_rgb(56.0, 255.0, 138.0) * 0.28;
    if (theme == 1)      { halo_col = hex_rgb(255.0, 178.0, 44.0) * 0.28; }
    else if (theme == 2) { halo_col = hex_rgb(0.0, 255.0, 90.0) * 0.24; }
    else if (theme == 3) {
        let rayleigh = mix(hex_rgb(41.0, 58.0, 105.0), hex_rgb(117.0, 191.0, 255.0), day);
        let mie_warm = hex_rgb(245.0, 146.0, 86.0);
        halo_col = mix(rayleigh, mie_warm, clamp(sunset * 0.55 + mie_fwd * sunset * 0.35, 0.0, 0.78)) * 0.40;
    }
    else if (theme == 4) {
        let rayleigh = mix(hex_rgb(38.0, 58.0, 128.0), hex_rgb(98.0, 186.0, 255.0), day);
        let mie_warm = hex_rgb(255.0, 134.0, 62.0);
        halo_col = mix(rayleigh, mie_warm, clamp(sunset * 0.65 + mie_fwd * 0.32 * sunset, 0.0, 0.85)) * 0.74;
    }

    if (theme == 6) { halo_col = hex_rgb(52.0, 148.0, 255.0); }
    let alpha = rim * (0.20 + 0.54 * day + 0.20 * sunset * (0.5 + 0.5 * mie_fwd)) * fade;
    return vec4<f32>(halo_col * alpha, alpha);
}
