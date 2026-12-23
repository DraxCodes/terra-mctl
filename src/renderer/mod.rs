//! Two-pass wgpu 24 planetary rendering engine (Phase 2):
//! - Pass 1 (Offscreen Rgba16Float HDR + Depth32Float):
//!     1. Opaque WGS-84 Ocean & Subdivided Continents (depth writes ON)
//!     2. Atmospheric Limb & Live 360x181 NOAA SWPC OVATION Aurora Curtain Shell (112–215 km, additive)
//!     3. Vector Overlays: Graticule, Borders, Coastlines, Shipping Lanes, Submarine Cables,
//!        NWS Severe/Tornado Warning Polygons, SGP4 Orbits, ISS Footprint, NASA DSN Uplink/Downlink Beams
//!     4. Instanced SDF Entity & Event Markers (ENU-projected Aircraft/Ships, Satellites, ISS,
//!        NDBC Weather Buoys, DART Tsunami Buoys, Argo Diving Floats, Ocean Gliders,
//!        USGS Seismic Ripples, Blitzortung Lightning Bolts, Wildfires, Volcanoes, Cyclones,
//!        Conflicts, IODA Internet Outages, GPSJam EW Zones, NASA DSN Complexes)
//! - Pass 2: Starfield backdrop, thresholded selective bloom, optional CRT FX, ACES tonemap -> sRGB

pub mod cockpit;

use bytemuck::{Pod, Zeroable};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};
use wgpu::util::DeviceExt;

use crate::camera::{CameraFrame, CameraViewMode, PlanetCamera};
use crate::config::{AppConfig, MapStyle};
use crate::feeds::aircraft::lookup_aircraft_spec;
use crate::feeds::events::DisasterKind;
#[cfg(not(target_arch = "wasm32"))]
use crate::feeds::satellite_tiles::SAT_MIP_LEVELS;
use crate::feeds::satellite_tiles::{
    generate_tile_mipmaps, SatAtlasAllocator, SatTileUniforms, SatelliteTileQueue,
    SAT_ATLAS_LAYERS, SAT_MAX_UPLOADS_PER_FRAME, SAT_TILE_PX,
};
use crate::feeds::satellites::ISS_NORAD_ID;
use crate::feeds::ships::ShipCategory;
use crate::feeds::vector_tiles::{VecBuildingVertex, VecPolyVertex, VecSegInstance};
use crate::feeds::weather::{
    ATMOS_TEX_H, ATMOS_TEX_W, GLOBAL_RADAR_H, GLOBAL_RADAR_W, GLOBAL_SAT_H, GLOBAL_SAT_W,
    LOCAL_RADAR_H, LOCAL_RADAR_W,
};
use crate::feeds::{SelectedTarget, TelemetryState};
use crate::geo_data::{GeoDataset, LineVertex, SurfaceVertex};
use crate::geodesy::{
    dead_reckon, enu_basis, geodetic_to_flat_vec2, geodetic_to_world_dvec3,
    geodetic_to_world_vec3, subsolar_point, FLAT_MAP_HALF_HEIGHT, FLAT_MAP_HALF_WIDTH,
};
use crate::wireframe::solid_aircraft::{
    get_solid_aircraft, resolve_aircraft_livery, Aircraft3DUniforms, AircraftVertex,
    SHADER as AIRCRAFT_3D_SHADER,
};
use crate::wireframe::{classify_aircraft_wireframe, WireframeKind};

