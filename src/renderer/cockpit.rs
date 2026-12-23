//! Dedicated 0.04m near-plane 3D Cockpit Interior Renderer.
//!
//! Renders clean, non-cartoony, theme-harmonized 3D cockpit interiors for 4 aircraft families
//! (`Airliner`, `BizjetGa`, `Fighter`, `Helicopter`) using an isolated near-field perspective
//! matrix (`near = 0.04 m`, `far = 25.0 m`) and its own `Depth32Float` attachment so the
//! planetary `12 m` world near plane never clips interior pillars, glare shields, or HUD glass.

use bytemuck::{Pod, Zeroable};
use glam::{vec3, Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::camera::PlanetCamera;
use crate::config::StyleTheme;
use crate::wireframe::WireframeKind;

pub const COCKPIT_SHADER: &str = include_str!("shaders/cockpit_3d.wgsl");
pub const COCKPIT_NEAR_M: f32 = 0.04;
pub const COCKPIT_FAR_M: f32 = 25.0;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

// Material IDs matching `cockpit_3d.wgsl`.
const MAT_FRAME: u32 = 0;
const MAT_GLARESHIELD: u32 = 1;
const MAT_TRIM: u32 = 2;
const MAT_EFIS: u32 = 3;
const MAT_ANNUNCIATOR: u32 = 4;
const MAT_GLASS: u32 = 5;
const MAT_HUD_COMBINER: u32 = 6;

/// Four distinct 3D cockpit interior architectural families derived from `WireframeKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CockpitFamily {
    Airliner = 0,
    BizjetGa = 1,
    Fighter = 2,
    Helicopter = 3,
}

impl CockpitFamily {
    pub const ALL: [CockpitFamily; 4] = [
        Self::Airliner,
        Self::BizjetGa,
        Self::Fighter,
        Self::Helicopter,
    ];

    pub fn from_wireframe_kind(kind: WireframeKind) -> Self {
        use WireframeKind::*;
        match kind {
            HeliUtility | HeliChinook => Self::Helicopter,
            FighterF35
            | FighterF22
            | FighterF16
            | FighterF15
            | FighterF18
            | FighterTyphoon => Self::Fighter,
            BusinessJet | GeneralAviationProp | MilitaryUavReaper | MilitaryUavGlobalHawk => {
                Self::BizjetGa
            }
            _ => Self::Airliner,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CockpitVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub ao: f32,
    pub mat_id: u32,
}

impl CockpitVertex {
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x2,
            3 => Float32,
            4 => Uint32
        ],
    };
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CockpitUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub sun_local: [f32; 4],
    pub theme_accent: [f32; 4],
    pub ambient_time: [f32; 4],
    pub flight_params: [f32; 4],
}

pub struct CockpitMeshData {
    pub opaque_verts: Vec<CockpitVertex>,
    pub opaque_indices: Vec<u16>,
    pub glass_verts: Vec<CockpitVertex>,
    pub glass_indices: Vec<u16>,
}

struct CockpitGpuMesh {
    opaque_vb: wgpu::Buffer,
    opaque_ib: wgpu::Buffer,
    opaque_index_count: u32,
    glass_vb: wgpu::Buffer,
    glass_ib: wgpu::Buffer,
    glass_index_count: u32,
}

/// Self-contained dedicated near-field 3D cockpit interior renderer.
pub struct CockpitRenderer {
    device: wgpu::Device,
    sample_count: u32,
    opaque_pipeline: wgpu::RenderPipeline,
    glass_pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    meshes: [CockpitGpuMesh; 4],
    depth_view: Option<wgpu::TextureView>,
    depth_size: (u32, u32),
}

impl CockpitRenderer {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Self {
        let samples = sample_count.max(1);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cockpit_3d.wgsl"),
            source: wgpu::ShaderSource::Wgsl(COCKPIT_SHADER.into()),
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Cockpit3DBGL"),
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

        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cockpit3DUniforms"),
            contents: bytemuck::bytes_of(&CockpitUniforms::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cockpit3DBG"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Cockpit3DLayout"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });

        let multisample = wgpu::MultisampleState {
            count: samples,
            mask: !0,
            alpha_to_coverage_enabled: false,
        };

        let opaque_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cockpit3DOpaquePipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[CockpitVertex::LAYOUT],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_opaque"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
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

