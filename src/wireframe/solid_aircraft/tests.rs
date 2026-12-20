use super::*;
use crate::geodesy::{enu_basis, geodetic_to_world_dvec3, WGS84_A_M};
use std::mem::{size_of, size_of_val};

// Compile-checks & unit-tests `src/renderer/cockpit.rs` + `cockpit_3d.wgsl` cleanly in this
// isolated worktree without modifying `src/renderer/mod.rs`.
#[path = "../../renderer/cockpit.rs"]
mod cockpit_pass_check;

#[test]
fn geometry_and_budget() {
    let mut total = 0;
    assert!(get_solid_aircraft(SpaceIss).is_none());
    for (i, s) in AIRFRAMES.iter().enumerate() {
        let k = s.kind;
        assert!(AIRFRAMES[..i].iter().all(|other| other.kind != k));
        let mesh = get_solid_aircraft(k).unwrap();
        assert!(std::ptr::eq(mesh, get_solid_aircraft(k).unwrap()));
        let tris = mesh.indices.len() / 3;
        let bytes = size_of_val(&*mesh.vertices) + size_of_val(&*mesh.indices);
        total += bytes;
        println!(
            "{k:?} {} verts, {tris} triangles, {bytes} bytes",
            mesh.vertices.len()
        );
        assert_eq!(mesh.indices.len() % 3, 0);
        assert!(
            (3_000..=12_000).contains(&tris),
            "{k:?}: {tris} triangles outside 3,000..=12,000 budget"
        );
        assert!(
            mesh.vertices.len() < u16::MAX as usize,
            "{k:?}: {} verts exceeded u16 budget",
            mesh.vertices.len()
        );
        let mut used = vec![false; mesh.vertices.len()];
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        let mut min_ao = f32::INFINITY;
        let mut max_ao = f32::NEG_INFINITY;
        for v in &mesh.vertices {
            let p = Vec3::from(v.pos);
            let n = Vec3::from(v.normal);
            assert!(
                p.is_finite()
                    && n.is_normalized()
                    && v.uv[0].is_finite()
                    && v.uv[1].is_finite()
                    && (0.1..=1.0).contains(&v.ao)
                    && v.mat_id <= MAX_ZONE_ID,
                "{k:?}: invalid vertex {v:?}"
            );
            min = min.min(p);
            max = max.max(p);
            min_ao = min_ao.min(v.ao);
            max_ao = max_ao.max(v.ao);
        }
        assert!(
            min_ao < 0.72 && max_ao >= 0.90,
            "{k:?}: expected sculpted vertex AO contrast, got [{min_ao}, {max_ao}]"
        );
        for (tri_i, ids) in mesh.indices.chunks_exact(3).enumerate() {
            let [a, b, c] = [ids[0], ids[1], ids[2]].map(|id| {
                used[id as usize] = true;
                mesh.vertices[id as usize]
            });
            let p = Vec3::from(a.pos);
            let area = (Vec3::from(b.pos) - p).cross(Vec3::from(c.pos) - p);
            assert!(area.length() > 1e-8, "{k:?} degenerate triangle {tri_i}");
            let mut sum = Vec3::ZERO;
            for v in [a, b, c] {
                assert_eq!(a.mat_id, v.mat_id, "{k:?} mixed mat_id in tri {tri_i}");
                assert_eq!(a.spin_id, v.spin_id, "{k:?} mixed spin_id in tri {tri_i}");
                sum += Vec3::from(v.normal);
            }
            assert!(
                sum.dot(area) > 0.,
                "{k:?} winding {tri_i}: {a:?} {b:?} {c:?}"
            );
        }
        assert!(
            used.iter().all(|u| *u),
            "{k:?}: unused vertices present in mesh"
        );
        if !matches!(k, HeliUtility | HeliChinook) {
            assert!(
                ((max.x - min.x) / s.length - 1.).abs() < 0.03,
                "{k:?}: length mismatch {min} {max} vs {}",
                s.length
            );
            assert!(
                ((max.z - min.z) / s.span - 1.).abs() < 0.03,
                "{k:?}: span mismatch {min} {max} vs {}",
                s.span
            );
        }
        for material in [Glass, Red, Green, Strobe, Beacon] {
            assert!(
                mesh.vertices.iter().any(|v| v.mat_id == material as u32),
                "{k:?} missing material {}",
                material as u32
            );
        }
        let livery = resolve_aircraft_livery("", "", false, k);
        let channels: &[f32] = bytemuck::cast_slice(std::slice::from_ref(&livery));
        assert!(channels
            .chunks_exact(4)
            .all(|c| c[3] == 1. && c[0..3].iter().all(|v| *v > 0. && *v <= 1.)));
    }
    println!("Full high-detail mesh cache: {total} bytes");
}