#[cfg(not(target_arch = "wasm32"))]
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
#[cfg(target_arch = "wasm32")]
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
#[cfg(not(target_arch = "wasm32"))]
const SAT_GPU_MIP_LEVELS: u32 = SAT_MIP_LEVELS;
#[cfg(target_arch = "wasm32")]
const SAT_GPU_MIP_LEVELS: u32 = 1;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const MAX_DYNAMIC_LINE_VERTS: usize = 65_536;
const MAX_ENTITIES: usize = 50_000;
const MAX_WIND_RIBBON_SEGS: usize = 7_500;
const WIND_STREAMLINE_COUNT: usize = 540;
const WIND_STREAMLINE_SEGS: usize = 10;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub camera_right: [f32; 4],
    pub camera_up: [f32; 4],
    pub sun_dir: [f32; 4],
    pub viewport: [f32; 4],
    pub fx_params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct WeatherUniforms {
    pub flags: [f32; 4],
    pub local_bounds: [f32; 4],
    pub meta: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
struct WindParticle {
    lat_deg: f64,
    lon_deg: f64,
    age: f32,
    max_age: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct VectorMapUniforms {
    params: [f32; 4],
    building_params: [f32; 4],
    water_col: [f32; 4],
    park_col: [f32; 4],
    apron_col: [f32; 4],
    building_col: [f32; 4],
    motorway_col: [f32; 4],
    primary_col: [f32; 4],
    secondary_col: [f32; 4],
    minor_col: [f32; 4],
    runway_col: [f32; 4],
    outline_col: [f32; 4],
}

const MAX_VEC_POLY_VERTS: usize = crate::feeds::vector_tiles::MAX_SCENE_POLY_VERTS;
const MAX_VEC_SEG_INSTS: usize = crate::feeds::vector_tiles::MAX_SCENE_ROAD_SEGS;
const MAX_VEC_BUILDING_VERTS: usize = crate::feeds::vector_tiles::MAX_SCENE_BUILDING_VERTS;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct EntityInstance {
    pub pos_globe: [f32; 3],
    pub pos_flat: [f32; 2],
    pub param0: f32,
    pub size_px: f32,
    pub kind: u32,
    pub param1: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct WindSegInstance {
    pub pos_globe_a: [f32; 3],
    pub pos_globe_b: [f32; 3],
    pub pos_flat_a: [f32; 2],
    pub pos_flat_b: [f32; 2],
    pub t_range: [f32; 2],
    pub params: [f32; 3],
}

/// Screen-space hit record captured for each aircraft actually rendered during `prepare_frame`,
/// ensuring mouse picking matches the exact visible silhouette (altitude compression, clustering,
/// camera frame, and timestamp) with zero parallax or culled-aircraft mismatch.
#[derive(Debug, Clone)]
pub struct RenderedAircraftHit {
    pub icao24: String,
    pub screen_pos: glam::Vec2,
    pub heading_rad: f32,
    pub size_px: f32,
    pub is_military: bool,
}

/// Shared visual altitude compression for aircraft across GPU rendering, mouse picking,
/// selection brackets, HUD callouts, and flight-path anchoring so cruising airliners at
/// 11 km never clip behind the camera and grounded planes sit flush on airport runways/aprons.
#[inline]
pub fn aircraft_visual_alt_m(alt_m: f64, on_ground: bool, camera_alt_km: f64) -> f64 {
    // Vector runways sit at 3,470m and taxiways at 3,455m; placing grounded aircraft at 3,485m
    // (+15m above runway) prevents z-fighting and eliminates street-zoom perspective parallax.
    const RUNWAY_DATUM_M: f64 = 3_485.0;
    if on_ground {
        return RUNWAY_DATUM_M;
    }
    let max_vis_alt_m =
        (RUNWAY_DATUM_M + camera_alt_km * 180.0).clamp(RUNWAY_DATUM_M + 40.0, 22_000.0);
    alt_m.max(3_535.0).min(max_vis_alt_m)
}

/// Maps a physical screen pixel coordinate `(px, py)` through the exact CRT barrel warp used
/// in `postprocess.wgsl` so mouse picking lands on the exact rendered scene texel.
pub fn map_screen_click_to_scene(
    px: f32,
    py: f32,
    vw: f32,
    vh: f32,
    config: &AppConfig,
) -> glam::Vec2 {
    let theme = config.theme as u32;
    let crt_on = config.layers.crt_fx && theme < 3;
    if !crt_on {
        return glam::Vec2::new(px, py);
    }
    let crt_amt = if theme == 2 {
        config.crt_intensity.min(0.35)
    } else {
        config.crt_intensity
    };
    let k = 0.012 * crt_amt;
    if k <= 1e-6 || vw <= 1.0 || vh <= 1.0 {
        return glam::Vec2::new(px, py);
    }
    let p_x = (px / vw) * 2.0 - 1.0;
    let p_y = (py / vh) * 2.0 - 1.0;
    let scale = 1.0 + k * (p_x * p_x + p_y * p_y);
    let warped_u = (p_x * scale) * 0.5 + 0.5;
    let warped_v = (p_y * scale) * 0.5 + 0.5;
    glam::Vec2::new(warped_u * vw, warped_v * vh)
}

#[inline]
fn dist_point_to_segment(p: glam::Vec2, a: glam::Vec2, b: glam::Vec2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq < 1e-6 {
        p.distance(a)
    } else {
        let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
        p.distance(a + ab * t)
    }
}

/// Computes `(silhouette_dist_px, center_dist_px)` from a scene-space click point to a rendered
/// aircraft's oriented fuselage + wingbar silhouette (matching `entities.wgsl` cases 0 and 21).
pub fn distance_to_aircraft_silhouette(
    click: glam::Vec2,
    hit: &RenderedAircraftHit,
) -> (f32, f32) {
    let (sin_h, cos_h) = hit.heading_rad.sin_cos();
    // In screen pixels (+X right, +Y down), heading 0 (North) points up (0, -1) and East points (+1, 0).
    let nose_dir = glam::Vec2::new(sin_h, -cos_h);
    let right_dir = glam::Vec2::new(-nose_dir.y, nose_dir.x);
    let sz = hit.size_px.max(1.0);

    let tail = hit.screen_pos - nose_dir * (0.44 * sz);
    let nose = hit.screen_pos + nose_dir * (0.56 * sz);
    let wing_center = hit.screen_pos + nose_dir * (0.04 * sz);
    let wing_l = wing_center - right_dir * (0.58 * sz);
    let wing_r = wing_center + right_dir * (0.58 * sz);

    let d_fuse = dist_point_to_segment(click, tail, nose);
    let d_wing = dist_point_to_segment(click, wing_l, wing_r);
    (d_fuse.min(d_wing), click.distance(hit.screen_pos))
}

/// Exact per-frame projection + rendered aircraft hit list snapshot from the last frame
/// presented on screen, used by mouse picking so clicks land 1:1 on visible pixels.
#[derive(Debug, Clone)]
pub struct PickFrameSnapshot {
    pub cam: CameraFrame,
    pub cam_alt_km: f64,
    pub now: DateTime<Utc>,
    pub rendered_aircraft: Vec<RenderedAircraftHit>,
}

struct AircraftGpuMesh {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    index_count: u32,
}

/// Retained shader modules and pipeline layouts so all Pass 1 scene pipelines can be
/// cleanly rebuilt whenever MSAA `sample_count` changes at runtime via `set_sample_count` / `apply_quality`.
struct ScenePipelineResources {
    earth_shader: wgpu::ShaderModule,
    aurora_shader: wgpu::ShaderModule,
    weather_shader: wgpu::ShaderModule,
    lines_shader: wgpu::ShaderModule,
    wind_ribbon_shader: wgpu::ShaderModule,
    entities_shader: wgpu::ShaderModule,
    vec_shader: wgpu::ShaderModule,
    aircraft_3d_shader: wgpu::ShaderModule,
    scene_layout: wgpu::PipelineLayout,
    textured_scene_layout: wgpu::PipelineLayout,
    surface_pipeline_layout: wgpu::PipelineLayout,
    weather_pipeline_layout: wgpu::PipelineLayout,
    vec_pipeline_layout: wgpu::PipelineLayout,
    aircraft_3d_layout: wgpu::PipelineLayout,
}

struct ScenePipelines {
    surface_pipeline: wgpu::RenderPipeline,
    vec_poly_pipeline: wgpu::RenderPipeline,
    vec_seg_pipeline: wgpu::RenderPipeline,
    vec_building_pipeline: wgpu::RenderPipeline,
    atmosphere_pipeline: wgpu::RenderPipeline,
    aurora_pipeline: wgpu::RenderPipeline,
    weather_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    wind_ribbon_pipeline: wgpu::RenderPipeline,
    entity_pipeline: wgpu::RenderPipeline,
    aircraft_3d_pipeline: wgpu::RenderPipeline,
}

/// Offscreen HDR scene color (with optional MSAA color + depth) and 3-level Dual-Filter Kawase
/// bloom pyramid (half, quarter, eighth resolution) targets and bind groups.
struct OffscreenTargets {
    msaa_hdr_view: Option<wgpu::TextureView>,
    hdr_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    bloom_views: [wgpu::TextureView; 3],
    scene_read_bg: wgpu::BindGroup,
    bloom_read_bgs: [wgpu::BindGroup; 3],
    post_bind_group: wgpu::BindGroup,
}

pub struct PlanetRenderer {
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,

    // Static geospatial GPU buffers
    ocean_vb: wgpu::Buffer,
    ocean_ib: wgpu::Buffer,
    ocean_index_count: u32,

    land_vb: wgpu::Buffer,
    land_ib: wgpu::Buffer,
    land_index_count: u32,

    coast_vb: wgpu::Buffer,
    coast_count: u32,
    border_vb: wgpu::Buffer,
    border_count: u32,
    graticule_vb: wgpu::Buffer,
    graticule_count: u32,
    shipping_vb: wgpu::Buffer,
    shipping_count: u32,
    cable_vb: wgpu::Buffer,
    cable_count: u32,
    railway_vb: wgpu::Buffer,
    railway_count: u32,

    // Dynamic per-frame GPU buffers (orbits + DSN beams + NWS warning polygons + instanced entities + curved wind ribbons)
    dynamic_line_vb: wgpu::Buffer,
    dynamic_line_count: u32,
    entity_vb: wgpu::Buffer,
    entity_count: u32,
    wind_ribbon_vb: wgpu::Buffer,
    wind_ribbon_count: u32,

    // Live 360x181 NOAA SWPC OVATION Aurora GPU texture
    aurora_texture: wgpu::Texture,
    aurora_bind_group: wgpu::BindGroup,
    uploaded_aurora_version: u64,

    // Multi-Zoom Satellite Imagery Texture2DArray (192x 256x256 sRGB + O(1) GPU hash table)
    sat_uniform_buf: wgpu::Buffer,
    sat_texture: wgpu::Texture,
    sat_bind_group: wgpu::BindGroup,
    sat_atlas: SatAtlasAllocator,
    last_sat_params: [f32; 4],

    // Live Global Atmospheric Field + RainViewer Doppler Radar GPU textures
    weather_uniform_buf: wgpu::Buffer,
    atmos_texture: wgpu::Texture,
    aux_texture: wgpu::Texture,
    global_radar_texture: wgpu::Texture,
    local_radar_texture: wgpu::Texture,
    global_sat_texture: wgpu::Texture,
    weather_bind_group: wgpu::BindGroup,
    uploaded_weather_grid_version: u64,
    uploaded_global_radar_version: u64,
    uploaded_local_radar_version: u64,
    draw_weather_shell: bool,
    uploaded_global_sat_version: u64,

    // Native GPU Vector Map (MVT / PMTiles) polygon + screen-space AA road/runway + 3D extruded buildings
    vec_uniform_buf: wgpu::Buffer,
    vec_bind_group: wgpu::BindGroup,
    vec_poly_vb: wgpu::Buffer,
    vec_poly_count: u32,
    vec_seg_vb: wgpu::Buffer,
    vec_seg_count: u32,
    vec_building_vb: wgpu::Buffer,
    vec_building_count: u32,
    buildings_3d_enabled: bool,
    draw_buildings_3d: bool,
    uploaded_vector_version: u64,

    // Render pipelines (rebuilt cleanly when MSAA sample_count changes)
    pipeline_resources: ScenePipelineResources,
    scene_pipelines: ScenePipelines,
    aircraft_3d_uniform_buf: wgpu::Buffer,
    aircraft_3d_bind_group: wgpu::BindGroup,
    aircraft_gpu_meshes: HashMap<WireframeKind, AircraftGpuMesh>,
    active_3d_aircraft: Option<WireframeKind>,
    cockpit_renderer: cockpit::CockpitRenderer,
    active_cockpit_family: Option<cockpit::CockpitFamily>,
    bloom_extract_pipeline: wgpu::RenderPipeline,
    bloom_down_pipeline: wgpu::RenderPipeline,
    bloom_up_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,

    // Animated live curved wind streamline particles
    wind_particles: Vec<WindParticle>,
    wind_last_sec: f32,
    wind_rng: u64,
    wind_ribbon_scratch: Vec<WindSegInstance>,

    // Offscreen HDR + MSAA + Depth + 3-level Kawase Bloom targets & bind groups
    bloom_bgl: wgpu::BindGroupLayout,
    post_bgl: wgpu::BindGroupLayout,
    post_sampler: wgpu::Sampler,
    targets: OffscreenTargets,
    sample_count: u32,
    multires_bloom: bool,
    max_entities: usize,
    wind_streamlines: usize,
    wallpaper_entity_interval_sec: f32,
    last_entity_rebuild_sec: f32,
    last_entity_alt_km: f32,
    last_entity_morph: f32,
    last_entity_sat_updated: Option<DateTime<Utc>>,
    last_entity_air_updated: Option<DateTime<Utc>>,
    last_entity_ship_updated: Option<DateTime<Utc>>,
    last_entity_events_updated: Option<DateTime<Utc>>,
    width: u32,
    height: u32,

    // Reusable CPU staging vectors & clustering scratch sets (zero per-frame heap allocs)
    line_scratch: Vec<LineVertex>,
    entity_scratch: Vec<EntityInstance>,
    rendered_aircraft: Vec<RenderedAircraftHit>,
    last_frame_cam: Option<CameraFrame>,
    last_frame_alt_km: f64,
    last_frame_now: Option<DateTime<Utc>>,
    has_rendered_frame: bool,
    jam_cells: HashSet<(i32, i32)>,
    ocean_cells: HashSet<(i32, i32)>,
    occupied_cells: HashSet<(i32, i32)>,
    drawn_stations: HashSet<String>,

    // Dynamic line buffer cache keys (avoids ~1,200 redundant SGP4 orbit propagations every frame)
    last_orbit_rebuild_sec: f32,
    last_line_selected_sat: Option<u64>,
    last_line_selected_air: Option<String>,
    last_sat_updated: Option<DateTime<Utc>>,
    last_dsn_updated: Option<DateTime<Utc>>,
    last_weather_updated: Option<DateTime<Utc>>,
    last_air_updated: Option<DateTime<Utc>>,
    last_line_layer_mask: u8,
}

impl PlanetRenderer {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        geo: &GeoDataset,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);

        let initial_uniforms = FrameUniforms {
            view_proj: glam::Mat4::IDENTITY.to_cols_array_2d(),
            camera_pos: [0.0, 0.0, 3.0, 3.0],
            camera_right: [1.0, 0.0, 0.0, 0.0],
            camera_up: [0.0, 1.0, 0.0, 0.0],
            sun_dir: [1.0, 0.0, 0.0, 1.0],
            viewport: [width as f32, height as f32, 0.0, 1.0],
            fx_params: [0.0, 0.72, 0.65, 0.0],
        };

        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("FrameUniforms"),
            contents: bytemuck::bytes_of(&initial_uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("FrameUniformsBGL"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("FrameUniformsBG"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        // Live 360x181 R8Unorm NOAA OVATION Aurora texture + Repeat-U / Clamp-V linear sampler
        let aurora_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("OvationAurora360x181"),
            size: wgpu::Extent3d {
                width: 360,
                height: 181,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let aurora_view = aurora_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let aurora_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("OvationAuroraSampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let texture_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("TextureSamplerBGL"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let aurora_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("AuroraBG"),
            layout: &texture_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&aurora_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&aurora_sampler),
                },
            ],
        });

        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("PostSampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        // Upload static geospatial buffers
        let ocean_vb = create_vertex_buf(device, "OceanVB", &geo.ocean_vertices);
        let ocean_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("OceanIB"),
            contents: bytemuck::cast_slice(&geo.ocean_indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let land_vb = create_vertex_buf(device, "LandVB", &geo.land_vertices);
        let land_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("LandIB"),
            contents: bytemuck::cast_slice(&geo.land_indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let coast_vb = create_vertex_buf(device, "CoastVB", &geo.coastline_vertices);
        let border_vb = create_vertex_buf(device, "BorderVB", &geo.border_vertices);
        let graticule_vb = create_vertex_buf(device, "GraticuleVB", &geo.graticule_vertices);
        let shipping_vb = create_vertex_buf(device, "ShippingVB", &geo.shipping_lane_vertices);
        let cable_vb = create_vertex_buf(device, "CableVB", &geo.cable_vertices);
        let railway_vb = create_vertex_buf(device, "RailwayVB", &geo.railway_vertices);

        let dynamic_line_vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("DynamicLineVB"),
            size: (MAX_DYNAMIC_LINE_VERTS * std::mem::size_of::<LineVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let entity_vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("DynamicEntityVB"),
            size: (MAX_ENTITIES * std::mem::size_of::<EntityInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let wind_ribbon_vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("WindRibbonVB"),
            size: (MAX_WIND_RIBBON_SEGS * std::mem::size_of::<WindSegInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Compile WGSL shaders
        let earth_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("earth.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/earth.wgsl").into()),
        });
        let aurora_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aurora.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/aurora.wgsl").into()),
        });
        let weather_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("weather_overlay.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/weather_overlay.wgsl").into()),
        });
        let lines_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lines.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/lines.wgsl").into()),
        });
        let wind_ribbon_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wind_ribbons.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/wind_ribbons.wgsl").into()),
        });
        let entities_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("entities.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/entities.wgsl").into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("postprocess.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/postprocess.wgsl").into()),
        });

        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ScenePipelineLayout"),
            bind_group_layouts: &[&uniform_bgl],
            push_constant_ranges: &[],
        });
        let textured_scene_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("TexturedScenePipelineLayout"),
                bind_group_layouts: &[&uniform_bgl, &texture_bgl],
                push_constant_ranges: &[],
            });

        // Multi-Zoom Satellite Imagery Texture2DArray + O(1) GPU Tile Lookup Table (@group(1) of earth.wgsl)
        let sat_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("SatTileUniforms"),
            contents: bytemuck::bytes_of(&SatTileUniforms::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let sat_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SatImageryAtlas2DArray"),
            size: wgpu::Extent3d {
                width: SAT_TILE_PX,
                height: SAT_TILE_PX,
                depth_or_array_layers: SAT_ATLAS_LAYERS as u32,
            },
            mip_level_count: SAT_GPU_MIP_LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let sat_view = sat_texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sat_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("SatImagerySampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: if SAT_GPU_MIP_LEVELS > 1 {
                wgpu::FilterMode::Linear
            } else {
                wgpu::FilterMode::Nearest
            },
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            anisotropy_clamp: if SAT_GPU_MIP_LEVELS > 1 { 8 } else { 1 },
            ..Default::default()
        });
        let sat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("SatImageryBGL"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sat_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("SatImageryBG"),
            layout: &sat_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: sat_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&sat_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sat_sampler),
                },
            ],
        });
        let surface_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("SurfaceSatPipelineLayout"),
                bind_group_layouts: &[&uniform_bgl, &sat_bgl],
                push_constant_ranges: &[],
            });

        // Global Atmospheric + RainViewer Doppler Radar GPU textures & bind group
        let weather_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("WeatherUniforms"),
            contents: bytemuck::bytes_of(&WeatherUniforms {
                flags: [0.0; 4],
                local_bounds: [0.0; 4],
                meta: [0.0; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let make_rgba_tex = |label: &str, w: u32, h: u32| -> wgpu::Texture {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let atmos_texture = make_rgba_tex("AtmosGridTex", ATMOS_TEX_W as u32, ATMOS_TEX_H as u32);
        let aux_texture = make_rgba_tex("AuxGridTex", ATMOS_TEX_W as u32, ATMOS_TEX_H as u32);
        let global_radar_texture =
            make_rgba_tex("GlobalRadarTex", GLOBAL_RADAR_W as u32, GLOBAL_RADAR_H as u32);
        let local_radar_texture =
            make_rgba_tex("LocalRadarTex", LOCAL_RADAR_W as u32, LOCAL_RADAR_H as u32);
        let global_sat_texture =
            make_rgba_tex("GlobalSatWeatherTex", GLOBAL_SAT_W as u32, GLOBAL_SAT_H as u32);
        let wx_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("WeatherSampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let weather_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("WeatherOverlayBGL"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let atmos_view = atmos_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let aux_view = aux_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let glob_rad_view = global_radar_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let loc_rad_view = local_radar_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let glob_sat_view = global_sat_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let weather_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("WeatherOverlayBG"),
            layout: &weather_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: weather_uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&atmos_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&aux_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&glob_rad_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&loc_rad_view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&wx_sampler) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&glob_sat_view) },
            ],
        });
        let weather_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("WeatherPipelineLayout"),
            bind_group_layouts: &[&uniform_bgl, &weather_bgl],
            push_constant_ranges: &[],
        });

        // Native GPU Vector Map (MVT / PMTiles) polygons + screen-space AA roads/runways/CAD + 3D buildings
        let vec_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("VectorMapUniforms"),
            contents: bytemuck::bytes_of(&VectorMapUniforms {
                params: [0.0; 4],
                building_params: [0.0; 4],
                water_col: [0.02, 0.08, 0.12, 0.92],
                park_col: [0.04, 0.11, 0.07, 0.52],
                apron_col: [0.08, 0.14, 0.12, 0.85],
                building_col: [0.07, 0.15, 0.11, 0.82],
                motorway_col: [0.92, 0.98, 0.45, 0.96],
                primary_col: [0.35, 0.96, 0.62, 0.92],
                secondary_col: [0.22, 0.78, 0.50, 0.84],
                minor_col: [0.16, 0.56, 0.38, 0.64],
                runway_col: [0.55, 0.96, 1.00, 0.96],
                outline_col: [0.24, 0.78, 0.52, 0.48],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let vec_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("VectorMapBGL"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let vec_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("VectorMapBG"),
            layout: &vec_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: vec_uniform_buf.as_entire_binding(),
            }],
        });
        let vec_poly_vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("VectorPolyVB"),
            size: (MAX_VEC_POLY_VERTS * std::mem::size_of::<VecPolyVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vec_seg_vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("VectorSegVB"),
            size: (MAX_VEC_SEG_INSTS * std::mem::size_of::<VecSegInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vec_building_vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("VectorBuilding3DVB"),
            size: (MAX_VEC_BUILDING_VERTS * std::mem::size_of::<VecBuildingVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vec_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("VectorMapShader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/vector_map.wgsl").into()),
        });
        let vec_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("VectorMapPipelineLayout"),
            bind_group_layouts: &[&uniform_bgl, &vec_bgl],
            push_constant_ranges: &[],
        });

        // Opaque 3D Skinned Aircraft & Helicopter Pipeline (Chase Camera View, camera-relative f64->f32!)
        let aircraft_3d_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aircraft_3d.wgsl"),
            source: wgpu::ShaderSource::Wgsl(AIRCRAFT_3D_SHADER.into()),
        });
        let aircraft_3d_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Aircraft3DBGL"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let aircraft_3d_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Aircraft3DUniforms"),
            contents: bytemuck::bytes_of(&Aircraft3DUniforms::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let aircraft_3d_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Aircraft3DBG"),
            layout: &aircraft_3d_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: aircraft_3d_uniform_buf.as_entire_binding(),
            }],
        });
        let aircraft_3d_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Aircraft3DLayout"),
            bind_group_layouts: &[&uniform_bgl, &aircraft_3d_bgl],
            push_constant_ranges: &[],
        });

        // Multiresolution Dual-Filter Kawase Bloom & Final Post-Processing Pipelines
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("PostCompositeBGL"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("PostCompositePipelineLayout"),
            bind_group_layouts: &[&uniform_bgl, &post_bgl],
            push_constant_ranges: &[],
        });

        let bloom_extract_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("BloomExtractPipeline"),
                layout: Some(&textured_scene_layout),
                vertex: wgpu::VertexState {
                    module: &post_shader,
                    entry_point: Some("vs_post"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &post_shader,
                    entry_point: Some("fs_bloom_extract"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            });

        let bloom_down_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("BloomDownPipeline"),
            layout: Some(&textured_scene_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_post"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_bloom_down"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        let bloom_up_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::Zero,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let bloom_up_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("BloomUpPipeline"),
            layout: Some(&textured_scene_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_post"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_bloom_up"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(bloom_up_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        // Conditional linear->sRGB: sRGB swapchains hardware-encode on write (fs_post_linear),
        // while linear/unorm swapchains encode once in shader (fs_post_srgb) — zero double-encoding!
        let post_entry = if target_format.is_srgb() {
            "fs_post_linear"
        } else {
            "fs_post_srgb"
        };
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("PostPipeline"),
            layout: Some(&post_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_post"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some(post_entry),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        let pipeline_resources = ScenePipelineResources {
            earth_shader,
            aurora_shader,
            weather_shader,
            lines_shader,
            wind_ribbon_shader,
            entities_shader,
            vec_shader,
            aircraft_3d_shader,
            scene_layout,
            textured_scene_layout,
            surface_pipeline_layout,
            weather_pipeline_layout,
            vec_pipeline_layout,
            aircraft_3d_layout,
        };
        let sample_count = 1u32;
        let scene_pipelines = build_scene_pipelines(device, &pipeline_resources, sample_count);
        let targets = create_offscreen_targets(
            device,
            &texture_bgl,
            &post_bgl,
            &post_sampler,
            width,
            height,
            sample_count,
        );

        Self {
            uniform_buffer,
            uniform_bind_group,
            ocean_vb,
            ocean_ib,
            ocean_index_count: geo.ocean_indices.len() as u32,
            land_vb,
            land_ib,
            land_index_count: geo.land_indices.len() as u32,
            coast_vb,
            coast_count: geo.coastline_vertices.len() as u32,
            border_vb,
            border_count: geo.border_vertices.len() as u32,
            graticule_vb,
            graticule_count: geo.graticule_vertices.len() as u32,
            shipping_vb,
            shipping_count: geo.shipping_lane_vertices.len() as u32,
            cable_vb,
            cable_count: geo.cable_vertices.len() as u32,
            railway_vb,
            railway_count: geo.railway_vertices.len() as u32,
            dynamic_line_vb,
            dynamic_line_count: 0,
            entity_vb,
            entity_count: 0,
            wind_ribbon_vb,
            wind_ribbon_count: 0,
            aurora_texture,
            aurora_bind_group,
            uploaded_aurora_version: 0,
            sat_uniform_buf,
            sat_texture,
            sat_bind_group,
            sat_atlas: SatAtlasAllocator::new(),
            last_sat_params: [-1.0; 4],
            weather_uniform_buf,
            atmos_texture,
            aux_texture,
            global_radar_texture,
            local_radar_texture,
            global_sat_texture,
            weather_bind_group,
            uploaded_weather_grid_version: 0,
            uploaded_global_radar_version: 0,
            uploaded_local_radar_version: 0,
            draw_weather_shell: true,
            uploaded_global_sat_version: 0,
            vec_uniform_buf,
            vec_bind_group,
            vec_poly_vb,
            vec_poly_count: 0,
            vec_seg_vb,
            vec_seg_count: 0,
            vec_building_vb,
            vec_building_count: 0,
            buildings_3d_enabled: true,
            draw_buildings_3d: false,
            uploaded_vector_version: 0,
            pipeline_resources,
            scene_pipelines,
            aircraft_3d_uniform_buf,
            aircraft_3d_bind_group,
            aircraft_gpu_meshes: HashMap::with_capacity(8),
            active_3d_aircraft: None,
            cockpit_renderer: cockpit::CockpitRenderer::new(device, HDR_FORMAT, sample_count),
            active_cockpit_family: None,
            bloom_extract_pipeline,
            bloom_down_pipeline,
            bloom_up_pipeline,
            post_pipeline,
            wind_particles: (0..WIND_STREAMLINE_COUNT)
                .map(|i| {
                    let f = i as f64;
                    WindParticle {
                        lat_deg: ((f * 37.13) % 150.0) - 75.0,
                        lon_deg: ((f * 83.71) % 360.0) - 180.0,
                        age: 0.4 + (i % 60) as f32 * 0.04,
                        max_age: 2.6 + (i % 19) as f32 * 0.14,
                    }
                })
                .collect(),
            wind_last_sec: 0.0,
            wind_rng: 0x9E37_79B9_7F4A_7C15,
            wind_ribbon_scratch: Vec::with_capacity(MAX_WIND_RIBBON_SEGS),
            bloom_bgl: texture_bgl,
            post_bgl,
            post_sampler,
            targets,
            sample_count,
            multires_bloom: true,
            max_entities: MAX_ENTITIES,
            wind_streamlines: WIND_STREAMLINE_COUNT,
            wallpaper_entity_interval_sec: 0.0,
            last_entity_rebuild_sec: -999.0,
            last_entity_alt_km: 14_500.0,
            last_entity_morph: 0.0,
            last_entity_sat_updated: None,
            last_entity_air_updated: None,
            last_entity_ship_updated: None,
            last_entity_events_updated: None,
            width,
            height,
            line_scratch: Vec::with_capacity(24_000),
            entity_scratch: Vec::with_capacity(24_000),
            rendered_aircraft: Vec::with_capacity(4_096),
            last_frame_cam: None,
            last_frame_alt_km: 14_500.0,
            last_frame_now: None,
            has_rendered_frame: false,
            jam_cells: HashSet::with_capacity(512),
            ocean_cells: HashSet::with_capacity(2048),
            occupied_cells: HashSet::with_capacity(4096),
            drawn_stations: HashSet::with_capacity(8),
            last_orbit_rebuild_sec: -999.0,
            last_line_selected_sat: None,
            last_line_selected_air: None,
            last_sat_updated: None,
            last_dsn_updated: None,
            last_weather_updated: None,
            last_air_updated: None,
            last_line_layer_mask: u8::MAX,
        }
    }

    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// Dynamically switch the offscreen scene MSAA sample count (1 or 4), cleanly rebuilding
    /// all Pass 1 scene pipelines and MSAA color/depth targets.
    pub fn set_sample_count(&mut self, device: &wgpu::Device, sample_count: u32) {
        let normalized = if sample_count >= 4 { 4 } else { 1 };
        if normalized == self.sample_count {
            return;
        }
        self.sample_count = normalized;
        self.scene_pipelines =
            build_scene_pipelines(device, &self.pipeline_resources, self.sample_count);
        self.cockpit_renderer =
            cockpit::CockpitRenderer::new(device, HDR_FORMAT, self.sample_count);
        self.targets = create_offscreen_targets(
            device,
            &self.bloom_bgl,
            &self.post_bgl,
            &self.post_sampler,
            self.width,
            self.height,
            self.sample_count,
        );
    }

    /// Apply hardware-probed `RenderQuality` budgets (4x MSAA on capable desktop GPUs,
    /// multiresolution Kawase bloom toggle, 3D extruded buildings toggle) cleanly at startup or on preset change.
    pub fn apply_quality(&mut self, device: &wgpu::Device, quality: &crate::quality::RenderQuality) {
        self.multires_bloom = quality.multires_bloom;
        self.buildings_3d_enabled = quality.buildings_3d;
        self.max_entities = quality.max_entities.clamp(1_024, MAX_ENTITIES);
        self.wind_streamlines = quality.wind_streamlines.clamp(64, WIND_STREAMLINE_COUNT);
        // In wallpaper mode, camera uniforms update every frame for silky-smooth rotation while
        // the heavy 15k+ entity & RK2 wind CPU rebuilds run at 10 Hz (or immediately on feed update).
        self.wallpaper_entity_interval_sec = if quality.host.is_wallpaper() { 0.10 } else { 0.0 };
        self.last_entity_rebuild_sec = -999.0;
        self.set_sample_count(device, quality.scene_sample_count);
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        self.targets = create_offscreen_targets(
            device,
            &self.bloom_bgl,
            &self.post_bgl,
            &self.post_sampler,
            width,
            height,
            self.sample_count,
        );
    }

    pub fn rendered_aircraft(&self) -> &[RenderedAircraftHit] {
        &self.rendered_aircraft
    }

    pub fn has_rendered_frame(&self) -> bool {
        self.has_rendered_frame
    }

    /// Drain up to `SAT_MAX_UPLOADS_PER_FRAME` decoded satellite tiles from the async queue,
    /// refresh LRU recency for resident viewport tiles, and upload all generated mipmap levels
    /// directly into slices of the GPU `Texture2DArray` (zero frame hitches!).
    pub fn upload_satellite_tiles(
        &mut self,
        queue: &wgpu::Queue,
        sat_q: &mut SatelliteTileQueue,
    ) {
        // Refresh LRU recency for currently visible resident tiles so they never evict while on-screen
        for key in sat_q.visible_touches.drain(..) {
            self.sat_atlas.touch(key);
        }

        let mut uploaded = 0usize;
        while uploaded < SAT_MAX_UPLOADS_PER_FRAME {
            let Some(tile) = sat_q.ready_uploads.pop_front() else {
                break;
            };
            if tile.rgba.len() != (SAT_TILE_PX * SAT_TILE_PX * 4) as usize {
                continue;
            }
            let (layer, evicted) = self.sat_atlas.insert(tile.key);
            if let Some(old_k) = evicted {
                sat_q.resident.remove(&old_k);
            }

            let generated_mips;
            let mip_chain: &[Vec<u8>] = if SAT_GPU_MIP_LEVELS > 1 {
                if tile.mips.len() >= SAT_GPU_MIP_LEVELS as usize {
                    &tile.mips
                } else {
                    generated_mips = generate_tile_mipmaps(&tile.rgba, SAT_TILE_PX);
                    &generated_mips
                }
            } else {
                &[]
            };

            if SAT_GPU_MIP_LEVELS > 1 && mip_chain.len() >= SAT_GPU_MIP_LEVELS as usize {
                for mip_level in 0..SAT_GPU_MIP_LEVELS {
                    let dim = (SAT_TILE_PX >> mip_level).max(1);
                    let data = &mip_chain[mip_level as usize];
                    if data.len() != (dim * dim * 4) as usize {
                        continue;
                    }
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &self.sat_texture,
                            mip_level,
                            origin: wgpu::Origin3d {
                                x: 0,
                                y: 0,
                                z: layer as u32,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        data,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(dim * 4),
                            rows_per_image: Some(dim),
                        },
                        wgpu::Extent3d {
                            width: dim,
                            height: dim,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            } else {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.sat_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &tile.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(SAT_TILE_PX * 4),
                        rows_per_image: Some(SAT_TILE_PX),
                    },
                    wgpu::Extent3d {
                        width: SAT_TILE_PX,
                        height: SAT_TILE_PX,
                        depth_or_array_layers: 1,
                    },
                );
            }

            sat_q.resident.insert(tile.key);
            if !tile.attribution.is_empty() {
                sat_q.active_attribution = tile.attribution.to_string();
            }
            uploaded += 1;
        }
    }

    pub fn capture_pick_snapshot(&self) -> Option<PickFrameSnapshot> {
        let cam = self.last_frame_cam?;
        let now = self.last_frame_now?;
        Some(PickFrameSnapshot {
            cam,
            cam_alt_km: self.last_frame_alt_km,
            now,
            rendered_aircraft: self.rendered_aircraft.clone(),
        })
    }

    pub fn prepare_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &PlanetCamera,
        config: &AppConfig,
        telemetry: &TelemetryState,
        geo: &GeoDataset,
        elapsed_sec: f32,
    ) {
        let now = Utc::now();
        let (_sun_lat, _sun_lon, sun_dir) = subsolar_point(now);
        let vw = self.width as f32;
        let vh = self.height as f32;
        let cam = camera.frame(vw, vh);
        let (_, proj_dmat4, _, _, _) = camera.view_proj_mat4_and_proj();
        let followed_icao = camera.view_mode.followed_aircraft();

        // Upload live 360x181 NOAA OVATION Aurora texture whenever a fresh forecast arrives
        if telemetry.aurora.version != self.uploaded_aurora_version
            && telemetry.aurora.data.len() == (360 * 181)
        {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.aurora_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &telemetry.aurora.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(360),
                    rows_per_image: Some(181),
                },
                wgpu::Extent3d {
                    width: 360,
                    height: 181,
                    depth_or_array_layers: 1,
                },
            );
            self.uploaded_aurora_version = telemetry.aurora.version;
        }

        // Upload live Global Atmospheric Grid textures (only when fresh 15m data arrives!)
        if telemetry.global_weather.version != self.uploaded_weather_grid_version
            && telemetry.global_weather.valid
            && telemetry.global_weather.atmos_tex.len() == (ATMOS_TEX_W * ATMOS_TEX_H * 4)
            && telemetry.global_weather.aux_tex.len() == (ATMOS_TEX_W * ATMOS_TEX_H * 4)
        {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atmos_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &telemetry.global_weather.atmos_tex,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some((ATMOS_TEX_W * 4) as u32),
                    rows_per_image: Some(ATMOS_TEX_H as u32),
                },
                wgpu::Extent3d {
                    width: ATMOS_TEX_W as u32,
                    height: ATMOS_TEX_H as u32,
                    depth_or_array_layers: 1,
                },
            );
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.aux_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &telemetry.global_weather.aux_tex,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some((ATMOS_TEX_W * 4) as u32),
                    rows_per_image: Some(ATMOS_TEX_H as u32),
                },
                wgpu::Extent3d {
                    width: ATMOS_TEX_W as u32,
                    height: ATMOS_TEX_H as u32,
                    depth_or_array_layers: 1,
                },
            );
            self.uploaded_weather_grid_version = telemetry.global_weather.version;
        }

        // Upload Global RainViewer Doppler Radar texture (only on 10m updates)
        if telemetry.global_radar.version != self.uploaded_global_radar_version
            && telemetry.global_radar.rgba.len() == (GLOBAL_RADAR_W * GLOBAL_RADAR_H * 4)
        {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.global_radar_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &telemetry.global_radar.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some((GLOBAL_RADAR_W * 4) as u32),
                    rows_per_image: Some(GLOBAL_RADAR_H as u32),
                },
                wgpu::Extent3d {
                    width: GLOBAL_RADAR_W as u32,
                    height: GLOBAL_RADAR_H as u32,
                    depth_or_array_layers: 1,
                },
            );
            self.uploaded_global_radar_version = telemetry.global_radar.version;
        }

        // Upload Local Zoom-In z=5 RainViewer Doppler Radar patch (only when panning/zooming new region)
        if telemetry.local_radar.version != self.uploaded_local_radar_version
            && telemetry.local_radar.valid
            && telemetry.local_radar.rgba.len() == (LOCAL_RADAR_W * LOCAL_RADAR_H * 4)
        {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.local_radar_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &telemetry.local_radar.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some((LOCAL_RADAR_W * 4) as u32),
                    rows_per_image: Some(LOCAL_RADAR_H as u32),
                },
                wgpu::Extent3d {
                    width: LOCAL_RADAR_W as u32,
                    height: LOCAL_RADAR_H as u32,
                    depth_or_array_layers: 1,
                },
            );
            self.uploaded_local_radar_version = telemetry.local_radar.version;
        }

        // Upload Global Satellite Precipitation + Clouds texture (NASA GIBS IMERG/IR + optional OWM)
        if telemetry.global_sat_weather.version != self.uploaded_global_sat_version
            && telemetry.global_sat_weather.rgba.len() == (GLOBAL_SAT_W * GLOBAL_SAT_H * 4)
        {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.global_sat_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &telemetry.global_sat_weather.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some((GLOBAL_SAT_W * 4) as u32),
                    rows_per_image: Some(GLOBAL_SAT_H as u32),
                },
                wgpu::Extent3d {
                    width: GLOBAL_SAT_W as u32,
                    height: GLOBAL_SAT_H as u32,
                    depth_or_array_layers: 1,
                },
            );
            self.uploaded_global_sat_version = telemetry.global_sat_weather.version;
        }

        // Zero-copy upload of Native GPU Vector Map (MVT / PMTiles) geometry when scene updates
        if telemetry.vector_scene.version != self.uploaded_vector_version && telemetry.vector_scene.valid {
            let pcount = telemetry.vector_scene.poly_verts.len().min(MAX_VEC_POLY_VERTS);
            if pcount > 0 {
                queue.write_buffer(
                    &self.vec_poly_vb,
                    0,
                    bytemuck::cast_slice(&telemetry.vector_scene.poly_verts[..pcount]),
                );
            }
            self.vec_poly_count = pcount as u32;

            let scount = telemetry.vector_scene.road_segs.len().min(MAX_VEC_SEG_INSTS);
            if scount > 0 {
                queue.write_buffer(
                    &self.vec_seg_vb,
                    0,
                    bytemuck::cast_slice(&telemetry.vector_scene.road_segs[..scount]),
                );
            }
            self.vec_seg_count = scount as u32;

            let bcount = telemetry.vector_scene.building_verts.len().min(MAX_VEC_BUILDING_VERTS);
            if bcount > 0 {
                queue.write_buffer(
                    &self.vec_building_vb,
                    0,
                    bytemuck::cast_slice(&telemetry.vector_scene.building_verts[..bcount]),
                );
            }
            self.vec_building_count = bcount as u32;
            self.uploaded_vector_version = telemetry.vector_scene.version;
        }

        // Update Satellite Imagery uniform hash table whenever tiles upload or map style / flight mode changes
        let is_flight_view = camera.view_mode.is_flight_view();
        let sat_blend = if config.map_style.uses_satellite() {
            1.0_f32
        } else {
            0.0_f32
        };
        let is_hybrid = config.map_style == MapStyle::Hybrid;
        let signed_max_z = if self.sat_atlas.global_z2_complete {
            self.sat_atlas.max_zoom_loaded as f32
        } else {
            -(self.sat_atlas.max_zoom_loaded as f32)
        };
        let sat_params = [
            sat_blend,
            signed_max_z,
            if is_hybrid { 1.0 } else { 0.0 },
            if is_flight_view { 1.0 } else { 0.0 },
        ];
        if self.sat_atlas.table_dirty || sat_params != self.last_sat_params {
            let sat_u = self
                .sat_atlas
                .build_uniforms(sat_blend, is_hybrid, is_flight_view);
            queue.write_buffer(&self.sat_uniform_buf, 0, bytemuck::bytes_of(&sat_u));
            self.sat_atlas.table_dirty = false;
            self.last_sat_params = sat_params;
        }

        let alt_km_wx = camera.altitude_km();
        let eff_alt_vec = camera.effective_ground_alt_km();
        let vec_opacity = if config.map_style == MapStyle::Satellite {
            0.0
        } else if config.layers.street_detail && telemetry.vector_scene.valid {
            if is_flight_view {
                if is_hybrid {
                    // Restrained road overlay over real satellite terrain in Cockpit/Chase views
                    0.38
                } else {
                    0.82
                }
            } else {
                let base = ((1_420.0 - eff_alt_vec) / 460.0).clamp(0.0, 1.0) as f32;
                if is_hybrid {
                    base * 0.56
                } else {
                    base
                }
            }
        } else {
            0.0
        };
        // Smooth altitude-adaptive line width: refined strokes at regional zoom, detailed at metro zoom.
        let px_scale = ((16.0 / eff_alt_vec.max(1.8)).powf(0.22)).clamp(0.48, 1.24) as f32;
        // Fade minor streets & building outlines smoothly above 45 km so regional maps never turn noisy!
        let minor_zoom_fade = ((65.0 - eff_alt_vec) / 48.0).clamp(0.20, 1.0) as f32;
        let outline_zoom_fade = ((38.0 - eff_alt_vec) / 28.0).clamp(0.14, 1.0) as f32;
        // Smoothly fade 3D extruded buildings in from flat footprints (>25 km or 2D flat) to full
        // shaded sun-lit 3D architecture (<18 km in 3D mode), while fading out CAD outlines to prevent moire!
        let bldg_3d_alpha = if self.buildings_3d_enabled
            && config.layers.street_detail
            && telemetry.vector_scene.valid
            && config.map_style != MapStyle::Satellite
            && self.vec_building_count > 0
        {
            let alt_fade = ((25.0 - eff_alt_vec) / 7.0).clamp(0.0, 1.0) as f32;
            let morph_fade = 1.0 - (camera.morph / 0.25).clamp(0.0, 1.0);
            alt_fade * morph_fade
        } else {
            0.0
        };
        self.draw_buildings_3d = bldg_3d_alpha > 0.01;
        let rail_alpha = if config.layers.railways { 1.0_f32 } else { 0.0_f32 };
        let building_params = [bldg_3d_alpha, if is_hybrid { 1.0 } else { 0.0 }, rail_alpha, 0.0];

        // Calibrated LINEAR HDR cartographic palettes (strictly below the Y > 0.58 bloom threshold so
        // roads & street grids are refined, hierarchical, and NEVER blinding white!).
        let mut vec_uniforms = match config.theme {
            crate::config::StyleTheme::MctlGreen => VectorMapUniforms {
                params: [vec_opacity, 0.0, px_scale, if telemetry.vector_scene.valid { 1.0 } else { 0.0 }],
                building_params,
                water_col: [0.006, 0.028, 0.036, 0.94],
                park_col: [0.014, 0.062, 0.034, 0.55],
                apron_col: [0.028, 0.072, 0.056, 0.85],
                building_col: [0.018, 0.062, 0.042, 0.82],
                motorway_col: [0.240, 0.340, 0.095, 0.90],
                primary_col: [0.052, 0.245, 0.145, 0.82],
                secondary_col: [0.026, 0.135, 0.082, 0.64],
                minor_col: [0.014, 0.072, 0.044, 0.42 * minor_zoom_fade],
                runway_col: [0.120, 0.360, 0.380, 0.94],
                outline_col: [0.022, 0.105, 0.064, 0.34 * outline_zoom_fade],
            },
            crate::config::StyleTheme::MctlAmber => VectorMapUniforms {
                params: [vec_opacity, 1.0, px_scale, if telemetry.vector_scene.valid { 1.0 } else { 0.0 }],
                building_params,
                water_col: [0.016, 0.012, 0.008, 0.94],
                park_col: [0.045, 0.032, 0.012, 0.48],
                apron_col: [0.068, 0.045, 0.018, 0.84],
                building_col: [0.052, 0.034, 0.014, 0.80],
                motorway_col: [0.380, 0.270, 0.068, 0.90],
                primary_col: [0.260, 0.155, 0.036, 0.82],
                secondary_col: [0.150, 0.088, 0.022, 0.64],
                minor_col: [0.082, 0.048, 0.014, 0.40 * minor_zoom_fade],
                runway_col: [0.380, 0.310, 0.150, 0.94],
                outline_col: [0.120, 0.072, 0.020, 0.32 * outline_zoom_fade],
            },
            crate::config::StyleTheme::Matrix => VectorMapUniforms {
                params: [vec_opacity, 2.0, px_scale, if telemetry.vector_scene.valid { 1.0 } else { 0.0 }],
                building_params,
                water_col: [0.004, 0.016, 0.010, 0.94],
                park_col: [0.008, 0.044, 0.018, 0.46],
                apron_col: [0.016, 0.062, 0.028, 0.82],
                building_col: [0.010, 0.048, 0.022, 0.80],
                motorway_col: [0.150, 0.360, 0.145, 0.90],
                primary_col: [0.036, 0.240, 0.082, 0.82],
                secondary_col: [0.018, 0.125, 0.044, 0.62],
                minor_col: [0.010, 0.065, 0.024, 0.38 * minor_zoom_fade],
                runway_col: [0.160, 0.380, 0.210, 0.94],
                outline_col: [0.016, 0.095, 0.038, 0.32 * outline_zoom_fade],
            },
            crate::config::StyleTheme::CrispModern => VectorMapUniforms {
                params: [vec_opacity, 3.0, px_scale, if telemetry.vector_scene.valid { 1.0 } else { 0.0 }],
                building_params,
                water_col: [0.014, 0.034, 0.068, 0.95],
                park_col: [0.022, 0.058, 0.052, 0.52],
                apron_col: [0.046, 0.068, 0.102, 0.86],
                building_col: [0.036, 0.056, 0.088, 0.84],
                motorway_col: [0.360, 0.230, 0.068, 0.90],
                primary_col: [0.120, 0.220, 0.340, 0.82],
                secondary_col: [0.062, 0.125, 0.205, 0.64],
                minor_col: [0.038, 0.072, 0.120, 0.42 * minor_zoom_fade],
                runway_col: [0.180, 0.340, 0.420, 0.94],
                outline_col: [0.055, 0.105, 0.175, 0.34 * outline_zoom_fade],
            },
            crate::config::StyleTheme::UltraOrbital | crate::config::StyleTheme::Telemetry => VectorMapUniforms {
                params: [vec_opacity, config.theme as u32 as f32, px_scale, if telemetry.vector_scene.valid { 1.0 } else { 0.0 }],
                building_params,
                water_col: [0.010, 0.026, 0.058, 0.95],
                park_col: [0.018, 0.048, 0.044, 0.48],
                apron_col: [0.036, 0.064, 0.098, 0.85],
                building_col: [0.028, 0.052, 0.084, 0.82],
                motorway_col: [0.360, 0.245, 0.078, 0.90],
                primary_col: [0.082, 0.230, 0.320, 0.82],
                secondary_col: [0.044, 0.130, 0.210, 0.64],
                minor_col: [0.026, 0.074, 0.125, 0.40 * minor_zoom_fade],
                runway_col: [0.165, 0.340, 0.420, 0.94],
                outline_col: [0.042, 0.115, 0.185, 0.32 * outline_zoom_fade],
            },
            crate::config::StyleTheme::NostromoBlueprint => VectorMapUniforms {
                params: [vec_opacity, 5.0, px_scale, if telemetry.vector_scene.valid { 1.0 } else { 0.0 }],
                building_params,
                water_col: [0.012, 0.022, 0.024, 0.94],
                park_col: [0.026, 0.036, 0.024, 0.46],
                apron_col: [0.044, 0.056, 0.038, 0.84],
                building_col: [0.036, 0.046, 0.032, 0.80],
                motorway_col: [0.340, 0.230, 0.068, 0.90],
                primary_col: [0.185, 0.235, 0.145, 0.82],
                secondary_col: [0.098, 0.135, 0.082, 0.64],
                minor_col: [0.055, 0.078, 0.048, 0.40 * minor_zoom_fade],
                runway_col: [0.310, 0.340, 0.250, 0.94],
                outline_col: [0.105, 0.135, 0.085, 0.32 * outline_zoom_fade],
            },
        };
        // Smoothly suppress 2D building CAD wireframe outlines as 3D buildings fade in (zero moire!)
        if bldg_3d_alpha > 0.01 {
            vec_uniforms.outline_col[3] *= 1.0 - bldg_3d_alpha;
        }
        // In Hybrid mode, let real satellite imagery show through by zeroing opaque polygon fills
        // and keeping roads refined so terrain remains the hero!
        if is_hybrid {
            vec_uniforms.water_col[3] = 0.0;
            vec_uniforms.park_col[3] = 0.0;
            vec_uniforms.apron_col[3] = 0.0;
            vec_uniforms.building_col[3] = 0.0;
            if is_flight_view {
                vec_uniforms.minor_col[3] *= 0.22;
                vec_uniforms.outline_col[3] = 0.0;
            }
        }
        queue.write_buffer(&self.vec_uniform_buf, 0, bytemuck::bytes_of(&vec_uniforms));

        let local_blend = if telemetry.local_radar.valid {
            ((3_100.0 - alt_km_wx) / 1_000.0).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let zoom_wx = ((15_000.0_f32 / (alt_km_wx.max(200.0) as f32)).ln() / 75.0_f32.ln())
            .clamp(0.0, 1.0);
        let flight_clouds = is_flight_view && config.layers.weather_clouds;
        self.draw_weather_shell = alt_km_wx >= 9.0 || flight_clouds;
        let street_cloud_fade = if is_flight_view {
            0.52
        } else {
            ((alt_km_wx - 12.0) / 35.0).clamp(0.0, 1.0) as f32
        };
        let street_radar_fade = if is_flight_view {
            0.0
        } else {
            ((alt_km_wx - 9.0) / 16.0).clamp(0.0, 1.0) as f32
        };
        let street_fog_fade = if is_flight_view {
            0.0
        } else {
            street_cloud_fade
        };
        let wx_uniforms = WeatherUniforms {
            flags: [
                if config.layers.weather_radar { street_radar_fade } else { 0.0 },
                if config.layers.weather_clouds { street_cloud_fade } else { 0.0 },
                if config.layers.weather_fog { street_fog_fade } else { 0.0 },
                if !is_flight_view && alt_km_wx > 9.0 {
                    (config.weather_heatmap as u32) as f32
                } else {
                    0.0
                },
            ],
            local_bounds: telemetry.local_radar.bounds,
            meta: [
                local_blend,
                if telemetry.global_weather.valid { 1.0 } else { 0.0 },
                if telemetry.global_radar.version > 0 { 1.0 } else { 0.0 },
                zoom_wx,
            ],
        };
        queue.write_buffer(&self.weather_uniform_buf, 0, bytemuck::bytes_of(&wx_uniforms));

        let suppress_city = if (config.layers.lightning && !telemetry.lightning.is_empty())
            || (config.layers.thermal_firms
                && telemetry
                    .global_events
                    .iter()
                    .any(|e| e.category == DisasterKind::ThermalHotspot))
        {
            1.0
        } else {
            0.0
        };

        let uniforms = FrameUniforms {
            view_proj: cam.vp.to_cols_array_2d(),
            camera_pos: [cam.eye.x, cam.eye.y, cam.eye.z, camera.distance as f32],
            camera_right: [cam.right.x, cam.right.y, cam.right.z, camera.morph],
            camera_up: [cam.up.x, cam.up.y, cam.up.z, elapsed_sec],
            sun_dir: [
                sun_dir.x as f32,
                sun_dir.y as f32,
                sun_dir.z as f32,
                if config.layers.day_night { 1.0 } else { 0.0 },
            ],
            viewport: [
                vw,
                vh,
                (config.theme as u32) as f32,
                config.cable_pulse_speed,
            ],
            fx_params: [
                if config.layers.crt_fx { 1.0 } else { 0.0 },
                config.crt_intensity,
                config.bloom_strength,
                suppress_city,
            ],
        };
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        // 1. Dynamic lines: SGP4 Orbits + NASA DSN Live Beams + NOAA NWS Severe Weather Polygons + Selected Flight Path
        let selected_sat_id = match &telemetry.selected {
            Some(SelectedTarget::Satellite(id)) => Some(*id),
            _ => None,
        };
        let selected_air_id = match &telemetry.selected {
            Some(SelectedTarget::Aircraft(id)) => Some(id.clone()),
            _ => None,
        };
        let line_layer_mask: u8 = ((config.layers.orbits && config.layers.satellites) as u8)
            | ((config.layers.dsn_beams as u8) << 1)
            | ((config.layers.severe_weather as u8) << 2);
        let need_line_rebuild = line_layer_mask != self.last_line_layer_mask
            || selected_sat_id != self.last_line_selected_sat
            || selected_air_id != self.last_line_selected_air
            || telemetry.sat_meta.last_updated != self.last_sat_updated
            || telemetry.dsn_meta.last_updated != self.last_dsn_updated
            || telemetry.weather_meta.last_updated != self.last_weather_updated
            || (selected_air_id.is_some()
                && (telemetry.air_meta.last_updated != self.last_air_updated
                    || (elapsed_sec - self.last_orbit_rebuild_sec).abs() >= 2.0))
            || ((config.layers.orbits && config.layers.satellites)
                && (elapsed_sec - self.last_orbit_rebuild_sec).abs() >= 4.0);

        if need_line_rebuild {
            self.last_line_layer_mask = line_layer_mask;
            self.last_line_selected_sat = selected_sat_id;
            self.last_line_selected_air = selected_air_id.clone();
            self.last_sat_updated = telemetry.sat_meta.last_updated;
            self.last_dsn_updated = telemetry.dsn_meta.last_updated;
            self.last_weather_updated = telemetry.weather_meta.last_updated;
            self.last_air_updated = telemetry.air_meta.last_updated;
            self.last_orbit_rebuild_sec = elapsed_sec;

            self.line_scratch.clear();

            if config.layers.orbits && config.layers.satellites {
                let mut secondary_tracks = 0usize;
                let mut cat_counts = [0usize; 10];
                for sat in &telemetry.satellites {
                    if !sat.valid || !sat.category.is_enabled(&config.layers) {
                        continue;
                    }
                    let is_highlight =
                        sat.norad_id == ISS_NORAD_ID || selected_sat_id == Some(sat.norad_id);
                    let cat_idx = (sat.category.color_code() as usize).min(9);
                    if is_highlight {
                        sat.build_orbit_track(now, true, &mut self.line_scratch);
                    } else if secondary_tracks < 24 && cat_counts[cat_idx] < 5 {
                        sat.build_orbit_track(now, false, &mut self.line_scratch);
                        secondary_tracks += 1;
                        cat_counts[cat_idx] += 1;
                    }
                    if self.line_scratch.len() + 500 > MAX_DYNAMIC_LINE_VERTS {
                        break;
                    }
                }
            }

            // Selected Aircraft Live Flight Path (historical trail + great-circle Origin->Aircraft->Dest or 25m projected track!)
            // Suppress trail/drop-line on the followed aircraft while in Chase/Cockpit view so it never slices through the 3D hull!
            if let Some(ref air_id) = selected_air_id {
                if camera.view_mode.followed_aircraft() != Some(air_id.as_str()) {
                    if let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == air_id) {
                    let cam_alt_km = camera.altitude_km();
                    let (cur_lat, cur_lon, cur_alt) = ac.current_position(now);
                    let cur_vis_alt = aircraft_visual_alt_m(cur_alt, ac.on_ground, cam_alt_km);
                    let kind_trail = if ac.is_military { 12u32 } else { 7u32 };
                    let kind_route = if ac.is_military { 10u32 } else { 8u32 };

                    // 1) Recorded historical trail
                    if ac.trail.len() >= 2 {
                        for w in ac.trail.windows(2) {
                            if self.line_scratch.len() + 2 > MAX_DYNAMIC_LINE_VERTS {
                                break;
                            }
                            let (la0, lo0, al0) = w[0];
                            let (la1, lo1, al1) = w[1];
                            if (lo1 - lo0).abs() > 160.0 {
                                continue;
                            }
                            self.line_scratch.push(LineVertex {
                                pos_globe: geodetic_to_world_vec3(
                                    la0,
                                    lo0,
                                    aircraft_visual_alt_m(al0, al0 <= 1.0, cam_alt_km),
                                )
                                .to_array(),
                                pos_flat: geodetic_to_flat_vec2(la0, lo0).to_array(),
                                phase: 0.2,
                                kind: kind_trail,
                                seed: 0.5,
                            });
                            self.line_scratch.push(LineVertex {
                                pos_globe: geodetic_to_world_vec3(
                                    la1,
                                    lo1,
                                    aircraft_visual_alt_m(al1, al1 <= 1.0, cam_alt_km),
                                )
                                .to_array(),
                                pos_flat: geodetic_to_flat_vec2(la1, lo1).to_array(),
                                phase: 0.9,
                                kind: kind_trail,
                                seed: 0.5,
                            });
                        }
                    }

                    // 2) Enriched Origin -> Aircraft -> Destination great-circle arc if available
                    let mut drew_route = false;
                    if let Some(enr) = telemetry.aircraft_enrichment.get(air_id) {
                        let mut draw_arc = |a: (f64, f64), b: (f64, f64), k: u32| {
                            let segs = 36usize;
                            let v0 = geodetic_to_world_dvec3(a.0, a.1, 0.0).normalize();
                            let v1 = geodetic_to_world_dvec3(b.0, b.1, 0.0).normalize();
                            let omega = v0.dot(v1).clamp(-1.0, 1.0).acos();
                            let sin_o = omega.sin();
                            let mut prev: Option<(glam::Vec3, glam::Vec2, f64)> = None;
                            for i in 0..=segs {
                                let t = i as f64 / segs as f64;
                                let dir = if sin_o > 1e-4 {
                                    (v0 * ((1.0 - t) * omega).sin() + v1 * (t * omega).sin()) / sin_o
                                } else {
                                    v0.lerp(v1, t).normalize()
                                };
                                let (la, lo, _) = crate::geodesy::world_to_geodetic(dir);
                                let cruise_alt = aircraft_visual_alt_m(
                                    (cur_alt.max(9_000.0)) * (t * std::f64::consts::PI).sin().sqrt().max(0.15),
                                    false,
                                    cam_alt_km,
                                );
                                let pg = geodetic_to_world_vec3(la, lo, cruise_alt);
                                let pf = geodetic_to_flat_vec2(la, lo);
                                if let Some((ppg, ppf, plo)) = prev {
                                    if (lo - plo).abs() < 160.0 && self.line_scratch.len() + 2 <= MAX_DYNAMIC_LINE_VERTS {
                                        self.line_scratch.push(LineVertex {
                                            pos_globe: ppg.to_array(),
                                            pos_flat: ppf.to_array(),
                                            phase: t as f32,
                                            kind: k,
                                            seed: 0.25,
                                        });
                                        self.line_scratch.push(LineVertex {
                                            pos_globe: pg.to_array(),
                                            pos_flat: pf.to_array(),
                                            phase: t as f32,
                                            kind: k,
                                            seed: 0.25,
                                        });
                                    }
                                }
                                prev = Some((pg, pf, lo));
                            }
                        };
                        if let Some(orig) = enr.origin_lat_lon {
                            draw_arc(orig, (cur_lat, cur_lon), kind_trail);
                            drew_route = true;
                        }
                        if let Some(dest) = enr.dest_lat_lon {
                            draw_arc((cur_lat, cur_lon), dest, kind_route);
                            drew_route = true;
                        }
                    }

                    // 3) Fallback 25-minute projected dead-reckoning track ahead of the aircraft
                    if !drew_route && !ac.on_ground && ac.velocity_mps > 20.0 {
                        let steps = 15usize;
                        let mut prev = (cur_lat, cur_lon);
                        for s in 1..=steps {
                            let dt_s = (s as f64) * 100.0; // 100s steps -> 25 min ahead
                            let next = dead_reckon(cur_lat, cur_lon, ac.velocity_mps, ac.heading_deg, dt_s);
                            if (next.1 - prev.1).abs() < 160.0 && self.line_scratch.len() + 2 <= MAX_DYNAMIC_LINE_VERTS {
                                self.line_scratch.push(LineVertex {
                                    pos_globe: geodetic_to_world_vec3(prev.0, prev.1, cur_vis_alt).to_array(),
                                    pos_flat: geodetic_to_flat_vec2(prev.0, prev.1).to_array(),
                                    phase: (s - 1) as f32 / steps as f32,
                                    kind: kind_route,
                                    seed: 0.7,
                                });
                                self.line_scratch.push(LineVertex {
                                    pos_globe: geodetic_to_world_vec3(next.0, next.1, cur_vis_alt).to_array(),
                                    pos_flat: geodetic_to_flat_vec2(next.0, next.1).to_array(),
                                    phase: s as f32 / steps as f32,
                                    kind: kind_route,
                                    seed: 0.7,
                                });
                            }
                            prev = next;
                        }
                    }
                    }
                }
            }

            // NASA Deep Space Network live azimuth/elevation beams firing off Goldstone, Madrid, Canberra
            if config.layers.dsn_beams {
                for (idx, link) in telemetry.dsn_links.iter().enumerate() {
                    let (Some(az_deg), Some(el_deg)) = (link.azimuth_deg, link.elevation_deg) else {
                        continue;
                    };
                    if !link.has_uplink && !link.has_downlink {
                        continue;
                    }
                    let (east, north, up_v) = enu_basis(link.station_lat, link.station_lon);
                    let az = az_deg.to_radians();
                    let el = el_deg.clamp(3.0, 89.0).to_radians();
                    let dir = (east * az.sin() + north * az.cos()) * el.cos() + up_v * el.sin();
                    let start = geodetic_to_world_dvec3(link.station_lat, link.station_lon, 5_000.0);
                    let beam_len = 0.68;
                    let kind = if link.has_uplink { 10u32 } else { 11u32 };
                    let seed = (idx as f32 * 0.271) % 1.0;

                    let flat_start = geodetic_to_flat_vec2(link.station_lat, link.station_lon);
                    let flat_dir = glam::Vec2::new(az.sin() as f32, az.cos() as f32) * 0.14;

                    let segs = 12usize;
                    for s in 0..segs {
                        if self.line_scratch.len() + 2 > MAX_DYNAMIC_LINE_VERTS {
                            break;
                        }
                        let t0 = s as f64 / segs as f64;
                        let t1 = (s + 1) as f64 / segs as f64;
                        let p0 = (start + dir * (beam_len * t0)).as_vec3();
                        let p1 = (start + dir * (beam_len * t1)).as_vec3();
                        let f0 = flat_start + flat_dir * t0 as f32;
                        let f1 = flat_start + flat_dir * t1 as f32;
                        self.line_scratch.push(LineVertex {
                            pos_globe: p0.to_array(),
                            pos_flat: f0.to_array(),
                            phase: t0 as f32,
                            kind,
                            seed,
                        });
                        self.line_scratch.push(LineVertex {
                            pos_globe: p1.to_array(),
                            pos_flat: f1.to_array(),
                            phase: t1 as f32,
                            kind,
                            seed,
                        });
                    }
                }
            }

            // Wave 2 Phase 12: WSPR.live Global Great-Circle HF Radio Propagation Arcs
            if config.layers.wspr_rf {
                for (idx, arc) in telemetry.wave2.wspr_arcs.iter().take(65).enumerate() {
                    let segs = 14usize;
                    let seed = if arc.band_m >= 40 {
                        0.55 + ((idx as f32 * 0.073) % 0.42)
                    } else {
                        (idx as f32 * 0.073) % 0.45
                    };
                    let p_a = geodetic_to_world_dvec3(arc.tx_lat, arc.tx_lon, 0.0).normalize();
                    let p_b = geodetic_to_world_dvec3(arc.rx_lat, arc.rx_lon, 0.0).normalize();
                    let dot = p_a.dot(p_b).clamp(-1.0, 1.0);
                    let omega = dot.acos();
                    if omega < 1e-4 || omega > 3.12 {
                        continue;
                    }
                    let sin_o = omega.sin();
                    let peak_alt_m = (arc.dist_km as f64 * 32.0).clamp(80_000.0, 340_000.0);
                    for s in 0..segs {
                        if self.line_scratch.len() + 2 > MAX_DYNAMIC_LINE_VERTS {
                            break;
                        }
                        let t0 = s as f64 / segs as f64;
                        let t1 = (s + 1) as f64 / segs as f64;
                        let interp = |t: f64| {
                            let w0 = ((1.0 - t) * omega).sin() / sin_o;
                            let w1 = (t * omega).sin() / sin_o;
                            let u = (p_a * w0 + p_b * w1).normalize();
                            let h = 12_000.0 + peak_alt_m * (t * std::f64::consts::PI).sin();
                            let (lat, lon, _) = crate::geodesy::world_to_geodetic(u);
                            (geodetic_to_world_vec3(lat, lon, h), geodetic_to_flat_vec2(lat, lon), lon)
                        };
                        let (g0, f0, lo0) = interp(t0);
                        let (g1, f1, lo1) = interp(t1);
                        if (lo1 - lo0).abs() < 160.0 {
                            self.line_scratch.push(LineVertex {
                                pos_globe: g0.to_array(),
                                pos_flat: f0.to_array(),
                                phase: t0 as f32,
                                kind: 14,
                                seed,
                            });
                            self.line_scratch.push(LineVertex {
                                pos_globe: g1.to_array(),
                                pos_flat: f1.to_array(),
                                phase: t1 as f32,
                                kind: 14,
                                seed,
                            });
                        }
                    }
                }
            }

            // Wave 2 Phase 13: Global Meteor Network 3D Upper-Atmosphere Shooting Star Streaks (70-110 km)
            if config.layers.meteor_streaks {
                for (idx, m) in telemetry.wave2.meteor_streaks.iter().take(260).enumerate() {
                    if self.line_scratch.len() + 2 > MAX_DYNAMIC_LINE_VERTS {
                        break;
                    }
                    let h0 = (m.ht_beg_km as f64 * 1_600.0).clamp(80_000.0, 260_000.0);
                    let h1 = (m.ht_end_km as f64 * 1_600.0).clamp(55_000.0, 220_000.0);
                    let g0 = geodetic_to_world_vec3(m.lat_beg, m.lon_beg, h0);
                    let g1 = geodetic_to_world_vec3(m.lat_end, m.lon_end, h1);
                    let f0 = geodetic_to_flat_vec2(m.lat_beg, m.lon_beg);
                    let f1 = geodetic_to_flat_vec2(m.lat_end, m.lon_end);
                    let kind = if m.peak_mag <= -2.0 { 12u32 } else { 7u32 };
                    let seed = (idx as f32 * 0.317) % 1.0;
                    self.line_scratch.push(LineVertex {
                        pos_globe: g0.to_array(),
                        pos_flat: f0.to_array(),
                        phase: 0.0,
                        kind,
                        seed,
                    });
                    self.line_scratch.push(LineVertex {
                        pos_globe: g1.to_array(),
                        pos_flat: f1.to_array(),
                        phase: 1.0,
                        kind,
                        seed,
                    });
                }
            }

            // Wave 2 Phase 11: AviationWeather International SIGMET Hazard Polygons
            if config.layers.sigmets_tfr {
                for (idx, sig) in telemetry.wave2.sigmets.iter().take(60).enumerate() {
                    if sig.polygon.len() < 3 {
                        continue;
                    }
                    let seed = (idx as f32 * 0.23) % 1.0;
                    for w in sig.polygon.windows(2) {
                        if self.line_scratch.len() + 2 > MAX_DYNAMIC_LINE_VERTS {
                            break;
                        }
                        if (w[1].1 - w[0].1).abs() > 160.0 {
                            continue;
                        }
                        let g0 = geodetic_to_world_vec3(w[0].0, w[0].1, 14_000.0);
                        let g1 = geodetic_to_world_vec3(w[1].0, w[1].1, 14_000.0);
                        let f0 = geodetic_to_flat_vec2(w[0].0, w[0].1);
                        let f1 = geodetic_to_flat_vec2(w[1].0, w[1].1);
                        self.line_scratch.push(LineVertex {
                            pos_globe: g0.to_array(),
                            pos_flat: f0.to_array(),
                            phase: 0.2,
                            kind: 12,
                            seed,
                        });
                        self.line_scratch.push(LineVertex {
                            pos_globe: g1.to_array(),
                            pos_flat: f1.to_array(),
                            phase: 0.8,
                            kind: 12,
                            seed,
                        });
                    }
                }
            }

            // NOAA NWS Active Severe / Tornado Warning Polygons (#FF49B2 perimeter)
            if config.layers.severe_weather {
                for (idx, warn) in telemetry.weather_warnings.iter().enumerate() {
                    let seed = (idx as f32 * 0.193) % 1.0;
                    for ring in &warn.polygons {
                        for w in ring.windows(2) {
                            if self.line_scratch.len() + 2 > MAX_DYNAMIC_LINE_VERTS {
                                break;
                            }
                            let (lat0, lon0) = w[0];
                            let (lat1, lon1) = w[1];
                            if (lon1 - lon0).abs() > 160.0 {
                                continue;
                            }
                            let p0 = geodetic_to_world_vec3(lat0, lon0, 4_800.0);
                            let p1 = geodetic_to_world_vec3(lat1, lon1, 4_800.0);
                            let f0 = geodetic_to_flat_vec2(lat0, lon0);
                            let f1 = geodetic_to_flat_vec2(lat1, lon1);
                            self.line_scratch.push(LineVertex {
                                pos_globe: p0.to_array(),
                                pos_flat: f0.to_array(),
                                phase: 0.0,
                                kind: 12,
                                seed,
                            });
                            self.line_scratch.push(LineVertex {
                                pos_globe: p1.to_array(),
                                pos_flat: f1.to_array(),
                                phase: 1.0,
                                kind: 12,
                                seed,
                            });
                        }
                    }
                }
            }

            self.dynamic_line_count = self.line_scratch.len().min(MAX_DYNAMIC_LINE_VERTS) as u32;
            if self.dynamic_line_count > 0 {
                queue.write_buffer(
                    &self.dynamic_line_vb,
                    0,
                    bytemuck::cast_slice(&self.line_scratch[..self.dynamic_line_count as usize]),
                );
            }
        }

        // 1c. Skinned 3D Aircraft / Helicopter Mesh Update (Chase Camera View — 1 draw call, lazy GPU cache!)
        self.active_3d_aircraft = None;
        if let (CameraViewMode::Chase(ref chase_icao), Some(fp)) =
            (&camera.view_mode, camera.flight_pose)
        {
            if let Some(ac) = telemetry.aircraft.iter().find(|a| &a.icao24 == chase_icao) {
                let enrich = telemetry.aircraft_enrichment.get(chase_icao);
                let icao_type = enrich
                    .filter(|e| !e.icao_type.is_empty())
                    .map(|e| e.icao_type.as_str())
                    .unwrap_or(ac.aircraft_type.as_str());
                let operator = enrich
                    .filter(|e| !e.owner_operator.is_empty())
                    .map(|e| e.owner_operator.as_str())
                    .unwrap_or(ac.origin_country.as_str());
                let wf_kind = classify_aircraft_wireframe(
                    icao_type,
                    &ac.emitter_category,
                    ac.is_military,
                );
                if let Some(mesh) = get_solid_aircraft(wf_kind) {
                    self.aircraft_gpu_meshes.entry(wf_kind).or_insert_with(|| {
                        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Aircraft3DVB"),
                            contents: bytemuck::cast_slice(&mesh.vertices),
                            usage: wgpu::BufferUsages::VERTEX,
                        });
                        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Aircraft3DIB"),
                            contents: bytemuck::cast_slice(&mesh.indices),
                            usage: wgpu::BufferUsages::INDEX,
                        });
                        AircraftGpuMesh {
                            vb,
                            ib,
                            index_count: mesh.indices.len() as u32,
                        }
                    });
                    let livery =
                        resolve_aircraft_livery(&ac.callsign, operator, ac.is_military, wf_kind);
                    let u3d = mesh.uniforms(
                        fp.body,
                        fp.origin_world,
                        fp.eye_world,
                        proj_dmat4,
                        elapsed_sec as f64,
                        livery,
                    );
                    queue.write_buffer(&self.aircraft_3d_uniform_buf, 0, bytemuck::bytes_of(&u3d));
                    self.active_3d_aircraft = Some(wf_kind);
                }
            }
        }

        // 1d. Dedicated 0.04m Near-Plane 3D Cockpit Interior Pass (Cockpit View)
        self.active_cockpit_family = None;
        if let CameraViewMode::Cockpit(ref cockpit_icao) = &camera.view_mode {
            let fam = telemetry
                .aircraft
                .iter()
                .find(|a| &a.icao24 == cockpit_icao)
                .map(|ac| {
                    let enrich = telemetry.aircraft_enrichment.get(cockpit_icao);
                    let icao_type = enrich
                        .filter(|e| !e.icao_type.is_empty())
                        .map(|e| e.icao_type.as_str())
                        .unwrap_or(ac.aircraft_type.as_str());
                    let wf = classify_aircraft_wireframe(
                        icao_type,
                        &ac.emitter_category,
                        ac.is_military,
                    );
                    cockpit::CockpitFamily::from_wireframe_kind(wf)
                })
                .unwrap_or(cockpit::CockpitFamily::Airliner);
            self.cockpit_renderer.prepare(
                queue,
                self.width,
                self.height,
                fam,
                camera,
                config.theme,
                sun_dir.as_vec3(),
            );
            self.active_cockpit_family = Some(fam);
        }

        // 2. Instanced SDF Entities & Live Event Effects (logarithmic altitude sizing + density clustering)
        let altitude_km = camera.altitude_km().max(200.0) as f32;
        if self.wallpaper_entity_interval_sec > 0.0
            && self.has_rendered_frame
            && !is_flight_view
            && (elapsed_sec - self.last_entity_rebuild_sec).abs() < self.wallpaper_entity_interval_sec
            && (altitude_km - self.last_entity_alt_km).abs() / self.last_entity_alt_km.max(100.0) < 0.02
            && (camera.morph - self.last_entity_morph).abs() < 0.005
            && telemetry.sat_meta.last_updated == self.last_entity_sat_updated
            && telemetry.air_meta.last_updated == self.last_entity_air_updated
            && telemetry.ship_meta.last_updated == self.last_entity_ship_updated
            && telemetry.events_meta.last_updated == self.last_entity_events_updated
        {
            self.last_frame_cam = Some(cam);
            self.last_frame_alt_km = camera.altitude_km();
            self.last_frame_now = Some(now);
            return;
        }
        self.last_entity_rebuild_sec = elapsed_sec;
        self.last_entity_alt_km = altitude_km;
        self.last_entity_morph = camera.morph;
        self.last_entity_sat_updated = telemetry.sat_meta.last_updated;
        self.last_entity_air_updated = telemetry.air_meta.last_updated;
        self.last_entity_ship_updated = telemetry.ship_meta.last_updated;
        self.last_entity_events_updated = telemetry.events_meta.last_updated;

        self.entity_scratch.clear();
        self.rendered_aircraft.clear();
        self.last_frame_cam = Some(cam);
        self.last_frame_alt_km = camera.altitude_km();
        self.last_frame_now = Some(now);
        self.has_rendered_frame = true;
        let zoom = ((15_000.0_f32 / altitude_km).ln() / 75.0_f32.ln()).clamp(0.0, 1.0);

        // 2a. GPSJam GNSS Electronic Warfare Interference Zones (underlay hex rings; suppressed in Flight View)
        if config.layers.gps_jamming && !is_flight_view {
            self.jam_cells.clear();
            let jam_px = 5.5 + zoom * 7.5;
            for z in &telemetry.gps_jam_zones {
                if self.entity_scratch.len() >= MAX_ENTITIES - 256 {
                    break;
                }
                let p = geodetic_to_world_vec3(z.lat_deg, z.lon_deg, 4_400.0);
                let f = geodetic_to_flat_vec2(z.lat_deg, z.lon_deg);
                if let Some((scr, _)) = cam.project_to_screen(p, f) {
                    let cell = ((scr.x / 10.0) as i32, (scr.y / 10.0) as i32);
                    if zoom < 0.7 && !self.jam_cells.insert(cell) {
                        continue;
                    }
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: jam_px,
                        kind: 17,
                        param1: z.bad_ratio,
                    });
                }
            }
        }

        // 2b. Landing points & Tier-1 IXPs (precomputed positions + horizon/frustum culled; suppressed in Flight View)
        if config.layers.landing_points && !is_flight_view {
            let landing_px = 1.6 + zoom * 2.2;
            let ixp_px = 3.2 + zoom * 3.8;
            for (idx, st) in geo.landing_stations.iter().enumerate() {
                if self.entity_scratch.len() >= MAX_ENTITIES - 256 {
                    break;
                }
                let p = glam::Vec3::from_array(st.pos_globe);
                let f = glam::Vec2::from_array(st.pos_flat);
                if cam.project_to_screen(p, f).is_none() {
                    continue;
                }
                let (kind, size_px) = if st.is_ixp {
                    (5u32, ixp_px)
                } else {
                    (4u32, landing_px)
                };
                self.entity_scratch.push(EntityInstance {
                    pos_globe: st.pos_globe,
                    pos_flat: st.pos_flat,
                    param0: 0.0,
                    size_px,
                    kind,
                    param1: (idx as f32 * 0.137) % 1.0,
                });
            }
        }

        // 2c. Ocean Science Fleet: NDBC Buoys, DART Tsunami Stations, Argo Floats, IOOS Gliders
        let ocean_cell = (18.0 - zoom * 10.0).clamp(6.0, 18.0);
        self.ocean_cells.clear();

        if (config.layers.ocean_buoys || config.layers.dart_tsunami) && !is_flight_view {
            let buoy_px = 2.6 + zoom * 3.8;
            let dart_px = 4.2 + zoom * 4.4;
            for buoy in &telemetry.buoys {
                if self.entity_scratch.len() >= MAX_ENTITIES - 256 {
                    break;
                }
                if buoy.is_dart && !config.layers.dart_tsunami {
                    continue;
                }
                if !buoy.is_dart && !config.layers.ocean_buoys {
                    continue;
                }
                let p = geodetic_to_world_vec3(buoy.lat_deg, buoy.lon_deg, 3_600.0);
                let f = geodetic_to_flat_vec2(buoy.lat_deg, buoy.lon_deg);
                if let Some((scr, _)) = cam.project_to_screen(p, f) {
                    if !buoy.is_dart && zoom < 0.72 {
                        let cell = ((scr.x / ocean_cell) as i32, (scr.y / ocean_cell) as i32);
                        if !self.ocean_cells.insert(cell) {
                            continue;
                        }
                    }
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: if buoy.is_dart { dart_px } else { buoy_px },
                        kind: if buoy.is_dart { 8 } else { 7 },
                        param1: buoy.wave_height_m.unwrap_or(0.0),
                    });
                }
            }
        }

        if config.layers.argo_floats && !is_flight_view {
            let argo_px = 2.8 + zoom * 3.6;
            for fl in &telemetry.argo_floats {
                if self.entity_scratch.len() >= MAX_ENTITIES - 256 {
                    break;
                }
                let p = geodetic_to_world_vec3(fl.lat_deg, fl.lon_deg, 3_600.0);
                let f = geodetic_to_flat_vec2(fl.lat_deg, fl.lon_deg);
                if let Some((scr, _)) = cam.project_to_screen(p, f) {
                    if zoom < 0.72 {
                        let cell = ((scr.x / ocean_cell) as i32, (scr.y / ocean_cell) as i32);
                        if !self.ocean_cells.insert(cell) {
                            continue;
                        }
                    }
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: argo_px,
                        kind: 9,
                        param1: 0.5,
                    });
                }
            }
        }

        if config.layers.ocean_gliders && !is_flight_view {
            let glider_px = 3.8 + zoom * 4.0;
            for gl in &telemetry.gliders {
                if self.entity_scratch.len() >= MAX_ENTITIES - 256 {
                    break;
                }
                let p = geodetic_to_world_vec3(gl.lat_deg, gl.lon_deg, 3_600.0);
                let f = geodetic_to_flat_vec2(gl.lat_deg, gl.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: glider_px,
                        kind: 9,
                        param1: 1.0,
                    });
                }
            }
        }

        // 2d. Live AIS Ships (Commercial hull + bridge, Naval warship + radar ring, Fishing trawler + close-zoom V-wake!)
        self.occupied_cells.clear();
        let cell_px = (7.5 - zoom * 4.5).clamp(2.5, 7.5);
        if (config.layers.ships || config.layers.military_ships || config.layers.fishing_ships) && !is_flight_view {
            let wake_scale = if zoom > 0.42 { 1.0 + (zoom - 0.42) * 0.48 } else { 1.0 };
            let ship_px = (3.4 + zoom * 6.8) * wake_scale;
            let mil_ship_px = (5.0 + zoom * 7.2) * wake_scale;
            for ship in telemetry.ships.values() {
                if self.entity_scratch.len() >= MAX_ENTITIES - 256 {
                    break;
                }
                let (kind, size_px, sub_code, bypass_cluster) = match ship.category {
                    ShipCategory::Military => {
                        if !config.layers.military_ships { continue; }
                        (22u32, mil_ship_px, 0.0_f32, true)
                    }
                    ShipCategory::Fishing => {
                        if !config.layers.fishing_ships { continue; }
                        (23u32, ship_px * 1.04, 0.0_f32, false)
                    }
                    ShipCategory::Passenger => {
                        if !config.layers.ships { continue; }
                        (1u32, ship_px * 1.08, 1.0_f32, false)
                    }
                    _ => {
                        if !config.layers.ships { continue; }
                        (1u32, ship_px, 0.0_f32, false)
                    }
                };
                let (lat, lon) = ship.current_position(now);
                let p = geodetic_to_world_vec3(lat, lon, 3_600.0);
                let f = geodetic_to_flat_vec2(lat, lon);
                if let Some((scr, _)) = cam.project_to_screen(p, f) {
                    let cell = ((scr.x / cell_px) as i32, (scr.y / cell_px) as i32);
                    if !bypass_cluster && zoom < 0.76 && !self.occupied_cells.insert(cell) {
                        continue;
                    }
                    let h = cam.project_heading_rad(lat, lon, ship.cog_deg, p, f);
                    let sog_norm = (ship.sog_knots as f32 / 22.0).clamp(0.02, 0.95);
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: h,
                        size_px,
                        kind,
                        param1: sub_code + sog_norm,
                    });
                }
            }
        }

        // 2e. Live ADS-B Aircraft (Refined multi-part airliner / heavy / light / military fighter & tanker SDFs)
        // Two-pass altitude-priority clustering keeps orbital/continental Europe crisp & architectural!
        if config.layers.aircraft || config.layers.military_aircraft {
            self.occupied_cells.clear();
            let air_cell_px = (12.5 - zoom * 9.5).clamp(3.0, 12.5);
            let lead_scale = if zoom > 0.42 { 1.0 + (zoom - 0.42) * 0.40 } else { 1.0 };
            let air_px = (4.0 + zoom * 7.8) * lead_scale;
            let mil_air_px = (5.8 + zoom * 8.0) * lead_scale;

            let classify_aircraft = |ac: &crate::feeds::aircraft::Aircraft| -> f32 {
                if ac.is_military {
                    if let Some(spec) = lookup_aircraft_spec(&ac.aircraft_type) {
                        let role_l = spec.role.to_ascii_lowercase();
                        if role_l.contains("airlift")
                            || role_l.contains("tanker")
                            || role_l.contains("transport")
                        {
                            return 1.0; // Heavy military tanker/transport silhouette
                        }
                    }
                    if ac.emitter_category.eq_ignore_ascii_case("A5")
                        || ac.emitter_category.eq_ignore_ascii_case("A4")
                    {
                        return 1.0;
                    }
                    return 0.0; // Tactical fighter / delta silhouette
                }
                if ac.emitter_category.eq_ignore_ascii_case("A5")
                    || ac.emitter_category.eq_ignore_ascii_case("A4")
                {
                    return 1.0; // Heavy widebody
                }
                if ac.emitter_category.eq_ignore_ascii_case("A7")
                    || ac.emitter_category.eq_ignore_ascii_case("A1")
                {
                    return 2.0; // Light / rotorcraft
                }
                if let Some(spec) = lookup_aircraft_spec(&ac.aircraft_type) {
                    let role_l = spec.role.to_ascii_lowercase();
                    if role_l.contains("widebody") || role_l.contains("heavy") {
                        return 1.0;
                    }
                    if role_l.contains("general")
                        || role_l.contains("private")
                        || role_l.contains("turboprop")
                    {
                        return 2.0;
                    }
                }
                0.0 // Standard commercial airliner
            };

            // Pass 0: Military + high-altitude cruise / heavy widebodies take cell priority
            // Pass 1: Remaining mid/low-altitude civil aircraft fill unoccupied cells
            for pass in 0..2 {
                for ac in &telemetry.aircraft {
                    if self.entity_scratch.len() >= MAX_ENTITIES - 256 {
                        break;
                    }
                    if ac.is_military && !config.layers.military_aircraft {
                        continue;
                    }
                    if !ac.is_military && !config.layers.aircraft {
                        continue;
                    }
                    // Hide flat 2D SDF dart for the plane currently followed in Cockpit / Chase 3D view!
                    if followed_icao == Some(ac.icao24.as_str()) {
                        continue;
                    }
                    let subtype = classify_aircraft(ac);
                    let is_priority = ac.is_military || subtype == 1.0 || ac.alt_m >= 9_000.0;
                    if (pass == 0 && !is_priority) || (pass == 1 && is_priority) {
                        continue;
                    }
                    let kin = ac.current_kinematics(now);
                    let (lat, lon, alt_m) = (kin.lat_deg, kin.lon_deg, kin.alt_m);
                    // In Cockpit / Chase 3D view, only show nearby airspace traffic (<= 140 km) so the
                    // horizon isn't cluttered with hundreds of distant flat airplane icons!
                    if is_flight_view {
                        if let Some(fp) = camera.flight_pose {
                            let dlat = (lat - fp.lat_deg) * 111.0;
                            let dlon = (lon - fp.lon_deg) * 111.0 * fp.lat_deg.to_radians().cos().abs().max(0.2);
                            if dlat.hypot(dlon) > 140.0 {
                                continue;
                            }
                        }
                    }
                    // In Cockpit / Chase 3D view, place nearby airborne traffic at true physical altitude
                    // above the 3,485m runway datum so passing airliners appear at their real horizon elevation!
                    let vis_alt_m = if is_flight_view {
                        if ac.on_ground {
                            PlanetCamera::FLIGHT_GROUND_DATUM_M
                        } else {
                            PlanetCamera::FLIGHT_GROUND_DATUM_M + alt_m.max(25.0)
                        }
                    } else {
                        aircraft_visual_alt_m(alt_m, ac.on_ground, camera.altitude_km())
                    };
                    let p = geodetic_to_world_vec3(lat, lon, vis_alt_m);
                    let f = geodetic_to_flat_vec2(lat, lon);
                    if let Some((scr, _)) = cam.project_to_screen(p, f) {
                        let cell = ((scr.x / air_cell_px) as i32, (scr.y / air_cell_px) as i32);
                        // Military flights and flight-view traffic bypass tight orbital clustering!
                        if !ac.is_military
                            && !is_flight_view
                            && zoom < 0.80
                            && !self.occupied_cells.insert(cell)
                        {
                            continue;
                        }
                        let h = cam.project_heading_rad(lat, lon, kin.fuselage_heading_deg, p, f);
                        let alt_norm = if ac.on_ground {
                            0.04_f32
                        } else {
                            (alt_m as f32 / 12_500.0).clamp(0.08, 0.95)
                        };
                        let base_sz = if ac.is_military {
                            mil_air_px * if subtype >= 1.0 { 1.12 } else { 1.0 }
                        } else {
                            let sub_mul = if subtype == 1.0 {
                                1.18
                            } else if subtype == 2.0 {
                                0.86
                            } else {
                                1.0
                            };
                            air_px * sub_mul * (0.86 + 0.22 * alt_norm)
                        };
                        let sz = if is_flight_view {
                            base_sz.max(7.2)
                        } else {
                            base_sz
                        };
                        self.rendered_aircraft.push(RenderedAircraftHit {
                            icao24: ac.icao24.clone(),
                            screen_pos: scr,
                            heading_rad: h,
                            size_px: sz,
                            is_military: ac.is_military,
                        });
                        self.entity_scratch.push(EntityInstance {
                            pos_globe: p.to_array(),
                            pos_flat: f.to_array(),
                            param0: h,
                            size_px: sz,
                            kind: if ac.is_military { 21 } else { 0 },
                            param1: subtype + alt_norm,
                        });
                    }
                }
            }
        }

        // 2f. USGS Earthquakes (magnitude-scaled concentric seismic wave ripples)
        if config.layers.earthquakes && !is_flight_view {
            for (idx, q) in telemetry.earthquakes.iter().enumerate() {
                if self.entity_scratch.len() >= MAX_ENTITIES - 128 {
                    break;
                }
                if q.magnitude < config.layers.quake_min_mag {
                    continue;
                }
                if q.magnitude < 2.5 && zoom < 0.4 {
                    continue;
                }
                let p = geodetic_to_world_vec3(q.lat_deg, q.lon_deg, 4_600.0);
                let f = geodetic_to_flat_vec2(q.lat_deg, q.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    let m = (q.magnitude - 2.5).clamp(0.0, 6.5);
                    let radius_px = (7.0 + 22.0 * (1.0 + m).log2()) * (0.75 + 0.45 * zoom);
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: q.magnitude,
                        size_px: radius_px,
                        kind: 10,
                        param1: (idx as f32 * 0.371) % 1.0,
                    });
                }
            }
        }

        // 2g. Global Disasters, Volcanoes, Wildfires, Cyclones, Tsunamis, FIRMS Thermal & ACLED Conflicts
        // Cap FIRMS thermal hotspots in GPU scratch so satellites/stations/markers are NEVER starved!
        if (config.layers.disasters || config.layers.thermal_firms || config.layers.conflicts) && !is_flight_view {
            let ev_px = 6.2 + zoom * 5.0;
            let mut firms_drawn = 0usize;
            for ev in &telemetry.global_events {
                if self.entity_scratch.len() >= MAX_ENTITIES - 2_048 {
                    break;
                }
                if ev.category == DisasterKind::ThermalHotspot {
                    if firms_drawn >= 3_500 {
                        continue;
                    }
                    firms_drawn += 1;
                }
                let (kind, sub_flag, enabled) = match ev.category {
                    DisasterKind::ThermalHotspot => (12u32, 1.0, config.layers.thermal_firms),
                    DisasterKind::Wildfire => (12u32, 0.0, config.layers.disasters),
                    DisasterKind::Volcano => (13u32, 0.0, config.layers.disasters),
                    DisasterKind::Cyclone | DisasterKind::SevereStorm => {
                        (14u32, 0.0, config.layers.disasters)
                    }
                    DisasterKind::Tsunami => (
                        20u32,
                        if ev.severity.eq_ignore_ascii_case("WARNING") {
                            1.0
                        } else {
                            0.0
                        },
                        config.layers.disasters,
                    ),
                    DisasterKind::Conflict | DisasterKind::Explosion => {
                        (15u32, 0.0, config.layers.conflicts)
                    }
                    _ => (12u32, 1.0, config.layers.disasters),
                };
                if !enabled {
                    continue;
                }
                let p = geodetic_to_world_vec3(ev.lat_deg, ev.lon_deg, 4_800.0);
                let f = geodetic_to_flat_vec2(ev.lat_deg, ev.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: if ev.category == DisasterKind::ThermalHotspot {
                            3.0 + zoom * 3.0
                        } else if ev.category == DisasterKind::Tsunami {
                            8.5 + zoom * 5.5
                        } else {
                            ev_px
                        },
                        kind,
                        param1: sub_flag,
                    });
                }
            }
        }

        // 2h. NOAA NWS Tornado / Severe Weather Warning Centroid Markers
        if config.layers.severe_weather {
            let warn_px = 6.8 + zoom * 5.2;
            for w in &telemetry.weather_warnings {
                if self.entity_scratch.len() >= MAX_ENTITIES - 128 {
                    break;
                }
                let p = geodetic_to_world_vec3(w.lat_deg, w.lon_deg, 4_900.0);
                let f = geodetic_to_flat_vec2(w.lat_deg, w.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: warn_px,
                        kind: 14,
                        param1: 1.0,
                    });
                }
            }
        }

        // 2h2. Live Global Surface Weather Stations (Aviation Weather Center METARs, kind=24)
        if config.layers.weather_stations && !is_flight_view {
            let wx_px = 4.6 + zoom * 4.4;
            for st in &telemetry.weather_stations {
                if self.entity_scratch.len() >= MAX_ENTITIES - 96 {
                    break;
                }
                let p = geodetic_to_world_vec3(st.lat_deg, st.lon_deg, 4_700.0);
                let f = geodetic_to_flat_vec2(st.lat_deg, st.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    let cat_code = match st.flight_cat.as_str() {
                        "MVFR" => 1.0,
                        "IFR" => 2.0,
                        "LIFR" => 3.0,
                        _ => 0.0,
                    };
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: wx_px,
                        kind: 24,
                        param1: cat_code,
                    });
                }
            }
        }

        // 2i. Georgia Tech IODA Internet Outages (#B394FF broken hexagon)
        if config.layers.internet_outages && !is_flight_view {
            let out_px = 7.2 + zoom * 4.8;
            for out in &telemetry.internet_outages {
                if self.entity_scratch.len() >= MAX_ENTITIES - 96 {
                    break;
                }
                let p = geodetic_to_world_vec3(out.lat_deg, out.lon_deg, 5_000.0);
                let f = geodetic_to_flat_vec2(out.lat_deg, out.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: out_px,
                        kind: 16,
                        param1: 1.0,
                    });
                }
            }
        }

        // 2i2. Geolocated World & Military News Dispatches (broadcast diamond, kind = 25)
        if config.layers.news_events && !is_flight_view {
            let news_px = 6.2 + zoom * 4.4;
            let alt_km = camera.altitude_km();
            for item in &telemetry.news_items {
                if self.entity_scratch.len() >= MAX_ENTITIES - 80 {
                    break;
                }
                if !crate::feeds::news::news_visible(item, alt_km, telemetry.active_news_filter) {
                    continue;
                }
                let p = geodetic_to_world_vec3(item.lat_deg, item.lon_deg, 4_850.0);
                let f = geodetic_to_flat_vec2(item.lat_deg, item.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: if item.is_military_related {
                            news_px * 1.16
                        } else {
                            news_px
                        },
                        kind: if item.source == "SUBTEL-CABLE" { 32 } else { 25 },
                        param1: if item.is_military_related { 1.0 } else { 0.0 },
                    });
                }
            }
        }

        // 2j. Real-Time Blitzortung Lightning Strikes
        if config.layers.lightning {
            let bolt_px = 11.0 + zoom * 10.0;
            for st in &telemetry.lightning {
                if self.entity_scratch.len() >= MAX_ENTITIES - 64 {
                    break;
                }
                let age = elapsed_sec - st.received_sec;
                if age < 0.0 || age > 1.8 {
                    continue;
                }
                let p = geodetic_to_world_vec3(st.lat_deg, st.lon_deg, 5_200.0);
                let f = geodetic_to_flat_vec2(st.lat_deg, st.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: age,
                        size_px: bolt_px,
                        kind: 11,
                        param1: ((st.id % 997) as f32) / 997.0,
                    });
                }
            }
        }

        // 2k. NASA Deep Space Network Ground Complexes (Goldstone, Madrid, Canberra)
        if config.layers.dsn_beams {
            self.drawn_stations.clear();
            for link in &telemetry.dsn_links {
                if !self.drawn_stations.insert(link.station_name.clone()) {
                    continue;
                }
                let p = geodetic_to_world_vec3(link.station_lat, link.station_lon, 5_000.0);
                let f = geodetic_to_flat_vec2(link.station_lat, link.station_lon);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: 7.5 + zoom * 4.5,
                        kind: 18,
                        param1: 1.0,
                    });
                }
            }
        }

        // 2k2. Launch Library 2 Upcoming Orbital Rocket Launch Pads (#6CFFBA rocket/ring)
        if config.layers.launches {
            let pad_px = 7.2 + zoom * 4.8;
            for launch in &telemetry.launches {
                if self.entity_scratch.len() >= MAX_ENTITIES - 32 {
                    break;
                }
                let p = geodetic_to_world_vec3(launch.lat_deg, launch.lon_deg, 5_000.0);
                let f = geodetic_to_flat_vec2(launch.lat_deg, launch.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: pad_px,
                        kind: 19,
                        param1: 1.0,
                    });
                }
            }
        }

        // 2k3. Global Power, Nuclear Reactors, Radiation, Finance, Datacenters, OpenAQ & Near-Earth Asteroids
        if (config.layers.nuclear_reactors || config.layers.power_plants) && !is_flight_view {
            let npp_px = 7.4 + zoom * 5.2;
            let pwr_px = 6.4 + zoom * 4.6;
            for (idx, plant) in telemetry.power_plants.iter().enumerate() {
                let is_nuc = plant.kind == crate::feeds::global_intel::PowerPlantKind::Nuclear;
                if is_nuc && !config.layers.nuclear_reactors {
                    continue;
                }
                if !is_nuc && !config.layers.power_plants {
                    continue;
                }
                if self.entity_scratch.len() >= MAX_ENTITIES - 128 {
                    break;
                }
                let p = geodetic_to_world_vec3(plant.lat_deg, plant.lon_deg, 4_750.0);
                let f = geodetic_to_flat_vec2(plant.lat_deg, plant.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    let param1 = if is_nuc {
                        if plant.status.contains("Construction") || plant.status.contains("Commissioning") {
                            1.0
                        } else if plant.status.contains("Shutdown") || plant.status.contains("Floating") {
                            2.0
                        } else {
                            0.0
                        }
                    } else {
                        plant.kind.color_code()
                    };
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: (idx as f32 * 0.137) % 1.0,
                        size_px: if is_nuc { npp_px } else { pwr_px },
                        kind: if is_nuc { 27 } else { 28 },
                        param1,
                    });
                }
            }
        }

        if config.layers.radiation_monitors && !is_flight_view {
            let rad_px = 6.2 + zoom * 4.6;
            for sen in &telemetry.radiation_sensors {
                if self.entity_scratch.len() >= MAX_ENTITIES - 128 {
                    break;
                }
                let p = geodetic_to_world_vec3(sen.lat_deg, sen.lon_deg, 4_650.0);
                let f = geodetic_to_flat_vec2(sen.lat_deg, sen.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    let dose_norm = (sen.usv_h / 0.80).clamp(0.0, 1.0);
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: rad_px,
                        kind: 29,
                        param1: dose_norm,
                    });
                }
            }
        }

        if config.layers.financial_hubs && !is_flight_view {
            let fin_px = 7.4 + zoom * 5.2;
            for hub in &telemetry.financial_hubs {
                if self.entity_scratch.len() >= MAX_ENTITIES - 96 {
                    break;
                }
                let p = geodetic_to_world_vec3(hub.lat_deg, hub.lon_deg, 4_900.0);
                let f = geodetic_to_flat_vec2(hub.lat_deg, hub.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    let mode = if hub.is_central_bank {
                        2.0
                    } else if hub.is_market_open(now) {
                        1.0
                    } else {
                        0.0
                    };
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: if hub.is_central_bank { fin_px * 1.06 } else { fin_px },
                        kind: 30,
                        param1: mode,
                    });
                }
            }
        }

        if config.layers.datacenters && !is_flight_view {
            let dc_px = 6.0 + zoom * 4.8;
            for dc in &telemetry.datacenters {
                if self.entity_scratch.len() >= MAX_ENTITIES - 96 {
                    break;
                }
                let p = geodetic_to_world_vec3(dc.lat_deg, dc.lon_deg, 4_450.0);
                let f = geodetic_to_flat_vec2(dc.lat_deg, dc.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    let mega = ((dc.net_count as f32 - 45.0) / 350.0).clamp(0.0, 1.0);
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: dc_px * (0.9 + 0.35 * mega),
                        kind: 31,
                        param1: mega,
                    });
                }
            }
        }

        if config.layers.air_quality_stations && !is_flight_view {
            let aq_px = 4.6 + zoom * 3.8;
            for st in &telemetry.air_quality_stations {
                if self.entity_scratch.len() >= MAX_ENTITIES - 64 {
                    break;
                }
                let p = geodetic_to_world_vec3(st.lat_deg, st.lon_deg, 4_550.0);
                let f = geodetic_to_flat_vec2(st.lat_deg, st.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: 0.0,
                        size_px: aq_px,
                        kind: 33,
                        param1: (st.pm25 / 60.0).clamp(0.0, 1.0),
                    });
                }
            }
        }

        if config.layers.near_earth_objects {
            let neo_px = 7.4 + zoom * 4.8;
            for (idx, neo) in telemetry.near_earth_objects.iter().enumerate() {
                if self.entity_scratch.len() >= MAX_ENTITIES - 32 {
                    break;
                }
                // Place Near-Earth Asteroids on an outer planetary shell (1,650 km visual altitude)
                let p = geodetic_to_world_vec3(neo.lat_deg, neo.lon_deg, 1_650_000.0);
                let f = geodetic_to_flat_vec2(neo.lat_deg, neo.lon_deg);
                if cam.project_to_screen(p, f).is_some() {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: p.to_array(),
                        pos_flat: f.to_array(),
                        param0: (idx as f32 * 0.21) % 1.0,
                        size_px: if neo.hazardous { neo_px * 1.18 } else { neo_px },
                        kind: 34,
                        param1: if neo.hazardous { 1.0 } else { 0.0 },
                    });
                }
            }
        }

        // 2l. Live SGP4 Satellites + ISS Priority Station (category-filtered & color-coded!)
        if config.layers.satellites {
            let iss_px = if is_flight_view {
                (10.5 + zoom * 7.5).max(14.0)
            } else {
                10.5 + zoom * 7.5
            };
            let sat_px = if is_flight_view {
                (4.2 + zoom * 3.8).max(6.2)
            } else {
                4.2 + zoom * 3.8
            };
            for sat in &telemetry.satellites {
                if !sat.valid || !sat.category.is_enabled(&config.layers) {
                    continue;
                }
                if self.entity_scratch.len() >= MAX_ENTITIES - 16 {
                    break;
                }
                let p = sat.world_pos.as_vec3();
                let f = geodetic_to_flat_vec2(sat.lat_deg, sat.lon_deg);
                if cam.project_to_screen(p, f).is_none() {
                    continue;
                }
                let is_priority = sat.norad_id == ISS_NORAD_ID;
                self.entity_scratch.push(EntityInstance {
                    pos_globe: p.to_array(),
                    pos_flat: f.to_array(),
                    param0: 0.0,
                    size_px: if is_priority { iss_px } else { sat_px },
                    kind: if is_priority { 3 } else { 2 },
                    param1: if is_priority { 1.0 } else { sat.category.color_code() },
                });
            }
        }

        // 2l2. Multi-Segment Curved RK2 Wind Streamline Ribbons (Global 24x12 + Zoomed 7x7 Regional Grid!)
        // Suppressed in Cockpit / Chase flight view so forward horizon & airframes stay uncluttered.
        self.wind_ribbon_scratch.clear();
        if config.layers.weather_wind && telemetry.global_weather.valid && !is_flight_view {
            let dt = (elapsed_sec - self.wind_last_sec).clamp(0.0, 0.1);
            self.wind_last_sec = elapsed_sec;
            let alt_km = camera.altitude_km();
            let (center_lat, center_lon, half_lat, half_lon) = if camera.morph > 0.5 {
                let c_lat = (camera.flat_center.y as f64 / FLAT_MAP_HALF_HEIGHT * 90.0)
                    .clamp(-78.0, 78.0);
                let c_lon = (camera.flat_center.x as f64 / FLAT_MAP_HALF_WIDTH * 180.0)
                    .clamp(-180.0, 180.0);
                let h_lat = ((camera.flat_half_height() / FLAT_MAP_HALF_HEIGHT) * 86.0)
                    .clamp(1.2, 82.0);
                let h_lon = ((camera.flat_half_height() * camera.aspect / FLAT_MAP_HALF_WIDTH)
                    * 178.0)
                    .clamp(1.8, 179.0);
                (c_lat, c_lon, h_lat, h_lon)
            } else {
                let h_lat = (alt_km / 155.0).clamp(0.35, 78.0);
                let cos_c = camera.lat_deg.to_radians().cos().abs().max(0.26);
                let h_lon = ((h_lat * 1.55) / cos_c).clamp(0.50, 179.0);
                (camera.lat_deg, camera.lon_deg, h_lat, h_lon)
            };

            let advect_scale = (half_lat / 16.0).clamp(0.025, 1.45) * dt as f64;
            let base_width_px = (1.42 + zoom * 0.85).clamp(1.30, 2.35);
            let active_wind_count = self.wind_particles.len().min(self.wind_streamlines);
            let grid_cols = 24usize;
            let grid_rows = (active_wind_count + grid_cols - 1) / grid_cols;

            let mut next_rand = || -> f64 {
                self.wind_rng ^= self.wind_rng << 13;
                self.wind_rng ^= self.wind_rng >> 7;
                self.wind_rng ^= self.wind_rng << 17;
                (self.wind_rng as f64) / (u64::MAX as f64)
            };

            for (idx, p) in self.wind_particles[..active_wind_count].iter_mut().enumerate() {
                p.age += dt;
                let mut dlon_c = p.lon_deg - center_lon;
                if dlon_c > 180.0 {
                    dlon_c -= 360.0;
                }
                if dlon_c < -180.0 {
                    dlon_c += 360.0;
                }
                let out_of_box = (p.lat_deg - center_lat).abs() > half_lat * 1.15
                    || dlon_c.abs() > half_lon * 1.15;

                if p.age >= p.max_age || out_of_box {
                    // Stratified jittered respawn keeps wind coverage balanced across the whole viewport
                    let gx = (idx % grid_cols) as f64;
                    let gy = (idx / grid_cols) as f64;
                    let u_strat = ((gx + next_rand()) / grid_cols as f64) * 2.0 - 1.0;
                    let v_strat = ((gy + next_rand()) / grid_rows as f64) * 2.0 - 1.0;
                    p.lat_deg = (center_lat + v_strat * half_lat).clamp(-81.0, 81.0);
                    let lon_raw = center_lon + u_strat * half_lon;
                    p.lon_deg = ((lon_raw + 180.0).rem_euclid(360.0)) - 180.0;
                    p.max_age = 2.2 + (next_rand() as f32) * 1.8;
                    p.age = if out_of_box {
                        0.45 + (next_rand() as f32) * (p.max_age * 0.45)
                    } else {
                        0.0
                    };
                }

                // Advect particle head forward along blended (global + 7x7 regional) wind vector
                let (u0, v0) = telemetry
                    .global_weather
                    .sample_wind_blended(&telemetry.regional_wind, p.lat_deg, p.lon_deg);
                let spd = (u0 * u0 + v0 * v0).sqrt();
                if spd < 0.35 {
                    continue;
                }
                let cos_p = p.lat_deg.to_radians().cos().abs().max(0.22);
                p.lat_deg = (p.lat_deg + (v0 as f64) * 0.13 * advect_scale).clamp(-82.0, 82.0);
                let nl = p.lon_deg + ((u0 as f64) / cos_p) * 0.13 * advect_scale;
                p.lon_deg = ((nl + 180.0).rem_euclid(360.0)) - 180.0;

                if self.wind_ribbon_scratch.len() + WIND_STREAMLINE_SEGS >= MAX_WIND_RIBBON_SEGS {
                    break;
                }

                // Trace curved streamline backward from head via RK2 midpoint integration so even
                // frame 0 and zoomed views show smooth, organically curved flow ribbons!
                let speed_norm = (spd / 20.0).clamp(0.12, 1.0);
                let life_t = (p.age / p.max_age).clamp(0.0, 1.0);
                let life_fade = (life_t * 3.8).min(1.0) * ((1.0 - life_t) * 2.8).min(1.0);
                if life_fade < 0.05 {
                    continue;
                }

                let total_deg = half_lat * (0.050 + 0.095 * speed_norm as f64);
                let step_deg = total_deg / WIND_STREAMLINE_SEGS as f64;
                let mut pts: [(f64, f64); WIND_STREAMLINE_SEGS + 1] = [(p.lat_deg, p.lon_deg); WIND_STREAMLINE_SEGS + 1];
                let mut cur_lat = p.lat_deg;
                let mut cur_lon = p.lon_deg;
                let mut valid_steps = 0usize;

                for s in 1..=WIND_STREAMLINE_SEGS {
                    let (wu1, wv1) = telemetry.global_weather.sample_wind_blended(
                        &telemetry.regional_wind,
                        cur_lat,
                        cur_lon,
                    );
                    let s1 = (wu1 * wu1 + wv1 * wv1).sqrt();
                    if s1 < 0.25 {
                        break;
                    }
                    let d1_lat = -(wv1 as f64 / s1 as f64) * step_deg;
                    let cos1 = cur_lat.to_radians().cos().abs().max(0.22);
                    let d1_lon = -(wu1 as f64 / s1 as f64) * (step_deg / cos1);

                    let mid_lat = (cur_lat + d1_lat * 0.5).clamp(-83.0, 83.0);
                    let mid_lon = ((cur_lon + d1_lon * 0.5 + 180.0).rem_euclid(360.0)) - 180.0;
                    let (wu2, wv2) = telemetry.global_weather.sample_wind_blended(
                        &telemetry.regional_wind,
                        mid_lat,
                        mid_lon,
                    );
                    let s2 = (wu2 * wu2 + wv2 * wv2).sqrt().max(0.25);
                    let cos2 = mid_lat.to_radians().cos().abs().max(0.22);
                    let next_lat = (cur_lat - (wv2 as f64 / s2 as f64) * step_deg).clamp(-83.0, 83.0);
                    let next_lon =
                        ((cur_lon - (wu2 as f64 / s2 as f64) * (step_deg / cos2) + 180.0)
                            .rem_euclid(360.0))
                            - 180.0;
                    if (next_lon - cur_lon).abs() > 80.0 {
                        break;
                    }
                    cur_lat = next_lat;
                    cur_lon = next_lon;
                    pts[s] = (cur_lat, cur_lon);
                    valid_steps = s;
                }

                if valid_steps < 2 {
                    continue;
                }

                // Emit segments ordered from tail (t=0) -> head (t=1)
                let width_px = base_width_px * (0.82 + 0.42 * speed_norm);
                for seg in (0..valid_steps).rev() {
                    let (lat_a, lon_a) = pts[seg + 1]; // nearer tail
                    let (lat_b, lon_b) = pts[seg];     // nearer head
                    let pg_a = geodetic_to_world_vec3(lat_a, lon_a, 3_200.0);
                    let pg_b = geodetic_to_world_vec3(lat_b, lon_b, 3_200.0);
                    let pf_a = geodetic_to_flat_vec2(lat_a, lon_a);
                    let pf_b = geodetic_to_flat_vec2(lat_b, lon_b);
                    if cam.project_to_screen(pg_a, pf_a).is_none()
                        || cam.project_to_screen(pg_b, pf_b).is_none()
                    {
                        continue;
                    }
                    let t0 = 1.0 - (seg + 1) as f32 / valid_steps as f32;
                    let t1 = 1.0 - seg as f32 / valid_steps as f32;
                    self.wind_ribbon_scratch.push(WindSegInstance {
                        pos_globe_a: pg_a.to_array(),
                        pos_globe_b: pg_b.to_array(),
                        pos_flat_a: pf_a.to_array(),
                        pos_flat_b: pf_b.to_array(),
                        t_range: [t0, t1],
                        params: [width_px, speed_norm, life_fade],
                    });
                }
            }
        }
        self.wind_ribbon_count = self.wind_ribbon_scratch.len().min(MAX_WIND_RIBBON_SEGS) as u32;
        if self.wind_ribbon_count > 0 {
            queue.write_buffer(
                &self.wind_ribbon_vb,
                0,
                bytemuck::cast_slice(&self.wind_ribbon_scratch[..self.wind_ribbon_count as usize]),
            );
        }

        // 2l-b. Live Trains & Rail Line Status (Phase 1)
        let entity_reserve = MAX_ENTITIES.saturating_sub(64);
        if config.layers.trains {
            let train_sz = (6.8_f32 + (1.0_f32 - zoom) * 2.6_f32).clamp(5.8_f32, 10.5_f32);
            for tr in &telemetry.trains {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let (lat, lon) = tr.current_position(now);
                let pg = geodetic_to_world_vec3(lat, lon, 4_250.0);
                let pf = geodetic_to_flat_vec2(lat, lon);
                let heading_rad = camera.project_heading_rad(lat, lon, tr.heading_deg as f64, pg, pf);
                let delay_frac = if tr.delay_secs.unwrap_or(0) >= 300 { 0.5 } else { 0.0 };
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: heading_rad,
                    size_px: train_sz,
                    kind: 35,
                    param1: tr.category.code() as f32 + delay_frac,
                });
            }
            for rs in &telemetry.rail_statuses {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                if rs.severity < 10 {
                    let pg = geodetic_to_world_vec3(rs.lat_deg, rs.lon_deg, 4_450.0);
                    let pf = geodetic_to_flat_vec2(rs.lat_deg, rs.lon_deg);
                    // Use regional rail-alert hex (kind 41, sub 1 = crimson fault) rather than FAA airport runway icon
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: pg.to_array(),
                        pos_flat: pf.to_array(),
                        param0: 0.0,
                        size_px: if rs.severity <= 6 { 9.2 } else { 7.8 },
                        kind: 41,
                        param1: 1.0,
                    });
                }
            }
        }

        // 2l-c. Phases 2–4: SondeHub Balloons, FAA NAS Delays, IOC Tide Gauges, IMF Chokepoints & River Floods
        if config.layers.weather_balloons {
            let sz = (7.2_f32 + (1.0_f32 - zoom) * 2.0_f32).clamp(6.2_f32, 9.8_f32);
            for b in &telemetry.weather_balloons {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                // Exaggerate stratospheric altitude cleanly above commercial flight levels
                let vis_alt_m = (b.alt_m.clamp(0.0, 42_000.0) * 6.5).max(18_000.0);
                let pg = geodetic_to_world_vec3(b.lat_deg, b.lon_deg, vis_alt_m);
                let pf = geodetic_to_flat_vec2(b.lat_deg, b.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: b.heading_deg.to_radians(),
                    size_px: sz,
                    kind: 36,
                    param1: if b.burst_detected || b.vel_v_mps < -1.5 { 1.0 } else { 0.0 },
                });
            }
        }
        if config.layers.airport_delays {
            for d in &telemetry.airport_delays {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(d.lat_deg, d.lon_deg, 5_100.0);
                let pf = geodetic_to_flat_vec2(d.lat_deg, d.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: if d.is_ground_stop { 11.5 } else { 9.2 },
                    kind: 37,
                    param1: if d.is_ground_stop { 1.0 } else { 0.25 },
                });
            }
        }
        if config.layers.tide_gauges {
            let sz = (5.4_f32 + (1.0_f32 - zoom) * 1.8_f32).clamp(4.8_f32, 8.0_f32);
            for tg in &telemetry.tide_gauges {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(tg.lat_deg, tg.lon_deg, 4_100.0);
                let pf = geodetic_to_flat_vec2(tg.lat_deg, tg.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: sz,
                    kind: 38,
                    param1: 0.5,
                });
            }
        }
        if config.layers.chokepoints {
            for cp in &telemetry.chokepoints {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(cp.lat_deg, cp.lon_deg, 4_950.0);
                let pf = geodetic_to_flat_vec2(cp.lat_deg, cp.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: 10.5,
                    kind: 39,
                    param1: cp.stress_norm,
                });
            }
        }
        if config.layers.river_floods {
            for rf in &telemetry.river_floods {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(rf.lat_deg, rf.lon_deg, 4_550.0);
                let pf = geodetic_to_flat_vec2(rf.lat_deg, rf.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: (7.0 + rf.severity_norm * 3.5).clamp(7.0, 11.0),
                    kind: 40,
                    param1: rf.severity_norm,
                });
            }
        }

        // 2l-d. Phases 5–8: Grid/Gas/BGP, Deep Space, Humanitarian, Ground Mobility & Biosphere
        if config.layers.grid_monitors {
            for gn in &telemetry.grid_nodes {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(gn.lat_deg, gn.lon_deg, 4_650.0);
                let pf = geodetic_to_flat_vec2(gn.lat_deg, gn.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: (7.5 + gn.severity_norm * 2.5).clamp(7.2, 10.5),
                    kind: 41,
                    param1: gn.kind.shader_sub(),
                });
            }
        }
        if config.layers.deep_space_events {
            for ds in &telemetry.deep_space_events {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(ds.lat_deg, ds.lon_deg, 5_350.0);
                let pf = geodetic_to_flat_vec2(ds.lat_deg, ds.lon_deg);
                let retracted_flag = if ds.status_badge == "RETRACTED" { -1.0 } else { 0.0 };
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: retracted_flag,
                    size_px: 8.8,
                    kind: 42,
                    param1: ds.kind.shader_sub(),
                });
            }
        }
        if config.layers.humanitarian_events {
            for hu in &telemetry.humanitarian_alerts {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(hu.lat_deg, hu.lon_deg, 4_950.0);
                let pf = geodetic_to_flat_vec2(hu.lat_deg, hu.lon_deg);
                let is_who = hu.source_kind.contains("WHO");
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: 8.8,
                    kind: 43,
                    param1: if is_who { 1.0 } else { 0.0 },
                });
            }
        }
        if config.layers.ground_mobility {
            let sz = (5.8_f32 + (1.0_f32 - zoom) * 2.2_f32).clamp(5.2_f32, 9.0_f32);
            for ga in &telemetry.ground_activities {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(ga.lat_deg, ga.lon_deg, 4_350.0);
                let pf = geodetic_to_flat_vec2(ga.lat_deg, ga.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: sz,
                    kind: 44,
                    param1: ga.kind.shader_sub(),
                });
            }
        }
        if config.layers.biodiversity {
            let sz = (5.6_f32 + (1.0_f32 - zoom) * 2.0_f32).clamp(5.0_f32, 8.6_f32);
            for bs in &telemetry.bio_sightings {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(bs.lat_deg, bs.lon_deg, 4_200.0);
                let pf = geodetic_to_flat_vec2(bs.lat_deg, bs.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: sz,
                    kind: 44,
                    param1: 3.0,
                });
            }
        }

        // 2l-d. Wave 2 Layers (Phases 11–16): SatNOGS, Ionosondes, D-RAP, Neutrinos/GRBs, Geomag, Icebergs, Floods, Population & Cyber OSINT
        if config.layers.orbital_decay {
            for st in &telemetry.wave2.satnogs_stations {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(st.lat_deg, st.lon_deg, 4_600.0);
                let pf = geodetic_to_flat_vec2(st.lat_deg, st.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: 5.8,
                    kind: 41,
                    param1: 2.0,
                });
            }
        }
        if config.layers.wspr_rf {
            for io in &telemetry.wave2.ionosondes {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(io.lat_deg, io.lon_deg, 5_000.0);
                let pf = geodetic_to_flat_vec2(io.lat_deg, io.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: 6.2,
                    kind: 42,
                    param1: 1.0,
                });
            }
            for dr in telemetry.wave2.drap_points.iter().take(120) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(dr.lat_deg, dr.lon_deg, 6_000.0);
                let pf = geodetic_to_flat_vec2(dr.lat_deg, dr.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: (5.5 + (dr.max_freq_mhz * 0.15)).clamp(5.5, 9.5),
                    kind: 41,
                    param1: 1.0,
                });
            }
        }
        if config.layers.neutrinos_grb {
            if self.entity_scratch.len() < entity_reserve && !telemetry.wave2.neutrino_alerts.is_empty() {
                let pg = geodetic_to_world_vec3(-89.99, 0.0, 8_000.0);
                let pf = geodetic_to_flat_vec2(-89.99, 0.0);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: 10.5,
                    kind: 42,
                    param1: 2.0,
                });
            }
            for n in telemetry.wave2.neutrino_alerts.iter().take(40) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let lon = ((n.ra_deg + 180.0).rem_euclid(360.0)) - 180.0;
                let lat = n.dec_deg.clamp(-84.0, 84.0);
                let pg = geodetic_to_world_vec3(lat, lon, 16_000.0);
                let pf = geodetic_to_flat_vec2(lat, lon);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: if n.tier == "GOLD" { 8.4 } else { 6.2 },
                    kind: 42,
                    param1: if n.tier == "GOLD" { 0.0 } else { 2.0 },
                });
            }
        }
        if config.layers.geomag_geothermal {
            for ob in &telemetry.wave2.geomag_obs {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(ob.lat_deg, ob.lon_deg, 4_500.0);
                let pf = geodetic_to_flat_vec2(ob.lat_deg, ob.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: 6.2,
                    kind: 41,
                    param1: 0.0,
                });
            }
            for vq in telemetry.wave2.vedur_quakes.iter().take(120) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(vq.lat_deg, vq.lon_deg, 4_400.0);
                let pf = geodetic_to_flat_vec2(vq.lat_deg, vq.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: (4.8 + vq.mag * 1.1).clamp(4.8, 9.5),
                    kind: 43,
                    param1: 0.0,
                });
            }
        }
        if config.layers.icebergs_floods {
            for ib in &telemetry.wave2.icebergs {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(ib.lat_deg, ib.lon_deg, 4_800.0);
                let pf = geodetic_to_flat_vec2(ib.lat_deg, ib.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: (6.5 + (ib.length_nm * 0.12)).clamp(6.5, 11.5),
                    kind: 38,
                    param1: 0.0,
                });
            }
            for fl in telemetry.wave2.uk_floods.iter().take(120) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(fl.lat_deg, fl.lon_deg, 4_450.0);
                let pf = geodetic_to_flat_vec2(fl.lat_deg, fl.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: if fl.severity_level <= 2 { 8.4 } else { 6.2 },
                    kind: 40,
                    param1: if fl.severity_level <= 2 { 1.0 } else { 0.0 },
                });
            }
            for rg in telemetry.wave2.river_gauges.iter().take(120) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(rg.lat_deg, rg.lon_deg, 4_250.0);
                let pf = geodetic_to_flat_vec2(rg.lat_deg, rg.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: 5.0,
                    kind: 38,
                    param1: 0.0,
                });
            }
        }
        if config.layers.population_density {
            for pop in telemetry.wave2.pop_anchors.iter().take(800) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(pop.lat_deg, pop.lon_deg, 3_900.0);
                let pf = geodetic_to_flat_vec2(pop.lat_deg, pop.lon_deg);
                let sz = (3.4 + (pop.population as f32).log10().max(4.0) - 4.0).clamp(3.6, 8.2);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: sz,
                    kind: 44,
                    param1: 1.0,
                });
            }
        }
        if config.layers.sigmets_tfr {
            for tfr in telemetry.wave2.faa_tfrs.iter().take(80) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(tfr.lat_deg, tfr.lon_deg, 5_100.0);
                let pf = geodetic_to_flat_vec2(tfr.lat_deg, tfr.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: 7.4,
                    kind: 37,
                    param1: 1.0,
                });
            }
        }
        if config.layers.cyber_osint {
            for ev in telemetry.wave2.gdelt_events.iter().take(120) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(ev.lat_deg, ev.lon_deg, 4_550.0);
                let pf = geodetic_to_flat_vec2(ev.lat_deg, ev.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: if ev.quad_class == 4 { 7.6 } else { 5.8 },
                    kind: 43,
                    param1: if ev.quad_class == 4 { 1.0 } else { 0.0 },
                });
            }
            for cn in telemetry.wave2.cyber_nodes.iter().take(240) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(cn.lat_deg, cn.lon_deg, 4_300.0);
                let pf = geodetic_to_flat_vec2(cn.lat_deg, cn.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: 5.4,
                    kind: 41,
                    param1: if cn.kind == "ransomware" || cn.kind == "feodo" { 1.0 } else { 3.0 },
                });
            }
            for bc in telemetry.wave2.bitnodes_clusters.iter().take(120) {
                if self.entity_scratch.len() >= entity_reserve {
                    break;
                }
                let pg = geodetic_to_world_vec3(bc.lat_deg, bc.lon_deg, 4_150.0);
                let pf = geodetic_to_flat_vec2(bc.lat_deg, bc.lon_deg);
                self.entity_scratch.push(EntityInstance {
                    pos_globe: pg.to_array(),
                    pos_flat: pf.to_array(),
                    param0: 0.0,
                    size_px: (4.6 + (bc.node_count as f32).ln().max(0.0) * 0.6).clamp(4.6, 8.8),
                    kind: 44,
                    param1: 2.0,
                });
            }
        }

        // 2m. Selected target corner brackets (always drawn on top — suppressed for active Cockpit/Chase plane!)
        if let Some(sel) = &telemetry.selected {
            let hide_followed = matches!(
                sel,
                SelectedTarget::Aircraft(id) if followed_icao == Some(id.as_str())
            );
            if !hide_followed {
                if let Some((pg, pf)) =
                    resolve_selected_pos(sel, telemetry, geo, now, camera.altitude_km())
                {
                    self.entity_scratch.push(EntityInstance {
                        pos_globe: pg.to_array(),
                        pos_flat: pf.to_array(),
                        param0: 0.0,
                        size_px: 15.5,
                        kind: 6,
                        param1: 1.0,
                    });
                }
            }
        }

        self.entity_count = self.entity_scratch.len().min(self.max_entities) as u32;
        if self.entity_count > 0 {
            queue.write_buffer(
                &self.entity_vb,
                0,
                bytemuck::cast_slice(&self.entity_scratch[..self.entity_count as usize]),
            );
        }
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        config: &AppConfig,
    ) {
        // PASS 1: HDR Offscreen Planetary Scene (1x or 4x MSAA resolved into single-sample HDR)
        let has_cockpit = self.active_cockpit_family.is_some();
        {
            let (color_view, resolve_target, store_op) = match &self.targets.msaa_hdr_view {
                Some(msaa_v) if has_cockpit => (msaa_v, None, wgpu::StoreOp::Store),
                Some(msaa_v) => (msaa_v, Some(&self.targets.hdr_view), wgpu::StoreOp::Discard),
                None => (&self.targets.hdr_view, None, wgpu::StoreOp::Store),
            };

            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("PlanetScenePass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: store_op,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            rpass.set_bind_group(0, &self.uniform_bind_group, &[]);

            // 1. Opaque WGS-84 Ocean & Subdivided Continents (with Multi-Zoom Satellite Imagery Atlas!)
            rpass.set_pipeline(&self.scene_pipelines.surface_pipeline);
            rpass.set_bind_group(1, &self.sat_bind_group, &[]);
            rpass.set_vertex_buffer(0, self.ocean_vb.slice(..));
            rpass.set_index_buffer(self.ocean_ib.slice(..), wgpu::IndexFormat::Uint32);
            rpass.draw_indexed(0..self.ocean_index_count, 0, 0..1);

            // In Satellite / Hybrid mode once ALL 16 global z=2 tiles are resident, the seamless continuous WGS-84
            // sphere carries photorealistic coastlines/terrain at exact runway datum with zero 110m land steps!
            let skip_land_for_sat =
                config.map_style.uses_satellite() && self.sat_atlas.global_z2_complete
                    && config.theme != crate::config::StyleTheme::Telemetry;
            if config.layers.continents && self.land_index_count > 0 && !skip_land_for_sat {
                rpass.set_vertex_buffer(0, self.land_vb.slice(..));
                rpass.set_index_buffer(self.land_ib.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..self.land_index_count, 0, 0..1);
            }

            // 1b. Native GPU Vector Map (MVT / PMTiles): Triangulated Polygons + Screen-Space AA Roads & CAD Buildings
            // Pure Satellite mode skips vector map; Hybrid mode skips opaque fills and draws crisp roads/runways!
            if config.layers.street_detail
                && self.uploaded_vector_version > 0
                && config.map_style != MapStyle::Satellite
            {
                if self.vec_poly_count > 0 && config.map_style == MapStyle::Vector {
                    rpass.set_pipeline(&self.scene_pipelines.vec_poly_pipeline);
                    rpass.set_bind_group(1, &self.vec_bind_group, &[]);
                    rpass.set_vertex_buffer(0, self.vec_poly_vb.slice(..));
                    rpass.draw(0..self.vec_poly_count, 0..1);
                }
                if self.vec_seg_count > 0 {
                    rpass.set_pipeline(&self.scene_pipelines.vec_seg_pipeline);
                    rpass.set_bind_group(1, &self.vec_bind_group, &[]);
                    rpass.set_vertex_buffer(0, self.vec_seg_vb.slice(..));
                    rpass.draw(0..6, 0..self.vec_seg_count);
                }
                // Pass C: Depth-tested 3D Extruded Buildings (<25 km altitude in 3D mode)
                if self.draw_buildings_3d && self.vec_building_count > 0 {
                    rpass.set_pipeline(&self.scene_pipelines.vec_building_pipeline);
                    rpass.set_bind_group(1, &self.vec_bind_group, &[]);
                    rpass.set_vertex_buffer(0, self.vec_building_vb.slice(..));
                    rpass.draw(0..self.vec_building_count, 0..1);
                }
            }

            // 1c. Skinned 3D Aircraft / Helicopter Exterior (Chase Camera View)
            if let Some(wf_kind) = self.active_3d_aircraft {
                if let Some(mesh) = self.aircraft_gpu_meshes.get(&wf_kind) {
                    rpass.set_pipeline(&self.scene_pipelines.aircraft_3d_pipeline);
                    rpass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    rpass.set_bind_group(1, &self.aircraft_3d_bind_group, &[]);
                    rpass.set_vertex_buffer(0, mesh.vb.slice(..));
                    rpass.set_index_buffer(mesh.ib.slice(..), wgpu::IndexFormat::Uint16);
                    rpass.draw_indexed(0..mesh.index_count, 0, 0..1);
                }
            }

            // 2. Live NOAA OVATION Aurora Borealis & Australis 5-layer volumetric curtain shell
            if config.layers.aurora {
                rpass.set_pipeline(&self.scene_pipelines.aurora_pipeline);
                rpass.set_bind_group(1, &self.aurora_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.ocean_vb.slice(..));
                rpass.set_index_buffer(self.ocean_ib.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..self.ocean_index_count, 0, 0..5);
            }

            // 2b. Live Global-to-Local Atmospheric & Doppler Radar Overlay (Clouds, Fog, Radar, Heatmaps)
            // Skip below 9.0 km altitude where the camera sits underneath the 6.7 km spherical weather shell
            if self.draw_weather_shell
                && (config.layers.weather_radar
                    || config.layers.weather_clouds
                    || config.layers.weather_fog
                    || config.weather_heatmap != crate::config::WeatherHeatmapMode::Off)
            {
                rpass.set_pipeline(&self.scene_pipelines.weather_pipeline);
                rpass.set_bind_group(1, &self.weather_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.ocean_vb.slice(..));
                rpass.set_index_buffer(self.ocean_ib.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..self.ocean_index_count, 0, 0..1);
            }

            // 3. Vector Lines (Graticule, Shipping, Borders, Coastlines, Cables, Orbits, DSN Beams, NWS Polygons)
            rpass.set_pipeline(&self.scene_pipelines.line_pipeline);
            if config.layers.graticule && self.graticule_count > 0 {
                rpass.set_vertex_buffer(0, self.graticule_vb.slice(..));
                rpass.draw(0..self.graticule_count, 0..1);
            }
            if config.layers.shipping_lanes && self.shipping_count > 0 {
                rpass.set_vertex_buffer(0, self.shipping_vb.slice(..));
                rpass.draw(0..self.shipping_count, 0..1);
            }
            if config.layers.borders && self.border_count > 0 {
                rpass.set_vertex_buffer(0, self.border_vb.slice(..));
                rpass.draw(0..self.border_count, 0..1);
            }
            if config.layers.coastlines && self.coast_count > 0 {
                rpass.set_vertex_buffer(0, self.coast_vb.slice(..));
                rpass.draw(0..self.coast_count, 0..1);
            }
            if config.layers.submarine_cables && self.cable_count > 0 {
                rpass.set_vertex_buffer(0, self.cable_vb.slice(..));
                rpass.draw(0..self.cable_count, 0..1);
            }
            if config.layers.railways && self.railway_count > 0 {
                rpass.set_vertex_buffer(0, self.railway_vb.slice(..));
                rpass.draw(0..self.railway_count, 0..1);
            }
            if self.dynamic_line_count > 0 {
                rpass.set_vertex_buffer(0, self.dynamic_line_vb.slice(..));
                rpass.draw(0..self.dynamic_line_count, 0..1);
            }

            // 3b. Curved Multi-Segment Wind Streamline Ribbons (smoothly above radar & coastlines)
            if config.layers.weather_wind && self.wind_ribbon_count > 0 {
                rpass.set_pipeline(&self.scene_pipelines.wind_ribbon_pipeline);
                rpass.set_vertex_buffer(0, self.wind_ribbon_vb.slice(..));
                rpass.draw(0..6, 0..self.wind_ribbon_count);
            }

            // 4. Instanced SDF Entities & Event Effects
            if self.entity_count > 0 {
                rpass.set_pipeline(&self.scene_pipelines.entity_pipeline);
                rpass.set_vertex_buffer(0, self.entity_vb.slice(..));
                rpass.draw(0..6, 0..self.entity_count);
            }

            // 5. Outer Atmospheric Limb Shell (3D Globe)
            rpass.set_pipeline(&self.scene_pipelines.atmosphere_pipeline);
            rpass.set_vertex_buffer(0, self.ocean_vb.slice(..));
            rpass.set_index_buffer(self.ocean_ib.slice(..), wgpu::IndexFormat::Uint32);
            rpass.draw_indexed(0..self.ocean_index_count, 0, 0..1);
        }

        // PASS 1b: Dedicated 0.04m Near-Plane 3D Cockpit Interior Pass (with full MSAA resolve)
        if let Some(cockpit_family) = self.active_cockpit_family {
            let (color_view, resolve_target, store_op) = match &self.targets.msaa_hdr_view {
                Some(msaa_v) => (msaa_v, Some(&self.targets.hdr_view), wgpu::StoreOp::Discard),
                None => (&self.targets.hdr_view, None, wgpu::StoreOp::Store),
            };
            self.cockpit_renderer.record_pass(
                encoder,
                color_view,
                resolve_target,
                store_op,
                cockpit_family,
            );
        }

        // PASS 1.5: 3-Level Half/Quarter/Eighth-Resolution Dual-Filter Kawase Bloom Pyramid
        if config.bloom_strength > 0.01 {
            let run_bloom_pass = |encoder: &mut wgpu::CommandEncoder,
                                  label: &str,
                                  pipeline: &wgpu::RenderPipeline,
                                  src_bg: &wgpu::BindGroup,
                                  dst_view: &wgpu::TextureView,
                                  load_op: wgpu::LoadOp<wgpu::Color>| {
                let mut bpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: dst_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: load_op,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                bpass.set_pipeline(pipeline);
                bpass.set_bind_group(0, &self.uniform_bind_group, &[]);
                bpass.set_bind_group(1, src_bg, &[]);
                bpass.draw(0..3, 0..1);
            };

            // Extract selective bright highlights -> 1/2 res
            run_bloom_pass(
                encoder,
                "BloomExtractPass",
                &self.bloom_extract_pipeline,
                &self.targets.scene_read_bg,
                &self.targets.bloom_views[0],
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );

            if self.multires_bloom {
                // Downsample 1/2 -> 1/4 -> 1/8
                run_bloom_pass(
                    encoder,
                    "BloomDown1Pass",
                    &self.bloom_down_pipeline,
                    &self.targets.bloom_read_bgs[0],
                    &self.targets.bloom_views[1],
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                );
                run_bloom_pass(
                    encoder,
                    "BloomDown2Pass",
                    &self.bloom_down_pipeline,
                    &self.targets.bloom_read_bgs[1],
                    &self.targets.bloom_views[2],
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                );
                // Additive Kawase tent upsample 1/8 -> 1/4 -> 1/2
                run_bloom_pass(
                    encoder,
                    "BloomUp1Pass",
                    &self.bloom_up_pipeline,
                    &self.targets.bloom_read_bgs[2],
                    &self.targets.bloom_views[1],
                    wgpu::LoadOp::Load,
                );
                run_bloom_pass(
                    encoder,
                    "BloomUp0Pass",
                    &self.bloom_up_pipeline,
                    &self.targets.bloom_read_bgs[1],
                    &self.targets.bloom_views[0],
                    wgpu::LoadOp::Load,
                );
            }
        }

        // PASS 2: Full-Screen Style Post-Processing (single bloom sample + CRT + ACES + conditional sRGB)
        {
            let mut ppass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("PostProcessPass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            ppass.set_pipeline(&self.post_pipeline);
            ppass.set_bind_group(0, &self.uniform_bind_group, &[]);
            ppass.set_bind_group(1, &self.targets.post_bind_group, &[]);
            ppass.draw(0..3, 0..1);
        }
    }
}

pub fn resolve_selected_pos(
    sel: &SelectedTarget,
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    now: chrono::DateTime<Utc>,
    camera_alt_km: f64,
) -> Option<(glam::Vec3, glam::Vec2)> {
    match sel {
        SelectedTarget::Satellite(id) => telemetry
            .find_satellite(*id)
            .filter(|s| s.valid)
            .map(|s| (s.world_pos.as_vec3(), geodetic_to_flat_vec2(s.lat_deg, s.lon_deg))),
        SelectedTarget::Aircraft(icao) => telemetry
            .aircraft
            .iter()
            .find(|a| a.icao24 == *icao)
            .map(|a| {
                let (lat, lon, alt) = a.current_position(now);
                let vis_alt_m = aircraft_visual_alt_m(alt, a.on_ground, camera_alt_km);
                (
                    geodetic_to_world_vec3(lat, lon, vis_alt_m),
                    geodetic_to_flat_vec2(lat, lon),
                )
            }),
        SelectedTarget::Ship(mmsi) => telemetry.ships.get(mmsi).map(|s| {
            let (lat, lon) = s.current_position(now);
            (
                geodetic_to_world_vec3(lat, lon, 3_600.0),
                geodetic_to_flat_vec2(lat, lon),
            )
        }),
        SelectedTarget::Station(idx) => geo.landing_stations.get(*idx).map(|st| {
            (
                geodetic_to_world_vec3(st.lat, st.lon, 4_400.0),
                geodetic_to_flat_vec2(st.lat, st.lon),
            )
        }),
        SelectedTarget::SubmarineCable(idx) => geo.cables.get(*idx).map(|c| {
            (
                glam::Vec3::from_array(c.pos_globe),
                glam::Vec2::from_array(c.pos_flat),
            )
        }),
        SelectedTarget::Buoy(id) => telemetry.buoys.iter().find(|b| b.id == *id).map(|b| {
            (
                geodetic_to_world_vec3(b.lat_deg, b.lon_deg, 3_600.0),
                geodetic_to_flat_vec2(b.lat_deg, b.lon_deg),
            )
        }),
        SelectedTarget::ArgoFloat(id) => {
            telemetry.argo_floats.iter().find(|a| a.id == *id).map(|a| {
                (
                    geodetic_to_world_vec3(a.lat_deg, a.lon_deg, 3_600.0),
                    geodetic_to_flat_vec2(a.lat_deg, a.lon_deg),
                )
            })
        }
        SelectedTarget::Glider(id) => telemetry.gliders.iter().find(|g| g.id == *id).map(|g| {
            (
                geodetic_to_world_vec3(g.lat_deg, g.lon_deg, 3_600.0),
                geodetic_to_flat_vec2(g.lat_deg, g.lon_deg),
            )
        }),
        SelectedTarget::Earthquake(id) => {
            telemetry.earthquakes.iter().find(|q| q.id == *id).map(|q| {
                (
                    geodetic_to_world_vec3(q.lat_deg, q.lon_deg, 4_600.0),
                    geodetic_to_flat_vec2(q.lat_deg, q.lon_deg),
                )
            })
        }
        SelectedTarget::GlobalEvent(id) => {
            telemetry.global_events.iter().find(|e| e.id == *id).map(|e| {
                (
                    geodetic_to_world_vec3(e.lat_deg, e.lon_deg, 4_800.0),
                    geodetic_to_flat_vec2(e.lat_deg, e.lon_deg),
                )
            })
        }
        SelectedTarget::WeatherWarning(id) => telemetry
            .weather_warnings
            .iter()
            .find(|w| w.id == *id)
            .map(|w| {
                (
                    geodetic_to_world_vec3(w.lat_deg, w.lon_deg, 4_900.0),
                    geodetic_to_flat_vec2(w.lat_deg, w.lon_deg),
                )
            }),
        SelectedTarget::WeatherStation(id) => telemetry
            .weather_stations
            .iter()
            .find(|s| s.icao_id == *id)
            .map(|s| {
                (
                    geodetic_to_world_vec3(s.lat_deg, s.lon_deg, 4_700.0),
                    geodetic_to_flat_vec2(s.lat_deg, s.lon_deg),
                )
            }),
        SelectedTarget::WeatherPoint => telemetry.selected_weather.as_ref().map(|w| {
            (
                geodetic_to_world_vec3(w.lat_deg, w.lon_deg, 4_700.0),
                geodetic_to_flat_vec2(w.lat_deg, w.lon_deg),
            )
        }),
        SelectedTarget::InternetOutage(id) => telemetry
            .internet_outages
            .iter()
            .find(|o| o.id == *id)
            .map(|o| {
                (
                    geodetic_to_world_vec3(o.lat_deg, o.lon_deg, 5_000.0),
                    geodetic_to_flat_vec2(o.lat_deg, o.lon_deg),
                )
            }),
        SelectedTarget::GpsJam(hex) => telemetry
            .gps_jam_zones
            .iter()
            .find(|z| z.hex_id == *hex)
            .map(|z| {
                (
                    geodetic_to_world_vec3(z.lat_deg, z.lon_deg, 4_400.0),
                    geodetic_to_flat_vec2(z.lat_deg, z.lon_deg),
                )
            }),
        SelectedTarget::DsnDish(name) => {
            telemetry.dsn_links.iter().find(|d| d.dish_name == *name).map(|d| {
                (
                    geodetic_to_world_vec3(d.station_lat, d.station_lon, 5_000.0),
                    geodetic_to_flat_vec2(d.station_lat, d.station_lon),
                )
            })
        }
        SelectedTarget::OrbitalLaunch(id) => {
            telemetry.launches.iter().find(|l| l.id == *id).map(|l| {
                (
                    geodetic_to_world_vec3(l.lat_deg, l.lon_deg, 5_000.0),
                    geodetic_to_flat_vec2(l.lat_deg, l.lon_deg),
                )
            })
        }
        SelectedTarget::NewsItem(id) => {
            telemetry.news_items.iter().find(|n| n.id == *id).map(|n| {
                (
                    geodetic_to_world_vec3(n.lat_deg, n.lon_deg, 4_850.0),
                    geodetic_to_flat_vec2(n.lat_deg, n.lon_deg),
                )
            })
        }
        SelectedTarget::PowerPlant(id) => {
            telemetry.power_plants.iter().find(|p| p.id == *id).map(|p| {
                (
                    geodetic_to_world_vec3(p.lat_deg, p.lon_deg, 4_750.0),
                    geodetic_to_flat_vec2(p.lat_deg, p.lon_deg),
                )
            })
        }
        SelectedTarget::RadiationSensor(id) => {
            telemetry.radiation_sensors.iter().find(|r| r.id == *id).map(|r| {
                (
                    geodetic_to_world_vec3(r.lat_deg, r.lon_deg, 4_650.0),
                    geodetic_to_flat_vec2(r.lat_deg, r.lon_deg),
                )
            })
        }
        SelectedTarget::FinancialHub(id) => {
            telemetry.financial_hubs.iter().find(|h| h.id == *id).map(|h| {
                (
                    geodetic_to_world_vec3(h.lat_deg, h.lon_deg, 4_900.0),
                    geodetic_to_flat_vec2(h.lat_deg, h.lon_deg),
                )
            })
        }
        SelectedTarget::Datacenter(id) => {
            telemetry.datacenters.iter().find(|d| d.id == *id).map(|d| {
                (
                    geodetic_to_world_vec3(d.lat_deg, d.lon_deg, 4_450.0),
                    geodetic_to_flat_vec2(d.lat_deg, d.lon_deg),
                )
            })
        }
        SelectedTarget::NearEarthObject(id) => {
            telemetry.near_earth_objects.iter().find(|n| n.id == *id).map(|n| {
                (
                    geodetic_to_world_vec3(n.lat_deg, n.lon_deg, 1_650_000.0),
                    geodetic_to_flat_vec2(n.lat_deg, n.lon_deg),
                )
            })
        }
        SelectedTarget::Train(id) => telemetry.trains.iter().find(|t| t.id == *id).map(|t| {
            let (lat, lon) = t.current_position(now);
            (
                geodetic_to_world_vec3(lat, lon, 4_250.0),
                geodetic_to_flat_vec2(lat, lon),
            )
        }),
        SelectedTarget::RailStatus(id) => {
            telemetry.rail_statuses.iter().find(|r| r.id == *id).map(|r| {
                (
                    geodetic_to_world_vec3(r.lat_deg, r.lon_deg, 4_450.0),
                    geodetic_to_flat_vec2(r.lat_deg, r.lon_deg),
                )
            })
        }
        SelectedTarget::WeatherBalloon(id) => {
            telemetry.weather_balloons.iter().find(|b| b.id == *id).map(|b| {
                let vis_alt_m = (b.alt_m.clamp(0.0, 42_000.0) * 6.5).max(18_000.0);
                (
                    geodetic_to_world_vec3(b.lat_deg, b.lon_deg, vis_alt_m),
                    geodetic_to_flat_vec2(b.lat_deg, b.lon_deg),
                )
            })
        }
        SelectedTarget::AirportDelay(iata) => {
            telemetry.airport_delays.iter().find(|d| d.iata == *iata).map(|d| {
                (
                    geodetic_to_world_vec3(d.lat_deg, d.lon_deg, 5_100.0),
                    geodetic_to_flat_vec2(d.lat_deg, d.lon_deg),
                )
            })
        }
        SelectedTarget::TideGauge(code) => {
            telemetry.tide_gauges.iter().find(|t| t.code == *code).map(|t| {
                (
                    geodetic_to_world_vec3(t.lat_deg, t.lon_deg, 4_100.0),
                    geodetic_to_flat_vec2(t.lat_deg, t.lon_deg),
                )
            })
        }
        SelectedTarget::Chokepoint(id) => {
            telemetry.chokepoints.iter().find(|c| c.id == *id).map(|c| {
                (
                    geodetic_to_world_vec3(c.lat_deg, c.lon_deg, 4_950.0),
                    geodetic_to_flat_vec2(c.lat_deg, c.lon_deg),
                )
            })
        }
        SelectedTarget::RiverFlood(id) => {
            telemetry.river_floods.iter().find(|f| f.id == *id).map(|f| {
                (
                    geodetic_to_world_vec3(f.lat_deg, f.lon_deg, 4_550.0),
                    geodetic_to_flat_vec2(f.lat_deg, f.lon_deg),
                )
            })
        }
        SelectedTarget::GridNode(id) => {
            telemetry.grid_nodes.iter().find(|n| n.id == *id).map(|n| {
                (
                    geodetic_to_world_vec3(n.lat_deg, n.lon_deg, 4_650.0),
                    geodetic_to_flat_vec2(n.lat_deg, n.lon_deg),
                )
            })
        }
        SelectedTarget::DeepSpaceEvent(id) => {
            telemetry.deep_space_events.iter().find(|e| e.id == *id).map(|e| {
                (
                    geodetic_to_world_vec3(e.lat_deg, e.lon_deg, 5_350.0),
                    geodetic_to_flat_vec2(e.lat_deg, e.lon_deg),
                )
            })
        }
        SelectedTarget::Humanitarian(id) => {
            telemetry.humanitarian_alerts.iter().find(|h| h.id == *id).map(|h| {
                (
                    geodetic_to_world_vec3(h.lat_deg, h.lon_deg, 4_950.0),
                    geodetic_to_flat_vec2(h.lat_deg, h.lon_deg),
                )
            })
        }
        SelectedTarget::GroundActivity(id) => {
            telemetry.ground_activities.iter().find(|a| a.id == *id).map(|a| {
                (
                    geodetic_to_world_vec3(a.lat_deg, a.lon_deg, 4_350.0),
                    geodetic_to_flat_vec2(a.lat_deg, a.lon_deg),
                )
            })
        }
        SelectedTarget::BioSighting(id) => {
            telemetry.bio_sightings.iter().find(|b| b.id == *id).map(|b| {
                (
                    geodetic_to_world_vec3(b.lat_deg, b.lon_deg, 4_200.0),
                    geodetic_to_flat_vec2(b.lat_deg, b.lon_deg),
                )
            })
        }
    }
}

fn create_vertex_buf<T: Pod>(device: &wgpu::Device, label: &str, data: &[T]) -> wgpu::Buffer {
    if data.is_empty() {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: std::mem::size_of::<T>().max(16) as u64,
            usage: wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        })
    } else {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(data),
            usage: wgpu::BufferUsages::VERTEX,
        })
    }
}