        let glass_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cockpit3DGlassPipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[CockpitVertex::LAYOUT],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_glass"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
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

        let upload = |fam: CockpitFamily| -> CockpitGpuMesh {
            let data = build_cockpit_mesh(fam);
            let opaque_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("CockpitOpaqueVB"),
                contents: bytemuck::cast_slice(&data.opaque_verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let opaque_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("CockpitOpaqueIB"),
                contents: bytemuck::cast_slice(&data.opaque_indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            let glass_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("CockpitGlassVB"),
                contents: bytemuck::cast_slice(&data.glass_verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let glass_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("CockpitGlassIB"),
                contents: bytemuck::cast_slice(&data.glass_indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            CockpitGpuMesh {
                opaque_vb,
                opaque_ib,
                opaque_index_count: data.opaque_indices.len() as u32,
                glass_vb,
                glass_ib,
                glass_index_count: data.glass_indices.len() as u32,
            }
        };

        let meshes = [
            upload(CockpitFamily::Airliner),
            upload(CockpitFamily::BizjetGa),
            upload(CockpitFamily::Fighter),
            upload(CockpitFamily::Helicopter),
        ];

        Self {
            device: device.clone(),
            sample_count: samples,
            opaque_pipeline,
            glass_pipeline,
            uniform_buf,
            bind_group,
            meshes,
            depth_view: None,
            depth_size: (0, 0),
        }
    }

    fn ensure_depth(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.depth_size == (w, h) && self.depth_view.is_some() {
            return;
        }
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Cockpit3DDepth"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: self.sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        self.depth_view = Some(tex.create_view(&wgpu::TextureViewDescriptor::default()));
        self.depth_size = (w, h);
    }

    /// Computes dedicated 0.04m near-plane uniforms synced to camera FOV, head look, theme & sun.
    pub fn build_uniforms(
        width: u32,
        height: u32,
        family: CockpitFamily,
        camera: &PlanetCamera,
        theme: StyleTheme,
        sun_dir: Vec3,
    ) -> CockpitUniforms {
        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        let fov_y = camera
            .flight_pose
            .map(|fp| fp.fov_y_rad as f32)
            .unwrap_or_else(|| 68.0_f32.to_radians());

        let (sy, cy) = (camera.look_yaw_rad as f32).sin_cos();
        let (sp, cp) = (camera.look_pitch_rad as f32).sin_cos();
        // Local pilot-eye frame: +X forward, +Y up, +Z starboard
        let look_dir = vec3(cy * cp, sp, sy * cp).normalize_or_zero();
        let view = Mat4::look_at_rh(Vec3::ZERO, look_dir, Vec3::Y);
        let proj = Mat4::perspective_rh(fov_y, aspect, COCKPIT_NEAR_M, COCKPIT_FAR_M);
        let view_proj = proj * view;

        let (sun_local, day, pitch_rad, roll_rad) = if let Some(fp) = camera.flight_pose {
            let sl = (fp.body.transpose() * sun_dir.as_dvec3())
                .as_vec3()
                .normalize_or_zero();
            let up = fp.origin_world.normalize().as_vec3();
            let d = ((up.dot(sun_dir.normalize_or_zero()) + 0.10) / 0.20).clamp(0.0, 1.0);
            let smooth_d = d * d * (3.0 - 2.0 * d);
            (
                if sl.length_squared() > 0.1 {
                    sl
                } else {
                    vec3(0.4, 0.8, 0.3).normalize()
                },
                smooth_d,
                fp.pitch_deg.to_radians() as f32,
                fp.roll_deg.to_radians() as f32,
            )
        } else {
            (vec3(0.4, 0.8, 0.3).normalize(), 1.0, 0.0, 0.0)
        };

        let [ar, ag, ab] = theme.accent_rgb();
        let srgb_lin = |c: u8| {
            let v = c as f32 / 255.0;
            v * (v * (v * 0.305306 + 0.682171) + 0.012523)
        };
        let accent_lin = [srgb_lin(ar), srgb_lin(ag), srgb_lin(ab)];
        let glow_intensity = match theme {
            StyleTheme::CrispModern | StyleTheme::UltraOrbital | StyleTheme::Telemetry => 0.88,
            StyleTheme::NostromoBlueprint => 0.94,
            _ => 1.05,
        };

        CockpitUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            sun_local: [sun_local.x, sun_local.y, sun_local.z, day],
            theme_accent: [accent_lin[0], accent_lin[1], accent_lin[2], glow_intensity],
            ambient_time: [0.09, 0.11, 0.14, 0.0],
            flight_params: [pitch_rad, roll_rad, family as u32 as f32, 1.0],
        }
    }

    /// Prepares depth target and writes frame uniforms ahead of `record_pass`.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        family: CockpitFamily,
        camera: &PlanetCamera,
        theme: StyleTheme,
        sun_dir: Vec3,
    ) {
        self.ensure_depth(width, height);
        let uniforms = Self::build_uniforms(width, height, family, camera, theme, sun_dir);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
    }

    /// Records the isolated 0.04m near-plane 3D Cockpit Interior Pass on an active HDR color view
    /// (supporting both single-sample HDR and 4x MSAA -> single-sample HDR resolve).
    pub fn record_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        resolve_target: Option<&wgpu::TextureView>,
        store_op: wgpu::StoreOp,
        family: CockpitFamily,
    ) {
        let Some(depth_view) = self.depth_view.as_ref() else {
            return;
        };
        let mesh = &self.meshes[family as usize];

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cockpit3DInteriorPass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                resolve_target,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: store_op,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });

        if mesh.opaque_index_count > 0 {
            rpass.set_pipeline(&self.opaque_pipeline);
            rpass.set_bind_group(0, &self.bind_group, &[]);
            rpass.set_vertex_buffer(0, mesh.opaque_vb.slice(..));
            rpass.set_index_buffer(mesh.opaque_ib.slice(..), wgpu::IndexFormat::Uint16);
            rpass.draw_indexed(0..mesh.opaque_index_count, 0, 0..1);
        }

        if mesh.glass_index_count > 0 {
            rpass.set_pipeline(&self.glass_pipeline);
            rpass.set_bind_group(0, &self.bind_group, &[]);
            rpass.set_vertex_buffer(0, mesh.glass_vb.slice(..));
            rpass.set_index_buffer(mesh.glass_ib.slice(..), wgpu::IndexFormat::Uint16);
            rpass.draw_indexed(0..mesh.glass_index_count, 0, 0..1);
        }
    }

    /// Invokes the isolated 0.04m near-plane 3D Cockpit Interior Pass on top of the active HDR color view.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        family: CockpitFamily,
        camera: &PlanetCamera,
        theme: StyleTheme,
        sun_dir: Vec3,
    ) {
        self.prepare(queue, width, height, family, camera, theme, sun_dir);
        self.record_pass(encoder, color_view, None, wgpu::StoreOp::Store, family);
    }
}