#[test]
fn camera_and_animation_anchors() {
    for s in AIRFRAMES.iter() {
        let k = s.kind;
        let mesh = get_solid_aircraft(k).unwrap();
        let a = &mesh.anchors;
        assert_eq!(a.length_m, s.length);
        let eye = a.cockpit_eye_local;
        let chase = a.chase_offset_local;
        assert!(eye.is_finite() && eye.x > 0. && eye.x <= 0.5 * s.length && eye.z == 0.);
        assert!(chase.is_finite() && chase.x < -s.length && chase.y > 0. && chase.z == 0.);
        let glass_distance = mesh
            .vertices
            .iter()
            .filter(|v| v.mat_id == Glass as u32)
            .map(|v| Vec3::from(v.pos).distance(eye))
            .fold(f32::INFINITY, f32::min);
        assert!(
            glass_distance < s.radius,
            "{k:?}: eye to glass {glass_distance}"
        );
        let expected = match k {
            MilitaryTransportC130 | MilitaryTransportA400M => 4,
            HeliUtility | HeliChinook | TurbopropRegional => 2,
            GeneralAviationProp | MilitaryAwacs | MilitaryUavReaper => 1,
            _ => 0,
        };
        assert_eq!(a.spins.len(), expected, "{k:?}");
        for (j, g) in a.spins.iter().enumerate() {
            let (pivot, axis) = g.spin_axis;
            assert!(pivot.is_finite() && axis.is_normalized());
            assert!(g.speed_rad_s.is_finite() && g.speed_rad_s != 0.);
            assert!(!g.spin_vert_range.is_empty() && g.spin_vert_range.end <= mesh.vertices.len());
            for (i, v) in mesh.vertices.iter().enumerate() {
                assert_eq!(g.spin_vert_range.contains(&i), v.spin_id as usize == j + 1);
            }
        }
        assert!(mesh.vertices.iter().all(|v| v.spin_id as usize <= expected));
        if k == HeliChinook {
            assert_eq!(a.spins[0].speed_rad_s, -a.spins[1].speed_rad_s);
        }
    }
}

#[test]
fn attitude_signs_and_handedness() {
    for (lat, lon) in [(0., 0.), (-90., -60.), (90., 30.), (51.5, 0.12)] {
        let (e, n, u) = enu_basis(lat, lon);
        let level = aircraft_basis(lat, lon, 0., 0., 0.);
        assert!(level.abs_diff_eq(DMat3::from_cols(n, u, e), 1e-12));
        let eastbound = aircraft_basis(lat, lon, std::f64::consts::FRAC_PI_2, 0., 0.);
        assert!(eastbound.abs_diff_eq(DMat3::from_cols(e, u, -n), 1e-12));
        let banked = aircraft_basis(lat, lon, 1.3, 0.25, 0.54);
        assert!(banked.x_axis.dot(u) > 0. && banked.z_axis.dot(u) < 0.);
        assert!((banked.determinant() - 1.).abs() < 1e-12);
        assert!((banked.transpose() * banked).abs_diff_eq(DMat3::IDENTITY, 1e-12));
    }
}

#[test]
fn camera_relative_clip_matches_full_precision() {
    let mesh = get_solid_aircraft(GeneralAviationProp).unwrap();
    let livery = resolve_aircraft_livery("", "", false, GeneralAviationProp);
    let proj = DMat4::perspective_rh(1.0, 1.6, 0.25 / WGS84_A_M, 48.);
    for (lat, lon) in [(0., 0.), (51.47, -0.46), (-89.99, 179.999), (90., -77.)] {
        let origin = geodetic_to_world_dvec3(lat, lon, 2000.);
        let body = aircraft_basis(lat, lon, 1.13, 0.14, 0.43);
        let eye = origin + body * mesh.anchors.chase_offset_local.as_dvec3() / WGS84_A_M;
        let vp = proj * DMat4::look_at_rh(eye, origin, body.y_axis);
        let uniform = mesh.uniforms(body, origin, eye, proj, 1234.5, livery);
        let model = glam::Mat4::from_cols_array_2d(&uniform.model);
        for v in &mesh.vertices {
            let p = Vec3::from(v.pos);
            let world = origin + body * p.as_dvec3() / WGS84_A_M;
            let expected = vp * world.extend(1.);
            let relative = model.transform_point3(p);
            let actual = vp.as_mat4() * relative.extend(0.) + glam::Vec4::Z * uniform.projection[0];
            let ndc = actual.truncate() / actual.w;
            assert!(ndc.abs_diff_eq((expected.truncate() / expected.w).as_vec3(), 5e-7));
        }
    }
}

#[test]
fn shader_and_uniform_layouts() {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
        TypeInner,
    };
    let module = wgsl::parse_str(SHADER).unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap();
    assert_eq!(size_of::<AircraftVertex>(), 44);
    assert_eq!(size_of::<Aircraft3DUniforms>(), 288);
    for (name, size) in [
        ("FrameUniforms", size_of::<crate::renderer::FrameUniforms>()),
        ("Aircraft3DUniforms", size_of::<Aircraft3DUniforms>()),
        (
            "AircraftLiveryUniforms",
            size_of::<AircraftLiveryUniforms>(),
        ),
    ] {
        let ty = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some(name))
            .unwrap()
            .1;
        let TypeInner::Struct { span, .. } = ty.inner else {
            panic!("{name}")
        };
        assert_eq!(span as usize, size, "{name}");
    }
}
