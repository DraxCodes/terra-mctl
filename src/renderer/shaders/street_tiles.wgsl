// Pixel-perfect zoomed-in Web Mercator Slippy Map street & road overlay shader.
// Projects native 5x5 (1280x1280) OSM/Esri Web Mercator tiles directly onto a local WGS-84 geodesic patch
// (and 2D orthographic flat map) with zero CPU reprojection blur, and harmonizes roads, buildings,
// water, and street labels into the active TERRA-MCTL visual theme!

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    camera_right: vec4<f32>,
    camera_up: vec4<f32>,
    sun_dir: vec4<f32>,
    viewport: vec4<f32>,
    fx_params: vec4<f32>,
};

struct StreetUniforms {
    // [x0, y0, zoom_scale (2^z), grid_n (5.0)]
    tile_grid: vec4<f32>,
    // [opacity, theme_id, morph, valid]
    params: vec4<f32>,
    // Theme palette tint colors for tactical street-map stylization
    bg_tint: vec4<f32>,
    road_tint: vec4<f32>,
    highway_tint: vec4<f32>,
    water_tint: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(1) @binding(0) var<uniform> st: StreetUniforms;
@group(1) @binding(1) var street_tex: texture_2d<f32>;
@group(1) @binding(2) var street_sampler: sampler;

struct StreetIn {
    @location(0) pos_globe: vec3<f32>,
    @location(1) pos_flat: vec2<f32>,
    @location(2) lon_lat: vec2<f32>,
};

struct StreetOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) lon_lat: vec2<f32>,
};

const PI: f32 = 3.14159265359;

@vertex
fn vs_street(in: StreetIn) -> StreetOut {
    var out: StreetOut;
    let morph = frame.camera_right.w;
    // In 2D flat mode sit at z = 0.00095 (above land 0.0008, below weather 0.0011, borders & entities!)
    let flat_p = vec3<f32>(in.pos_flat.x, in.pos_flat.y, 0.00095);
    let pos = mix(in.pos_globe, flat_p, morph);
    out.clip_pos = frame.view_proj * vec4<f32>(pos, 1.0);
    out.lon_lat = in.lon_lat;
    return out;
}

@fragment
fn fs_street(in: StreetOut) -> @location(0) vec4<f32> {
    if (st.params.w < 0.5 || st.params.x < 0.01) {
        discard;
    }

    // Exact Web Mercator pixel-perfect UV directly from geodetic (lon, lat) in degrees
    let lon = in.lon_lat.x;
    let lat = clamp(in.lon_lat.y, -85.0511, 85.0511);
    let n = st.tile_grid.z;
    let fx = ((lon + 180.0) / 360.0) * n;
    let lat_rad = lat * (PI / 180.0);
    let fy = (1.0 - log(tan(lat_rad) + 1.0 / cos(lat_rad)) / PI) * 0.5 * n;

    let u = (fx - st.tile_grid.x) / st.tile_grid.w;
    let v = (fy - st.tile_grid.y) / st.tile_grid.w;
    if (u <= 0.001 || u >= 0.999 || v <= 0.001 || v >= 0.999) {
        discard;
    }

    let raw = textureSample(street_tex, street_sampler, vec2<f32>(u, v));
    if (raw.a < 0.05) {
        discard;
    }

    // Soft 4.5% edge feather so the high-res street patch blends cleanly into the globe
    let edge_d = min(min(u, 1.0 - u), min(v, 1.0 - v));
    let edge_fade = smoothstep(0.0, 0.045, edge_d);

    let rgb = raw.rgb;
    let luma = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
    let max_c = max(rgb.r, max(rgb.g, rgb.b));
    let min_c = min(rgb.r, min(rgb.g, rgb.b));
    let sat = max_c - min_c;

    // Classify OSM map elements cleanly for theme-harmonized dark cartography:
    // - Water: blue-dominant medium-light fill (e.g. #aad3df)
    let is_water = smoothstep(0.04, 0.14, rgb.b - max(rgb.r, rgb.g * 0.96)) * smoothstep(0.50, 0.72, rgb.b);
    // - Parks / forests: green-dominant fill
    let is_park = smoothstep(0.03, 0.12, rgb.g - max(rgb.r, rgb.b)) * smoothstep(0.55, 0.80, rgb.g);
    // - Highways / trunk / primary arterials: warm saturated red/orange/yellow strokes
    let is_highway = smoothstep(0.10, 0.28, sat) * smoothstep(0.05, 0.18, rgb.r - rgb.b) * (1.0 - is_park);
    // - Dark street text, rail tracks & road casings: very low luminance
    let is_ink = smoothstep(0.52, 0.18, luma) * (1.0 - is_highway * 0.6);
    // - Bright white streets vs light-gray buildings/land:
    //   In OSM: land=#f2efe9 (luma ~0.94), buildings=#d9d0c9 (luma ~0.83), local roads=#ffffff (luma 1.0)
    let is_local_road = smoothstep(0.955, 0.992, luma) * (1.0 - sat * 4.0) * (1.0 - is_water);
    let is_building = smoothstep(0.89, 0.78, luma) * smoothstep(0.68, 0.78, luma) * (1.0 - sat * 5.0) * (1.0 - is_water) * (1.0 - is_park);

    // Base dark map canvas harmonized to active theme
    let inv_luma = clamp(1.0 - luma, 0.0, 1.0);
    var col = st.bg_tint.rgb * (0.72 + inv_luma * 0.55);

    // Parks: subtle recessed tint
    col = mix(col, st.bg_tint.rgb * vec3<f32>(0.85, 1.28, 0.95) + st.road_tint.rgb * 0.06, is_park * 0.70);
    // Buildings: crisp architectural footprints
    col = mix(col, st.bg_tint.rgb * 1.48 + st.road_tint.rgb * 0.11, is_building * 0.85);
    // Waterways / rivers / bays
    col = mix(col, st.water_tint.rgb, is_water * 0.92);
    // Local streets & residential roads
    col = mix(col, st.road_tint.rgb * 0.62 + vec3<f32>(0.08), is_local_road * 0.82);
    // Major highways, motorways & arterial roads
    col = mix(col, st.highway_tint.rgb, is_highway * 0.90);
    // Street names, transit labels, rail tracks & crisp road borders (inverted bright for dark mode!)
    let label_col = mix(st.road_tint.rgb * 1.35 + vec3<f32>(0.22), vec3<f32>(0.94, 0.97, 1.0), 0.45);
    col = mix(col, label_col, is_ink * 0.92);

    let alpha = st.params.x * edge_fade * raw.a;
    return vec4<f32>(col, alpha);
}