// ============================================================================
// PROCEDURAL 3D COCKPIT INTERIOR GEOMETRY BUILDER (PILOT-EYE METRES)
// ============================================================================

#[derive(Default)]
struct CockpitBuilder {
    opaque_verts: Vec<CockpitVertex>,
    opaque_indices: Vec<u16>,
    glass_verts: Vec<CockpitVertex>,
    glass_indices: Vec<u16>,
}

impl CockpitBuilder {
    fn push_quad(
        verts: &mut Vec<CockpitVertex>,
        indices: &mut Vec<u16>,
        pts: [Vec3; 4],
        outward: Vec3,
        ao: f32,
        mat_id: u32,
    ) {
        let mut n = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalize_or_zero();
        if n.length_squared() < 0.5 {
            return;
        }
        let flip = n.dot(outward) < 0.0;
        if flip {
            n = -n;
        }
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let base = verts.len() as u16;
        for (i, &p) in pts.iter().enumerate() {
            verts.push(CockpitVertex {
                pos: p.to_array(),
                normal: n.to_array(),
                uv: uvs[i],
                ao: ao.clamp(0.18, 1.0),
                mat_id,
            });
        }
        if flip {
            indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        } else {
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }

    /// Extruded chamfered structural beam/pillar between `a` and `b` with rectangular cross-section.
    fn strut(&mut self, a: Vec3, b: Vec3, half_w: f32, half_d: f32, ao: f32, mat_id: u32) {
        let axis = (b - a).normalize_or_zero();
        if axis.length_squared() < 0.5 {
            return;
        }
        let mut side = axis.cross(Vec3::X).normalize_or_zero();
        if side.length_squared() < 0.1 {
            side = axis.cross(Vec3::Z).normalize_or_zero();
        }
        let depth = side.cross(axis).normalize_or_zero();

        let ring = |p: Vec3| -> [Vec3; 4] {
            [
                p + side * half_w + depth * half_d,
                p - side * half_w + depth * half_d,
                p - side * half_w - depth * half_d,
                p + side * half_w - depth * half_d,
            ]
        };
        let ra = ring(a);
        let rb = ring(b);
        Self::push_quad(&mut self.opaque_verts, &mut self.opaque_indices, ra, -axis, ao * 0.85, mat_id);
        Self::push_quad(&mut self.opaque_verts, &mut self.opaque_indices, rb, axis, ao * 0.85, mat_id);
        for i in 0..4 {
            let j = (i + 1) % 4;
            let out = (ra[i] + ra[j]) * 0.5 - a;
            Self::push_quad(
                &mut self.opaque_verts,
                &mut self.opaque_indices,
                [ra[i], ra[j], rb[j], rb[i]],
                out,
                ao,
                mat_id,
            );
        }
    }

    /// Axis-aligned or sloped closed box given 4 front corners and 4 rear corners (CCW).
    fn slab(&mut self, front: [Vec3; 4], back: [Vec3; 4], ao_front: f32, ao_back: f32, mat_id: u32) {
        let cf = (front[0] + front[1] + front[2] + front[3]) * 0.25;
        let cb = (back[0] + back[1] + back[2] + back[3]) * 0.25;
        Self::push_quad(
            &mut self.opaque_verts,
            &mut self.opaque_indices,
            front,
            cf - cb,
            ao_front,
            mat_id,
        );
        Self::push_quad(
            &mut self.opaque_verts,
            &mut self.opaque_indices,
            back,
            cb - cf,
            ao_back,
            mat_id,
        );
        let ao_mid = 0.5 * (ao_front + ao_back);
        for i in 0..4 {
            let j = (i + 1) % 4;
            let out = (front[i] + front[j]) * 0.5 - cf;
            Self::push_quad(
                &mut self.opaque_verts,
                &mut self.opaque_indices,
                [front[i], front[j], back[j], back[i]],
                out,
                ao_mid,
                mat_id,
            );
        }
    }

    /// Recessed illuminated display/legend quad facing back toward pilot eye (`-X`, slightly `+Y`).
    fn display_panel(&mut self, bl: Vec3, br: Vec3, tr: Vec3, tl: Vec3, mat_id: u32) {
        let center = (bl + br + tr + tl) * 0.25;
        let to_eye = (-center).normalize_or_zero();
        Self::push_quad(
            &mut self.opaque_verts,
            &mut self.opaque_indices,
            [bl, br, tr, tl],
            to_eye,
            1.0,
            mat_id,
        );
    }

    /// Translucent glass quad (windshield perimeter sheen or fighter HUD combiner).
    fn glass_pane(&mut self, bl: Vec3, br: Vec3, tr: Vec3, tl: Vec3, mat_id: u32) {
        let center = (bl + br + tr + tl) * 0.25;
        let to_eye = (-center).normalize_or_zero();
        Self::push_quad(
            &mut self.glass_verts,
            &mut self.glass_indices,
            [bl, br, tr, tl],
            to_eye,
            1.0,
            mat_id,
        );
    }

    /// Builds a clean sculpted glare shield coaming + recessed instrument panel + dual EFIS displays.
    fn add_glare_shield_and_efis(&mut self, half_w: f32, y_top: f32, x_near: f32, x_far: f32) {
        // Sculpted angled top glare shield hood
        let f = [
            vec3(x_far, y_top - 0.04, -half_w),
            vec3(x_far, y_top - 0.04, half_w),
            vec3(x_far, y_top + 0.01, half_w),
            vec3(x_far, y_top + 0.01, -half_w),
        ];
        let b = [
            vec3(x_near, y_top - 0.055, -half_w * 0.94),
            vec3(x_near, y_top - 0.055, half_w * 0.94),
            vec3(x_near, y_top, half_w * 0.94),
            vec3(x_near, y_top, -half_w * 0.94),
        ];
        self.slab(f, b, 0.72, 0.92, MAT_GLARESHIELD);

        // Recessed vertical/tilted main instrument panel bulkhead below glare shield
        let y_bot = y_top - 0.44;
        let pf = [
            vec3(x_near + 0.14, y_bot, -half_w * 0.96),
            vec3(x_near + 0.14, y_bot, half_w * 0.96),
            vec3(x_near + 0.10, y_top - 0.045, half_w * 0.96),
            vec3(x_near + 0.10, y_top - 0.045, -half_w * 0.96),
        ];
        let pb = [
            vec3(x_near + 0.06, y_bot, -half_w * 0.92),
            vec3(x_near + 0.06, y_bot, half_w * 0.92),
            vec3(x_near + 0.025, y_top - 0.048, half_w * 0.92),
            vec3(x_near + 0.025, y_top - 0.048, -half_w * 0.92),
        ];
        self.slab(pf, pb, 0.56, 0.68, MAT_FRAME);

        // Dual recessed theme-harmonized EFIS/PFD screens (left & right of center)
        let scr_w = (half_w * 0.36).min(0.32);
        let scr_x_bot = x_near + 0.046;
        let scr_x_top = x_near + 0.018;
        let scr_y_top = y_top - 0.075;
        let scr_y_bot = y_top - 0.34;
        for side in [-1.0_f32, 1.0] {
            let cz = side * (half_w * 0.42).min(0.36);
            let z0 = cz - scr_w * 0.5;
            let z1 = cz + scr_w * 0.5;
            // Thin anodized display bezel frame
            self.strut(
                vec3(scr_x_top, scr_y_top, z0),
                vec3(scr_x_top, scr_y_top, z1),
                0.008,
                0.008,
                0.82,
                MAT_TRIM,
            );
            self.display_panel(
                vec3(scr_x_bot, scr_y_bot, z0),
                vec3(scr_x_bot, scr_y_bot, z1),
                vec3(scr_x_top, scr_y_top, z1),
                vec3(scr_x_top, scr_y_top, z0),
                MAT_EFIS,
            );
        }

        // Subtle center MCP autopilot / annunciator strip
        let mcp_w = (half_w * 0.24).min(0.20);
        self.display_panel(
            vec3(x_near + 0.012, y_top - 0.046, -mcp_w),
            vec3(x_near + 0.012, y_top - 0.046, mcp_w),
            vec3(x_near + 0.006, y_top - 0.014, mcp_w),
            vec3(x_near + 0.006, y_top - 0.014, -mcp_w),
            MAT_ANNUNCIATOR,
        );
    }

    fn finish(self) -> CockpitMeshData {
        CockpitMeshData {
            opaque_verts: self.opaque_verts,
            opaque_indices: self.opaque_indices,
            glass_verts: self.glass_verts,
            glass_indices: self.glass_indices,
        }
    }
}

/// Builds clean, non-cartoony 3D cockpit interior geometry in pilot-eye local metres.
pub fn build_cockpit_mesh(family: CockpitFamily) -> CockpitMeshData {
    let mut b = CockpitBuilder::default();

    match family {
        CockpitFamily::Airliner => {
            // Wide panoramic airliner flight deck: sleek angled A/B pillars, overhead brow & dual EFIS
            // (unobstructed center forward glass so the collimated HUD pitch ladder & FPM read cleanly!)
            b.add_glare_shield_and_efis(1.24, -0.39, 0.80, 1.14);

            // Overhead flight-deck brow / MCP ceiling panel
            let brow_f = [
                vec3(1.10, 0.54, -1.16),
                vec3(1.10, 0.54, 1.16),
                vec3(1.10, 0.70, 1.16),
                vec3(1.10, 0.70, -1.16),
            ];
            let brow_b = [
                vec3(0.66, 0.58, -1.10),
                vec3(0.66, 0.58, 1.10),
                vec3(0.66, 0.74, 1.10),
                vec3(0.66, 0.74, -1.10),
            ];
            b.slab(brow_f, brow_b, 0.68, 0.84, MAT_FRAME);
            // Subtle anodized aluminum brow lip trim
            b.strut(
                vec3(0.92, 0.555, -0.92),
                vec3(0.92, 0.555, 0.92),
                0.008,
                0.010,
                0.92,
                MAT_TRIM,
            );
            // Subtle backlit overhead compass/status legend strip
            b.display_panel(
                vec3(0.76, 0.555, -0.22),
                vec3(0.76, 0.555, 0.22),
                vec3(0.72, 0.595, 0.22),
                vec3(0.72, 0.595, -0.22),
                MAT_ANNUNCIATOR,
            );

            // Subtle anodized glare shield top trim strip
            b.strut(
                vec3(0.84, -0.382, -1.06),
                vec3(0.84, -0.382, 1.06),
                0.007,
                0.009,
                0.92,
                MAT_TRIM,
            );

            for side in [-1.0_f32, 1.0] {
                // Sleek angled A-pillar (wide panoramic forward window)
                b.strut(
                    vec3(0.94, -0.40, side * 0.96),
                    vec3(0.82, 0.57, side * 0.86),
                    0.026,
                    0.032,
                    0.78,
                    MAT_FRAME,
                );
                b.strut(
                    vec3(0.91, -0.39, side * 0.935),
                    vec3(0.79, 0.56, side * 0.835),
                    0.007,
                    0.009,
                    0.92,
                    MAT_TRIM,
                );
                // Side window B-pillar & window sill
                b.strut(
                    vec3(0.54, -0.38, side * 1.18),
                    vec3(0.50, 0.58, side * 1.06),
                    0.028,
                    0.034,
                    0.74,
                    MAT_FRAME,
                );
                b.strut(
                    vec3(0.94, -0.39, side * 0.96),
                    vec3(0.24, -0.37, side * 1.20),
                    0.026,
                    0.032,
                    0.76,
                    MAT_GLARESHIELD,
                );
            }
            // Panoramic forward windshield glass (Fresnel corner sheen only!)
            b.glass_pane(
                vec3(1.06, -0.37, -0.92),
                vec3(1.06, -0.37, 0.92),
                vec3(0.94, 0.55, 0.84),
                vec3(0.94, 0.55, -0.84),
                MAT_GLASS,
            );
        }

        CockpitFamily::BizjetGa => {
            // Sleek uninterrupted curved composite brow (zero center post!) + swept A-pillars
            b.add_glare_shield_and_efis(1.06, -0.36, 0.76, 1.08);

            // Multi-segment curved overhead composite brow arch
            let arch_pts = [
                (-0.92_f32, 0.44_f32, 0.72_f32),
                (-0.56, 0.52, 0.84),
                (-0.20, 0.55, 0.90),
                (0.20, 0.55, 0.90),
                (0.56, 0.52, 0.84),
                (0.92, 0.44, 0.72),
            ];
            for w in arch_pts.windows(2) {
                let a = vec3(w[0].2, w[0].1, w[0].0);
                let c = vec3(w[1].2, w[1].1, w[1].0);
                b.strut(a, c, 0.036, 0.044, 0.76, MAT_FRAME);
                b.strut(
                    a + vec3(-0.02, -0.025, 0.0),
                    c + vec3(-0.02, -0.025, 0.0),
                    0.010,
                    0.012,
                    0.88,
                    MAT_TRIM,
                );
            }

            for side in [-1.0_f32, 1.0] {
                // Sleek swept A-pillar
                b.strut(
                    vec3(0.94, -0.37, side * 0.86),
                    vec3(0.72, 0.45, side * 0.90),
                    0.026,
                    0.030,
                    0.76,
                    MAT_FRAME,
                );
                // Side sill rail
                b.strut(
                    vec3(0.94, -0.36, side * 0.86),
                    vec3(0.22, -0.34, side * 1.04),
                    0.026,
                    0.030,
                    0.74,
                    MAT_GLARESHIELD,
                );
            }

            // Single wraparound panoramic glazing pane (subtle corner sheen only)
            b.glass_pane(
                vec3(1.04, -0.34, -0.84),
                vec3(1.04, -0.34, 0.84),
                vec3(0.86, 0.52, 0.82),
                vec3(0.86, 0.52, -0.82),
                MAT_GLASS,
            );
        }

        CockpitFamily::Fighter => {
            // Compact center UFC glare shield + thin curved bubble canopy arch + green holographic HUD combiner glass
            b.add_glare_shield_and_efis(0.62, -0.34, 0.68, 0.94);

            // Thin swept bubble-canopy bow arch (maximum visibility!)
            let bow = [
                (-0.62_f32, -0.26_f32, 0.58_f32),
                (-0.58, 0.14, 0.70),
                (-0.42, 0.44, 0.80),
                (-0.18, 0.56, 0.86),
                (0.18, 0.56, 0.86),
                (0.42, 0.44, 0.80),
                (0.58, 0.14, 0.70),
                (0.62, -0.26, 0.58),
            ];
            for w in bow.windows(2) {
                let p0 = vec3(w[0].2, w[0].1, w[0].0);
                let p1 = vec3(w[1].2, w[1].1, w[1].0);
                b.strut(p0, p1, 0.017, 0.022, 0.78, MAT_FRAME);
                b.strut(
                    p0 + vec3(-0.014, 0.0, 0.0),
                    p1 + vec3(-0.014, 0.0, 0.0),
                    0.006,
                    0.007,
                    0.92,
                    MAT_TRIM,
                );
            }

            // Side canopy sill rails running aft beside pilot shoulders
            for side in [-1.0_f32, 1.0] {
                b.strut(
                    vec3(0.74, -0.33, side * 0.54),
                    vec3(0.16, -0.26, side * 0.64),
                    0.024,
                    0.028,
                    0.74,
                    MAT_FRAME,
                );
                // Twin thin HUD combiner support brackets rising from glare shield
                b.strut(
                    vec3(0.72, -0.34, side * 0.175),
                    vec3(0.66, -0.02, side * 0.175),
                    0.009,
                    0.012,
                    0.86,
                    MAT_TRIM,
                );
            }

            // Angled green-tinted holographic Fighter HUD combiner glass!
            b.glass_pane(
                vec3(0.71, -0.26, -0.17),
                vec3(0.71, -0.26, 0.17),
                vec3(0.62, 0.18, 0.17),
                vec3(0.62, 0.18, -0.17),
                MAT_HUD_COMBINER,
            );
            // Subtle bubble canopy perimeter glazing sheen
            b.glass_pane(
                vec3(0.86, -0.28, -0.58),
                vec3(0.86, -0.28, 0.58),
                vec3(0.82, 0.52, 0.46),
                vec3(0.82, 0.52, -0.46),
                MAT_GLASS,
            );
        }

        CockpitFamily::Helicopter => {
            // Panoramic greenhouse frame + narrow center console + open lower chin-window cutouts!
            b.add_glare_shield_and_efis(0.46, -0.34, 0.74, 1.02);

            // Overhead rotor-brake & switch console brow
            let brow_f = [
                vec3(1.04, 0.52, -1.06),
                vec3(1.04, 0.52, 1.06),
                vec3(1.04, 0.68, 1.06),
                vec3(1.04, 0.68, -1.06),
            ];
            let brow_b = [
                vec3(0.64, 0.56, -1.02),
                vec3(0.64, 0.56, 1.02),
                vec3(0.64, 0.72, 1.02),
                vec3(0.64, 0.72, -1.02),
            ];
            b.slab(brow_f, brow_b, 0.68, 0.80, MAT_FRAME);

            // Slim vertical greenhouse center mullion
            b.strut(vec3(1.02, -0.35, 0.0), vec3(0.96, 0.54, 0.0), 0.015, 0.022, 0.78, MAT_FRAME);

            for side in [-1.0_f32, 1.0] {
                // Wide greenhouse outer A-pillar extending down past chin window
                b.strut(
                    vec3(0.92, -0.66, side * 0.94),
                    vec3(0.84, 0.54, side * 0.88),
                    0.024,
                    0.028,
                    0.76,
                    MAT_FRAME,
                );
                // Horizontal crossbar separating main windshield from open lower chin window
                b.strut(
                    vec3(0.98, -0.35, side * 0.44),
                    vec3(0.92, -0.35, side * 0.93),
                    0.016,
                    0.020,
                    0.80,
                    MAT_TRIM,
                );
                // Lower chin-window frame sill
                b.strut(
                    vec3(0.96, -0.66, side * 0.44),
                    vec3(0.92, -0.66, side * 0.94),
                    0.020,
                    0.024,
                    0.70,
                    MAT_FRAME,
                );
                // Greenhouse windshield glass pane
                let (z0, z1) = if side < 0.0 {
                    (-0.88, -0.02)
                } else {
                    (0.02, 0.88)
                };
                b.glass_pane(
                    vec3(1.00, -0.34, z0),
                    vec3(1.00, -0.34, z1),
                    vec3(0.94, 0.52, z1 * 0.94),
                    vec3(0.94, 0.52, z0 * 0.94),
                    MAT_GLASS,
                );
            }
        }
    }

    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn cockpit_shader_and_uniform_layouts_validate() {
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
            TypeInner,
        };
        let module = wgsl::parse_str(COCKPIT_SHADER)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(COCKPIT_SHADER)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap();
        assert_eq!(size_of::<CockpitVertex>(), 40);
        assert_eq!(size_of::<CockpitUniforms>(), 128);
        let ty = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some("CockpitUniforms"))
            .unwrap()
            .1;
        let TypeInner::Struct { span, .. } = ty.inner else {
            panic!("CockpitUniforms must be struct")
        };
        assert_eq!(span as usize, size_of::<CockpitUniforms>());
    }

    #[test]
    fn all_four_cockpit_families_generate_valid_near_field_geometry() {
        for fam in CockpitFamily::ALL {
            let mesh = build_cockpit_mesh(fam);
            assert!(!mesh.opaque_verts.is_empty(), "{fam:?} opaque verts empty");
            assert!(!mesh.opaque_indices.is_empty(), "{fam:?} opaque indices empty");
            assert!(!mesh.glass_verts.is_empty(), "{fam:?} glass verts empty");
            assert!(!mesh.glass_indices.is_empty(), "{fam:?} glass indices empty");
            assert_eq!(mesh.opaque_indices.len() % 3, 0);
            assert_eq!(mesh.glass_indices.len() % 3, 0);

            for v in mesh.opaque_verts.iter().chain(mesh.glass_verts.iter()) {
                let p = Vec3::from(v.pos);
                let n = Vec3::from(v.normal);
                assert!(p.is_finite() && n.is_normalized(), "{fam:?}: {v:?}");
                assert!(
                    p.length() > COCKPIT_NEAR_M * 2.0 && p.length() < COCKPIT_FAR_M * 0.5,
                    "{fam:?}: vertex {p:?} outside safe 0.04m..25m cockpit range"
                );
                assert!((0.15..=1.0).contains(&v.ao), "{fam:?}: bad ao {}", v.ao);
                assert!(v.mat_id <= MAT_HUD_COMBINER);
            }
            if fam == CockpitFamily::Fighter {
                assert!(
                    mesh.glass_verts.iter().any(|v| v.mat_id == MAT_HUD_COMBINER),
                    "Fighter cockpit must include HUD combiner glass"
                );
            }
        }
        assert_eq!(
            CockpitFamily::from_wireframe_kind(WireframeKind::Boeing737),
            CockpitFamily::Airliner
        );
        assert_eq!(
            CockpitFamily::from_wireframe_kind(WireframeKind::BusinessJet),
            CockpitFamily::BizjetGa
        );
        assert_eq!(
            CockpitFamily::from_wireframe_kind(WireframeKind::FighterF22),
            CockpitFamily::Fighter
        );
        assert_eq!(
            CockpitFamily::from_wireframe_kind(WireframeKind::HeliUtility),
            CockpitFamily::Helicopter
        );
    }

    #[test]
    fn cockpit_renderer_api_and_uniform_builder_compile_cleanly() {
        let cam = PlanetCamera::new(51.47, -0.46, 10.0, 16.0 / 9.0);
        for theme in StyleTheme::ALL {
            let u = CockpitRenderer::build_uniforms(
                1920,
                1080,
                CockpitFamily::Airliner,
                &cam,
                theme,
                Vec3::new(0.4, 0.8, 0.3).normalize(),
            );
            assert!(u.theme_accent.iter().all(|v| v.is_finite() && *v >= 0.0));
            assert!(u.view_proj.iter().flatten().all(|v| v.is_finite()));
        }
        // Verify exact integration signatures for PlanetRenderer without needing a headless GPU device
        let _new_fn: fn(&wgpu::Device, wgpu::TextureFormat, u32) -> CockpitRenderer =
            CockpitRenderer::new;
        let _render_fn: fn(
            &mut CockpitRenderer,
            &mut wgpu::CommandEncoder,
            &wgpu::TextureView,
            &wgpu::Queue,
            u32,
            u32,
            CockpitFamily,
            &PlanetCamera,
            StyleTheme,
            Vec3,
        ) = CockpitRenderer::render;
    }
}