fn build_scene_pipelines(
    device: &wgpu::Device,
    res: &ScenePipelineResources,
    sample_count: u32,
) -> ScenePipelines {
    let multisample = wgpu::MultisampleState {
        count: sample_count,
        mask: !0,
        alpha_to_coverage_enabled: false,
    };

    let surface_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<SurfaceVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 24, shader_location: 2, format: wgpu::VertexFormat::Float32x2 },
            wgpu::VertexAttribute { offset: 32, shader_location: 3, format: wgpu::VertexFormat::Float32x2 },
            wgpu::VertexAttribute { offset: 40, shader_location: 4, format: wgpu::VertexFormat::Float32 },
        ],
    };

    let additive_blend = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    };

    let surface_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("SurfacePipeline"),
        layout: Some(&res.surface_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &res.earth_shader,
            entry_point: Some("vs_surface"),
            buffers: &[surface_layout.clone()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.earth_shader,
            entry_point: Some("fs_surface"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let atmosphere_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("AtmospherePipeline"),
        layout: Some(&res.scene_layout),
        vertex: wgpu::VertexState {
            module: &res.earth_shader,
            entry_point: Some("vs_atmosphere"),
            buffers: &[surface_layout.clone()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.earth_shader,
            entry_point: Some("fs_atmosphere"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(additive_blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: Some(wgpu::Face::Front),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let aurora_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("OvationAuroraPipeline"),
        layout: Some(&res.textured_scene_layout),
        vertex: wgpu::VertexState {
            module: &res.aurora_shader,
            entry_point: Some("vs_aurora"),
            buffers: &[surface_layout.clone()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.aurora_shader,
            entry_point: Some("fs_aurora"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(additive_blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let weather_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("WeatherOverlayPipeline"),
        layout: Some(&res.weather_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &res.weather_shader,
            entry_point: Some("vs_weather"),
            buffers: &[surface_layout],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.weather_shader,
            entry_point: Some("fs_weather"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: -2,
                slope_scale: -1.5,
                clamp: 0.0,
            },
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let vec_poly_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<VecPolyVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 20,
                shader_location: 2,
                format: wgpu::VertexFormat::Uint32,
            },
        ],
    };
    let vec_poly_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("VectorPolyPipeline"),
        layout: Some(&res.vec_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &res.vec_shader,
            entry_point: Some("vs_vec_poly"),
            buffers: &[vec_poly_layout],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.vec_shader,
            entry_point: Some("fs_vec_poly"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: -1,
                slope_scale: -1.0,
                clamp: 0.0,
            },
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let vec_seg_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<VecSegInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 24,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 32,
                shader_location: 3,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 40,
                shader_location: 4,
                format: wgpu::VertexFormat::Uint32,
            },
            wgpu::VertexAttribute {
                offset: 44,
                shader_location: 5,
                format: wgpu::VertexFormat::Float32,
            },
        ],
    };
    let vec_seg_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("VectorSegPipeline"),
        layout: Some(&res.vec_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &res.vec_shader,
            entry_point: Some("vs_vec_seg"),
            buffers: &[vec_seg_layout],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.vec_shader,
            entry_point: Some("fs_vec_seg"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: -2,
                slope_scale: -1.5,
                clamp: 0.0,
            },
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let vec_building_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<VecBuildingVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 24,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 32,
                shader_location: 3,
                format: wgpu::VertexFormat::Float32,
            },
        ],
    };
    let vec_building_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("VectorBuilding3DPipeline"),
        layout: Some(&res.vec_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &res.vec_shader,
            entry_point: Some("vs_vec_building"),
            buffers: &[vec_building_layout],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.vec_shader,
            entry_point: Some("fs_vec_building"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: -1,
                slope_scale: -1.0,
                clamp: 0.0,
            },
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let line_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<LineVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x2 },
            wgpu::VertexAttribute { offset: 20, shader_location: 2, format: wgpu::VertexFormat::Float32 },
            wgpu::VertexAttribute { offset: 24, shader_location: 3, format: wgpu::VertexFormat::Uint32 },
            wgpu::VertexAttribute { offset: 28, shader_location: 4, format: wgpu::VertexFormat::Float32 },
        ],
    };
    let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("LinePipeline"),
        layout: Some(&res.scene_layout),
        vertex: wgpu::VertexState {
            module: &res.lines_shader,
            entry_point: Some("vs_line"),
            buffers: &[line_layout],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.lines_shader,
            entry_point: Some("fs_line"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: -2,
                slope_scale: -1.0,
                clamp: 0.0,
            },
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let entity_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<EntityInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x2 },
            wgpu::VertexAttribute { offset: 20, shader_location: 2, format: wgpu::VertexFormat::Float32 },
            wgpu::VertexAttribute { offset: 24, shader_location: 3, format: wgpu::VertexFormat::Float32 },
            wgpu::VertexAttribute { offset: 28, shader_location: 4, format: wgpu::VertexFormat::Uint32 },
            wgpu::VertexAttribute { offset: 32, shader_location: 5, format: wgpu::VertexFormat::Float32 },
        ],
    };
    let entity_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("EntityPipeline"),
        layout: Some(&res.scene_layout),
        vertex: wgpu::VertexState {
            module: &res.entities_shader,
            entry_point: Some("vs_entity"),
            buffers: &[entity_layout],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.entities_shader,
            entry_point: Some("fs_entity"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let wind_ribbon_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<WindSegInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 24, shader_location: 2, format: wgpu::VertexFormat::Float32x2 },
            wgpu::VertexAttribute { offset: 32, shader_location: 3, format: wgpu::VertexFormat::Float32x2 },
            wgpu::VertexAttribute { offset: 40, shader_location: 4, format: wgpu::VertexFormat::Float32x2 },
            wgpu::VertexAttribute { offset: 48, shader_location: 5, format: wgpu::VertexFormat::Float32x3 },
        ],
    };
    let wind_ribbon_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("WindRibbonPipeline"),
        layout: Some(&res.scene_layout),
        vertex: wgpu::VertexState {
            module: &res.wind_ribbon_shader,
            entry_point: Some("vs_wind_ribbon"),
            buffers: &[wind_ribbon_layout],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.wind_ribbon_shader,
            entry_point: Some("fs_wind_ribbon"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    let aircraft_3d_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Aircraft3DPipeline"),
        layout: Some(&res.aircraft_3d_layout),
        vertex: wgpu::VertexState {
            module: &res.aircraft_3d_shader,
            entry_point: Some("vs_main"),
            buffers: &[AircraftVertex::LAYOUT],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &res.aircraft_3d_shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    ScenePipelines {
        surface_pipeline,
        vec_poly_pipeline,
        vec_seg_pipeline,
        vec_building_pipeline,
        atmosphere_pipeline,
        aurora_pipeline,
        weather_pipeline,
        line_pipeline,
        wind_ribbon_pipeline,
        entity_pipeline,
        aircraft_3d_pipeline,
    }
}

fn create_offscreen_targets(
    device: &wgpu::Device,
    bloom_bgl: &wgpu::BindGroupLayout,
    post_bgl: &wgpu::BindGroupLayout,
    post_sampler: &wgpu::Sampler,
    width: u32,
    height: u32,
    sample_count: u32,
) -> OffscreenTargets {
    let msaa_hdr_view = if sample_count > 1 {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SceneHDR_MSAA"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Some(tex.create_view(&wgpu::TextureViewDescriptor::default()))
    } else {
        None
    };

    let hdr_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("SceneHDR"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let hdr_view = hdr_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("SceneDepth"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

    // 3-level Dual-Filter Kawase bloom pyramid: half, quarter, eighth resolution
    let w0 = (width / 2).max(1);
    let h0 = (height / 2).max(1);
    let w1 = (w0 / 2).max(1);
    let h1 = (h0 / 2).max(1);
    let w2 = (w1 / 2).max(1);
    let h2 = (h1 / 2).max(1);
    let make_bloom_view = |label: &str, bw: u32, bh: u32| -> wgpu::TextureView {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: bw, height: bh, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    };
    let bloom_views = [
        make_bloom_view("BloomHalf", w0, h0),
        make_bloom_view("BloomQuarter", w1, h1),
        make_bloom_view("BloomEighth", w2, h2),
    ];

    let make_read_bg = |label: &str, view: &wgpu::TextureView| -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: bloom_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(post_sampler),
                },
            ],
        })
    };
    let scene_read_bg = make_read_bg("BloomSceneReadBG", &hdr_view);
    let bloom_read_bgs = [
        make_read_bg("BloomReadHalfBG", &bloom_views[0]),
        make_read_bg("BloomReadQuarterBG", &bloom_views[1]),
        make_read_bg("BloomReadEighthBG", &bloom_views[2]),
    ];

    let post_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("PostProcessBG"),
        layout: post_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&hdr_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(post_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&bloom_views[0]),
            },
        ],
    });

    OffscreenTargets {
        msaa_hdr_view,
        hdr_view,
        depth_view,
        bloom_views,
        scene_read_bg,
        bloom_read_bgs,
        post_bind_group,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::StyleTheme;
    use crate::feeds::aircraft::Aircraft;

    #[test]
    fn aircraft_visual_altitude_prevents_low_zoom_parallax_and_matches_selected_anchor() {
        let now = Utc::now();
        let mut tele = TelemetryState::new();
        tele.aircraft.clear();
        let geo = GeoDataset::build_embedded();
        tele.aircraft.push(Aircraft {
            icao24: "406A91".into(),
            callsign: "BAW117".into(),
            origin_country: "United Kingdom".into(),
            registration: "G-ZBKA".into(),
            aircraft_type: "B789".into(),
            emitter_category: "A5".into(),
            emergency: String::new(),
            is_military: false,
            lat_deg: 51.50,
            lon_deg: -0.10,
            alt_m: 11_200.0,
            velocity_mps: 240.0,
            heading_deg: 90.0,
            vertical_rate_mps: 0.0,
            squawk: "1234".into(),
            on_ground: false,
            updated_utc: now,
            source: "TEST",
            trail: vec![(51.50, -0.10, 11_200.0)],
            track_rate_dps: 0.0,
            roll_deg: 0.0,
            true_heading_deg: None,
            nav_heading_deg: None,
            nav_altitude_m: None,
            source_tier: 4,
            nac_p: 10,
            blend_offset_lat: 0.0,
            blend_offset_lon: 0.0,
            blend_offset_alt_m: 0.0,
            blend_start_utc: now,
            ias_kt: None,
            tas_kt: None,
            mach: None,
            wind_dir_deg: None,
            wind_spd_kt: None,
            oat_c: None,
            tat_c: None,
            nav_qnh_hpa: None,
            nav_modes: Vec::new(),
            rssi_db: None,
            geom_alt_m: None,
        });

        // At 12 km camera altitude, a cruising airliner at 11.2 km compresses smoothly
        // and resolve_selected_pos must produce the exact same 3D anchor as prepare_frame!
        let cam_alt_km = 12.0;
        let expected_vis_alt = aircraft_visual_alt_m(11_200.0, false, cam_alt_km);
        assert!((expected_vis_alt - 5_645.0).abs() < 1e-3);

        // Grounded aircraft sit flush at the 3,485m runway datum (zero street-zoom parallax!)
        assert!((aircraft_visual_alt_m(0.0, true, 1.5) - 3_485.0).abs() < 1e-3);
        assert!((aircraft_visual_alt_m(0.0, true, 50.0) - 3_485.0).abs() < 1e-3);

        let (pg, pf) = resolve_selected_pos(
            &SelectedTarget::Aircraft("406A91".into()),
            &tele,
            &geo,
            now,
            cam_alt_km,
        )
        .unwrap();
        let expected_pg = geodetic_to_world_vec3(51.50, -0.10, expected_vis_alt);
        let expected_pf = geodetic_to_flat_vec2(51.50, -0.10);
        assert!((pg - expected_pg).length() < 1e-6);
        assert!((pf - expected_pf).length() < 1e-6);

        // And projecting from a 12 km camera slightly off-center must stay cleanly in front of camera
        let cam = PlanetCamera::new(51.48, -0.12, cam_alt_km, 16.0 / 9.0);
        let frame = cam.frame(1920.0, 1080.0);
        let rendered = frame.project_to_screen(pg, pf).expect("visible rendered aircraft");
        // Without compression (11.2 km raw), screen position would be massively drifted!
        let raw_pg = geodetic_to_world_vec3(51.50, -0.10, 11_200.0);
        if let Some((raw_scr, _)) = frame.project_to_screen(raw_pg, pf) {
            assert!(
                raw_scr.distance(rendered.0) > 100.0,
                "expected large parallax without shared visual altitude compression"
            );
        }
    }

    #[test]
    fn crt_barrel_click_mapping_matches_postprocess_shader() {
        let mut cfg = AppConfig::default();
        cfg.theme = StyleTheme::MctlGreen;
        cfg.layers.crt_fx = true;
        cfg.crt_intensity = 0.72;

        // Center pixel is invariant under barrel distortion
        let center = map_screen_click_to_scene(960.0, 540.0, 1920.0, 1080.0, &cfg);
        assert!((center - glam::Vec2::new(960.0, 540.0)).length() < 1e-4);

        // Near top-right corner, scene UV is warped outward (matching fs_post crt_barrel)
        let corner = map_screen_click_to_scene(1824.0, 54.0, 1920.0, 1080.0, &cfg);
        assert!(corner.x > 1830.0 && corner.y < 50.0);

        // CrispModern disables CRT barrel distortion even when crt_fx flag is true
        cfg.theme = StyleTheme::CrispModern;
        let unwarped = map_screen_click_to_scene(1824.0, 54.0, 1920.0, 1080.0, &cfg);
        assert!((unwarped - glam::Vec2::new(1824.0, 54.0)).length() < 1e-4);
    }

    #[test]
    fn aircraft_silhouette_hit_test_covers_nose_wings_and_tail_for_all_headings() {
        // Heading East (+PI/2): nose points right (+X), wings run vertically (±Y)
        let hit = RenderedAircraftHit {
            icao24: "TEST01".into(),
            screen_pos: glam::Vec2::new(500.0, 300.0),
            heading_rad: std::f32::consts::FRAC_PI_2,
            size_px: 16.0,
            is_military: false,
        };
        let (d_nose, _) = distance_to_aircraft_silhouette(glam::Vec2::new(508.0, 300.0), &hit);
        let (d_tail, _) = distance_to_aircraft_silhouette(glam::Vec2::new(493.0, 300.0), &hit);
        let (d_wing, _) = distance_to_aircraft_silhouette(glam::Vec2::new(500.6, 308.0), &hit);
        assert!(d_nose < 0.25, "nose should hit silhouette cleanly: {d_nose}");
        assert!(d_tail < 0.25, "tail should hit silhouette cleanly: {d_tail}");
        assert!(d_wing < 0.25, "wing should hit silhouette cleanly: {d_wing}");

        // Heading North (0): nose points up (-Y)
        let hit_n = RenderedAircraftHit {
            heading_rad: 0.0,
            ..hit
        };
        let (d_n_nose, _) = distance_to_aircraft_silhouette(glam::Vec2::new(500.0, 292.0), &hit_n);
        assert!(d_n_nose < 0.25, "north nose should hit silhouette cleanly: {d_n_nose}");
    }

    #[test]
    fn gpu_smoke_validates_all_shaders_msaa4_kawase_bloom_and_3d_buildings() {
        let instance = wgpu::Instance::default();
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })) else {
            return; // Headless CI without GPU adapter: skip gracefully
        };
        let caps = crate::quality::AdapterCaps::probe(&adapter);
        let desc = crate::quality::negotiate_device_descriptor(crate::quality::RuntimeHost::Headless, &adapter);
        let Ok((device, queue)) = pollster::block_on(adapter.request_device(&desc, None)) else {
            return;
        };

        let geo = GeoDataset::build_embedded();
        let mut tele = TelemetryState::new();
        let cfg = AppConfig::default();
        let cam = PlanetCamera::new(51.5074, -0.1278, 8.0, 16.0 / 9.0);

        // 1) Test linear target (fs_post_srgb) + 4x MSAA switch + Kawase bloom + 3D buildings render pass
        let mut r_unorm = PlanetRenderer::new(&device, wgpu::TextureFormat::Rgba8Unorm, 128, 72, &geo);
        assert_eq!(r_unorm.sample_count(), 1);
        if caps.hdr_msaa4 && caps.depth_msaa4 {
            r_unorm.set_sample_count(&device, 4);
            assert_eq!(r_unorm.sample_count(), 4);
        }
        // Populate a valid 3D building vertex triangle so Pass C exercises the GPU pipeline
        tele.vector_scene.valid = true;
        tele.vector_scene.version = 1;
        tele.vector_scene.building_verts = vec![
            VecBuildingVertex { pos_globe: [0.0, 1.0, 0.0], normal: [0.0, 1.0, 0.0], pos_flat: [0.0, 0.0], shade: 1.15 },
            VecBuildingVertex { pos_globe: [0.001, 1.0, 0.0], normal: [0.0, 1.0, 0.0], pos_flat: [0.01, 0.0], shade: 1.15 },
            VecBuildingVertex { pos_globe: [0.0, 1.0, 0.001], normal: [0.0, 1.0, 0.0], pos_flat: [0.0, 0.01], shade: 1.15 },
        ];
        r_unorm.prepare_frame(&device, &queue, &cam, &cfg, &tele, &geo, 1.0);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("TestTargetUnorm"),
            size: wgpu::Extent3d { width: 128, height: 72, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        r_unorm.render(&mut enc, &view, &cfg);
        queue.submit(Some(enc.finish()));
        device.poll(wgpu::Maintain::Wait);

        // 2) Test sRGB target (fs_post_linear) to validate zero double-encode entry point too
        let r_srgb = PlanetRenderer::new(&device, wgpu::TextureFormat::Bgra8UnormSrgb, 128, 72, &geo);
        assert_eq!(r_srgb.sample_count(), 1);
    }
}
