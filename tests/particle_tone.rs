#![cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]

use icexiv_renderer::assets::avfx::{
    ParticleType, VFX_IDENTITY_BASIS, VfxDrawModel, VfxMeshInstance, VfxModelMorph, VfxQuad,
};
use icexiv_renderer::render::test_support::{
    ModelSnapshotOptions, render_model_snapshot_with_options,
};

fn quad(x: f32) -> VfxQuad {
    VfxQuad {
        particle_type: Some(ParticleType::Quad),
        particle_index: 0,
        soft_particle: false,
        soft_particle_fade_range: 1.,
        depth_offset_type: 0,
        depth_offset: 0.,
        parallel_blur_mask: None,
        powder_single: false,
        windmill_uv_type: 0,
        disc: None,
        polygon: None,
        laser: None,
        line: None,
        polyline: None,
        decal: None,
        position: [x, 0.5, 0.],
        size: [0.3; 2],
        orientation: [0., 0., 0., 1.],
        parent_basis: VFX_IDENTITY_BASIS,
        movement_direction: [0., 0., 1.],
        facing_parent_basis: VFX_IDENTITY_BASIS,
        rotation_direction_base: icexiv_renderer::assets::avfx::rotation_direction_base::NONE,
        color: [0.25, 0.5, 2., 0.375],
        draw_layer: 0,
        soft_key_offset: 0.,
        draw_priority: 0,
        draw_order: None,
        pivot: [0.; 2],
        texture_indexes: [-1; 4],
        texture_uv_sets: [0; 4],
        combine_mode_tc1: [0; 2],
        combine_modes: [[0; 2]; 3],
        color_to_alpha: [false; 4],
        uv_origins: [[0.; 2]; 4],
        uv_scales: [[1.; 2]; 4],
        uv_by_pixel_position: [false; 4],
        uv_rotations: [0.; 4],
        texture_borders: [[0; 2]; 4],
        texture_filters: [0; 4],
        texture1_is_shape_mask: false,
        texture1_enabled: false,
        texture1_use_screen_copy: false,
        draw_mode: icexiv_renderer::assets::avfx::DRAW_MODE_OPACITY,
        depth_test: false,
        depth_write: false,
        cull_mode: 0,
        texture_distortion_index: -1,
        distortion_power: 0.,
        distortion_targets: 0,
        uvd_origin: [0.; 2],
        uvd_scale: [1.; 2],
        uvd_rotation: 0.,
        uvd_by_pixel_position: false,
        distortion_uv_set: 0,
        distortion_borders: [0; 2],
        distortion_filter: 0,
        texture_palette_index: -1,
        palette_offset: 0.,
        palette_border: 0,
        palette_filter: 0,
    }
}

fn particle_scene() -> (
    icexiv_renderer::render::prepared::ModelData,
    VfxDrawModel,
    Vec<VfxMeshInstance>,
    Vec<bool>,
) {
    // A degenerate owner triangle defines the camera volume but shades no pixels.
    let owner = icexiv_renderer::render::prepared::ModelData {
        bounds: Default::default(),
        textures: vec![],
        materials: vec![],
        meshes: vec![icexiv_renderer::render::prepared::ModelMesh {
            lod: Default::default(),
            path: "tone-test".into(),
            part_index: 0,
            mesh_category: None,
            submesh: None,
            shape_influences: vec![],
            shape_targets: vec![],
            material_index: 0,
            material_slot: 0,
            material_name: String::new(),
            color: [1.; 3],
            bone_table: None,
            vertices: [-1., 0., 1.]
                .map(|x| icexiv_renderer::render::prepared::ModelVertex {
                    position: [x, 0., 0.],
                    normal: [0., 0., 1.],
                    blend_weights: None,
                    blend_indices: None,
                    uv0: [0.; 2],
                    uv1: [0.; 2],
                    uv2: [0.; 2],
                    uv3: [0.; 2],
                    texcoord2: None,
                    texcoord5: None,
                    bitangent: [0., 1., 0., 1.],
                    normal1: None,
                    bitangent1: None,
                    color: [1.; 4],
                    color1: None,
                    flow0: None,
                    flow1: None,
                })
                .to_vec(),
            indices: vec![0, 1, 2],
        }],
    };
    // Two LightModel definitions deliberately share one model ID. Carry the
    // definition gate through real playback, then place the packets for readback.
    let model = icexiv_renderer::assets::avfx::VfxDrawModel {
        vertices: [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
            .map(|[x, y]| icexiv_renderer::assets::avfx::VfxDrawVertex {
                position: [x, y, 0.],
                position_w: 1.,
                normal: [128, 128, 255, 128],
                tangent: [255, 128, 128, 255],
                uvs: [[0.; 2]; 4],
                color: [255; 4],
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let file = icexiv_renderer::assets::avfx::AvfxFile {
        timelines: vec![icexiv_renderer::assets::avfx::AvfxTimeline {
            binder_index: -1,
            items: vec![icexiv_renderer::assets::avfx::AvfxTimelineItem {
                enabled: true,
                start_time: 0,
                end_time: -1,
                binder_index: -1,
                effector_index: -1,
                emitter_index: 0,
                platform: 0,
                clip_index: -1,
            }],
            ..Default::default()
        }],
        emitters: vec![icexiv_renderer::assets::avfx::AvfxEmitter {
            emitter_type: Some(icexiv_renderer::assets::avfx::EmitterType::Point),
            create_count: icexiv_renderer::assets::avfx::AvfxCurve {
                keys: vec![icexiv_renderer::assets::avfx::AvfxCurveKey {
                    time: 0,
                    interpolation: 1,
                    x: 0.,
                    y: 0.,
                    z: 1.,
                }],
                ..Default::default()
            },
            particle_items: (0..2)
                .map(|i| icexiv_renderer::assets::avfx::AvfxEmitterItem {
                    enabled: true,
                    target_index: i,
                    create_count: 1,
                    create_probability: 100,
                    parameter_link: -1,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }],
        models: vec![icexiv_renderer::assets::avfx::VfxModelGeometry {
            draw: Some(model.clone()),
            ..Default::default()
        }],
        particles: [true, false]
            .map(|gate| icexiv_renderer::assets::avfx::AvfxParticle {
                particle_type: Some(ParticleType::LightModel),
                data: icexiv_renderer::assets::avfx::AvfxParticleData::LightModel { model_index: 0 },
                is_apply_tone_map: gate,
                depth_offset_type: if gate { 0 } else { 1 },
                draw_mode: icexiv_renderer::assets::avfx::DRAW_MODE_OPACITY,
                collision_type: -1,
                ..Default::default()
            })
            .to_vec(),
        ..Default::default()
    };
    let materials = icexiv_renderer::render::low_level::ParticleMaterials::prepare(&file);
    let mut meshes = vec![];
    icexiv_renderer::assets::avfx::VfxPlayback::new(icexiv_renderer::assets::avfx::VfxRuntime::new(&file))
        .sample(&mut vec![], &mut meshes);
    assert_eq!(meshes.len(), 2);
    let gates: Vec<_> = meshes
        .iter_mut()
        .map(|m| {
            let (gate, _) = materials.sample(m.particle_index, m.position, [0.; 3], None);
            assert_eq!(gate, m.depth_offset_type == 0);
            assert_eq!(m.model_index, 0);
            let q = quad(if gate { -0.5 } else { 0.5 });
            m.position = [q.position[0], -0.5, 0.];
            m.orientation = q.orientation;
            m.parent_basis = q.parent_basis;
            m.rotation_direction_base = q.rotation_direction_base;
            m.scale = [0.3, 0.3, 1.];
            m.color = q.color;
            m.fresnel = None;
            m.texture1_enabled = false;
            gate
        })
        .collect();
    (owner, model, meshes, gates)
}

#[test]
#[ignore = "requires native GPU (XIV_ALLOW_GPU_TESTS=1)"]
fn nonfinite_particle_origins_leave_finite_hdr_pixels_unchanged() {
    let (owner, model, finite_meshes, _) = particle_scene();
    let render = |quads: Vec<VfxQuad>, meshes: Vec<VfxMeshInstance>| {
        let options = ModelSnapshotOptions::new("nonfinite particle origin")
            .with_camera(0., 0., 3., [0.; 2])
            .with_viewport(64, 64)
            .with_vfx_quads(quads)
            .with_vfx_mesh_instances(meshes)
            .with_vfx_meshes([model.clone()])
            .with_hdr_scene_capture();
        render_model_snapshot_with_options(options, &owner)
            .unwrap()
            .hdr_scene_rgba
            .unwrap()
    };
    let background = render(vec![], vec![]);
    let reference = render(vec![quad(-0.5)], finite_meshes.clone());
    let mut with_invalid = finite_meshes.clone();
    let mut invalid_mesh = finite_meshes[0];
    invalid_mesh.position = [f32::NAN; 3];
    with_invalid.push(invalid_mesh);
    let actual = render(vec![quad(-0.5), quad(f32::NAN)], with_invalid);
    assert_eq!(actual, reference);
    let covered = actual.iter().zip(background).filter(|(a, b)| **a != *b).count();
    assert!(covered > 32);
    eprintln!("{covered} finite HDR pixels covered");
}

#[test]
#[ignore = "requires native GPU (XIV_ALLOW_GPU_TESTS=1)"]
fn forward_tone_preserves_alpha_and_separates_particle_definitions() {
    let (owner, model, meshes, gates) = particle_scene();
    let render = |name: &str, particle_tone: [f32; 3]| {
        let opts = ModelSnapshotOptions {
            vfx_quad_tone: vec![true, false],
            vfx_mesh_tone: gates.clone(),
            ..ModelSnapshotOptions::new(name)
                .with_camera(0., 0., 3., [0.; 2])
                .with_viewport(64, 64)
                .with_vfx_quads([quad(-0.5), quad(0.5)])
                .with_vfx_mesh_instances(meshes.iter().copied())
                .with_vfx_meshes([model.clone()])
                .with_render_options(icexiv_renderer::render::ModelRenderOptions {
                    particle_tone,
                    ..Default::default()
                })
                .with_hdr_scene_capture()
        };
        render_model_snapshot_with_options(opts, &owner)
            .unwrap()
            .hdr_scene_rgba
            .unwrap()
    };
    let neutral = render("bATM-neutral", [0., 1., 1.]);
    // T.w applies to both particles, independent of the reciprocal sqrt.
    let scaled = render("bATM-scaled", [0., 2., 1.]);
    let gated = render("bATM-gated", [0.5, 2., 7.]); // K = rsqrt(4) = 0.5
    let mut counts = [0; 4];
    for (i, ((a, b), c)) in neutral.iter().zip(&scaled).zip(&gated).enumerate() {
        if *a != [0.25, 0.5, 2., 0.375] {
            assert_eq!((a, a), (b, c), "background {i}");
            continue;
        }
        let side = usize::from(i % 64 >= 32);
        counts[side + 2 * usize::from(i / 64 >= 32)] += 1;
        assert_eq!(*b, [0.5, 1., 4., 0.375], "global scale {i}");
        assert_eq!(c, if side == 0 { a } else { b }, "gate / alpha {i}");
    }
    assert!(
        counts.iter().all(|n| *n > 16),
        "particle coverage {counts:?}"
    );
    eprintln!("HDR pixels checked per particle: {counts:?}");

    // The two meshes use identical geometry and material flags. Only TN's UV
    // origin selects between a tangent-facing and a surface-facing normal.
    let mut normals = meshes.clone();
    for mesh in &mut normals {
        mesh.texture_normal_index = 0;
        mesh.normal_power = 1.;
        mesh.normal_uv_origin = [if mesh.position[0] < 0. { -0.25 } else { 0.25 }, 0.];
        mesh.normal_uv_scale = [1.; 2];
        mesh.fresnel = Some(icexiv_renderer::assets::avfx_sim::VfxFresnel {
            kind: 2,
            direction: [0., 0., 1.],
            exponent: 1.,
            color_begin: [0., 0., 0., 1.],
            color_end: [1.; 4],
        });
    }
    let normal_map = icexiv_renderer::assets::avfx::VfxTextureRgba {
        width: 2,
        height: 1,
        rgba: vec![255, 128, 128, 255, 128, 128, 255, 255],
        ..Default::default()
    };
    let opts = ModelSnapshotOptions {
        vfx_textures: vec![Some((&normal_map).into())],
        // Ambient-only lighting has a fixed 0.90 multiplier in the preview.
        vfx_quad_styles: vec![
            icexiv_renderer::render::model::VfxParticleStyle {
                ambient_light: true,
                ..Default::default()
            },
            Default::default(),
        ],
        ..ModelSnapshotOptions::new("VFX normal UV and ambient lighting")
            .with_camera(0., 0., 3., [0.; 2])
            .with_viewport(64, 64)
            .with_vfx_quads([quad(-0.5), quad(0.5)])
            .with_vfx_mesh_instances(normals)
            .with_vfx_meshes([model.clone()])
            .with_hdr_scene_capture()
    };
    let pixels = render_model_snapshot_with_options(opts, &owner)
        .unwrap()
        .hdr_scene_rgba
        .unwrap();
    // Check against the previous neutral image to inspect only fully covered pixels.
    for (i, pixel) in pixels
        .iter()
        .enumerate()
        .filter(|(i, _)| neutral[*i] == [0.25, 0.5, 2., 0.375])
    {
        let right = i % 64 >= 32;
        if i / 64 < 32 {
            let expected = if right { 2.0 } else { 1.8 };
            assert!(
                (pixel[2] - expected).abs() < 0.003,
                "ambient pixel {i}: {pixel:?}"
            );
        } else if right {
            assert!(pixel[2] > 1.98, "surface-facing normal {pixel:?}");
        } else {
            assert!(pixel[2] < 0.04, "tangent-facing normal {pixel:?}");
        }
    }

    // Compare projected ring and rectangular decal HDR values on an opaque receiver.
    let mut receiver = owner.clone();
    for (v, xy) in receiver.meshes[0]
        .vertices
        .iter_mut()
        .zip([[-2., -1.], [2., -1.], [0., 2.]])
    {
        v.position = [xy[0], xy[1], 0.];
    }
    let decals = [false, true].map(|ring| {
        let mut q = quad(if ring { 0.35 } else { -0.35 });
        q.position[1] = 0.;
        q.orientation = glam::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2).to_array();
        q.particle_type = Some(if ring {
            ParticleType::DecalRing
        } else {
            ParticleType::Decal
        });
        q.decal = Some(icexiv_renderer::assets::avfx_sim::VfxDecal {
            ring,
            scaling_scale: 1.,
            depth_type: 0,
            ring_width: 0.12,
            ring_fan: 1.,
            scale_z: 0.6,
        });
        q
    });
    let opts = ModelSnapshotOptions {
        vfx_quad_tone: vec![true, false],
        ..ModelSnapshotOptions::new("projected decal exposure")
            .with_camera(0., 0., 3., [0.; 2])
            .with_render_options(icexiv_renderer::render::ModelRenderOptions {
                particle_tone: [0.5, 2., 7.],
                ..Default::default()
            })
            .with_viewport(64, 64)
            .with_vfx_quads(decals)
            .with_hdr_scene_capture()
    };
    let hdr = render_model_snapshot_with_options(opts, &receiver)
        .unwrap()
        .hdr_scene_rgba
        .unwrap();
    for expected in [[0.25, 0.5, 2., 0.375], [0.5, 1., 4., 0.375]] {
        assert!(
            hdr.iter().filter(|pixel| **pixel == expected).count() > 4,
            "projected decal {expected:?}"
        );
    }

    // The Disc vertex shader clamps endpoint colors to 10 before interpolation.
    // 12 * 0.5 must therefore read back as 5, not 6. Neither the ordinary
    // quad nor the mesh shares that pack, despite sharing the Document factor.
    let mut disc = quad(-0.5);
    disc.particle_type = Some(ParticleType::Disc);
    disc.orientation = glam::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2).to_array();
    disc.color[0] = 12.;
    disc.disc = Some(icexiv_renderer::assets::avfx_sim::VfxDisc {
        counts: [1, 2, 24],
        angle: std::f32::consts::TAU,
        radius: [0.3; 2],
        width: [0.2; 2],
        height_inner: [0.; 2],
        height_outer: [0.; 2],
        color_inner: [1.; 4],
        color_outer: [1.; 4],
        point_interval_factor: 0.,
        scaling_scale: 1.,
        scale_z: 0.6,
    });
    let factor = [0.5, 2., 0., 0.5];
    let opts = ModelSnapshotOptions {
        vfx_quad_document_colors: vec![factor; 2],
        vfx_mesh_document_colors: vec![factor; 2],
        ..ModelSnapshotOptions::new("C012-Disc-Quad-LightModel")
            .with_camera(0., 0., 3., [0.; 2])
            .with_viewport(64, 64)
            .with_vfx_quads([disc, quad(0.5)])
            .with_vfx_mesh_instances(meshes)
            .with_vfx_meshes([model])
            .with_hdr_scene_capture()
    };
    let hdr = render_model_snapshot_with_options(opts, &owner)
        .unwrap()
        .hdr_scene_rgba
        .unwrap();
    let mut coverage = [0; 4];
    for (i, pixel) in hdr.iter().enumerate() {
        let quadrant = usize::from(i % 64 >= 32) + 2 * usize::from(i / 64 >= 32);
        let red = if quadrant == 0 { 5. } else { 0.125 };
        if *pixel == [red, 1., 0., 0.1875] {
            coverage[quadrant] += 1;
        }
    }
    assert!(
        coverage.iter().all(|n| *n > 16),
        "Document HDR pixels: {coverage:?}"
    );
}

#[test]
#[ignore = "requires native GPU (XIV_ALLOW_GPU_TESTS=1)"]
fn model_morph_matches_baked_geometry_with_per_instance_targets_and_first_stream_uvs() {
    let (owner, mut base, mut instances, _) = particle_scene();
    for v in &mut base.vertices {
        v.color = [40, 80, 24, 160];
        v.uvs = [[-0.25, 0.]; 4];
    }
    let mut resources = vec![base.clone()];
    let mut baked = Vec::new();
    for (i, (weight, color, scale, baked_color)) in [
        (0.5, [80, 20, 8, 80], 0.5, [60, 50, 16, 120]),
        (1.5, [100, 120, 16, 200], 1.25, [130, 140, 12, 220]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut target = base.clone();
        let mut expected = base.clone();
        for (v, reference) in target.vertices.iter_mut().zip(&mut expected.vertices) {
            v.position[0] *= scale;
            v.color = color;
            v.uvs = [[0.25, 0.]; 4];
            reference.position[0] *= 1. + weight * (scale - 1.);
            reference.color = baked_color;
        }
        if i == 0 {
            // Model [10, 11] at DAT0 +2682590592 has a shorter second VDrw.
            // The D3D11 input assembler fetches zero when that stream ends.
            target.vertices.pop();
            let missing = expected.vertices.last_mut().unwrap();
            let source = base.vertices.last().unwrap();
            missing.position = source.position.map(|component| component * (1. - weight));
            missing.position_w = 1. - weight;
            missing.color = source.color.map(|channel| channel / 2);
        }
        // Secondary geometry supplies only vertex attributes. Its indices are unused.
        target.indices.clear();
        resources.push(target);
        baked.push(expected);
        let instance = &mut instances[i];
        instance.morph = Some(VfxModelMorph {
            model_index: i + 1,
            weight,
        });
        instance.texture_indexes[0] = 0;
        instance.combine_mode_tc1 = [1, 1];
        instance.texture1_enabled = true;
        instance.texture_filters[0] = 0;
        instance.uv_scales[0] = [1.; 2];
        instance.uv_origins[0] = [0.; 2];
    }
    let texture = icexiv_renderer::assets::avfx::VfxTextureRgba {
        width: 2,
        height: 1,
        rgba: vec![255, 255, 255, 255, 0, 0, 0, 255],
        ..Default::default()
    };
    let render = |meshes: Vec<VfxDrawModel>, packets: &[VfxMeshInstance]| {
        let opts = ModelSnapshotOptions {
            vfx_textures: vec![Some((&texture).into())],
            ..ModelSnapshotOptions::new("Model morph")
                .with_camera(0., 0., 3., [0.; 2])
                .with_viewport(64, 64)
                .with_vfx_meshes(meshes)
                .with_vfx_mesh_instances(packets.iter().copied())
                .with_hdr_scene_capture()
        };
        render_model_snapshot_with_options(opts, &owner)
            .unwrap()
            .hdr_scene_rgba
            .unwrap()
    };
    let actual = render(resources, &instances);
    for (i, instance) in instances.iter_mut().enumerate() {
        instance.model_index = i;
        instance.morph = None;
    }
    let expected = render(baked, &instances);
    let mut covered = [0; 2];
    for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
        for channel in 0..4 {
            assert!(
                (a[channel] - b[channel]).abs() < 0.001,
                "pixel {i}: {a:?}, {b:?}"
            );
        }
        // The two packets' authored and vertex alpha are both below one.
        if a[3] > 0.15 && a[3] < 0.35 && a[0] > 0.02 {
            covered[usize::from(i % 64 >= 32)] += 1;
        }
    }
    assert!(
        covered.iter().all(|n| *n > 16),
        "morph coverage {covered:?}"
    );
}

#[test]
#[ignore = "requires native GPU (XIV_ALLOW_GPU_TESTS=1)"]
fn submitted_continuous_history_reaches_two_column_polyline_pixels() {
    use icexiv_renderer::assets::avfx::*;

    let curve = |values: &[(i16, f32)]| AvfxCurve {
        keys: values
            .iter()
            .map(|&(time, z)| AvfxCurveKey {
                time,
                z,
                interpolation: AvfxCurveKey::INTERPOLATION_LINEAR,
                x: 0.0,
                y: 0.0,
            })
            .collect(),
        ..Default::default()
    };
    let file = AvfxFile {
        timelines: vec![AvfxTimeline {
            binder_index: -1,
            items: vec![AvfxTimelineItem {
                enabled: true,
                start_time: 0,
                end_time: -1,
                binder_index: -1,
                effector_index: -1,
                emitter_index: 0,
                platform: 0,
                clip_index: -1,
            }],
            ..Default::default()
        }],
        emitters: vec![AvfxEmitter {
            // Exercise the whole-file continuous fallback with one moving ribbon.
            emitter_type: Some(EmitterType::Unknown(99)),
            effector_index: -1,
            create_count: curve(&[(0, 1.0)]),
            create_interval: curve(&[(0, 1000.0)]),
            particle_items: vec![AvfxEmitterItem {
                enabled: true,
                target_index: 0,
                create_time: 1,
                create_count: 1,
                create_probability: 100,
                parameter_link: -1,
                ..Default::default()
            }],
            ..Default::default()
        }],
        particles: vec![AvfxParticle {
            particle_type: Some(ParticleType::Polyline),
            collision_type: -1,
            position: AvfxCurve3Axis {
                x: Some(curve(&[(0, -0.7), (6, 0.7)])),
                ..Default::default()
            },
            data: AvfxParticleData::Polyline(AvfxParticleDataPolyline {
                create_line_type: 1,
                point_count: 12,
                is_spline: true,
                length: curve(&[(0, 2.0)]),
                width: curve(&[(0, 0.12)]),
                width_begin: curve(&[(0, 1.0)]),
                width_end: curve(&[(0, 1.0)]),
                ..Default::default()
            }),
            draw_mode: icexiv_renderer::assets::avfx::DRAW_MODE_OPACITY,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut playback = VfxPlayback::new(VfxRuntime::new(&file));
    assert!(playback.fallback_reason().is_some());
    let (owner, _, _, _) = particle_scene();
    let mut packets = Vec::new();
    let mut meshes = Vec::new();
    playback.sample(&mut packets, &mut meshes);
    let capture = |quads: &[VfxQuad]| {
        render_model_snapshot_with_options(
            ModelSnapshotOptions::new("PositionHistory")
                .with_camera(0., 0., 3., [0.; 2])
                .with_viewport(64, 64)
                .with_vfx_quads(quads.to_vec())
                .with_hdr_scene_capture(),
            &owner,
        )
        .unwrap()
        .hdr_scene_rgba
        .unwrap()
    };
    let initial = capture(&packets);
    for _ in 0..6 {
        playback.advance(1.0 / 30.0).unwrap();
        playback.sample(&mut packets, &mut meshes);
    }
    let line = packets[0].polyline.as_deref().unwrap();
    assert!(!line.use_edge && line.points()[0] != line.points()[11]);
    let drawn = capture(&packets);
    let changed = drawn
        .iter()
        .zip(initial)
        .filter(|(pixel, before)| pixel[0] > before[0] + 0.25)
        .count();
    assert!(changed > 32, "visible history pixels {changed}");
}

#[test]
#[ignore = "requires native GPU (XIV_ALLOW_GPU_TESTS=1)"]
fn water_decals_require_visible_water_at_each_sample() {
    let (mut owner, _, _, _) = particle_scene();
    let material = |slot: usize, family: &str, transparency: f32| {
        serde_json::from_value(serde_json::json!({
            "slot": slot, "materialIndex": slot, "name": family, "shaderPackageName": family,
            "fallbackColor": [0.1, 0.2, 0.3], "diffuseColor": [1., 1., 1.],
            "specularColor": [0., 0., 0.], "emissiveColor": [0., 0., 0.],
            "roughness": 0.7, "metalness": 0., "transparency": transparency,
            "renderBackfaces": true,
        })).unwrap()
    };
    owner.materials = vec![material(0, "bg.shpk", 1.), material(1, "water.shpk", 0.5)];
    let triangle = |x: f32, y: f32, z: f32, size: f32, material: usize| {
        let mut mesh = owner.meshes[0].clone();
        mesh.material_index = material as u16;
        mesh.material_slot = material;
        for (v, xy) in mesh.vertices.iter_mut().zip([[-1., -1.], [1., -1.], [0., 1.]]) {
            v.position = [x + size * xy[0], y + size * xy[1], z];
        }
        mesh
    };
    // Equal-sized dry and water triangles. An opaque mesh covers part of the water.
    owner.meshes = vec![
        triangle(-0.45, 0., 0., 0.36, 0),
        triangle(0.45, 0., 0., 0.36, 1),
        triangle(0.45, 0., 0.1, 0.18, 0),
    ];

    let mut q = quad(0.);
    q.position = [0.; 3];
    // The camera lies inside this volume and the negative X scale reverses winding.
    q.size = [-3., 3.];
    q.particle_type = Some(ParticleType::Decal);
    q.orientation = glam::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2).to_array();
    q.decal = Some(icexiv_renderer::assets::avfx::VfxDecal {
        ring: false, scaling_scale: 1., depth_type: 1, ring_width: 0., ring_fan: 1., scale_z: 3.,
    });
    let render = |samples, owner: &icexiv_renderer::render::prepared::ModelData, decal: Option<&VfxQuad>| {
        let options = ModelSnapshotOptions::new("water receiver")
            .with_camera(0., 0., 3., [0.; 2])
            .with_viewport(64, 64)
            .with_vfx_quads(decal.cloned())
            .with_render_options(icexiv_renderer::render::ModelRenderOptions { msaa_samples: samples, ..Default::default() })
            .with_hdr_scene_capture();
        render_model_snapshot_with_options(options, owner).unwrap().hdr_scene_rgba.unwrap()
    };
    for samples in [1, 4] {
        let before = render(samples, &owner, None);
        let after = render(samples, &owner, Some(&q));
        let mut coverage = [0; 2];
        for (i, (a, b)) in before.iter().zip(&after).enumerate() {
            coverage[usize::from(i % 64 >= 32)] += usize::from(a != b);
        }
        assert_eq!(coverage[0], 0, "dry material received a water decal");
        assert!(coverage[1] > 15, "water decal coverage {coverage:?}");
        if samples == 1 {
            let mut positive = q.clone();
            positive.size[0] = -positive.size[0];
            assert_eq!(after, render(samples, &owner, Some(&positive)), "mirrored volume");
            let mut both = positive.clone();
            both.decal.as_mut().unwrap().depth_type = 2;
            let combined = render(samples, &owner, Some(&both));
            let mut scene = positive;
            scene.decal.as_mut().unwrap().depth_type = 0;
            let ordinary = render(samples, &owner, Some(&scene));
            assert!(ordinary.iter().zip(&before).enumerate().any(|(i, (a,b))| i % 64 < 32 && a != b));
            for (i, pixel) in combined.iter().enumerate() {
                assert_eq!(pixel, if after[i] != before[i] { &after[i] } else { &ordinary[i] }, "combined receiver at {i}");
            }
        }
        let mut unobstructed = owner.clone();
        unobstructed.meshes.pop();
        let all_water = render(samples, &unobstructed, Some(&q));
        assert!(after.iter().zip(all_water).filter(|(a, b)| **a != q.color && *b == q.color).count() > 3,
            "decal leaked onto the opaque surface in front of the water");
    }
}

#[test]
#[ignore = "requires native GPU (XIV_ALLOW_GPU_TESTS=1)"]
fn deferred_decals_change_encoded_albedo_before_model_lighting() {
    use icexiv_renderer::render::{ModelDebugMode, ModelRenderOptions};
    let (mut owner, _, _, _) = particle_scene();
    owner.materials =
        vec![serde_json::from_value(serde_json::json!({
        "slot":0, "materialIndex":0, "name":"receiver", "shaderPackageName":"bg.shpk",
        "fallbackColor":[0.36,0.49,0.64], "diffuseColor":[1.,1.,1.], "specularColor":[0.,0.,0.],
        "emissiveColor":[0.,0.,0.], "roughness":0.7, "metalness":0.4, "renderBackfaces":true
    })).unwrap()];
    for (vertex, xy) in owner.meshes[0]
        .vertices
        .iter_mut()
        .zip([[-1., -1.], [1., -1.], [0., 1.]])
    {
        vertex.position = [xy[0], xy[1], 0.];
    }
    let mut decal = quad(0.);
    decal.particle_type = Some(ParticleType::Decal);
    decal.position = [0.; 3];
    decal.size = [3.; 2];
    decal.orientation = glam::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2).to_array();
    decal.color = [0.2, 0.45, 0.8, 0.5];
    decal.texture1_enabled = true;
    decal.texture_indexes[0] = 0;
    decal.combine_mode_tc1 = [1, 1];
    // A derivative-selected level zero would remove the entire decal.
    let texture = icexiv_renderer::assets::avfx::VfxTextureRgba {
        width: 2, height: 2, rgba: vec![0; 16],
        mips: vec![icexiv_renderer::assets::avfx::VfxTextureMipRgba {
            width: 1, height: 1, rgba: vec![255; 4],
        }],
        ..Default::default()
    };
    decal.draw_mode = icexiv_renderer::assets::avfx::DRAW_MODE_BLEND;
    decal.decal = Some(icexiv_renderer::assets::avfx::VfxDecal {
        ring: false,
        scaling_scale: 1.,
        depth_type: 3,
        ring_width: 0.,
        ring_fan: 1.,
        scale_z: 6.,
    });
    let render = |samples, mode, depth_type| {
        let mut q = decal.clone();
        q.decal.as_mut().unwrap().depth_type = depth_type;
        let options = ModelSnapshotOptions::new("deferred material decal")
            .with_camera(0., 0., 3., [0.; 2])
            .with_viewport(48, 48)
            .with_vfx_quads([q])
            .with_vfx_textures([Some((&texture).into())])
            .with_render_options(ModelRenderOptions {
                msaa_samples: samples,
                debug_mode: mode,
                ..Default::default()
            })
            .with_hdr_scene_capture();
        render_model_snapshot_with_options(options, &owner)
            .unwrap()
            .hdr_scene_rgba
            .unwrap()
    };
    for samples in [1, 4] {
        let index = 24 * 48 + 24;
        let before = render(samples, ModelDebugMode::BaseColor, 4);
        let after = render(samples, ModelDebugMode::BaseColor, 3);
        let expected =
            (0..3).map(|i| (0.5 * before[index][i].sqrt() + 0.5 * decal.color[i]).powi(2));
        for (i, value) in expected.enumerate() {
            assert!(
                (after[index][i] - value).abs() < 0.003,
                "sample count {samples}, base {:?}, projected {:?}, expected {value}",
                before[index],
                after[index]
            );
        }
        assert_ne!(before[index], after[index]);
        if samples == 1 {
            let original = render(samples, ModelDebugMode::MaterialProperties, 4)[index];
            let actual = render(samples, ModelDebugMode::MaterialProperties, 3)[index];
            assert!(
                original[0] > 0.1 && (actual[0] - original[0] * 0.5).abs() < 0.002,
                "material coefficient {original:?} -> {actual:?}"
            );
            assert_eq!(actual[1..], original[1..]);
        }
        assert_eq!(after, render(samples, ModelDebugMode::BaseColor, 5));
        let before_lighting = render(samples, ModelDebugMode::Final, 4);
        let after_lighting = render(samples, ModelDebugMode::Final, 3);
        assert_ne!(before_lighting[index], after_lighting[index]);
        assert_ne!(after_lighting[index], after[index]);
        assert_eq!(before_lighting[0], after_lighting[0]);
    }
}

#[test]
#[ignore = "requires XIV_GAME_DIR, XIV_ALLOW_GPU_TESTS=1 and native wgpu"]
fn retail_deferred_decal_selects_only_the_submitted_main_view_pass() -> anyhow::Result<()> {
    use icexiv_renderer::{
        assets::{
            Resource, SqPackResource,
            avfx::{AvfxFile, AvfxParticleData, VfxPlayback, VfxRuntime, decode_atex_rgba},
        },
        render::{ModelRenderOptions, low_level::VfxTextureInput},
    };

    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let file = AvfxFile::parse(&game.read("vfx/cut/kinact/kinact06290/eff/kinact06290_04.avfx")?)?;
    let textures = file
        .texture_paths
        .iter()
        .map(|path| {
            let raw = game.read(path)?;
            let texture =
                decode_atex_rgba(&raw).ok_or_else(|| anyhow::anyhow!("invalid ATEX {path}"))?;
            Ok(Some(VfxTextureInput::from(&texture)))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let packet = |depth_type| -> anyhow::Result<VfxQuad> {
        let mut file = file.clone();
        let AvfxParticleData::Decal(decal) = &mut file.particles[1].data else {
            anyhow::bail!("expected rectangular decal at Ptcl[1]");
        };
        assert_eq!(decal.ddtt, 3);
        decal.ddtt = depth_type;
        let playback = VfxPlayback::new(VfxRuntime::new(&file));
        let mut quads = Vec::new();
        playback.sample(&mut quads, &mut Vec::new());
        let mut draws = quads.into_iter().filter(|q| q.particle_index == 1);
        let draw = draws
            .next()
            .expect("frame zero produces the material decal");
        assert_eq!(draw.decal.as_ref().unwrap().depth_type, depth_type);
        assert!(draws.next().is_none());
        Ok(draw)
    };
    let original = packet(3)?;
    let mask8 = packet(4)?;
    let both = packet(5)?;
    let (mut receiver, _, _, _) = particle_scene();
    receiver.materials = vec![serde_json::from_value(serde_json::json!({
        "slot":0, "materialIndex":0, "name":"receiver", "shaderPackageName":"bg.shpk",
        "fallbackColor":[0.65,0.55,0.45], "diffuseColor":[1.,1.,1.], "specularColor":[0.,0.,0.],
        "emissiveColor":[0.,0.,0.], "roughness":0.5, "metalness":0.3, "renderBackfaces":true
    }))?];
    let basis = glam::Mat3::from_cols_array_2d(&original.parent_basis)
        * glam::Mat3::from_quat(glam::Quat::from_array(original.orientation));
    let scale = original.size[0].abs().max(0.1) * 1.6;
    for (vertex, [x, z]) in
        receiver.meshes[0]
            .vertices
            .iter_mut()
            .zip([[-1., -1.], [1., -1.], [0., 1.]])
    {
        vertex.position = (glam::Vec3::from(original.position)
            + basis * glam::Vec3::new(x * scale, 0., z * scale))
        .to_array();
        vertex.normal = basis.y_axis.to_array();
    }

    for samples in [1, 4] {
        let render = |quad: Option<&VfxQuad>| -> anyhow::Result<Vec<[f32; 4]>> {
            let options = ModelSnapshotOptions::new("retail material decal")
                .with_camera(0., 1.25, 2.7, [0.; 2])
                .with_viewport(128, 128)
                .with_render_options(ModelRenderOptions {
                    msaa_samples: samples,
                    ..Default::default()
                })
                .with_vfx_textures(textures.clone())
                .with_vfx_quads(quad.into_iter().cloned())
                .with_hdr_scene_capture();
            Ok(render_model_snapshot_with_options(options, &receiver)?
                .hdr_scene_rgba
                .unwrap())
        };
        let empty = render(None)?;
        let material = render(Some(&original))?;
        assert_eq!(render(Some(&mask8))?, empty);
        assert_eq!(render(Some(&both))?, material);
        let changed = material
            .iter()
            .zip(&empty)
            .filter(|(a, b)| (0..3).any(|i| (a[i] - b[i]).abs() > 1. / 1024.))
            .count();
        assert!(changed > 100);
        eprintln!("{samples}x MSAA, DDTT=3 changed {changed} HDR pixels, DDTT=4 changed zero");
    }
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR, XIV_ALLOW_GPU_TESTS=1 and native wgpu"]
fn directional_blur_uses_the_selected_documents_screen_mask() -> anyhow::Result<()> {
    use icexiv_renderer::assets::avfx::{AvfxFile, decode_atex_rgba};
    use icexiv_renderer::assets::vfx::{ModelVfxAttachment, ModelVfxAttachments, ModelVfxData};
    use icexiv_renderer::assets::{Resource, SqPackResource};

    const EFFECT: &str = "vfx/cut/mkdqst/mkdqst00220/eff/mkdqst00220_14a.avfx";
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let file = AvfxFile::parse(&game.read(EFFECT)?)?;
    let textures = file.texture_paths.iter()
        .map(|path| {
            let raw = game.read(path)?;
            Ok(Some(decode_atex_rgba(&raw).ok_or_else(|| anyhow::anyhow!("invalid ATEX {path}"))?))
        })
        .collect::<anyhow::Result<_>>()?;
    let real = ModelVfxData {
        avfx_path: EFFECT.into(), file, textures, ..Default::default()
    };

    let (mut owner, _, _, _) = particle_scene();
    owner.materials = vec![serde_json::from_value(serde_json::json!({
        "slot":0, "materialIndex":0, "name":"checker", "shaderPackageName":"bg.shpk",
        "fallbackColor":[1.,1.,1.], "diffuseColor":[1.,1.,1.], "specularColor":[0.,0.,0.],
        "emissiveColor":[1.,0.2,0.1], "roughness":0.5, "metalness":0., "renderBackfaces":true
    }))?];
    let mesh = &mut owner.meshes[0];
    let vertex = mesh.vertices[0].clone();
    mesh.vertices.clear();
    mesh.indices.clear();
    for x in -8..=8 {
        for y in -6..=6 {
            if (x + y) % 2 == 0 { continue; }
            let start = mesh.vertices.len() as u32;
            for [dx, dy] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                let mut v = vertex.clone();
                v.position = [(x as f32 + dx) * 0.13, (y as f32 + dy) * 0.13, 0.];
                mesh.vertices.push(v);
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
        }
    }

    let mut no_writer = real.clone();
    for emitter in &mut no_writer.file.emitters { emitter.particle_items.clear(); }
    let flat = |value| {
        let mut effect = real.clone();
        let texture = effect.textures[0].as_mut().unwrap();
        texture.rgba.fill(value);
        for mip in &mut texture.mips { mip.rgba.fill(value); }
        effect
    };
    let foreign_writer = |value| {
        let mut writer = flat(value);
        for effect in &mut writer.file.effectors { effect.data = None; }
        writer
    };
    let changed = |a: &[[f32; 4]], b: &[[f32; 4]]| {
        a.iter().zip(b).filter(|(x, y)| (x[0] - y[0]).abs() > 1. / 1024.).count()
    };
    for samples in [1, 4] {
        let render = |effects: &[ModelVfxData]| -> anyhow::Result<Vec<[f32; 4]>> {
            let mut opts = ModelSnapshotOptions::new("directional blur screen mask")
                .with_camera(0., 0., 2.6, [0.; 2])
                .with_viewport(192, 128)
                .with_render_options(icexiv_renderer::render::ModelRenderOptions {
                    msaa_samples: samples, ..Default::default()
                })
                .with_hdr_scene_capture();
            if !effects.is_empty() {
                opts = opts.with_model_vfx(ModelVfxAttachments {
                    attachments: effects.iter().map(|data| ModelVfxAttachment {
                        model_path: "tone-test".into(), data: data.clone(), ..Default::default()
                    }).collect(),
                    ..Default::default()
                }, 1. / 30.);
            }
            Ok(render_model_snapshot_with_options(opts, &owner)?.hdr_scene_rgba.unwrap())
        };
        let background = render(&[])?;
        let empty = render(std::slice::from_ref(&no_writer))?;
        let texture = render(std::slice::from_ref(&real))?;
        let white = render(&[flat(255)])?;
        let other = render(&[real.clone(), foreign_writer(0)])?;
        let fallback = render(&[no_writer.clone(), foreign_writer(255)])?;
        assert_eq!(background, empty);
        assert!(changed(&texture, &empty) > 1000);
        assert!(changed(&texture, &white) > 1000);
        assert_eq!(changed(&texture, &other), 0, "selected and foreign writer");
        assert_eq!(changed(&white, &fallback), 0, "foreign writer without selected geometry");
    }
    Ok(())
}

#[test]
#[ignore = "requires explicit native GPU opt-in"]
fn depth_offset_scales_to_ffxiv_near_and_preserves_untested_overlays() -> anyhow::Result<()> {
    icexiv_renderer::render::test_support::require_gpu_test_opt_in()
        .map_err(anyhow::Error::msg)?;

    // Solid opaque wall at z = 0 spanning [-1, 1] x [-1, 1]; camera sits at +Z looking at origin.
    let (mut owner, _, _, _) = particle_scene();
    owner.materials = vec![serde_json::from_value(serde_json::json!({
        "slot":0, "materialIndex":0, "name":"wall", "shaderPackageName":"bg.shpk",
        "fallbackColor":[0.05,0.05,0.05], "diffuseColor":[0.05,0.05,0.05], "specularColor":[0.,0.,0.],
        "emissiveColor":[0.02,0.02,0.02], "roughness":1.0, "metalness":0., "renderBackfaces":true
    }))?];
    let mesh = &mut owner.meshes[0];
    let v0 = mesh.vertices[0].clone();
    mesh.vertices = [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]]
        .map(|pos| {
            let mut v = v0.clone();
            v.position = pos;
            v
        })
        .to_vec();
    mesh.indices = vec![0, 1, 2, 0, 2, 3];

    let make_particle = |z: f32, depth_test: bool, depth_offset_type: i32, authored_dpof: f32| {
        let mut q = quad(0.0);
        q.position = [0.0, 0.0, z];
        q.size = [0.4, 0.4];
        q.color = [0.1, 1.0, 0.2, 1.0];
        q.depth_test = depth_test;
        q.depth_offset_type = depth_offset_type;
        // Forward-Z convention from prepare_forward_depth: negate authored DpOf.
        q.depth_offset = -authored_dpof;
        q
    };

    for msaa in [1u32, 4u32] {
        let render = |quads: &[VfxQuad]| -> anyhow::Result<[f32; 4]> {
            let mut opts = ModelSnapshotOptions::new("depth offset scaling")
                .with_camera(0.0, 0.0, 2.5, [0.0, 0.0])
                .with_viewport(64, 64)
                .with_render_options(icexiv_renderer::render::ModelRenderOptions {
                    msaa_samples: msaa,
                    ..Default::default()
                })
                .with_hdr_scene_capture();
            if !quads.is_empty() {
                opts = opts.with_vfx_quads(quads.to_vec());
            }
            let img = render_model_snapshot_with_options(opts, &owner)?
                .hdr_scene_rgba
                .unwrap();
            Ok(img[32 * 64 + 32])
        };

        let wall = render(&[])?;
        // 1. DOTy=0 DpOf=+0.04 at z=-0.65 (behind wall): FFXIV shifts by ~0.35m so it stays occluded.
        //    Without the 0.1 near-plane scaling it jumped >1.3m forward and bled through the wall.
        let occluded_doty0 = render(&[make_particle(-0.65, true, 0, 0.04)])?;
        assert!(
            (occluded_doty0[1] - wall[1]).abs() < 0.05,
            "MSAA {msaa}x DOTy=0 DpOf=0.04 behind wall should be occluded: wall={wall:?} got={occluded_doty0:?}"
        );

        // 2. DOTy=1 DpOf=+0.002 at z=-0.65: under FFXIV near=0.1 it shifts ~0.32m and stays
        //    occluded; without near-plane scaling it jumped >1.9m forward through the wall.
        let occluded_doty1 = render(&[make_particle(-0.65, true, 1, 0.002)])?;
        assert!(
            (occluded_doty1[1] - wall[1]).abs() < 0.05,
            "MSAA {msaa}x DOTy=1 DpOf=0.002 behind wall should be occluded: wall={wall:?} got={occluded_doty1:?}"
        );

        // 3. DsDt=false overlay at z=-0.65 MUST still render on top of the wall.
        let overlay = render(&[make_particle(-0.65, false, 0, 0.0)])?;
        assert!(
            overlay[1] - wall[1] > 0.4,
            "MSAA {msaa}x DsDt=false overlay must render over wall: wall={wall:?} got={overlay:?}"
        );

        // 4. Small legitimate Z-bias lift (DpOf=+0.004 at z=-0.015) MUST still lift in front of wall.
        let lifted = render(&[make_particle(-0.015, true, 0, 0.004)])?;
        assert!(
            lifted[1] - wall[1] > 0.4,
            "MSAA {msaa}x small DpOf=+0.004 should still lift in front of wall: wall={wall:?} got={lifted:?}"
        );
    }
    Ok(())
}
