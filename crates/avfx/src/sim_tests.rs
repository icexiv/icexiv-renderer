use super::*;
use crate::parser::{
    AvfxColorCurve, AvfxCurve, AvfxCurve3Axis, AvfxCurveKey, AvfxEffector, AvfxEmitter,
    AvfxFile, AvfxLife, AvfxParticle, AvfxParticleDataLaser, AvfxParticleTexture,
    AvfxScheduler, AvfxSchedulerItem, AvfxTimeline, AvfxTimelineItem, AvfxUvSet,
    ConeEmitterData, EmitterType, ParticleType,
};

fn linear_curve(value: f32) -> AvfxCurve {
    AvfxCurve {
        keys: vec![AvfxCurveKey {
            time: 0,
            interpolation: 1,
            x: 0.0,
            y: 0.0,
            z: value,
        }],
        ..Default::default()
    }
}

#[test]
fn unbound_root_consumes_revised_transform_while_bound_root_stays_at_bind_point() {
    let mut file = AvfxFile::default();
    file.global.revised_position = [2.0, 3.0, 4.0];
    file.global.revised_rotation = [0.0, 0.0, std::f32::consts::FRAC_PI_2];
    file.global.revised_scale = [2.0, 3.0, 4.0];
    let runtime = VfxRuntime::new(&file);

    let root = runtime.bind_base(-1);
    assert_eq!(root.position, [2.0, 3.0, 4.0]);
    // Document +28 has identity basis; +30 carries root revision.
    // +38 computes rounded column lengths, not the authored scale.
    assert_eq!(root.linear, VFX_IDENTITY_BASIS);
    assert_eq!(root.transform_point([1.0, 0.0, 0.0]), [3.0, 3.0, 4.0]);
    for (actual, expected) in root.scale.into_iter().zip([2.0, 3.0, 4.0]) {
        assert!((actual - expected).abs() < 1e-6);
    }
    let position = root.transform_point(root.auxiliary_matrix.transform_point([1.0, 0.0, 0.0]));
    for (actual, expected) in position.into_iter().zip([2.0, 5.0, 4.0]) {
        assert!((actual - expected).abs() < 1e-6);
    }

    let bound = runtime.bind_base(0);
    assert_eq!(bound.position, [0.0, 0.0, 0.0]);
    assert_eq!(bound.scale, [1.0, 1.0, 1.0]);

    file.global.revised_scale = [0.0; 3];
    let zero = VfxRuntime::new(&file).bind_base(-1);
    assert_eq!(zero.scale, [0.0; 3]);
    assert_eq!(zero.auxiliary_matrix.basis, [[0.0; 3]; 3]);
}

#[test]
fn root_revised_color_is_applied_once_to_emitter_color() {
    let emitter = AvfxEmitter::default();
    let animation = EmitterColorAnimation {
        emitter: &emitter,
        emitter_index: 0,
        instance_seed: 0,
        clock: InstanceClock::new(-1.0, 1.0, 0, 0),
        parent: ParentColor::None,
    };
    assert_eq!(animation.at(0.0), [1.0; 4]);
    let mut color = animation.at(0.0);
    color[0] *= 0.5;
    color[1] *= 2.0;
    color[2] *= 3.0;
    assert_eq!(color, [0.5, 2.0, 3.0, 1.0]);
}

fn axis3(x: Option<f32>, y: Option<f32>, z: Option<f32>) -> AvfxCurve3Axis {
    AvfxCurve3Axis {
        axis_connect: 0,
        x: x.map(linear_curve),
        y: y.map(linear_curve),
        z: z.map(linear_curve),
        ..Default::default()
    }
}

fn frame_ramp(start: f32, end: f32, first: i16, last: i16) -> AvfxCurve {
    let mut curve = linear_curve(start);
    curve.keys[0].time = first;
    curve.keys.push(AvfxCurveKey {
        time: last,
        z: end,
        ..curve.keys[0]
    });
    curve
}

fn color_curve(r: f32, g: f32, b: f32, a: f32) -> AvfxColorCurve {
    AvfxColorCurve {
        rgb: Some(AvfxCurve {
            keys: vec![AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: r,
                y: g,
                z: b,
            }],
            ..Default::default()
        }),
        alpha: Some(linear_curve(a)),
        ..Default::default()
    }
}

#[test]
fn runtime_property_evaluators_keep_local_and_total_curve_ages_separate() {
    let mut add = frame_ramp(0.0, 10.0, 0, 10);
    add.post_behavior = crate::parser::BEHAVIOR_ADD;
    let mut repeat = add.clone();
    repeat.post_behavior = crate::parser::BEHAVIOR_REPEAT;
    let ages = CurveAges {
        local: 5.0,
        total: 25.0,
    };
    let curve = AvfxCurve3Axis {
        x: Some(add),
        y: Some(repeat),
        ..Default::default()
    };
    assert_eq!(eval3_seeded_at(&curve, ages, 1.0, 7), [25.0, 5.0, 1.0]);
}

fn quad_particle() -> AvfxParticle {
    AvfxParticle {
        particle_type: Some(ParticleType::Quad),
        raw_particle_type: 8,
        draw_mode: 2,
        rotation_direction_base: 6,
        scale: axis3(Some(0.2), Some(0.2), None),
        color: color_curve(0.5, 0.6, 0.8, 0.9),
        texture_color1: Some(AvfxParticleTexture {
            enabled: true,
            uv_set_index: 0,
            texture_index: -1,
            mask_texture_index: 2,
            texture_list: vec![2],
            ..Default::default()
        }),
        uv_sets: vec![AvfxUvSet {
            calculate_uv: 0,
            scale: Default::default(),
            scroll: Default::default(),
            rotation: Default::default(),
            rotation_random: Default::default(),
        }],
        ..Default::default()
    }
}

// Motion tests using +Y explicitly rotate the client's default +Z cone.
fn upward_cone() -> ConeEmitterData {
    ConeEmitterData {
        rotation: crate::parser::EmitterDataRotation {
            angles: [
                linear_curve(-std::f32::consts::FRAC_PI_2),
                Default::default(),
                Default::default(),
            ],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn fixture_file() -> AvfxFile {
    AvfxFile {
        version: 0x2011_0913,
        schedulers: vec![AvfxScheduler {
            item_count: None,
            items: vec![AvfxSchedulerItem {
                enabled: true,
                start_time: 0,
                timeline_index: 0,
            }],
            triggers: Vec::new(),
        }],
        timelines: vec![AvfxTimeline {
            loop_start: 0,
            loop_end: 0,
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
            clip_count: 0,
            clips: Vec::new(),
        }],
        emitters: vec![AvfxEmitter {
            emitter_type: Some(EmitterType::Cone),
            raw_emitter_type: 1,
            child_limit: 128,
            life: AvfxLife {
                enabled: true,
                value: 30.0,
                value_random: 0.0,
                random_type: 0,
            },
            create_count: linear_curve(2.0),
            create_interval: linear_curve(15.0),
            position: axis3(None, Some(0.5), None),
            data: Some(AvfxEmitterData::Cone(ConeEmitterData {
                inner_size: linear_curve(0.1),
                outer_size: linear_curve(0.5),
                injection_speed: linear_curve(0.03),
                injection_angle: linear_curve(0.0),
                ..Default::default()
            })),
            particle_items: vec![AvfxEmitterItem {
                enabled: true,
                target_index: 0,
                create_time: 0,
                create_count: 3,
                create_probability: 100,
                ..Default::default()
            }],
            ..Default::default()
        }],
        particles: vec![AvfxParticle {
            life: AvfxLife {
                enabled: true,
                value: 30.0,
                value_random: 0.0,
                random_type: 0,
            },
            ..quad_particle()
        }],
        ..Default::default()
    }
}

#[test]
fn parsed_byte_depth_flags_reach_continuous_and_staged_outputs() {
    fn block(name: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut bytes = name.to_vec();
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(payload);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes
    }
    for test in [false, true] {
        for write in [false, true] {
            for soft in [false, true] {
                let bytes = block(
                    b"XFVA",
                    &block(
                        b"lctP",
                        &[
                            block(b"tDsD", &[u8::from(test)]),
                            block(b"wDsD", &[u8::from(write)]),
                            block(b"pSsD", &[u8::from(soft)]),
                        ]
                        .concat(),
                    ),
                );
                let parsed = AvfxFile::parse(&bytes).unwrap();
                let flags = &parsed.particles[0];
                let mut file = fixture_file();
                file.emitters[0].effector_index = -1;
                file.emitters[0].particle_items[0].parameter_link = -1;
                let p = &mut file.particles[0];
                p.collision_type = -1;
                p.depth_test = flags.depth_test;
                p.depth_write = flags.depth_write;
                p.is_soft_particle = flags.is_soft_particle;
                let mut quads = Vec::new();
                let runtime = VfxRuntime::new(&file);
                runtime.sample(0.0, &mut quads);
                assert!(!quads.is_empty());
                assert!(
                    quads
                        .iter()
                        .all(|q| (q.depth_test, q.depth_write, q.soft_particle)
                            == (test, write, soft))
                );
                let mut playback = VfxPlayback::new(runtime);
                assert_eq!(playback.fallback_reason(), None);
                playback.advance(1.0 / 60.0).unwrap();
                playback.sample(&mut quads, &mut Vec::new());
                assert!(!quads.is_empty());
                assert!(
                    quads
                        .iter()
                        .all(|q| (q.depth_test, q.depth_write, q.soft_particle)
                            == (test, write, soft))
                );
            }
        }
    }
}

#[test]
fn laser_sampling_uses_dedicated_geometry_only_for_supported_finite_data() {
    let mut file = fixture_file();
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::Laser);
    particle.rotation_direction_base = 1;
    particle.data = AvfxParticleData::Laser(AvfxParticleDataLaser {
        length: linear_curve(0.75),
        width: linear_curve(0.2),
        ..Default::default()
    });
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(!quads.is_empty());
    assert!(quads.iter().all(|quad| quad.laser.is_some()));

    file.particles[0].rotation_direction_base = 3;
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(quads.is_empty());

    file.particles[0].rotation_direction_base = 1;
    let AvfxParticleData::Laser(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.width.keys[0].z = f32::INFINITY;
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(quads.is_empty());
}

#[test]
fn static_non_edge_polyline_reaches_continuous_geometry() {
    let mut file = fixture_file();
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::Polyline);
    particle.rotation_direction_base = 1;
    particle.data = AvfxParticleData::Polyline(crate::parser::AvfxParticleDataPolyline {
        create_line_type: 0,
        point_count: 6,
        use_edge: false,
        is_local: true,
        point_count_end_distortion: 1,
        length: linear_curve(5.0),
        width: linear_curve(1.0),
        ..Default::default()
    });

    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(!quads.is_empty());
    for quad in &quads {
        let polyline = quad.polyline.as_deref().expect("Polyline must use dedicated geometry");
        assert!(!polyline.use_edge);
        assert!(!polyline.reverse_uv);
        assert_eq!(polyline.point_count, 6);
        assert_eq!(polyline.point_end_distortion(), [0, 255, 255, 255, 255, 0]);
    }

    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.is_spline = true;
    }
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(quads.iter().all(|q| {
        q.polyline.as_deref()
            .is_some_and(|p| !p.reverse_uv && p.uv_span == 1.0)
    }));
    assert!(!quads.is_empty());

    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.is_spline = false;
        data.create_line_type = 1;
    }
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(!quads.is_empty());
    assert!(quads.iter().all(|q| {
        q.polyline.as_deref()
            .is_some_and(|p| p.points().iter().all(|position| *position == q.position))
    }));
}

#[test]
fn line_sampling_uses_dedicated_normal_and_supported_simple_paths() {
    let mut file = fixture_file();
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::Line);
    particle.rotation_direction_base = 1;
    particle.data = AvfxParticleData::Line(crate::parser::AvfxParticleDataLine {
        length: linear_curve(0.75),
        color_begin: color_curve(1.0, 0.5, 0.25, 1.0),
        color_end: color_curve(0.25, 0.5, 1.0, 0.5),
        ..Default::default()
    });
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(!quads.is_empty());
    assert!(quads.iter().all(|quad| quad.line.is_some()));
    let mut normal_at_two = Vec::new();
    VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut normal_at_two);
    let expected_colors: Vec<_> = normal_at_two
        .iter()
        .map(|quad| {
            let line = quad.line.unwrap();
            let quantize = |color: [f32; 4]| {
                color.map(|value| (value * 1000.0).clamp(0.0, 10000.0).trunc() * 0.001)
            };
            (quantize(line.color_begin), quantize(line.color_end))
        })
        .collect();

    let particle = &mut file.particles[0];
    particle.simple_anim_enable = true;
    particle.simple = Some(crate::parser::AvfxParticleSimple {
        create_count: 2,
        create_interval: 1,
        create_interval_count: 1,
        create_interval_life: 10,
        block_num: 1,
        injection_model_index: -1,
        injection_vertex_bind_model_index: -1,
        coord_accuracy: [1.0; 3],
        velocity_min: 0.1,
        velocity_max: 0.1,
        line_length_min: 0.25,
        line_length_max: 0.5,
        colors: [[255; 4]; 4],
        frames: [0, 3, 6, 10],
        ..Default::default()
    });
    VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut quads);
    assert!(!quads.is_empty());
    assert_eq!(quads.len() % 2, 0);
    assert!(quads.iter().all(|quad| quad.line.is_some()));
    for quad in &quads {
        let line = quad.line.unwrap();
        let offset = line.endpoint_offset.unwrap();
        let length = offset.iter().map(|value| value * value).sum::<f32>().sqrt();
        assert!((length - 0.25).abs() < 1.0e-6);
        assert!(expected_colors.contains(&(line.color_begin, line.color_end)));
    }
    let baseline = quads.clone();
    file.particles[0].simple.as_mut().unwrap().coord_gravity = [100.0, -200.0, 300.0];
    VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut quads);
    assert_eq!(quads.len(), baseline.len());
    for (i, (accelerated, normal)) in quads.iter().zip(&baseline).enumerate() {
        let age = if i % 2 == 0 { 2.0 } else { 1.0 };
        for a in 0..3 {
            let offset = [100., -200., 300.][a] * age * age * 0.5;
            assert!((accelerated.position[a] - normal.position[a] - offset).abs() < 0.0001);
        }
    }
    let accelerated = quads.clone();

    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_model_index = 0;
    VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut quads);
    assert_eq!(
        quads, accelerated,
        "unused IJMN must leave the point source unchanged"
    );

    file.particles[0].simple_anim_enable = false;
    file.particles[0].rotation_direction_base = 6;
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(quads.is_empty());

    file.particles[0].rotation_direction_base = 1;
    let AvfxParticleData::Line(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.length.keys[0].z = f32::NAN;
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(quads.is_empty());
}

fn creation_count_fixture(
    children: bool,
    create_time: i32,
    count: i32,
    curve: f32,
) -> AvfxFile {
    let mut file = fixture_file();
    file.emitters[0].life.enabled = false;
    file.emitters[0].create_count = linear_curve(curve);
    file.emitters[0].particle_items[0].create_time = create_time;
    file.emitters[0].particle_items[0].create_count = count;
    if children {
        let mut child = file.emitters[0].clone();
        child.create_count = linear_curve(1.0);
        child.create_interval = linear_curve(1000.0);
        child.particle_items[0].create_time = 1;
        child.particle_items[0].create_count = 1;
        file.emitters.push(child);
        let mut item = file.emitters[0].particle_items.remove(0);
        item.target_index = 1;
        file.emitters[0].emitter_items.push(item);
    }
    file
}

#[test]
fn non_shape_particle_paths_do_not_emit_quad_or_model_geometry() {
    for (raw, particle_type) in [
        (0, Some(ParticleType::Parameter)),
        (7, Some(ParticleType::Reserve0)),
        (14, Some(ParticleType::ModelSkin)),
        (15, Some(ParticleType::Dissolve)),
        (999, Some(ParticleType::Unknown(999))),
        (u32::MAX, Some(ParticleType::Unknown(u32::MAX))),
        (u32::MAX, None),
    ] {
        let mut file = creation_count_fixture(false, 0, 1, 1.0);
        file.particles[0].particle_type = particle_type;
        file.particles[0].raw_particle_type = raw;

        let runtime = VfxRuntime::new(&file);
        let mut quads = Vec::new();
        let mut meshes = Vec::new();
        runtime.sample(0.0, &mut quads);
        runtime.sample_mesh(0.0, &mut meshes);
        assert!(quads.is_empty(), "{particle_type:?}");
        assert!(meshes.is_empty(), "{particle_type:?}");
    }
}

fn assert_rotation(actual: [f32; 4], expected: [f32; 4]) {
    for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
        assert_coordinate(quat_rotate(actual, axis), quat_rotate(expected, axis));
    }
}

fn rotate_axes(mut vector: [f32; 3], angles: [f32; 3], axes: [usize; 3]) -> [f32; 3] {
    for axis in axes {
        let (s, c) = angles[axis].sin_cos();
        let [x, y, z] = vector;
        vector = match axis {
            0 => [x, y * c - z * s, y * s + z * c],
            1 => [x * c + z * s, y, z * c - x * s],
            2 => [x * c - y * s, x * s + y * c, z],
            _ => unreachable!(),
        };
    }
    vector
}

#[test]
fn euler_rotation_orders_match_client_axis_sequences_and_byte_aliases() {
    // 0x14040c1a8 and the three two-axis tables select these products.
    let orders = [
        [0, 1, 2],
        [1, 2, 0],
        [2, 0, 1],
        [0, 2, 1],
        [1, 0, 2],
        [2, 1, 0],
    ];
    for (order, axes) in orders.into_iter().enumerate() {
        for mask in 0..8 {
            let angles = std::array::from_fn(|axis| {
                if mask & (1 << axis) != 0 {
                    [0.43, -0.71, 1.09][axis]
                } else {
                    -0.0
                }
            });
            for vector in [[0.37, -0.52, 0.81], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
                let expected = rotate_axes(vector, angles, axes);
                for alias in [-512, -256, 0, 256, 512] {
                    assert_coordinate(
                        quat_rotate(quat_from_euler(order as i32 + alias, angles), vector),
                        expected,
                    );
                }
            }
        }
    }
}

#[test]
fn euler_unknown_order_keeps_single_axis_but_clears_combined_rotation() {
    for order in [6, 7, 127, 128, 255, -1, -2, i32::MAX] {
        for mask in 0_u32..8 {
            let angles = std::array::from_fn(|axis| {
                if mask & (1 << axis) != 0 {
                    [0.43, -0.71, 1.09][axis]
                } else {
                    -0.0
                }
            });
            for vector in VFX_IDENTITY_BASIS {
                let expected = if mask.count_ones() < 2 {
                    rotate_axes(vector, angles, [0, 1, 2])
                } else {
                    vector
                };
                assert_coordinate(
                    quat_rotate(quat_from_euler(order, angles), vector),
                    expected,
                );
            }
        }
    }
}

#[test]
fn euler_field_width_and_unknown_orders_reach_shape_emitter_and_particle_sampling() {
    for target in 0..3 {
        let mut file = model_emission_fixture(3);
        file.models[0].emit_vertex_numbers = vec![0];
        let configure = |file: &mut AvfxFile, order: i32, angles: [f32; 3]| match target {
            0 => {
                file.emitters[0].rotation_order = order;
                file.emitters[0].rotation =
                    axis3(Some(angles[0]), Some(angles[1]), Some(angles[2]));
            }
            1 => {
                file.particles[0].rotation_order = order;
                file.particles[0].rotation =
                    axis3(Some(angles[0]), Some(angles[1]), Some(angles[2]));
            }
            _ => {
                let Some(AvfxEmitterData::Model(data)) = &mut file.emitters[0].data else {
                    unreachable!()
                };
                data.rotation.order = order;
                data.rotation.angles = angles.map(linear_curve);
            }
        };
        for (actual_order, expected_order, expected_angles) in [
            (257, 1, [0.43, -0.71, 1.09]),
            (-254, 2, [0.43, -0.71, 1.09]),
            (6, 0, [0.0; 3]),
            (-1, 0, [0.0; 3]),
        ] {
            configure(&mut file, actual_order, [0.43, -0.71, 1.09]);
            let mut reference = file.clone();
            configure(&mut reference, expected_order, expected_angles);
            for time in [0.0, 0.4] {
                let mut actual = Vec::new();
                let mut expected = Vec::new();
                VfxRuntime::new(&file).sample(time, &mut actual);
                VfxRuntime::new(&reference).sample(time, &mut expected);
                assert!(!actual.is_empty());
                assert_eq!(
                    actual, expected,
                    "target {target}, order {actual_order}, time {time}"
                );
            }
        }
    }
}

#[test]
fn creation_angles_add_to_particle_euler_without_rotating_shape() {
    let mut file = creation_count_fixture(false, 1, 3, 0.0);
    let angles = [0.17, -0.28, 0.39];
    file.emitters[0].particle_items[0].by_injection_angle = angles;
    file.particles[0].rotation = axis3(Some(0.4), Some(-0.6), Some(0.8));
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(Default::default()),
        ..Default::default()
    });
    for kind in [
        ParticleType::Quad,
        ParticleType::Powder,
        ParticleType::Windmill,
        ParticleType::Model,
        ParticleType::LightModel,
    ] {
        file.particles[0].particle_type = Some(kind);
        file.particles[0].data = match kind {
            ParticleType::Model => AvfxParticleData::Model {
                model_number_random_value: 0,
                model_number_random_type: 0,
                model_number_random_interval: 0,
                fresnel_type: 0,
                directional_light_type: 0,
                point_light_type: 0,
                is_lightning: false,
                is_morph: false,
                model_indexes: vec![0],
                animation_number: None,
                morph: None,
                fresnel_curve: None,
                fresnel_curve_random: None,
                fresnel_rotation: None,
                color_begin: Default::default(),
                color_end: Default::default(),
            },
            ParticleType::LightModel => AvfxParticleData::LightModel { model_index: 0 },
            _ => AvfxParticleData::default(),
        };
        for order in 0..6 {
            file.particles[0].rotation_order = order;
            for facing in [crate::parser::rotation_direction_base::NONE, 5] {
                file.particles[0].rotation_direction_base = facing;
                let mut baseline = file.clone();
                baseline.emitters[0].particle_items[0].by_injection_angle = [0.0; 3];
                for frame in [0.0, 2.0] {
                    let sample = |file: &AvfxFile| {
                        let runtime = VfxRuntime::new(file);
                        let mut quads = Vec::new();
                        let mut meshes = Vec::new();
                        runtime.sample(frame / AVFX_FPS, &mut quads);
                        runtime.sample_mesh(frame / AVFX_FPS, &mut meshes);
                        quads
                            .iter()
                            .map(|q| (q.position, q.orientation))
                            .chain(meshes.iter().map(|m| (m.position, m.orientation)))
                            .collect::<Vec<_>>()
                    };
                    let actual = sample(&file);
                    let expected = sample(&baseline);
                    assert_eq!(actual.len(), 3);
                    for (index, ((position, rotation), (birth, _))) in
                        actual.into_iter().zip(expected).enumerate()
                    {
                        assert_coordinate(position, birth);
                        let euler = std::array::from_fn(|axis| {
                            [0.4, -0.6, 0.8][axis] + angles[axis] * index as f32
                        });
                        let rotation_order =
                            if matches!(kind, ParticleType::Powder | ParticleType::Windmill) {
                                2
                            } else {
                                order
                            };
                        assert_rotation(rotation, quat_from_euler(rotation_order, euler));
                    }
                }
            }
        }
    }
}

#[test]
fn light_model_depth_offset_reaches_mesh_instances() {
    let mut file = creation_count_fixture(false, 0, 1, 1.0);
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(Default::default()),
        ..Default::default()
    });
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::LightModel);
    particle.data = AvfxParticleData::LightModel { model_index: 0 };
    particle.depth_offset = -0.125;

    for offset_type in [0, 1] {
        file.particles[0].depth_offset_type = offset_type;
        let mut meshes = Vec::new();
        VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].depth_offset_type, offset_type);
        assert_eq!(meshes[0].depth_offset, -0.125);
    }
}

#[test]
fn creation_angles_keep_signed_counters_across_dead_history_and_loops() {
    let mut file = creation_count_fixture(false, 0, 1, 3.0);
    file.emitters[0].create_interval = linear_curve(1.0);
    file.emitters[0].loop_start = 2;
    file.emitters[0].loop_end = 7;
    file.emitters[0].particle_items[0].by_injection_angle = [0.0, 0.0, 0.001];
    let mut second = file.emitters[0].particle_items[0];
    second.by_injection_angle[2] = -0.002;
    file.emitters[0].particle_items.push(second);
    file.particles[0].life.value = 0.0;
    let runtime = VfxRuntime::new(&file);
    for frame in [0.0, 1.0, 10923.0, 65536.0, 3_000_000.0, 1.0] {
        let mut quads = Vec::new();
        runtime.sample(frame / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), 6, "frame={frame}");
        for (index, quad) in quads.iter().enumerate() {
            let ordinal = (frame as u64 * 3 + (index % 3) as u64) as i16;
            let angle = if index < 3 { 0.001 } else { -0.002 };
            assert_rotation(
                quad.orientation,
                quat_from_euler(0, [0.0, 0.0, angle * f32::from(ordinal)]),
            );
        }
    }
}

#[test]
fn creation_angles_count_probability_passes_and_varying_batches() {
    for probability in [37, 100] {
        let mut file = creation_count_fixture(false, 0, 1, 2.0);
        file.emitters[0].child_limit = 0;
        file.emitters[0].create_interval = linear_curve(1.0);
        file.emitters[0].create_count = frame_ramp(2.0, 7.0, 0, 20);
        file.emitters[0].particle_items[0].by_injection_angle = [0.0, 0.0, 0.04];
        file.emitters[0].particle_items[0].create_probability = probability;
        file.particles[0].life.enabled = false;
        let mut births = Vec::new();
        VfxRuntime::new(&file).sample_ambient(24.0, &mut |ctx, item, particle| {
            let mut quads = Vec::new();
            VfxRuntime::new(&file).push_quad(ctx, item, particle, &mut quads);
            births.push((ctx.age, quads.into_iter().next().unwrap()));
        });
        assert!(births.len() > 10);
        for (ordinal, (_, quad)) in births.iter().enumerate() {
            assert_rotation(
                quad.orientation,
                quat_from_euler(0, [0.0, 0.0, 0.04 * ordinal as f32]),
            );
        }
        file.particles[0].life.enabled = true;
        file.particles[0].life.value = 1.0;
        let mut actual = Vec::new();
        VfxRuntime::new(&file).sample(24.0 / AVFX_FPS, &mut actual);
        let expected: Vec<_> = births
            .into_iter()
            .filter_map(|(age, q)| (age <= 1.0).then_some(q))
            .enumerate()
            .map(|(order, mut quad)| {
                quad.draw_order = Some(order as u64);
                quad
            })
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(actual, expected);
    }
}

#[test]
fn creation_angles_skip_constant_count_tail_with_its_prefix_counter() {
    let mut file = creation_count_fixture(false, 0, 1, 2.0);
    file.emitters[0].create_interval = linear_curve(1.0);
    file.emitters[0].create_count = frame_ramp(2.0, 5.0, 0, 10);
    file.emitters[0].create_count.keys[1].interpolation = AvfxCurveKey::INTERPOLATION_STEP;
    file.emitters[0].particle_items[0].by_injection_angle = [0.0, 0.0, 0.001];
    file.particles[0].life.value = 0.0;
    let runtime = VfxRuntime::new(&file);
    for frame in [10.0, 3_000_000.0, 20.0] {
        let mut quads = Vec::new();
        runtime.sample(frame / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), 5);
        for (index, quad) in quads.iter().enumerate() {
            let ordinal = (20 + (frame as u64 - 10) * 5 + index as u64) as i16;
            assert_rotation(
                quad.orientation,
                quat_from_euler(0, [0.0, 0.0, 0.001 * f32::from(ordinal)]),
            );
        }
    }
}

#[test]
fn random_count_live_window_keeps_full_history_injection_angles() {
    let mut file = creation_count_fixture(false, 0, 1, 1.0);
    file.emitters[0].child_limit = 0;
    file.emitters[0].create_interval = linear_curve(1.0);
    file.emitters[0].create_count = frame_ramp(1.0, 2.0, 0, 4);
    file.emitters[0].create_count_random = linear_curve(100.0);
    file.emitters[0].create_count_random.random_type = 4;
    file.emitters[0].particle_items[0].by_injection_angle = [0.0, 0.0, 0.001];
    file.particles[0].life.enabled = false;

    let mut history = Vec::new();
    let runtime = VfxRuntime::new(&file);
    runtime.sample_ambient(19.0, &mut |ctx, item, particle| {
        let mut quads = Vec::new();
        runtime.push_quad(ctx, item, particle, &mut quads);
        if ctx.age == 0.0 {
            history.push(quads[0].orientation);
        }
    });
    assert!(history.len() > 2);

    file.particles[0].life.enabled = true;
    file.particles[0].life.value = 0.0;
    let mut visible = Vec::new();
    VfxRuntime::new(&file).sample(19.0 / AVFX_FPS, &mut visible);
    assert_eq!(
        visible
            .iter()
            .map(|quad| quad.orientation)
            .collect::<Vec<_>>(),
        history
    );
}

#[test]
fn creation_angles_are_child_local_and_enter_scalar_inheritance() {
    let mut file = creation_count_fixture(true, 1, 2, 0.0);
    file.emitters[0].data = None;
    let angles = [0.2, -0.3, 0.5];
    file.emitters[0].emitter_items[0].by_injection_angle = angles;
    file.emitters[0].position = Default::default();
    let child = &mut file.emitters[1];
    child.data = None;
    child.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    child.rotation = axis3(Some(0.4), Some(0.6), Some(-0.8));
    child.scale = axis3(Some(2.0), Some(3.0), Some(-1.0));
    child.particle_items[0].parent_influence_coord = 1;
    child.particle_items[0].influence_coord_rot = true;
    file.particles[0].rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    for rotation_order in 0..6 {
        file.emitters[1].rotation_order = rotation_order;
        for order in 0..6 {
            file.emitters[1].coord_compute_order = order;
            for inherit in [false, true] {
                file.emitters[1].particle_items[0].influence_coord_rot = inherit;
                let mut quads = Vec::new();
                VfxRuntime::new(&file).sample(0.0, &mut quads);
                assert_eq!(quads.len(), 2);
                for (index, quad) in quads.iter().enumerate() {
                    let euler = std::array::from_fn(|axis| {
                        [0.4, 0.6, -0.8][axis] + angles[axis] * index as f32
                    });
                    assert_coordinate(
                        quad.position,
                        coordinate_translation(
                            order,
                            [1.0, 2.0, 3.0],
                            quat_from_euler(rotation_order, euler),
                            [2.0, 3.0, -1.0],
                        ),
                    );
                    assert_rotation(
                        quad.orientation,
                        quat_from_euler(
                            file.particles[0].rotation_order,
                            if inherit { euler } else { [0.0; 3] },
                        ),
                    );
                }
            }
        }
    }
}

#[test]
fn timeline_root_ignores_definition_life_for_particles_and_child_births() {
    for children in [false, true] {
        let mut file = creation_count_fixture(children, 0, 1, 1.0);
        file.timelines[0].items[0].end_time = 100;
        file.emitters[0].create_interval = linear_curve(7.0);
        file.emitters[0].position.x = Some(frame_ramp(0.0, 100.0, 0, 100));
        if children {
            file.emitters[1].life.enabled = true;
            file.emitters[1].life.value = 1000.0;
        }
        let baseline = VfxRuntime::new(&file);
        for duration in [5.0, 10.0, 30.0] {
            file.emitters[0].life.enabled = true;
            file.emitters[0].life.value = duration;
            let runtime = VfxRuntime::new(&file);
            for frame in [0.0, 4.0, 7.0, 24.0, 90.0, 7.0] {
                let mut expected = Vec::new();
                let mut actual = Vec::new();
                baseline.sample(frame / AVFX_FPS, &mut expected);
                runtime.sample(frame / AVFX_FPS, &mut actual);
                assert!(!expected.is_empty());
                assert_eq!(
                    actual, expected,
                    "children={children}, Life={duration}, frame={frame}"
                );
            }
        }
    }
}

#[test]
fn timeline_root_keeps_color_components_and_random_state_past_definition_life() {
    let mut file = fixture_file();
    file.emitters[0].create_count = linear_curve(1.0);
    file.emitters[0].life.enabled = false;
    file.emitters[0].scale.x = Some(frame_ramp(1.0, 4.0, 0, 60));
    file.emitters[0].rotation.z = Some(frame_ramp(0.0, 1.0, 0, 60));
    file.emitters[0].color = animated_parent_color();
    file.emitters[0].color.random = [Some(linear_curve(0.4)), None, None, None, None];
    let item = &mut file.emitters[0].particle_items[0];
    item.create_time = 1;
    item.create_count = 1;
    item.parent_influence_color = 2;
    item.parent_influence_coord = 1;
    item.influence_coord_scale = true;
    item.influence_coord_rot = true;
    file.particles[0].life.enabled = false;
    let baseline = VfxRuntime::new(&file);
    file.emitters[0].life.enabled = true;
    file.emitters[0].life.value = 10.0;
    let runtime = VfxRuntime::new(&file);
    for frame in [0.0, 9.0, 10.0, 24.0, 90.0, 9.0] {
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        baseline.sample(frame / AVFX_FPS, &mut expected);
        runtime.sample(frame / AVFX_FPS, &mut actual);
        assert_eq!(expected.len(), 1);
        assert_eq!(actual, expected, "frame={frame}");
    }
}

#[test]
fn creation_trigger_does_not_depend_on_target_lifetime() {
    for children in [false, true] {
        let mut file = creation_count_fixture(children, 1, 1, 1.0);
        file.emitters[0].create_interval = linear_curve(5.0);
        file.particles[0].life.value = 20.0;
        if children {
            file.emitters[1].life.enabled = true;
            file.emitters[1].life.value = 1000.0;
        }
        for (frame, expected) in [(0.0, 1), (15.0, 1), (21.0, 0), (15.0, 1)] {
            let mut count = 0;
            VfxRuntime::new(&file).sample_ambient(frame, &mut |_, _, _| count += 1);
            assert_eq!(
                count, expected,
                "initial: children={children}, frame={frame}"
            );
        }
        file.particles[0].life.enabled = false;
        if children {
            file.emitters[0].emitter_items[0].create_time = 0;
            file.emitters[1].life.enabled = false;
        } else {
            file.emitters[0].particle_items[0].create_time = 0;
        }
        let mut count = 0;
        VfxRuntime::new(&file).sample_ambient(15.0, &mut |_, _, _| count += 1);
        assert_eq!(count, 4, "periodic: children={children}");
    }
}

#[test]
fn creation_trigger_startup_does_not_require_a_positive_interval() {
    for children in [false, true] {
        for create_time in [0, 1] {
            for interval in [0.0, -1.0] {
                let mut file = creation_count_fixture(children, create_time, 1, 1.0);
                file.emitters[0].create_interval = linear_curve(interval);
                for frame in [0.0, 1.0] {
                    let mut count = 0;
                    VfxRuntime::new(&file).sample_ambient(frame, &mut |_, _, _| count += 1);
                    assert_eq!(
                        count, 1,
                        "children={children}, CrTm={create_time}, CrI={interval}"
                    );
                }
            }
        }
    }
}

#[test]
fn creation_trigger_finish_waits_for_emitter_death_and_preserves_particle_tail() {
    let mut file = creation_count_fixture(false, 2, 1, 1.0);
    file.timelines[0].items[0].end_time = 10;
    file.emitters[0].create_interval = linear_curve(5.0);
    file.particles[0].life.value = 20.0;
    for (frame, expected) in [
        (0.0, 0),
        (10.0, 0),
        (11.0, 1),
        (30.0, 1),
        (31.0, 0),
        (11.0, 1),
    ] {
        let mut births = Vec::new();
        VfxRuntime::new(&file)
            .sample_ambient(frame, &mut |ctx, _, _| births.push(frame - ctx.age));
        assert_eq!(births, vec![10.0; expected], "frame={frame}");
    }
    file.timelines[0].items[0].end_time = -1;
    let mut count = 0;
    VfxRuntime::new(&file).sample_ambient(100.0, &mut |_, _, _| count += 1);
    assert_eq!(
        count, 0,
        "an infinite emitter never invokes its finish items"
    );
}

#[test]
fn finite_child_emitter_stops_without_restarting_and_keeps_descendants() {
    let mut file = creation_count_fixture(true, 1, 1, 1.0);
    file.emitters[1].life.enabled = true;
    file.emitters[1].life.value = 10.0;
    file.emitters[1].create_interval = linear_curve(5.0);
    file.emitters[1].particle_items[0].create_time = 0;
    file.particles[0].life.value = 6.0;
    for (frame, expected) in [
        (6.0, vec![0.0, 5.0]),
        (11.0, vec![5.0, 10.0]),
        (16.0, vec![10.0]),
        (17.0, vec![]),
        (6.0, vec![0.0, 5.0]),
    ] {
        let mut births = Vec::new();
        VfxRuntime::new(&file)
            .sample_ambient(frame, &mut |ctx, _, _| births.push(frame - ctx.age));
        assert_eq!(births, expected, "frame={frame}");
    }
}

#[test]
fn child_lifetime_override_scales_creation_animation_and_freezes_at_finish() {
    let mut file = creation_count_fixture(true, 1, 1, 1.0);
    file.emitters[0].data = None;
    let child = &mut file.emitters[1];
    child.life.enabled = true;
    child.life.value = 10.0;
    child.create_interval = linear_curve(5.0);
    child.position.x = Some(frame_ramp(0.0, 10.0, 0, 10));
    child.color = animated_parent_color();
    child.particle_items[0].create_time = 0;
    child.particle_items[0].parent_influence_color = 2;
    let item = &mut file.emitters[0].emitter_items[0];
    item.override_life = true;
    item.override_life_value = 5;
    for (frame, expected) in [
        (4.0, vec![0.0, 2.5]),
        (6.0, vec![0.0, 2.5, 5.0]),
        (4.0, vec![0.0, 2.5]),
    ] {
        let mut births = Vec::new();
        VfxRuntime::new(&file).sample_ambient(frame, &mut |ctx, _, _| {
            births.push(frame - ctx.age);
            let age = (frame * 2.0).min(10.0);
            assert!((ctx.emitter_now.position[0] - age).abs() < 1e-5);
            assert_color(
                ctx.parent_color.apply([1.0; 4], ctx.age),
                [1.0 + age / 10.0, 0.25, 0.5, 0.8],
            );
        });
        assert_eq!(births, expected);
    }
}

#[test]
fn child_curve_loop_preserves_initial_creation_randomness_and_integrated_gravity() {
    let mut file = creation_count_fixture(true, 1, 1, 1.0);
    file.emitters[0].data = None;
    file.particles[0].life.value = 100.0;
    let child = &mut file.emitters[1];
    child.life.enabled = true;
    child.life.value = 10.0;
    child.loop_start = 2;
    child.loop_end = 6;
    child.position.x = Some(frame_ramp(0.0, 12.0, 0, 12));
    child.gravity = linear_curve(2.0);
    child.color = color_curve(1.0, 1.0, 1.0, 1.0);
    child.color.random = [Some(linear_curve(0.4)), None, None, None, None];
    child.particle_items[0].parent_influence_color = 2;
    let mut first_color = None;
    for (frame, age) in [
        (2.0, 2.0),
        (5.0, 5.0),
        (6.0, 2.0),
        (10.0, 2.0),
        (11.0, 3.0),
        (2.0, 2.0),
    ] {
        let mut count = 0;
        VfxRuntime::new(&file).sample_ambient(frame, &mut |ctx, _, _| {
            count += 1;
            assert!((ctx.emitter_now.position[0] - age).abs() < 1e-5);
            assert!((ctx.emitter_now.position[1] - 1.0 - frame * frame).abs() < 1e-5);
            let color = ctx.parent_color.apply([1.0; 4], ctx.age);
            assert_eq!(color, *first_color.get_or_insert(color));
        });
        assert_eq!(count, 1, "frame={frame}");
    }
}

#[test]
fn particle_loop_outlives_nominal_life_without_resetting_motion_or_randomness() {
    let mut file = creation_count_fixture(false, 1, 1, 1.0);
    file.emitters[0].data = None;
    let particle = &mut file.particles[0];
    particle.life.value = 10.0;
    particle.loop_start = 2;
    particle.loop_end = 6;
    particle.position.x = Some(frame_ramp(0.0, 20.0, 0, 20));
    particle.gravity = linear_curve(2.0);
    particle.color.random = [Some(linear_curve(0.4)), None, None, None, None];
    let runtime = VfxRuntime::new(&file);
    let mut first_color = None;
    for (frame, curve_age) in [
        (0.0, 0.0),
        (5.0, 5.0),
        (6.0, 2.0),
        (10.0, 2.0),
        (15.0, 3.0),
        (100.0, 4.0),
        (5.0, 5.0),
    ] {
        let mut quads = Vec::new();
        runtime.sample_ambient(frame, &mut |ctx, item, particle| {
            runtime.push_quad(ctx, item, particle, &mut quads);
        });
        assert_eq!(quads.len(), 1, "frame={frame}");
        assert_eq!(quads[0].position, [curve_age, 0.5 + frame * frame, 0.0]);
        assert_eq!(quads[0].color, *first_color.get_or_insert(quads[0].color));
    }
}

#[test]
fn particle_overrides_have_independent_rates_scaled_loops_and_lifetime_boundaries() {
    let mut file = creation_count_fixture(false, 1, 1, 1.0);
    file.emitters[0].data = None;
    let item = file.emitters[0].particle_items[0];
    file.emitters[0].particle_items = [5, 10, 20]
        .map(|duration| AvfxEmitterItem {
            override_life: true,
            override_life_value: duration,
            ..item
        })
        .to_vec();
    let particle = &mut file.particles[0];
    particle.life.value = 10.0;
    particle.loop_start = 2;
    particle.loop_end = 6;
    particle.position.x = Some(frame_ramp(0.0, 20.0, 0, 20));
    let runtime = VfxRuntime::new(&file);
    // The fast instance reaches Life=10 before its scaled loop end=12.
    // The other instances wrap at real frame 6 and remain alive.
    for (frame, expected) in [
        (4.0, vec![(5, 8.0), (10, 4.0), (20, 2.0)]),
        (5.0, vec![(5, 10.0), (10, 5.0), (20, 2.5)]),
        (5.25, vec![(10, 5.25), (20, 2.625)]),
        (6.0, vec![(10, 2.0), (20, 1.0)]),
        (20.0, vec![(10, 4.0), (20, 2.0)]),
        (4.0, vec![(5, 8.0), (10, 4.0), (20, 2.0)]),
    ] {
        let mut actual = Vec::new();
        runtime.sample_ambient(frame, &mut |ctx, item, particle| {
            let mut quads = Vec::new();
            runtime.push_quad(ctx, item, particle, &mut quads);
            actual.push((item.override_life_value, quads[0].position[0]));
        });
        assert_eq!(actual, expected, "frame={frame}");
    }
}

#[test]
fn particle_inherited_life_uses_parent_nominal_life_before_its_rate() {
    let mut file = creation_count_fixture(true, 1, 1, 1.0);
    file.emitters[0].data = None;
    file.emitters[0].emitter_items[0].override_life = true;
    file.emitters[0].emitter_items[0].override_life_value = 5;
    let child = &mut file.emitters[1];
    child.data = None;
    child.life.enabled = true;
    child.life.value = 10.0;
    child.particle_items[0].inherit_parent_life = true;
    file.particles[0].life.value = 40.0;
    file.particles[0].position.x = Some(frame_ramp(0.0, 40.0, 0, 40));
    let runtime = VfxRuntime::new(&file);
    for (frame, expected) in [
        (0.0, vec![0.0]),
        (4.0, vec![16.0]),
        (6.0, vec![24.0]),
        (10.0, vec![40.0]),
        (10.25, vec![]),
        (4.0, vec![16.0]),
    ] {
        let mut quads = Vec::new();
        runtime.sample_ambient(frame, &mut |ctx, item, particle| {
            runtime.push_quad(ctx, item, particle, &mut quads);
        });
        assert_eq!(
            quads
                .iter()
                .map(|quad| quad.position[0])
                .collect::<Vec<_>>(),
            expected,
            "frame={frame}"
        );
    }
}

#[test]
fn particle_zero_life_is_finite_even_with_positive_override() {
    for (enabled, life, survives) in
        [(true, 0.0, false), (true, -1.0, true), (false, 0.0, true)]
    {
        let mut file = creation_count_fixture(false, 1, 1, 1.0);
        file.particles[0].life.enabled = enabled;
        file.particles[0].life.value = life;
        file.emitters[0].particle_items[0].override_life = true;
        file.emitters[0].particle_items[0].override_life_value = 60;
        assert_eq!(file.particles[0].life_frames(), (!survives).then_some(0.0));
        for frame in [0.0, 0.25, 60.0, 0.0] {
            let mut count = 0;
            VfxRuntime::new(&file).sample_ambient(frame, &mut |_, _, _| count += 1);
            assert_eq!(count, usize::from(frame == 0.0 || survives));
        }
    }
}

#[test]
fn particle_start_frame_separates_animation_motion_and_parent_time() {
    for prewarm in [false, true] {
        for duration in [100, 200] {
            let mut file = creation_count_fixture(false, 1, 1, 1.0);
            file.emitters[0].data = None;
            file.emitters[0].color = animated_parent_color();
            let item = &mut file.emitters[0].particle_items[0];
            item.start_frame = 10;
            item.start_frame_null_update = prewarm;
            item.override_life = true;
            item.override_life_value = duration;
            item.parent_influence_color = 2;
            let particle = &mut file.particles[0];
            particle.life.value = 100.0;
            particle.position.x = Some(frame_ramp(0.0, 100.0, 0, 100));
            particle.gravity = frame_ramp(0.0, 100.0, 0, 100);
            particle.color = color_curve(1.0, 1.0, 1.0, 1.0);
            let runtime = VfxRuntime::new(&file);
            for frame in [0.0_f32, 2.0, 5.0, 2.0] {
                let mut quads = Vec::new();
                runtime.sample_ambient(frame, &mut |ctx, item, particle| {
                    runtime.push_quad(ctx, item, particle, &mut quads);
                });
                assert_eq!(quads.len(), 1, "prewarm={prewarm}, frame={frame}");
                let rate = 100.0 / duration as f32;
                let age = (10.0 + frame) * rate;
                let elapsed = frame * rate;
                let y = if prewarm {
                    age.powi(3) / 6.0
                } else {
                    10.0 * rate * elapsed.powi(2) / 2.0 + elapsed.powi(3) / 6.0
                };
                let x = if !prewarm && frame == 0.0 { 0.0 } else { age };
                for (actual, expected) in quads[0].position.into_iter().zip([x, 0.5 + y, 0.0]) {
                    assert!((actual - expected).abs() < 1e-4, "{actual} != {expected}");
                }
                assert_color(quads[0].color, [1.0 + frame / 10.0, 0.25, 0.5, 0.8]);
            }
        }
    }
}

#[test]
fn emitter_start_frame_prewarms_descendants_only_when_requested() {
    for prewarm in [false, true] {
        let mut file = creation_count_fixture(true, 1, 1, 1.0);
        file.particles[0].life.enabled = false;
        file.emitters[0].data = None;
        let item = &mut file.emitters[0].emitter_items[0];
        item.start_frame = 12;
        item.start_frame_null_update = prewarm;
        let child = &mut file.emitters[1];
        child.data = None;
        child.create_interval = linear_curve(5.0);
        child.particle_items[0].create_time = 0;
        child.position.x = Some(frame_ramp(0.0, 100.0, 0, 100));
        for frame in [0.0, 2.0, 5.0, 0.0] {
            let mut births = Vec::new();
            VfxRuntime::new(&file).sample_ambient(frame, &mut |ctx, _, _| {
                births.push((frame - ctx.age, ctx.emitter.position[0]));
            });
            let expected = if prewarm {
                let mut values = vec![(-12.0, 0.0), (-7.0, 5.0), (-2.0, 10.0)];
                if frame >= 3.0 {
                    // Original linear reader: (15 / 100) * 100 rounds
                    // to 0x41700001; the old f64 shortcut produced 15.
                    values.push((3.0, f32::from_bits(0x41700001)));
                }
                values
            } else if frame >= 5.0 {
                vec![(0.0, 0.0), (5.0, 17.0)]
            } else {
                vec![(0.0, 0.0)]
            };
            assert_eq!(births, expected, "prewarm={prewarm}, frame={frame}");
        }
    }
}

#[test]
fn start_frame_prewarm_freezes_external_parent_and_keeps_descendant_tail() {
    let mut file = creation_count_fixture(true, 1, 1, 1.0);
    file.emitters[0].color = animated_parent_color();
    let item = &mut file.emitters[0].emitter_items[0];
    item.start_frame = 12;
    item.start_frame_null_update = true;
    item.parent_influence_color = 2;
    let child = &mut file.emitters[1];
    child.life.enabled = true;
    child.life.value = 10.0;
    child.color = color_curve(1.0, 1.0, 1.0, 1.0);
    child.particle_items[0].parent_influence_color = 1;
    file.particles[0].color = color_curve(1.0, 1.0, 1.0, 1.0);
    let runtime = VfxRuntime::new(&file);
    for frame in [0.0, 18.0, 18.25, 0.0] {
        let mut quads = Vec::new();
        runtime.sample_ambient(frame, &mut |ctx, item, particle| {
            runtime.push_quad(ctx, item, particle, &mut quads);
        });
        assert_eq!(quads.len(), usize::from(frame <= 18.0));
        for quad in quads {
            assert_color(quad.color, [1.0, 0.25, 0.5, 0.8]);
        }
    }
}

#[test]
fn powder_start_frame_distinguishes_age_assignment_from_child_prewarm() {
    for prewarm in [false, true] {
        let mut file = powder_emission_fixture();
        file.models.clear();
        file.emitters[0].position.x = Some(frame_ramp(0.0, 100.0, 0, 100));
        let item = &mut file.emitters[0].particle_items[0];
        item.start_frame = 12;
        item.start_frame_null_update = prewarm;
        item.parent_influence_coord = 2;
        file.particles[0].position.y = Some(frame_ramp(0.0, 100.0, 0, 100));
        let runtime = VfxRuntime::new(&file);
        for frame in [0.0, 10.0, 0.0] {
            let mut quads = Vec::new();
            runtime.sample_ambient(frame, &mut |ctx, item, particle| {
                runtime.push_quad(ctx, item, particle, &mut quads);
            });
            let expected = match (prewarm, frame == 0.0) {
                (false, true) => vec![[0.0; 3]],
                (false, false) => vec![[0.0; 3], [10.0, 22.0, 0.0]],
                (true, true) => vec![[0.0; 3], [0.0, 10.0, 0.0]],
                (true, false) => vec![[0.0; 3], [0.0, 10.0, 0.0], [8.0, 20.0, 0.0]],
            };
            assert_eq!(
                quads.iter().map(|q| q.position).collect::<Vec<_>>(),
                expected
            );
        }
    }
}

#[test]
fn start_frame_negative_loop_phase_keeps_the_birth_window_conservative() {
    let mut file = creation_count_fixture(false, 1, 1, 1.0);
    file.emitters[0].particle_items[0].start_frame = 12;
    file.particles[0].life.value = 10.0;
    file.particles[0].loop_start = -5;
    file.particles[0].loop_end = 12;
    for (frame, expected) in [(0.0, 1), (12.0, 1), (15.0, 1), (15.25, 0)] {
        let mut count = 0;
        VfxRuntime::new(&file).sample_ambient(frame, &mut |_, _, _| count += 1);
        assert_eq!(count, expected, "frame={frame}");
    }
}

#[test]
fn particle_birth_window_preserves_the_rounded_lifetime_boundary() {
    let mut file = creation_count_fixture(false, 1, 1, 1.0);
    file.particles[0].life.value = 1.0;
    file.emitters[0].particle_items[0].override_life = true;
    file.emitters[0].particle_items[0].override_life_value = 61;
    let finish = 61.0_f32.next_up();
    for (frame, expected) in [(61.0, 1), (finish, 1), (finish.next_up(), 0)] {
        let mut count = 0;
        VfxRuntime::new(&file).sample_ambient(frame, &mut |_, _, _| count += 1);
        assert_eq!(count, expected, "frame={frame}");
    }
}

#[test]
fn start_frame_fast_forward_retains_the_initial_creation_interval() {
    let mut file = creation_count_fixture(true, 1, 1, 1.0);
    file.emitters[0].emitter_items[0].start_frame = 30;
    file.emitters[1].create_interval = frame_ramp(2.0, 5.0, 0, 10);
    file.emitters[1].particle_items[0].create_time = 0;
    file.particles[0].life.value = 4.0;
    // Initialization latches interval 2 before assigning age 30. Later
    // intervals are 5, so creation times are 0, 2, 7, ..., 97.
    for (frame, expected) in [(100.0, vec![97.0]), (6.0, vec![2.0]), (7.0, vec![7.0])] {
        let mut births = Vec::new();
        VfxRuntime::new(&file).sample_ambient(frame, &mut |ctx, _, _| {
            births.push(frame - ctx.age);
        });
        assert_eq!(births, expected, "frame={frame}");
    }
}

#[test]
fn creation_trigger_finish_can_create_child_emitters() {
    let mut file = creation_count_fixture(true, 2, 1, 1.0);
    file.timelines[0].items[0].end_time = 10;
    for (frame, expected) in [(0.0, 0), (10.0, 0), (11.0, 1), (24.0, 1)] {
        let mut count = 0;
        VfxRuntime::new(&file).sample_ambient(frame, &mut |ctx, _, _| {
            count += 1;
            assert_eq!(frame - ctx.age, 10.0);
        });
        assert_eq!(count, expected);
    }
}

#[test]
fn initialization_creation_precedes_periodic_creation_at_startup() {
    let mut file = creation_count_fixture(false, 0, 1, 1.0);
    let mut initial = file.emitters[0].particle_items[0];
    initial.create_time = 1;
    initial.target_index = 1;
    file.particles.push(file.particles[0].clone());
    file.emitters[0].particle_items.push(initial);
    file.emitters[0].child_limit = 1;
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].particle_index, 1);
}

#[test]
fn creation_history_interleaves_items_at_each_periodic_event() {
    for children in [false, true] {
        let mut file = creation_count_fixture(children, 0, 1, 1.0);
        file.particles.push(file.particles[0].clone());
        let mut item = if children {
            file.emitters[1].particle_items[0].target_index = 1;
            file.emitters[0].emitter_items[0]
        } else {
            file.emitters[0].particle_items[0]
        };
        item.target_index = if children { 0 } else { 1 };
        file.emitters[0].particle_items.push(item);
        file.emitters[0].create_interval = linear_curve(10.0);
        let runtime = VfxRuntime::new(&file);
        for frame in [20.0, 10.0, 0.0, 20.0] {
            let mut actual = Vec::new();
            runtime.sample_ambient(frame, &mut |ctx, item, _| {
                actual.push((frame - ctx.age, item.target_index));
            });
            let expected: Vec<_> = (0..=frame as u32 / 10)
                .flat_map(|event| [(event as f32 * 10.0, 0), (event as f32 * 10.0, 1)])
                .collect();
            assert_eq!(actual, expected, "children={children}, frame={frame}");
        }
    }
}

#[test]
fn creation_capacity_respects_event_time_before_item_order() {
    let mut file = creation_count_fixture(false, 0, 1, 1.0);
    file.particles[0].life.enabled = false;
    file.particles.push(file.particles[0].clone());
    let emitter = &mut file.emitters[0];
    emitter.create_interval = linear_curve(10.0);
    emitter.child_limit = 3;
    emitter.particle_items.push(AvfxEmitterItem {
        target_index: 1,
        ..emitter.particle_items[0]
    });
    for frame in [20.0, 1000.0, 20.0] {
        let mut actual = Vec::new();
        VfxRuntime::new(&file).sample_ambient(frame, &mut |ctx, item, _| {
            actual.push((frame - ctx.age, item.target_index));
        });
        assert_eq!(actual, [(0.0, 0), (0.0, 1), (10.0, 0)]);
    }
}

#[test]
fn nonpositive_child_limit_does_not_impose_a_48_instance_limit() {
    for children in [false, true] {
        for limit in [-1, 0, 48, 60] {
            let mut file = creation_count_fixture(children, 1, 60, 1.0);
            file.emitters[0].child_limit = limit;
            let mut quads = Vec::new();
            VfxRuntime::new(&file).sample(0.0, &mut quads);
            assert_eq!(quads.len(), if limit == 48 { 48 } else { 60 });
        }
    }
}

#[test]
fn periodic_creation_ignores_generate_delay_for_both_target_kinds() {
    for children in [false, true] {
        let mut file = creation_count_fixture(children, 0, 1, 1.0);
        file.emitters[0].create_interval = linear_curve(5.0);
        for delay in [-7, 0, 5] {
            for by_one in [false, true] {
                let item = if children {
                    &mut file.emitters[0].emitter_items[0]
                } else {
                    &mut file.emitters[0].particle_items[0]
                };
                item.generate_delay = delay;
                item.generate_delay_by_one = by_one;
                for frame in [0.0, 4.0, 10.0, 4.0] {
                    let mut births = Vec::new();
                    VfxRuntime::new(&file).sample_ambient(frame, &mut |ctx, _, _| {
                        births.push(frame - ctx.age);
                    });
                    let expected: Vec<_> = (0..=frame as u32 / 5)
                        .map(|event| event as f32 * 5.0)
                        .collect();
                    assert_eq!(
                        births, expected,
                        "children={children}, GenD={delay}, bGD={by_one}, frame={frame}"
                    );
                }
            }
        }
    }
}

#[test]
fn positive_initial_delay_with_one_by_one_copy_has_no_creation_path() {
    for children in [false, true] {
        for parameter_link in [-1, 0] {
            let mut file = creation_count_fixture(children, 1, 1, 1.0);
            file.particles[0].life.enabled = false;
            let item = if children {
                &mut file.emitters[0].emitter_items[0]
            } else {
                &mut file.emitters[0].particle_items[0]
            };
            item.generate_delay = 5;
            item.generate_delay_by_one = true;
            item.parameter_link = parameter_link;
            let runtime = VfxRuntime::new(&file);
            for frame in [0.0, 4.0, 5.0, 100.0, 0.0] {
                let mut count = 0;
                runtime.sample_ambient(frame, &mut |_, _, _| count += 1);
                assert_eq!(
                    count, 0,
                    "children={children}, PrLk={parameter_link}, frame={frame}"
                );
            }
        }
    }
}

#[test]
fn positive_finish_delay_requires_an_attachable_helper() {
    for children in [false, true] {
        for (count, parameter_link) in [(1, -1), (1, 0), (3, -1)] {
            for by_one in [false, true] {
                let mut file = creation_count_fixture(children, 2, count, 1.0);
                file.timelines[0].items[0].end_time = 10;
                file.particles[0].life.enabled = false;
                let item = if children {
                    &mut file.emitters[0].emitter_items[0]
                } else {
                    &mut file.emitters[0].particle_items[0]
                };
                item.generate_delay = 5;
                item.generate_delay_by_one = by_one;
                item.parameter_link = parameter_link;
                let runtime = VfxRuntime::new(&file);
                for frame in [0.0, 10.0, 11.0, 15.0, 100.0, 11.0] {
                    let mut actual = 0;
                    runtime.sample_ambient(frame, &mut |_, _, _| actual += 1);
                    assert_eq!(
                        actual, 0,
                        "children={children}, CrCn={count}, PrLk={parameter_link}, bGD={by_one}, frame={frame}"
                    );
                }

                // Immediate finish creation is allowed on the dead parent.
                if children {
                    file.emitters[0].emitter_items[0].generate_delay = 0;
                } else {
                    file.emitters[0].particle_items[0].generate_delay = 0;
                }
                let mut actual = 0;
                VfxRuntime::new(&file).sample_ambient(11.0, &mut |_, _, _| actual += 1);
                assert_eq!(actual, count);
            }
        }
    }
}

#[test]
fn rejected_delay_items_do_not_consume_creation_capacity() {
    for children in [false, true] {
        let mut file = creation_count_fixture(children, 1, 1, 1.0);
        file.particles[0].life.enabled = false;
        file.particles.push(file.particles[0].clone());
        let mut accepted = if children {
            file.emitters[1].particle_items[0].target_index = 1;
            file.emitters[0].emitter_items[0]
        } else {
            file.emitters[0].particle_items[0]
        };
        accepted.create_time = 0;
        accepted.target_index = 0;
        let emitter = &mut file.emitters[0];
        emitter.child_limit = 1;
        emitter.create_interval = linear_curve(1000.0);
        let rejected = if children {
            &mut emitter.emitter_items[0]
        } else {
            emitter.particle_items[0].target_index = 1;
            &mut emitter.particle_items[0]
        };
        rejected.generate_delay = 5;
        rejected.generate_delay_by_one = true;
        emitter.particle_items.push(accepted);
        let runtime = VfxRuntime::new(&file);
        for frame in [0.0, 5.0, 100.0, 0.0] {
            let mut targets = Vec::new();
            runtime.sample_ambient(frame, &mut |_, item, _| targets.push(item.target_index));
            assert_eq!(targets, [0], "children={children}, frame={frame}");
        }
    }
}

#[test]
fn merged_creation_history_preserves_each_items_seed_and_lifetime_window() {
    let mut file = creation_count_fixture(false, 0, 1, 1.0);
    file.emitters[0].create_interval = linear_curve(3.0);
    file.particles[0].life.value = 10.0;
    file.particles[0].life.value_random = 3.0;
    file.particles[0].color.random = [Some(linear_curve(0.3)), None, None, None, None];
    file.particles.push(file.particles[0].clone());
    file.particles[1].life.value = 1.0;
    file.particles[1].life.value_random = 0.5;
    let emitter = &mut file.emitters[0];
    emitter.particle_items.push(AvfxEmitterItem {
        target_index: 1,
        ..emitter.particle_items[0]
    });
    for frame in [0.0, 6.25, 15.0, 100_000.0, 6.25] {
        let sample = |file: &AvfxFile| {
            let runtime = VfxRuntime::new(file);
            let mut quads = Vec::new();
            runtime.sample_ambient(frame, &mut |ctx, item, particle| {
                runtime.push_quad(ctx, item, particle, &mut quads);
            });
            quads
        };
        let combined = sample(&file);
        assert!(!combined.is_empty());
        for target in 0..2 {
            let mut isolated = file.clone();
            isolated.emitters[0].particle_items[1 - target].enabled = false;
            let actual: Vec<_> = combined
                .iter()
                .filter(|q| q.particle_index == target)
                .cloned()
                .collect();
            assert_eq!(actual, sample(&isolated), "target={target}, frame={frame}");
        }
    }
}

#[test]
fn creation_count_selects_curve_or_item_without_multiplication() {
    for children in [false, true] {
        for (mode, curve, count, expected) in [
            (0, 2.9, 3, 2),
            (0, 2.9, 0, 2),
            (0, 2.9, -5, 2),
            (1, 9.0, 3, 3),
            (1, 0.0, 3, 3),
            (1, -1.0, 3, 3),
        ] {
            let file = creation_count_fixture(children, mode, count, curve);
            let mut births = 0;
            VfxRuntime::new(&file).sample_ambient(0.0, &mut |_, _, _| births += 1);
            assert_eq!(
                births, expected,
                "children={children}, mode={mode}, curve={curve}, count={count}"
            );
        }
    }
}

#[test]
fn creation_count_preserves_zero_and_rejects_invalid_float_counts() {
    for children in [false, true] {
        for curve in [
            0.0,
            0.99,
            -0.99,
            -1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            2147483648.0,
        ] {
            let file = creation_count_fixture(children, 0, 7, curve);
            let mut births = 0;
            VfxRuntime::new(&file).sample_ambient(0.0, &mut |_, _, _| births += 1);
            assert_eq!(births, 0, "children={children}, curve={curve}");
        }
        for count in [0, -1, i32::MIN] {
            let file = creation_count_fixture(children, 1, count, 5.0);
            let mut births = 0;
            VfxRuntime::new(&file).sample_ambient(0.0, &mut |_, _, _| births += 1);
            assert_eq!(births, 0, "children={children}, count={count}");
        }
    }
}

#[test]
fn random_count_offsets_keep_zero_baseline_items_in_the_event_stream() {
    let mut file = creation_count_fixture(false, 0, 1, 0.0);
    file.emitters[0].create_count_random = linear_curve(2.0);
    file.emitters[0].create_count_random.random_type = 4;
    let emitter = &file.emitters[0];
    let item = &emitter.particle_items[0];
    assert!(emitter_can_create(emitter, item));
    assert!((0..32).any(|event| {
        emitter_create_count_at_seeded(emitter, item, 0.0, 0.0, event, 0xC2B2) > 0
    }));
    let mut births = 0;
    VfxRuntime::new(&file).sample_ambient(0.0, &mut |_, _, _| births += 1);
    assert!(births > 0);
}

#[test]
fn first_random_creation_count_uses_one_emitter_coefficient() {
    let mut file = creation_count_fixture(false, 0, 1, 0.0);
    file.emitters[0].create_count_random = linear_curve(100.0);
    file.emitters[0].create_count_random.random_type = 1;
    let emitter = &file.emitters[0];
    let item = &emitter.particle_items[0];
    let counts = (0..8)
        .map(|event| emitter_create_count_at_seeded(emitter, item, 0.0, 0.0, event, 0xC2B2))
        .collect::<Vec<_>>();
    assert!(counts.iter().all(|&count| count == counts[0]), "{counts:?}");
    assert_ne!(
        counts[0],
        emitter_create_count_at_seeded(emitter, item, 0.0, 0.0, 0, 0x1234)
    );

    file.emitters[0].create_count_random.random_type = 4;
    let emitter = &file.emitters[0];
    let item = &emitter.particle_items[0];
    let always_counts = (0..8)
        .map(|event| emitter_create_count_at_seeded(emitter, item, 0.0, 0.0, event, 0xC2B2))
        .collect::<Vec<_>>();
    assert!(always_counts.windows(2).any(|pair| pair[0] != pair[1]));
}

#[test]
fn creation_count_zero_histories_are_skipped_before_loop_enumeration() {
    for children in [false, true] {
        for mode in [0, 1, 2, -1, 3] {
            let mut file = creation_count_fixture(children, mode, 0, 0.99);
            file.emitters[0].life.enabled = true;
            file.emitters[0].life.value = 1.0;
            if children {
                file.emitters[1].life.enabled = true;
                file.emitters[1].life.value = 1.0;
            }
            let mut births = 0;
            VfxRuntime::new(&file).sample_ambient(2.0_f32.powi(40), &mut |_, _, _| births += 1);
            assert_eq!(births, 0, "children={children}, mode={mode}");
            file.emitters[0].create_count.keys.clear();
            VfxRuntime::new(&file).sample_ambient(0.0, &mut |_, _, _| births += 1);
            assert_eq!(births, 0);
        }
    }
}

#[test]
fn creation_count_finish_and_unknown_modes_do_not_fall_back_to_curve() {
    let mut file = fixture_file();
    let item = &mut file.emitters[0].particle_items[0];
    item.create_time = 2;
    item.create_count = 4;
    assert_eq!(
        emitter_create_count(&file.emitters[0], &file.emitters[0].particle_items[0], 0.0),
        4
    );
    file.emitters[0].particle_items[0].create_time = 99;
    let mut births = 0;
    VfxRuntime::new(&file).sample_ambient(0.0, &mut |_, _, _| births += 1);
    assert_eq!(births, 0);
}

#[test]
fn creation_count_animated_curve_uses_each_birth_and_keeps_child_limit() {
    for children in [false, true] {
        let mut file = creation_count_fixture(children, 0, 7, 1.99);
        let first = file.emitters[0].create_count.keys[0];
        file.emitters[0].create_count.keys.push(AvfxCurveKey {
            time: 15,
            z: 2.99,
            ..first
        });
        // A finite child currently permits periodic parent creation. The
        // lifecycle rule is audited separately from count selection.
        if children {
            file.emitters[1].life.enabled = true;
            file.emitters[1].life.value = 1000.0;
        }
        let mut births = Vec::new();
        for frame in [15.0, 0.0, 15.0] {
            births.clear();
            VfxRuntime::new(&file)
                .sample_ambient(frame, &mut |ctx, _, _| births.push(frame - ctx.age));
            assert_eq!(
                births,
                if frame == 0.0 {
                    vec![0.0]
                } else {
                    vec![0.0, 15.0, 15.0]
                }
            );
        }
        file.emitters[0].create_count = linear_curve(2147483520.0);
        file.emitters[0].child_limit = 2;
        births.clear();
        VfxRuntime::new(&file).sample_ambient(0.0, &mut |_, _, _| births.push(0.0));
        assert_eq!(births.len(), 2);
    }
}

fn assert_coordinate(actual: [f32; 3], expected: [f32; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 2e-5, "{actual:?} != {expected:?}");
    }
}

fn model_emission_fixture(method: i32) -> AvfxFile {
    let mut file = powder_emission_fixture();
    file.emitters[0].emitter_type = Some(EmitterType::Model);
    file.emitters[0].data = Some(AvfxEmitterData::Model(crate::parser::ModelEmitterData {
        model_index: 0,
        generate_method: method,
        injection_speed: linear_curve(0.5),
        ..Default::default()
    }));
    file.emitters[0].particle_items[0].parent_influence_coord = 0;
    file.models[0].emit_vertices = vec![
        crate::parser::VfxEmitVertex {
            position: [2.0, 0.0, 0.0],
            normal: [0.0, 1.0, 0.0],
            color: [255; 4],
        },
        crate::parser::VfxEmitVertex {
            position: [0.0, 0.0, 3.0],
            normal: [1.0, 0.0, 0.0],
            color: [255; 4],
        },
        crate::parser::VfxEmitVertex {
            position: [0.0, 4.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            color: [255; 4],
        },
    ];
    file.models[0].emit_vertex_numbers = vec![2, 0, 1];
    file.particles[0].particle_type = Some(ParticleType::Quad);
    file.particles[0].simple_anim_enable = false;
    file
}

fn linear_keyframes(keys: &[(i16, f32)]) -> AvfxCurve {
    AvfxCurve {
        keys: keys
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
    }
}

#[test]
fn model_shape_births_distinguish_to_vertex_and_on_vertex_and_follow_vnum() {
    for method in 0..8 {
        let mut file = model_emission_fixture(method);
        // A repeated index proves that random selection also goes through VNum.
        if method % 2 == 0 {
            file.models[0].emit_vertex_numbers = vec![2, 2, 2];
        } else {
            file.emitters[0].create_count = linear_curve(3.0);
        }
        let runtime = VfxRuntime::new(&file);
        let mut birth = Vec::new();
        let mut later = Vec::new();
        runtime.sample(0.0, &mut birth);
        runtime.sample(2.0 / AVFX_FPS, &mut later);
        let indices = if method % 2 == 0 {
            vec![2]
        } else {
            vec![2, 0, 1]
        };
        assert_eq!(birth.len(), indices.len());
        assert_eq!(later.len(), indices.len());
        for ((birth, later), index) in birth.iter().zip(&later).zip(indices) {
            let vertex = file.models[0].emit_vertices[index];
            let on_vertex = method % 4 >= 2;
            let origin = if on_vertex { vertex.position } else { [0.0; 3] };
            let direction = if on_vertex {
                vertex.normal
            } else {
                motion::normalized(vertex.position)
            };
            assert_coordinate(birth.position, origin);
            assert_coordinate(
                later.position,
                std::array::from_fn(|i| origin[i] + direction[i]),
            );
        }
    }
}

#[test]
fn ordered_model_shape_counter_is_shared_across_creation_items() {
    let mut file = model_emission_fixture(3);
    let second = file.emitters[0].particle_items[0];
    file.emitters[0].particle_items.push(second);

    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert_eq!(quads.len(), 2);
    assert_coordinate(quads[0].position, [0.0, 4.0, 0.0]);
    assert_coordinate(quads[1].position, [2.0, 0.0, 0.0]);
}

#[test]
fn ordered_model_shape_counter_includes_retired_births() {
    let mut file = model_emission_fixture(3);
    file.emitters[0].create_interval = linear_curve(1.0);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 0.0,
        ..Default::default()
    };

    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut quads);
    assert_eq!(quads.len(), 1);
    assert_coordinate(quads[0].position, [0.0, 0.0, 3.0]);
}

#[test]
fn ordered_model_shape_counter_recovers_probability_accepted_prefix() {
    let mut full = model_emission_fixture(3);
    full.emitters[0].create_interval = linear_curve(1.0);
    full.emitters[0].particle_items[0].create_probability = 50;
    if let Some(AvfxEmitterData::Model(data)) = &mut full.emitters[0].data {
        data.injection_speed = linear_curve(0.0);
    }
    full.particles[0].life = AvfxLife {
        enabled: true,
        value: 100.0,
        ..Default::default()
    };
    let mut current = full.clone();
    current.particles[0].life.value = 0.0;

    let full = VfxRuntime::new(&full);
    let current = VfxRuntime::new(&current);
    let mut checked = false;
    for frame in 1..30 {
        let time = frame as f32 / AVFX_FPS;
        let mut history = Vec::new();
        let mut visible = Vec::new();
        full.sample(time, &mut history);
        current.sample(time, &mut visible);
        if visible.is_empty() || history.len() < 2 || visible[0].position == [0.0, 4.0, 0.0] {
            continue;
        }
        assert_eq!(visible.len(), 1);
        assert_coordinate(visible[0].position, history.last().unwrap().position);
        checked = true;
        break;
    }
    assert!(checked, "fixture did not expose an accepted nonzero prefix");
}

#[test]
fn model_injection_angles_replace_normals_only_for_enabled_on_vertex() {
    let angles = [0.31_f32, -0.47, 0.59];
    // Independent XYZ rotation of +Z, followed by shape Rz(90),
    // parent scale (-2, 3, 0.5), then parent Ry(90).
    let (sx, cx) = angles[0].sin_cos();
    let (sy, cy) = angles[1].sin_cos();
    let (sz, cz) = angles[2].sin_cos();
    let custom = [cx * sy * cz + sx * sz, cx * sy * sz - sx * cz, cx * cy];
    let transformed = [0.5 * custom[2], 3.0 * custom[0], -2.0 * custom[1]];
    let norm = transformed.iter().map(|v| v * v).sum::<f32>().sqrt();
    for children in [false, true] {
        for method in 0..8 {
            for enabled in [false, true] {
                let mut file = model_emission_fixture(method);
                file.models[0].emit_vertex_numbers = vec![0];
                let emitter = &mut file.emitters[0];
                emitter.any_direction = enabled;
                emitter.rotation_order = 5;
                emitter.injection_angle = angles.map(linear_curve);
                emitter.scale = axis3(Some(-2.0), Some(3.0), Some(0.5));
                emitter.rotation = axis3(None, Some(std::f32::consts::FRAC_PI_2), None);
                let Some(AvfxEmitterData::Model(data)) = &mut emitter.data else {
                    unreachable!()
                };
                data.rotation.angles[2] = linear_curve(std::f32::consts::FRAC_PI_2);
                if children {
                    let mut item = emitter.particle_items.remove(0);
                    item.target_index = 1;
                    emitter.emitter_items.push(item);
                    file.emitters.push(AvfxEmitter {
                        emitter_type: Some(EmitterType::Point),
                        particle_items: vec![AvfxEmitterItem {
                            enabled: true,
                            target_index: 0,
                            create_time: 1,
                            create_count: 1,
                            create_probability: 100,
                            parent_influence_coord: 2,
                            parameter_link: -1,
                            ..Default::default()
                        }],
                        ..Default::default()
                    });
                }
                let on_vertex = method % 4 >= 2;
                let origin = if on_vertex { [0.0, 6.0, 0.0] } else { [0.0; 3] };
                let direction = if on_vertex && enabled {
                    transformed.map(|v| v / norm)
                } else if on_vertex {
                    [0.0, 0.0, -1.0]
                } else {
                    [0.0, 1.0, 0.0]
                };
                for frame in [2.0, 0.0, 2.0] {
                    let mut out = Vec::new();
                    VfxRuntime::new(&file).sample(frame / AVFX_FPS, &mut out);
                    assert_eq!(out.len(), 1);
                    assert_coordinate(
                        out[0].position,
                        std::array::from_fn(|i| origin[i] + frame * 0.5 * direction[i]),
                    );
                }
            }
        }
    }
}

#[test]
fn model_injection_random_angles_share_first_and_redraw_always_at_birth() {
    for mode in [1, 4] {
        let mut file = model_emission_fixture(3);
        file.models[0].emit_vertex_numbers = vec![0];
        let emitter = &mut file.emitters[0];
        emitter.any_direction = true;
        emitter.create_count = linear_curve(8.0);
        emitter.create_interval = linear_curve(10.0);
        emitter.injection_angle_random[0] = AvfxCurve {
            random_type: mode,
            ..linear_keyframes(&[(0, 0.4), (10, 0.8)])
        };
        let mut out = Vec::new();
        VfxRuntime::new(&file).sample(12.0 / AVFX_FPS, &mut out);
        assert_eq!(out.len(), 16);
        let coefficients: Vec<_> = out
            .iter()
            .enumerate()
            .map(|(i, q)| {
                assert!((q.position[0] - 2.0).abs() < 1e-5);
                let amplitude = if i < 8 { 0.4 } else { 0.8 };
                (-q.position[1]).atan2(q.position[2]) / amplitude
            })
            .collect();
        assert!(coefficients.iter().all(|c| (0.0..=1.00001).contains(c)));
        if mode == 1 {
            assert!(
                coefficients
                    .iter()
                    .all(|c| (c - coefficients[0]).abs() < 1e-5)
            );
        } else {
            assert!(
                coefficients[..8]
                    .windows(2)
                    .any(|c| (c[0] - c[1]).abs() > 1e-4)
            );
        }
    }
}

#[test]
fn model_random_speed_uses_client_modes_and_birth_amplitudes() {
    for children in [false, true] {
        for mode in 0..8 {
            for amplitude_sign in [-1.0, 1.0] {
                let mut file = model_emission_fixture(3);
                file.models[0].emit_vertex_numbers = vec![0];
                let emitter = &mut file.emitters[0];
                emitter.create_count = linear_curve(8.0);
                emitter.create_interval = linear_curve(10.0);
                let Some(AvfxEmitterData::Model(data)) = &mut emitter.data else {
                    unreachable!()
                };
                data.injection_speed = linear_keyframes(&[(0, 0.5), (10, -0.5)]);
                data.injection_speed_random = AvfxCurve {
                    random_type: mode | 8,
                    ..linear_keyframes(&[(0, amplitude_sign), (10, 2.0 * amplitude_sign)])
                };
                if children {
                    let mut item = emitter.particle_items.remove(0);
                    item.target_index = 1;
                    emitter.emitter_items.push(item);
                    file.emitters.push(AvfxEmitter {
                        emitter_type: Some(EmitterType::Point),
                        particle_items: vec![AvfxEmitterItem {
                            enabled: true,
                            target_index: 0,
                            create_time: 1,
                            create_count: 1,
                            create_probability: 100,
                            parent_influence_coord: 2,
                            parameter_link: -1,
                            ..Default::default()
                        }],
                        ..Default::default()
                    });
                }
                let mut out = Vec::new();
                VfxRuntime::new(&file).sample(12.0 / AVFX_FPS, &mut out);
                assert_eq!(out.len(), 16);
                let coefficients: Vec<_> = out
                    .iter()
                    .enumerate()
                    .map(|(i, quad)| {
                        assert!((quad.position[0] - 2.0).abs() < 1e-5);
                        assert!(quad.position[2].abs() < 1e-5);
                        let (age, base, amplitude) = if i < 8 {
                            (12.0, 0.5, amplitude_sign)
                        } else {
                            (2.0, -0.5, 2.0 * amplitude_sign)
                        };
                        (quad.position[1] / age - base) / amplitude
                    })
                    .collect();
                if matches!(mode, 3..=5) {
                    let (low, high) = match mode {
                        3 => (-1.0, 1.0),
                        4 => (0.0, 1.0),
                        _ => (-1.0, 0.0),
                    };
                    assert!(
                        coefficients
                            .iter()
                            .all(|v| *v >= low - 1e-5 && *v <= high + 1e-5)
                    );
                    assert!(
                        coefficients[..8]
                            .windows(2)
                            .any(|v| (v[0] - v[1]).abs() > 1e-4)
                    );
                } else {
                    // Model's constructor initializes the speed First byte to zero.
                    assert!(coefficients.iter().all(|v| v.abs() < 1e-5));
                }
            }
        }
    }
}

#[test]
fn model_birth_rotation_redraws_always_and_keeps_position_normal_coherent() {
    for mode in [1, 4] {
        let mut file = model_emission_fixture(3);
        file.models[0].emit_vertex_numbers = vec![0];
        file.emitters[0].create_count = linear_curve(8.0);
        let Some(AvfxEmitterData::Model(data)) = &mut file.emitters[0].data else {
            unreachable!()
        };
        data.rotation.angles_random[2] = AvfxCurve {
            random_type: mode,
            ..linear_curve(0.8)
        };
        let runtime = VfxRuntime::new(&file);
        let mut birth = Vec::new();
        let mut later = Vec::new();
        runtime.sample(0.0, &mut birth);
        runtime.sample(2.0 / AVFX_FPS, &mut later);
        assert_eq!(birth.len(), 8);
        assert_eq!(later.len(), 8);
        for (a, b) in birth.iter().zip(&later) {
            let [x, y, z] = a.position;
            assert!((x.hypot(y) - 2.0).abs() < 1e-5);
            assert!(z.abs() < 1e-5);
            assert_coordinate(b.position, [x - y * 0.5, y + x * 0.5, 0.0]);
        }
        let varies = birth
            .windows(2)
            .any(|v| (v[0].position[1] - v[1].position[1]).abs() > 1e-4);
        assert_eq!(varies, mode == 4);
    }
}

#[test]
fn model_shape_fields_use_client_byte_widths() {
    for method in 0..8 {
        let mut file = model_emission_fixture(method);
        file.models[0].emit_vertex_numbers = vec![0];
        let Some(AvfxEmitterData::Model(data)) = &mut file.emitters[0].data else {
            unreachable!()
        };
        data.rotation.angles = [0.3, -0.7, 1.1].map(linear_curve);
        let mut reference = Vec::new();
        VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut reference);
        assert_eq!(reference.len(), 1);
        for high_bits in [256, -256] {
            let mut alias = file.clone();
            let Some(AvfxEmitterData::Model(data)) = &mut alias.emitters[0].data else {
                unreachable!()
            };
            data.model_index += high_bits;
            data.generate_method += high_bits;
            data.rotation.order += high_bits;
            let mut actual = Vec::new();
            VfxRuntime::new(&alias).sample(2.0 / AVFX_FPS, &mut actual);
            assert_eq!(actual, reference);
        }
    }
}

#[test]
fn model_random_births_evaluate_speed_then_angles_then_low16_vertex_selection() {
    for method in [0, 2, 4, 6] {
        let mut file = model_emission_fixture(method);
        let Some(AvfxEmitterData::Model(data)) = &mut file.emitters[0].data else {
            unreachable!()
        };
        data.injection_speed_random = AvfxCurve {
            random_type: 4,
            ..linear_curve(1.0)
        };
        data.rotation.angles_random[2] = AvfxCurve {
            random_type: 4,
            ..linear_curve(0.8)
        };
        let runtime = VfxRuntime::new(&file);
        let mut calls = 0;
        runtime.sample_ambient(0.0, &mut |ctx, _, _| {
            calls += 1;
            for seed in 0..16 {
                let mut draws = SplitMix64::seeded(seed, 0, 0, 0);
                let speed = 0.5 + f32::from(draws.next_u64() as u16) / 65535.0;
                let angle = 0.8 * f32::from(draws.next_u64() as u16) / 65535.0;
                let ordinal = 3 * usize::from(draws.next_u64() as u16) / 65536;
                let vertex = file.models[0].emit_vertices[[2, 0, 1][ordinal]];
                let (s, c) = angle.sin_cos();
                let rotate = |[x, y, z]: [f32; 3]| [c * x - s * y, s * x + c * y, z];
                let mut rng = SplitMix64::seeded(seed, 0, 0, 0);
                let (position, direction, actual_speed, _) = runtime
                    .sample_spawn_shape(ctx.emitter_animation, 0.0, 0, &mut rng)
                    .unwrap();
                assert!((actual_speed - speed).abs() < 1e-6);
                if method & 2 == 0 {
                    assert_coordinate(position, [0.0; 3]);
                    assert_coordinate(direction, rotate(vertex.position));
                } else {
                    assert_coordinate(position, rotate(vertex.position));
                    assert_coordinate(direction, rotate(vertex.normal));
                }
            }
        });
        assert_eq!(calls, 1);
    }
}

#[test]
fn model_shape_optional_binding_uses_current_shape_and_parent_without_rewinding() {
    for method in [1, 3, 5, 7] {
        for follow in [false, true] {
            for scale in [[2.0, 3.0, 4.0], [-2.0, 3.0, 4.0], [0.0, 3.0, 4.0]] {
                let mut file = model_emission_fixture(method);
                file.models[0].emit_vertex_numbers = vec![0];
                let emitter = &mut file.emitters[0];
                emitter.position = axis3(Some(1.0), Some(2.0), Some(3.0));
                emitter.position.x = Some(linear_keyframes(&[(0, 1.0), (20, 5.0)]));
                emitter.scale = axis3(Some(scale[0]), Some(scale[1]), Some(scale[2]));
                let AvfxEmitterData::Model(data) = emitter.data.as_mut().unwrap() else {
                    unreachable!()
                };
                data.injection_speed = linear_curve(0.0);
                data.rotation.angles[2] =
                    linear_keyframes(&[(0, 0.0), (20, std::f32::consts::FRAC_PI_2)]);
                let item = &mut emitter.particle_items[0];
                item.parent_influence_coord = 1;
                item.influence_coord_pos = follow;
                file.particles[0].loop_start = 0;
                file.particles[0].loop_end = 4;
                let runtime = VfxRuntime::new(&file);
                for frame in [20.0, 0.0, 10.0, 20.0] {
                    let mut quads = Vec::new();
                    runtime.sample(frame / AVFX_FPS, &mut quads);
                    assert_eq!(quads.len(), 1);
                    let age = if follow { frame } else { 0.0 };
                    let angle = age / 20.0 * std::f32::consts::FRAC_PI_2;
                    let on_vertex = method % 4 == 3;
                    let expected = [
                        1.0 + age / 5.0
                            + if on_vertex {
                                2.0 * angle.cos() * scale[0]
                            } else {
                                0.0
                            },
                        2.0 + if on_vertex {
                            2.0 * angle.sin() * scale[1]
                        } else {
                            0.0
                        },
                        3.0,
                    ];
                    assert_coordinate(quads[0].position, expected);
                }
            }
        }
    }
}

#[test]
fn model_shape_invalid_vertex_selection_does_not_fabricate_births() {
    for numbers in [vec![], vec![-1], vec![3], vec![i16::MIN]] {
        let mut file = model_emission_fixture(3);
        file.models[0].emit_vertex_numbers = numbers;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert!(quads.is_empty());
    }
}

#[test]
fn model_shape_rotation_precedes_nonuniform_parent_for_positions_and_normals() {
    let angles = [0.3_f32, -0.7, 1.1];
    let orders = [
        [0, 1, 2],
        [1, 2, 0],
        [2, 0, 1],
        [0, 2, 1],
        [1, 0, 2],
        [2, 1, 0],
    ];
    for (order, axes) in orders.into_iter().enumerate() {
        let mut file = model_emission_fixture(3);
        file.models[0].emit_vertex_numbers = vec![0];
        file.models[0].emit_vertices[0].position = [2.0, 3.0, 4.0];
        file.models[0].emit_vertices[0].normal = [1.0, 2.0, 3.0];
        file.models[0].draw = Some(Default::default());
        let emitter = &mut file.emitters[0];
        emitter.scale = axis3(Some(-2.0), Some(3.0), Some(0.5));
        emitter.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
        let AvfxEmitterData::Model(data) = emitter.data.as_mut().unwrap() else {
            unreachable!()
        };
        data.rotation.order = order as i32;
        data.rotation.angles = angles.map(linear_curve);
        let reference = |mut point: [f32; 3]| {
            for axis in axes {
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                let (sin, cos) = angles[axis].sin_cos();
                let (x, y) = (point[a], point[b]);
                point[a] = cos * x - sin * y;
                point[b] = sin * x + cos * y;
            }
            [-3.0 * point[1], -2.0 * point[0], 0.5 * point[2]]
        };
        let origin = reference([2.0, 3.0, 4.0]);
        let normal = reference([1.0, 2.0, 3.0]);
        let length = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
        let expected = std::array::from_fn(|i| origin[i] + normal[i] / length);
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), 1);
        assert_coordinate(quads[0].position, expected);
        file.particles[0].particle_type = Some(ParticleType::LightModel);
        file.particles[0].data = AvfxParticleData::LightModel { model_index: 0 };
        let mut meshes = Vec::new();
        VfxRuntime::new(&file).sample_mesh(2.0 / AVFX_FPS, &mut meshes);
        assert_eq!(meshes.len(), 1);
        assert_coordinate(meshes[0].position, expected);
    }
}

#[test]
fn model_shape_random_rotation_is_shared_and_stable_between_birth_and_binding() {
    let mut file = model_emission_fixture(3);
    file.models[0].emit_vertex_numbers = vec![0];
    let emitter = &mut file.emitters[0];
    emitter.create_count = linear_curve(3.0);
    emitter.particle_items[0].parent_influence_coord = 1;
    let AvfxEmitterData::Model(data) = emitter.data.as_mut().unwrap() else {
        unreachable!()
    };
    data.injection_speed = linear_curve(0.0);
    data.rotation.angles = [0.3, 0.5, 0.8].map(linear_curve);
    data.rotation.angles_random = [0.6, 0.9, 0.4].map(linear_curve);
    file.particles[0].loop_end = 4;
    let mut reference = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut reference);
    assert_eq!(reference.len(), 3);
    assert_ne!(reference[0].position, [2.0, 0.0, 0.0]);
    for follow in [true, false] {
        file.emitters[0].particle_items[0].influence_coord_pos = follow;
        let runtime = VfxRuntime::new(&file);
        for frame in [20.0, 0.0, 5.0, 20.0] {
            let mut quads = Vec::new();
            runtime.sample(frame / AVFX_FPS, &mut quads);
            assert_eq!(quads.len(), 3);
            for quad in quads {
                assert_coordinate(quad.position, reference[0].position);
            }
        }
    }
}

#[test]
fn model_shape_binding_for_powder_uses_each_child_birth_time() {
    let mut file = model_emission_fixture(3);
    file.models[0].emit_vertex_numbers = vec![0];
    let emitter = &mut file.emitters[0];
    emitter.position.x = Some(linear_keyframes(&[(0, 0.0), (20, 4.0)]));
    emitter.particle_items[0].parent_influence_coord = 1;
    emitter.particle_items[0].influence_coord_pos = true;
    let AvfxEmitterData::Model(data) = emitter.data.as_mut().unwrap() else {
        unreachable!()
    };
    data.injection_speed = linear_curve(0.0);
    data.rotation.angles[2] = linear_keyframes(&[(0, 0.0), (20, std::f32::consts::FRAC_PI_2)]);
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::Powder);
    particle.simple_anim_enable = true;
    particle.loop_end = 4;
    particle.simple.as_mut().unwrap().injection_model_index = -1;
    let runtime = VfxRuntime::new(&file);
    for frame in [30.0, 20.0, 0.0, 30.0] {
        let mut quads = Vec::new();
        runtime.sample(frame / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), if frame == 0.0 { 1 } else { 3 });
        for (i, quad) in quads.into_iter().enumerate() {
            let age = i as f32 * 10.0;
            let angle = age / 20.0 * std::f32::consts::FRAC_PI_2;
            assert_coordinate(
                quad.position,
                [age / 5.0 + 2.0 * angle.cos(), 2.0 * angle.sin(), 0.0],
            );
        }
    }
}

#[test]
fn normalized_coordinate_modes_match_without_scene_ground_queries() {
    let mut file = powder_emission_fixture();
    file.emitters[0].rotation = axis3(Some(0.7), Some(-0.4), Some(0.9));
    file.emitters[0].scale = axis3(Some(-2.0), Some(3.0), Some(0.0));
    file.emitters[0].position = axis3(Some(2.0), Some(-3.0), Some(4.0));
    file.emitters[0].particle_items[0].influence_coord_rot = true;
    file.emitters[0].particle_items[0].influence_coord_pos = true;
    file.particles[0].simple_anim_enable = false;
    file.particles[0].position = axis3(Some(0.2), Some(0.3), Some(0.4));
    for kind in [
        ParticleType::Quad,
        ParticleType::Powder,
        ParticleType::Windmill,
    ] {
        file.particles[0].particle_type = Some(kind);
        for (alias, mode) in [(4, 2), (5, 3), (6, 0), (7, 1), (9, 8)] {
            file.emitters[0].particle_items[0].parent_influence_coord = alias;
            let mut actual = Vec::new();
            VfxRuntime::new(&file).sample(0.5, &mut actual);
            file.emitters[0].particle_items[0].parent_influence_coord = mode;
            let mut expected = Vec::new();
            VfxRuntime::new(&file).sample(0.5, &mut expected);
            assert!(!actual.is_empty());
            assert_eq!(actual, expected, "{kind:?}: {alias} -> {mode}");
        }
    }
}

#[test]
fn optional_inheritance_billboards_use_parent_z_and_scalar_scale() {
    let mut file = powder_emission_fixture();
    file.emitters[0].rotation = axis3(Some(0.7), Some(-0.4), Some(0.9));
    file.emitters[0].scale = axis3(Some(-2.0), Some(3.0), Some(0.0));
    let item = &mut file.emitters[0].particle_items[0];
    item.parent_influence_coord = 1;
    item.influence_coord_rot = true;
    item.influence_coord_scale = true;
    let particle = &mut file.particles[0];
    particle.simple_anim_enable = false;
    particle.particle_type = Some(ParticleType::Quad);
    particle.rotation = axis3(Some(0.2), Some(0.3), Some(0.4));
    for facing in [5, 6, 9] {
        file.particles[0].rotation_direction_base = facing;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert_eq!(quads.len(), 1);
        assert_eq!(quads[0].size, [-1.0, 1.5]);
        assert_eq!(quads[0].parent_basis, VFX_IDENTITY_BASIS);
        for axis in VFX_IDENTITY_BASIS {
            assert_coordinate(
                quat_rotate(quads[0].orientation, axis),
                quat_rotate(quat_from_euler(0, [0.2, 0.3, 1.3]), axis),
            );
        }
    }
}

#[test]
fn optional_inheritance_disables_components_and_adds_euler_before_rotation() {
    let mut file = powder_emission_fixture();
    file.models[0].draw = Some(Default::default());
    file.emitters[0].rotation = axis3(Some(0.7), Some(-0.4), Some(0.9));
    file.emitters[0].scale = axis3(Some(-2.0), Some(3.0), Some(0.0));
    file.emitters[0].particle_items[0].parent_influence_coord = 1;
    let particle = &mut file.particles[0];
    particle.simple_anim_enable = false;
    particle.particle_type = Some(ParticleType::LightModel);
    particle.data = AvfxParticleData::LightModel { model_index: 0 };
    particle.rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    particle.rotation = axis3(Some(-0.2), Some(0.6), Some(0.3));
    particle.scale = axis3(Some(0.5), Some(2.0), Some(4.0));
    for rotate in [false, true] {
        for scale in [false, true] {
            for order in 0..6 {
                file.emitters[0].particle_items[0].influence_coord_rot = rotate;
                file.emitters[0].particle_items[0].influence_coord_scale = scale;
                file.particles[0].rotation_order = order;
                let mut meshes = Vec::new();
                VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
                assert_eq!(meshes.len(), 1);
                let mesh = &meshes[0];
                let expected_rotation = quat_from_euler(
                    order,
                    if rotate {
                        [0.5, 0.2, 1.2]
                    } else {
                        [-0.2, 0.6, 0.3]
                    },
                );
                let expected_scale = if scale {
                    [-1.0, 6.0, 0.0]
                } else {
                    [0.5, 2.0, 4.0]
                };
                for axis in 0..3 {
                    let mut vertex = [0.0; 3];
                    vertex[axis] = mesh.scale[axis];
                    let actual = basis_transform(
                        mesh.parent_basis,
                        quat_rotate(mesh.orientation, vertex),
                    );
                    vertex[axis] = expected_scale[axis];
                    assert_coordinate(actual, quat_rotate(expected_rotation, vertex));
                }
            }
        }
    }
}

#[test]
fn optional_inheritance_position_switch_uses_current_point_or_cone_origin() {
    for cone in [false, true] {
        let mut file = powder_emission_fixture();
        let emitter = &mut file.emitters[0];
        emitter.position = axis3(Some(3.0), None, None);
        let curve = emitter.position.x.as_mut().unwrap();
        curve.keys.push(AvfxCurveKey {
            time: 10,
            z: 13.0,
            ..curve.keys[0]
        });
        emitter.particle_items[0].parent_influence_coord = 1;
        emitter.data = cone.then(|| {
            AvfxEmitterData::Cone(ConeEmitterData {
                outer_size: linear_curve(2.0),
                inner_size: linear_curve(2.0),
                ..Default::default()
            })
        });
        file.particles[0].simple_anim_enable = false;
        file.particles[0].particle_type = Some(ParticleType::Quad);
        file.particles[0].position = axis3(Some(1.0), None, None);
        let mut birth = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut birth);
        for follows in [false, true] {
            file.emitters[0].particle_items[0].influence_coord_pos = follows;
            let runtime = VfxRuntime::new(&file);
            for frame in [10.0, 2.0, 0.0] {
                let mut quads = Vec::new();
                runtime.sample(frame / AVFX_FPS, &mut quads);
                assert_eq!(quads.len(), 1);
                // Cone's +0xc8 getter returns its center, not its birth point.
                let expected = if follows {
                    [4.0 + frame, 0.0, 0.0]
                } else {
                    birth[0].position
                };
                assert_coordinate(quads[0].position, expected);
            }
        }
    }
}

#[test]
fn optional_inheritance_ccot_transforms_combined_pos_and_motion() {
    let mut file = powder_emission_fixture();
    let emitter = &mut file.emitters[0];
    emitter.position = axis3(Some(10.0), Some(20.0), Some(30.0));
    emitter.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
    emitter.scale = axis3(Some(-2.0), Some(3.0), Some(0.0));
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(1.0),
        ..upward_cone()
    }));
    emitter.particle_items[0].parent_influence_coord = 1;
    emitter.particle_items[0].influence_coord_scale = true;
    emitter.particle_items[0].influence_coord_rot = true;
    let particle = &mut file.particles[0];
    particle.simple_anim_enable = false;
    particle.particle_type = Some(ParticleType::Quad);
    particle.rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    particle.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    particle.scale = axis3(Some(0.5), Some(2.0), Some(4.0));
    // World injection is -X. After two frames Pos + motion = (-1,2,3).
    let translations = [
        [-1.0, 2.0, 3.0],
        [-12.0, 1.0, 0.0],
        [1.0, 12.0, 0.0],
        [2.0, -6.0, 0.0],
        [-2.0, -1.0, 3.0],
        [-1.0, 2.0, 3.0],
    ];
    for order in 0..6 {
        file.particles[0].coord_compute_order = order;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut quads);
        let [x, y, z] = translations[order as usize];
        assert_coordinate(quads[0].position, [10.0 + x, 20.0 + y, 30.0 + z]);
    }
}

#[test]
fn ccot_emitter_orders_transform_translation_and_geometry_separately() {
    // Rz(90), S(-2,3,0), P(1,2,3), vertex(2,1,4).
    let translations = [
        [1.0, 2.0, 3.0],
        [-6.0, -2.0, 0.0],
        [-2.0, 6.0, 0.0],
        [4.0, 3.0, 0.0],
        [-2.0, 1.0, 3.0],
        [1.0, 2.0, 3.0],
    ];
    let base = EmitterBase {
        linear: [[2.0, 0.0, 0.0], [1.0, 3.0, 0.0], [0.0, 0.0, -1.0]],
        ..EmitterBase::root([10.0, 20.0, 30.0])
    };
    for order in 0..6 {
        let emitter = AvfxEmitter {
            coord_compute_order: order,
            position: axis3(Some(1.0), Some(2.0), Some(3.0)),
            rotation: axis3(None, None, Some(std::f32::consts::FRAC_PI_2)),
            scale: axis3(Some(-2.0), Some(3.0), Some(0.0)),
            gravity: linear_curve(2.0),
            ..Default::default()
        };
        let animation = EmitterAnimation {
            parameter_values: None,
            shape_first: None,
            emitter: &emitter,
            clock: InstanceClock::root(&emitter, -1.0),
            base,
            binder_base: base,
            direction: [0.0; 3],
            parent: None,
            sampled_parent: None,
            parent_components: ParentComponents::None,
            creation_angle: [0.0; 3],
            random: SplitMix64::seeded(0, 0, 0, 0),
        };
        let world = animation.at(2.0).world();
        let [x, y, z] = translations[order as usize];
        assert_coordinate(
            world.position,
            [10.0 + 2.0 * x + y, 24.0 + 3.0 * y, 30.0 - z],
        );
        let [vx, vy, vz] = if matches!(order, 2 | 3 | 5) {
            [2.0, 6.0, 0.0]
        } else {
            [-3.0, -4.0, 0.0]
        };
        assert_coordinate(
            world.transform_point([2.0, 1.0, 4.0]),
            [
                10.0 + 2.0 * (x + vx) + y + vy,
                24.0 + 3.0 * (y + vy),
                30.0 - z - vz,
            ],
        );
    }
}

#[test]
fn ccot_particles_apply_order_to_pos_plus_motion_before_birth_origin() {
    let mut file = powder_emission_fixture();
    file.models[0].draw = Some(Default::default());
    let particle = &mut file.particles[0];
    particle.simple_anim_enable = false;
    particle.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    particle.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
    particle.scale = axis3(Some(-2.0), Some(3.0), Some(0.0));
    particle.gravity = linear_curve(2.0);
    let runtime = VfxRuntime::new(&file);
    let animation = EmitterAnimation {
        parameter_values: None,
        shape_first: None,
        emitter: &file.emitters[0],
        clock: InstanceClock::root(&file.emitters[0], -1.0),
        base: EmitterBase::root([0.0; 3]),
        binder_base: EmitterBase::root([0.0; 3]),
        direction: [0.0; 3],
        parent: None,
        sampled_parent: None,
        parent_components: ParentComponents::None,
        creation_angle: [0.0; 3],
        random: SplitMix64::seeded(0, 0, 0, 0),
    };
    // Pos + 2 frames of +Y motion is (1,4,3). Origin and gravity are outside CCOT.
    let translations = [
        [1.0, 4.0, 3.0],
        [-12.0, -2.0, 0.0],
        [-2.0, 12.0, 0.0],
        [8.0, 3.0, 0.0],
        [-4.0, 1.0, 3.0],
        [1.0, 4.0, 3.0],
    ];
    let mut saved_ctx = None;
    for mode in [0, 1, 2, 3] {
        let item = AvfxEmitterItem {
            parent_influence_coord: mode,
            ..Default::default()
        };
        let ctx = SpawnContext {
            cached_color: None,
            parameter_values: None,
            cached_xyz: None,
            collision_position: None,
            cached_textures: None,
            age: 2.0,
            total_age: 2.0,
            clock: InstanceClock::new(-1.0, 1.0, 0, 0),
            gravity_offset: None,
            client_injection: None,
            shape_binding: ShapeBinding::Center,
            motion: motion::InjectionMotion::new(
                &item,
                animation.at(0.0).world(),
                [7.0, 8.0, 9.0],
                motion::InjectionDirection::World([0.0, 1.0, 0.0]),
                [0.0, 1.0, 0.0],
                [0.; 3],
            ),
            emitter: animation.at(0.0),
            emitter_now: animation.at(2.0),
            detached_parent: None,
            binder_base: animation.binder_base,
            emitter_animation: &animation,
            root_transform_history: None,
            spawn_loop_age: 0.0,
            parent_color: ParentColor::None,
            revised_color: [1.0; 3],
            parent_components: ParentComponents::None,
            creation_angle: [0.0; 3],
            seed: 0,
            create_index: 0,
        };
        saved_ctx = Some(ctx);
        for order in 0..6 {
            let mut particle = file.particles[0].clone();
            particle.coord_compute_order = order;
            particle.particle_type = Some(ParticleType::Quad);
            let mut quads = Vec::new();
            runtime.push_quad(&ctx, &item, &particle, &mut quads);
            let q = &quads[0];
            let [x, y, z] = translations[order as usize];
            assert_coordinate(q.position, [7.0 + x, 12.0 + y, 9.0 + z]);
            let expected_x = if matches!(order, 2 | 3 | 5) {
                [0.0, 1.5, 0.0]
            } else {
                [0.0, -1.0, 0.0]
            };
            assert_coordinate(
                basis_transform(
                    q.parent_basis,
                    quat_rotate(q.orientation, [q.size[0], 0.0, 0.0]),
                ),
                expected_x,
            );
            for kind in [ParticleType::Model, ParticleType::LightModel] {
                particle.particle_type = Some(kind);
                particle.data = if kind == ParticleType::Model {
                    AvfxParticleData::Model {
                        model_number_random_value: 0,
                        model_number_random_type: 0,
                        model_number_random_interval: 0,
                        fresnel_type: 0,
                        directional_light_type: 0,
                        point_light_type: 0,
                        is_lightning: false,
                        is_morph: false,
                        model_indexes: vec![0],
                        animation_number: None,
                        morph: None,
                        fresnel_curve: None,
                        fresnel_curve_random: None,
                        fresnel_rotation: None,
                        color_begin: Default::default(),
                        color_end: Default::default(),
                    }
                } else {
                    AvfxParticleData::LightModel { model_index: 0 }
                };
                let mut meshes = Vec::new();
                runtime.push_mesh_instance(&ctx, &item, &particle, &mut meshes);
                assert_eq!(meshes[0].position, q.position);
                assert_coordinate(
                    basis_transform(
                        meshes[0].parent_basis,
                        quat_rotate(
                            meshes[0].orientation,
                            [0.5 * meshes[0].scale[0], 0.0, 0.0],
                        ),
                    ),
                    expected_x,
                );
            }
        }
    }
    let binder_rotation = quat_from_euler(0, [std::f32::consts::FRAC_PI_2, 0.0, 0.0]);
    let mut binder_ctx = saved_ctx.expect("inheritance fixture context");
    binder_ctx.binder_base = EmitterBase {
        orientation: binder_rotation,
        linear: rotation_scale_basis(binder_rotation, [1.0; 3]),
        ..EmitterBase::root([99.0, 99.0, 99.0])
    };
    let binder_item = AvfxEmitterItem {
        parent_influence_coord: 1,
        influence_coord_binder: true,
        ..Default::default()
    };
    let (binder_parent, _) = influence_transform(&binder_item, &binder_ctx);
    assert_eq!(binder_parent.position, [0.0; 3]);
    assert_coordinate(
        basis_transform(binder_parent.linear, [0.0, 0.0, 1.0]),
        [0.0, -1.0, 0.0],
    );
}

#[test]
fn ccot_powder_birth_geometry_and_current_axis_lengths_use_same_order() {
    let mut file = powder_emission_fixture();
    let particle = &mut file.particles[0];
    particle.coord_compute_order = 3;
    particle.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    particle.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
    particle.scale = axis3(Some(-2.0), Some(3.0), Some(0.0));
    particle.simple.as_mut().unwrap().scale_by_parent = true;
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(20.0 / AVFX_FPS, &mut quads);
    assert_eq!(quads.len(), 3);
    let packed = powder::packed_position([1.0, 1.0, 3.0], false);
    for quad in quads {
        // S * R * (packed source + Pos(1,2,3)).
        assert_coordinate(
            quad.position,
            [4.0 + 2.0 * packed[0], 3.0 + 3.0 * packed[1], 0.0],
        );
        assert!((quad.size[0] - 3.0).abs() < 1e-5);
        assert!((quad.size[1] - 2.0).abs() < 1e-5);
    }
}

#[test]
fn ccot_local_direction_transforms_pos_motion_and_fixed_geometry() {
    let mut file = powder_emission_fixture();
    file.models[0].emit_vertices[0].normal = [1.0, 0.0, 0.0];
    file.models[0].emit_vertices[0].position = [1.0, 2.0, 3.0];
    file.emitters[0].data = Some(AvfxEmitterData::Model(crate::parser::ModelEmitterData {
        model_index: 0,
        injection_speed: linear_curve(1.0),
        generate_method: 3,
        ..Default::default()
    }));
    file.emitters[0].position = axis3(Some(10.0), Some(20.0), Some(30.0));
    file.emitters[0].rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
    file.emitters[0].scale = axis3(Some(2.0), Some(3.0), Some(4.0));
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::Quad);
    particle.simple_anim_enable = false;
    particle.coord_compute_order = 1;
    particle.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    particle.scale = axis3(Some(2.0), Some(3.0), Some(4.0));
    particle.gravity = linear_curve(2.0);
    for (mode, position, x, y) in [
        (0, [-2.0, 46.0, 40.0], [0.0, 0.0, -1.0], [-1.5, 0.0, 0.0]),
        (1, [-2.0, 46.0, 40.0], [0.0, 0.0, -1.0], [-1.5, 0.0, 0.0]),
        (2, [-14.0, 58.0, 34.0], [0.0, 0.0, -4.0], [-4.5, 0.0, 0.0]),
        (3, [-14.0, 58.0, 34.0], [0.0, 0.0, -4.0], [-4.5, 0.0, 0.0]),
    ] {
        file.emitters[0].particle_items[0].parent_influence_coord = mode;
        file.emitters[0].particle_items[0].local_direction = 1;
        let runtime = VfxRuntime::new(&file);
        let mut quads = Vec::new();
        runtime.sample(2.0 / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), 1);
        let q = quads[0].clone();
        assert_coordinate(q.position, position);
        assert_coordinate(
            basis_transform(
                q.parent_basis,
                quat_rotate(q.orientation, [q.size[0], 0.0, 0.0]),
            ),
            x,
        );
        assert_coordinate(
            basis_transform(
                q.parent_basis,
                quat_rotate(q.orientation, [0.0, q.size[1], 0.0]),
            ),
            y,
        );
        runtime.sample(20.0 / AVFX_FPS, &mut quads);
        runtime.sample(2.0 / AVFX_FPS, &mut quads);
        assert_eq!(quads[0], q);
    }
}

#[test]
fn runtime_spline_drives_quad_and_mesh_scale_and_alpha() {
    let mut file = fixture_file();
    file.emitters[0].create_count = linear_curve(1.0);
    file.emitters[0].create_interval = linear_curve(1000.0);
    file.emitters[0].particle_items[0].create_count = 1;
    let mut curve = linear_curve(0.0);
    curve.keys[0].x = 1.0;
    curve.keys.push(AvfxCurveKey {
        time: 8,
        interpolation: AvfxCurveKey::INTERPOLATION_SPLINE,
        x: 0.0,
        y: 0.0,
        z: 1.0,
    });
    file.particles[0].scale.x = Some(curve.clone());
    file.particles[0].color.alpha = Some(curve);
    let quad_runtime = VfxRuntime::new(&file);
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(Default::default()),
        ..Default::default()
    });
    file.particles[0].particle_type = Some(ParticleType::LightModel);
    file.particles[0].data = AvfxParticleData::LightModel { model_index: 0 };
    let mesh_runtime = VfxRuntime::new(&file);
    for (age, expected) in [(4.0, 0.625), (2.0, 0.296875), (8.0, 1.0), (2.0, 0.296875)] {
        let mut quads = Vec::new();
        let mut meshes = Vec::new();
        quad_runtime.sample(age / AVFX_FPS, &mut quads);
        mesh_runtime.sample_mesh(age / AVFX_FPS, &mut meshes);
        assert_eq!((quads.len(), meshes.len()), (1, 1));
        assert_eq!(quads[0].size[0], expected * 0.5);
        assert_eq!(meshes[0].scale[0], expected);
        assert_eq!(quads[0].color[3], expected);
        assert_eq!(meshes[0].color[3], expected);
    }
}

#[test]
fn samples_deterministic_particle_batches() {
    let file = fixture_file();
    let runtime = VfxRuntime::new(&file);
    let mut quads_a = Vec::new();
    let mut quads_b = Vec::new();
    runtime.sample(1.0, &mut quads_a);
    runtime.sample(1.0, &mut quads_b);
    assert_eq!(quads_a, quads_b);
    // 间隔 15 帧、生命 30 帧、emitter Life 30：t=30 帧处恰有事件 k=0,1,2
    // （k=2 落在 emitter 寿命边界；CrTm=0 每事件只取 CrC=2）。
    assert_eq!(quads_a.len(), 6);
    let quad = &quads_a[0];
    // 颜色 = Col.RGB（HDR 无 Bri），alpha = Col.A。
    assert!((quad.color[2] - 0.8).abs() < 1.0e-6);
    assert!((quad.color[3] - 0.9).abs() < 1.0e-6);
    // TC1 TLst 优先。
    assert_eq!(quad.texture_indexes[0], 2);
    // 尺寸 = 半宽（scale 0.2 → 0.1）。
    assert!((quad.size[0] - 0.1).abs() < 1.0e-6);
    // 未设置粒子局部旋转时，四元数为单位。
    assert_eq!(quad.orientation, [0.0, 0.0, 0.0, 1.0]);
    // 发射器 Pos.Y = 0.5 生效。
    assert!(quad.position[1] >= 0.5 - 1.0e-5);
}

#[test]
fn quad_and_powder_preserve_particle_source_and_culling_mode() {
    for particle_type in [ParticleType::Quad, ParticleType::Powder] {
        for cull_mode in [0, 1, 2, 3, 4, 99] {
            let mut file = fixture_file();
            let particle = &mut file.particles[0];
            particle.particle_type = Some(particle_type);
            particle.culling_type = cull_mode;
            particle.simple_anim_enable = true;
            particle.simple = Some(crate::parser::AvfxParticleSimple {
                create_interval: 1,
                create_count: 1,
                create_interval_life: 30,
                scale_start: [1.0; 2],
                scale_end: [1.0; 2],
                scale_rand_x: [1.0; 2],
                scale_rand_y: [1.0; 2],
                colors: [[255; 4]; 4],
                ..Default::default()
            });
            file.particles.push(file.particles[0].clone());
            file.emitters[0].particle_items[0].target_index = 1;
            let mut quads = Vec::new();
            VfxRuntime::new(&file).sample(0.0, &mut quads);
            assert!(!quads.is_empty(), "{particle_type:?}");
            assert!(quads.iter().all(|quad| quad.cull_mode == cull_mode));
            assert!(quads.iter().all(|quad| {
                quad.particle_type == Some(particle_type) && quad.particle_index == 1
            }));
        }
    }
}

#[test]
fn tree_billboard_and_nonzero_simple_pivot_are_separate_particle_paths() {
    let mut file = fixture_file();
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::Quad);
    particle.rotation_direction_base = crate::parser::rotation_direction_base::TREE_BILLBOARD;
    particle.simple_anim_enable = true;
    particle.simple = Some(crate::parser::AvfxParticleSimple {
        pivot: [0.5, -0.25],
        ..Default::default()
    });
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(!quads.is_empty());
    assert!(quads.iter().all(|quad| quad.pivot == [0.0; 2]));

    let mut file = powder_emission_fixture();
    file.particles[0].simple.as_mut().unwrap().pivot = [0.5, -0.25];
    for base_direction_type in [0, 1, 2, 3, 4, 9] {
        file.particles[0]
            .simple
            .as_mut()
            .unwrap()
            .base_direction_type = base_direction_type;
        quads.clear();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert!(!quads.is_empty(), "SBDT={base_direction_type}");
        assert!(quads.iter().all(|quad| {
            quad.pivot == [0.5, -0.25]
                && quad.rotation_direction_base
                    != crate::parser::rotation_direction_base::TREE_BILLBOARD
        }));
    }
}

#[test]
fn powder_linked_scale_copies_the_quantized_x_multiplier_to_y() {
    let sample = |range_x, range_y, linked| {
        let mut file = powder_emission_fixture();
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.create_count = 64;
        simple.create_interval_count = 64;
        simple.scale_start = [2.0, 3.0];
        simple.scale_end = [2.0, 3.0];
        simple.scale_rand_x = range_x;
        simple.scale_rand_y = range_y;
        simple.scale_random_link = linked;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert_eq!(quads.len(), 64);
        quads
    };
    for range_x in [[-2.0, 3.0], [3.0, -2.0], [2.0, 2.0], [0.0, 1.0e-8]] {
        let baseline = sample(range_x, [0.0; 2], true);
        let changed_y = sample(range_x, [-100.0, 100.0], true);
        assert_eq!(baseline, changed_y, "bSRL ignores SRY0/1");
        for quad in baseline {
            assert!((quad.size[0] * 1.5 - quad.size[1]).abs() < 1.0e-6);
            let packed = quad.size[0] * 25.0;
            assert!((packed - packed.round()).abs() < 1.0e-4);
            assert!((-128.0001..=127.0001).contains(&packed));
        }
    }
    assert!(
        sample([0.0, 1.0], [0.0, 1.0], false)
            .iter()
            .any(|q| (q.size[0] * 1.5 - q.size[1]).abs() > 0.1)
    );
}

#[test]
fn powder_simple_rotation_uses_packed_angles_and_fixed_zxy_order() {
    let unit = std::f32::consts::TAU / 1024.0;
    let mut file = powder_emission_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 1;
    simple.rotation_start = [256.9 * unit, -512.9 * unit, 768.9 * unit];
    simple.rotation_add = [64.9 * unit, -32.9 * unit, 16.9 * unit];
    for order in 0..6 {
        file.particles[0].rotation_order = order;
        for age in [0.0_f32, 0.75, 17.5] {
            let mut quads = Vec::new();
            VfxRuntime::new(&file).sample(age / AVFX_FPS, &mut quads);
            assert_eq!(quads.len(), 1);
            let angles: [f32; 3] = std::array::from_fn(|axis| {
                let initial = [256, -512, 768][axis];
                let velocity = [64.0, -32.0, 16.0][axis];
                ((initial + (velocity * age).trunc() as i32) & 1023) as f32 * unit
            });
            let [x, y, z] = angles;
            for [px, py, pz] in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
                let after_z = [px * z.cos() - py * z.sin(), px * z.sin() + py * z.cos(), pz];
                let after_x = [
                    after_z[0],
                    after_z[1] * x.cos() - pz * x.sin(),
                    after_z[1] * x.sin() + pz * x.cos(),
                ];
                let expected = [
                    after_x[0] * y.cos() + after_x[2] * y.sin(),
                    after_x[1],
                    -after_x[0] * y.sin() + after_x[2] * y.cos(),
                ];
                let actual = quat_rotate(quads[0].orientation, [px, py, pz]);
                for axis in 0..3 {
                    assert!(
                        (actual[axis] - expected[axis]).abs() < 1.0e-5,
                        "order={order}, age={age}: {actual:?} != {expected:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn powder_simple_block_rotations_share_initial_state_and_advance_z() {
    let mut file = powder_emission_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 4;
    simple.block_num = 4;
    simple.create_interval = 0;
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert_eq!(quads.len(), 4);
    for (quad, expected) in quads.iter().zip([
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
    ]) {
        let actual = quat_rotate(quad.orientation, [1.0, 0.0, 0.0]);
        for axis in 0..3 {
            assert!(
                (actual[axis] - expected[axis]).abs() < 1.0e-6,
                "{actual:?} != {expected:?}"
            );
        }
    }
}

#[test]
fn powder_simple_scale_uses_signed_bytes_and_full_corner_extents() {
    let mut file = powder_emission_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 1;
    simple.scale_start = [2.0, 3.0];
    simple.scale_end = [2.0, 3.0];
    for (x, y, expected) in [
        (1.039, -0.039, [2.04, -0.06]),
        (2.56, -2.58, [-5.12, 7.62]),
        (5.12, 5.14, [0.0, 0.06]),
    ] {
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.scale_rand_x = [x; 2];
        simple.scale_rand_y = [y; 2];
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert_eq!(quads.len(), 1);
        for (actual, expected) in quads[0].size.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1.0e-6, "{actual} != {expected}");
        }
    }
}

#[test]
fn powder_simple_parent_scale_uses_spawner_matrix_axis_lengths() {
    let mut file = powder_emission_fixture();
    file.emitters[0].scale = axis3(Some(2.0), Some(3.0), Some(4.0));
    let particle = &mut file.particles[0];
    particle.rotation.z = Some(linear_curve(std::f32::consts::FRAC_PI_4));
    let simple = particle.simple.as_mut().unwrap();
    simple.create_count = 1;
    simple.scale_by_parent = true;
    simple.scale_start = [2.0, 3.0];
    simple.scale_end = simple.scale_start;
    // S(2,3,4) * Rz(45 degrees) * S(x,7,11) contains shear.
    for x in [0.0_f32, -5.0, 5.0] {
        file.particles[0].scale = axis3(Some(x), Some(7.0), Some(11.0));
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert_eq!(quads.len(), 1);
        let expected = [2.0 * x.abs() * 6.5_f32.sqrt(), 21.0 * 6.5_f32.sqrt()];
        for (actual, expected) in quads[0].size.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1.0e-5, "{actual} != {expected}");
        }
        if x == 0.0 {
            assert_eq!(quads[0].size[0], 0.0);
        }
    }
}

#[test]
fn powder_simple_parent_scale_respects_particle_loop_and_inheritance() {
    let mut file = powder_emission_fixture();
    let mut scale = linear_curve(2.0);
    scale.keys.push(AvfxCurveKey {
        time: 30,
        z: 8.0,
        ..scale.keys[0]
    });
    file.emitters[0].scale.x = Some(scale.clone());
    scale.keys[0].z = 3.0;
    scale.keys[1].z = 9.0;
    file.emitters[0].scale.y = Some(scale);
    let particle = &mut file.particles[0];
    let mut scale = linear_curve(1.0);
    scale.keys.push(AvfxCurveKey {
        time: 20,
        z: 5.0,
        ..scale.keys[0]
    });
    particle.scale.x = Some(scale);
    particle.scale.y = Some(linear_curve(4.0));
    particle.loop_start = 0;
    particle.loop_end = 10;
    particle.simple.as_mut().unwrap().create_count = 1;
    for (mode, expected) in [(3, [4.0, 12.0]), (2, [10.0, 24.0]), (6, [2.0, 4.0])] {
        file.emitters[0].particle_items[0].parent_influence_coord = mode;
        for enabled in [true, false] {
            file.particles[0].simple.as_mut().unwrap().scale_by_parent = enabled;
            let mut quads = Vec::new();
            VfxRuntime::new(&file).sample(0.5, &mut quads);
            assert_eq!(quads.len(), 1);
            assert_eq!(quads[0].size, if enabled { expected } else { [1.0; 2] });
        }
    }
}

#[test]
fn point_depth_inputs_reach_quad_powder_and_mesh_without_geometric_scale() {
    let mut file = powder_emission_fixture();
    file.models[0].draw = Some(Default::default());
    file.emitters[0].emitter_type = Some(EmitterType::Point);
    file.timelines[0].items[0].binder_index = 0;
    file.binders.push(crate::parser::AvfxBinder {
        bind_point_id: 3,
        vfx_scale_depth_offset: true,
        transform_scale_depth_offset: true,
        vfx_scale_bias: 9.0,
        ..Default::default()
    });
    file.global.bias_z_max_scale = 4.0;
    file.global.bias_z_max_distance = 8.0;
    file.particles[0].depth_offset = 0.2;
    let points = [crate::parser::VfxBindPoint {
        id: 3,
        parent_bone: None,
        translate: [0.0; 3],
        rotate: [0.0; 3],
    }];
    for kind in [
        ParticleType::Quad,
        ParticleType::Powder,
        ParticleType::LightModel,
    ] {
        file.particles[0].particle_type = Some(kind);
        file.particles[0].simple_anim_enable = false;
        if kind == ParticleType::LightModel {
            file.particles[0].data = AvfxParticleData::LightModel { model_index: 0 };
        }
        for scale_flag in [false, true] {
            file.binders[0].vfx_scale_enabled = scale_flag;
            for offset_type in [0, 1] {
                file.particles[0].depth_offset_type = offset_type;
                let runtime = VfxRuntime::with_bind_points(&file, &points)
                    .with_vfx_scale(2.0)
                    .unwrap()
                    .with_document_scale([9.0, -2.0, 0.5])
                    .unwrap()
                    .with_document_depth_offset(-0.1)
                    .unwrap()
                    .with_camera_position([0.0, 0.0, 4.0])
                    .unwrap();
                let mut quads = Vec::new();
                let mut meshes = Vec::new();
                runtime.sample(0.0, &mut quads);
                runtime.sample_mesh(0.0, &mut meshes);
                let offsets: Vec<_> = quads
                    .iter()
                    .map(|q| (q.depth_offset_type, q.depth_offset))
                    .chain(meshes.iter().map(|m| (m.depth_offset_type, m.depth_offset)))
                    .collect();
                assert_eq!(offsets.len(), 1, "{kind:?}");
                assert_eq!(
                    offsets[0],
                    (offset_type, -0.4),
                    "{kind:?} bVSc={scale_flag}"
                );
            }
        }
    }
    assert!(
        VfxRuntime::new(&file)
            .with_camera_position([f32::NAN; 3])
            .is_err()
    );
    assert!(
        VfxRuntime::new(&file)
            .with_document_depth_offset(f32::INFINITY)
            .is_err()
    );
}

#[test]
fn simple_powder_depth_uses_current_spawner_not_child_or_birth_positions() {
    let mut file = powder_emission_fixture();
    file.emitters[0].emitter_type = Some(EmitterType::Point);
    file.global.bias_z_max_scale = 4.0;
    file.global.bias_z_max_distance = 8.0;
    file.particles[0].depth_offset = -0.1;
    let mut movement = linear_curve(0.0);
    movement.keys.push(AvfxCurveKey {
        time: 30,
        z: 2.0,
        ..movement.keys[0]
    });
    file.particles[0].position.z = Some(movement);
    for bound in [false, true] {
        file.particles[0].simple.as_mut().unwrap().bind_parent = bound;
        let mut quads = Vec::new();
        VfxRuntime::new(&file)
            .with_camera_position([0.0, 0.0, 4.0])
            .unwrap()
            .sample(15.0 / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), 2);
        assert!(quads.iter().all(|q| (q.depth_offset - -0.15).abs() < 1e-6));
        assert!(quads.iter().all(|q| q.position != [0.0, 0.0, 1.0]));
    }
}

#[test]
fn point_document_scale_multiplies_base_getter_independently_of_bdse_and_basis() {
    let mut file = powder_emission_fixture();
    file.timelines[0].items[0].binder_index = 0;
    file.binders.push(crate::parser::AvfxBinder {
        bind_point_id: 3,
        transform_scale: 255,
        vfx_scale_enabled: true,
        vfx_scale_bias: 1.0,
        ..Default::default()
    });
    let points = [crate::parser::VfxBindPoint {
        id: 3,
        parent_bone: None,
        translate: [0.0; 3],
        rotate: [0.0; 3],
    }];
    let document_scale = [-3.0, 0.5, 0.0];
    for following in [false, true] {
        file.binders[0].following_target_orientation = following;
        for bdse in [false, true] {
            file.binders[0].document_scale_enabled = bdse;
            let reference = VfxRuntime::with_bind_points(&file, &points)
                .with_vfx_scale(2.0)
                .unwrap();
            let runtime = reference
                .clone()
                .with_document_scale(document_scale)
                .unwrap();
            assert_eq!(reference.bind_base(0).linear, runtime.bind_base(0).linear);
            let mut before = Vec::new();
            let mut after = Vec::new();
            reference.sample(0.5, &mut before);
            runtime.sample(0.5, &mut after);
            assert!(!before.is_empty());
            assert_eq!(before.len(), after.len());
            for (before, after) in before.into_iter().zip(after) {
                // The direct Binder root consumes +0x30 before +0x28.
                // Document scale changes offsets through the auxiliary
                // matrix, while the target's main matrix stays unchanged.
                for axis in 0..3 {
                    assert!(
                        (after.position[axis] - before.position[axis] * document_scale[axis])
                            .abs()
                            < 1e-5
                    );
                }
                assert_eq!(
                    after.size,
                    [
                        before.size[0] * document_scale[0],
                        before.size[1] * document_scale[1]
                    ]
                );
            }
        }
    }
    assert!(
        VfxRuntime::new(&file)
            .with_document_scale([1.0, f32::NAN, 1.0])
            .is_err()
    );
    assert!(
        VfxRuntime::new(&file)
            .with_document_scale([f32::INFINITY; 3])
            .is_err()
    );
}

#[test]
fn resolved_document_scale_is_not_applied_twice_to_revised_root_matrix() {
    let mut file = AvfxFile::default();
    file.global.revised_scale = [2.0, 3.0, 4.0];
    let reference = VfxRuntime::new(&file).bind_base(-1);
    let runtime = VfxRuntime::new(&file)
        .with_document_scale([-5.0, 0.0, 7.0])
        .unwrap();
    let actual = runtime.bind_base(-1);
    assert_eq!(actual.scale, [-5.0, 0.0, 7.0]);
    assert_eq!(actual.linear, reference.linear);
    assert_eq!(actual.position, reference.position);
}

#[test]
fn binder_query_scale_reaches_powder_size_without_scaling_target_basis() {
    let mut file = powder_emission_fixture();
    file.timelines[0].items[0].binder_index = 0;
    file.binders.push(crate::parser::AvfxBinder {
        bind_point_id: 3,
        transform_scale: 255,
        vfx_scale_enabled: true,
        vfx_scale_bias: 1.0,
        ..Default::default()
    });
    let points = [crate::parser::VfxBindPoint {
        parent_bone: None,
        id: 3,
        translate: [2.0, -3.0, 4.0],
        rotate: [0.0; 3],
    }];
    for following in [false, true] {
        file.binders[0].following_target_orientation = following;
        for by_parent in [false, true] {
            file.particles[0].simple.as_mut().unwrap().scale_by_parent = by_parent;
            let reference = VfxRuntime::with_bind_points(&file, &points);
            let scaled = reference.clone().with_vfx_scale(2.0).unwrap();
            assert_eq!(reference.bind_base(0).linear, scaled.bind_base(0).linear);
            let mut before = Vec::new();
            let mut after = Vec::new();
            reference.sample(0.5, &mut before);
            scaled.sample(0.5, &mut after);
            assert!(!before.is_empty());
            assert_eq!(before.len(), after.len());
            for (before, after) in before.into_iter().zip(after) {
                for axis in 0..3 {
                    let origin = points[0].translate[axis];
                    let expected = origin + 2.0 * (before.position[axis] - origin);
                    assert!((after.position[axis] - expected).abs() < 1e-5);
                }
                assert_eq!(before.parent_basis, after.parent_basis);
                assert_eq!(after.size, before.size.map(|v| v * 2.0));
            }
        }
    }
    for scale in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(VfxRuntime::new(&file).with_vfx_scale(scale).is_err());
    }
}

#[test]
fn powder_compensated_direction_divides_binder_scale_and_retains_emitter_scale() {
    let mut file = powder_emission_fixture();
    file.timelines[0].items[0].binder_index = 0;
    file.binders.push(crate::parser::AvfxBinder {
        bind_point_id: 3,
        vfx_scale_enabled: true,
        vfx_scale_bias: 1.0,
        ..Default::default()
    });
    let points = [crate::parser::VfxBindPoint {
        parent_bone: None,
        id: 3,
        translate: [0.0; 3],
        rotate: [0.0; 3],
    }];
    file.emitters[0].scale = axis3(Some(2.0), Some(-3.0), Some(4.0));
    for vfx_scale in [2.0, -2.0, 0.0] {
        for mode in 1..=4 {
            file.particles[0]
                .simple
                .as_mut()
                .unwrap()
                .base_direction_type = mode;
            let runtime = VfxRuntime::with_bind_points(&file, &points)
                .with_vfx_scale(vfx_scale)
                .unwrap();
            let mut quads = Vec::new();
            runtime.sample(0.5, &mut quads);
            if vfx_scale == 0.0 && mode >= 3 {
                assert!(
                    quads.is_empty(),
                    "undefined zero-scale division must not reach GPU"
                );
                continue;
            }
            assert!(!quads.is_empty());
            // The root auxiliary matrix first contributes Q to the
            // emitter basis. SBDT 3/4 then cancels Q, retaining local S.
            let factor = if mode >= 3 { 1.0 } else { vfx_scale };
            let expected = if mode == 1 || mode == 3 {
                [
                    [2.0 * factor, 0.0, 0.0],
                    [0.0, 0.0, -4.0 * factor],
                    [0.0, -3.0 * factor, 0.0],
                ]
            } else {
                [
                    [2.0 * factor, 0.0, 0.0],
                    [0.0, -3.0 * factor, 0.0],
                    [0.0, 0.0, 4.0 * factor],
                ]
            };
            assert!(quads.iter().all(|q| q.parent_basis == expected));
            assert!(quads.iter().all(|q| q.size == [vfx_scale; 2]));
        }
    }
}

#[test]
fn powder_simple_direction_uses_current_emitter_matrix() {
    let mut file = powder_emission_fixture();
    let mut rotation = linear_curve(0.0);
    rotation.keys.push(AvfxCurveKey {
        time: 30,
        z: std::f32::consts::PI,
        ..rotation.keys[0]
    });
    file.emitters[0].rotation.z = Some(rotation);
    // These particle curves must not replace the emitter's SBDT basis.
    file.particles[0].scale = axis3(Some(5.0), Some(7.0), Some(11.0));
    file.particles[0].rotation = axis3(Some(0.3), Some(0.7), Some(0.9));
    file.particles[0].simple.as_mut().unwrap().create_count = 1;
    for x in [2.0, 0.0] {
        file.emitters[0].scale = axis3(Some(x), Some(-3.0), Some(4.0));
        for influence in [3, 6] {
            file.emitters[0].particle_items[0].parent_influence_coord = influence;
            for mode in 0..=4 {
                file.particles[0]
                    .simple
                    .as_mut()
                    .unwrap()
                    .base_direction_type = mode;
                let mut quads = Vec::new();
                VfxRuntime::new(&file).sample(0.5, &mut quads);
                assert_eq!(quads.len(), 1);
                let expected = match mode {
                    1 | 3 => [[0.0, x, 0.0], [0.0, 0.0, -4.0], [3.0, 0.0, 0.0]],
                    2 | 4 => [[0.0, x, 0.0], [3.0, 0.0, 0.0], [0.0, 0.0, 4.0]],
                    _ => VFX_IDENTITY_BASIS,
                };
                assert_eq!(
                    quads[0].rotation_direction_base,
                    if mode == 0 { 5 } else { 10 }
                );
                for (actual, expected) in quads[0]
                    .parent_basis
                    .into_iter()
                    .flatten()
                    .zip(expected.into_iter().flatten())
                {
                    assert!(
                        (actual - expected).abs() < 1.0e-6,
                        "SBDT={mode}, PICd={influence}: {actual} != {expected}"
                    );
                }
            }
        }
    }
}

fn powder_emission_fixture() -> AvfxFile {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.data = None;
    emitter.position = Default::default();
    emitter.particle_items[0].create_count = 1;
    emitter.particle_items[0].parent_influence_coord = 3;
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::Powder);
    particle.rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    particle.life.enabled = false;
    particle.scale = Default::default();
    particle.simple_anim_enable = true;
    particle.simple = Some(crate::parser::AvfxParticleSimple {
        create_interval: 10,
        create_count: 3,
        create_interval_count: 1,
        create_interval_life: 100,
        injection_position_type: 1,
        injection_model_index: 0,
        injection_vertex_bind_model_index: -1,
        scale_start: [1.0; 2],
        scale_end: [1.0; 2],
        scale_rand_x: [1.0; 2],
        scale_rand_y: [1.0; 2],
        colors: [[255; 4]; 4],
        ..Default::default()
    });
    file.models.push(crate::parser::VfxModelGeometry {
        emit_vertex_numbers: vec![0],
        emit_vertices: vec![crate::parser::VfxEmitVertex {
            position: [1.0, 1.0, 3.0],
            normal: [0.0, 1.0, 0.0],
            color: [255; 4],
        }],
        draw: None,
        ..Default::default()
    });
    file
}

#[test]
fn powder_simple_coord_accuracy_controls_each_velocity_axis() {
    let mut file = powder_emission_fixture();
    file.models.clear();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.injection_model_index = -1;
    simple.injection_vertex_bind_model_index = -1;
    simple.coord_accuracy = [1.0; 3];
    simple.coord_gravity = [0.0, -0.04, 0.02];
    simple.velocity_min = 2.0;
    simple.velocity_max = 2.0;
    simple.create_new_after_delete = true;
    let sample = |file: &AvfxFile, frames| {
        let mut quads = Vec::new();
        VfxRuntime::new(file).sample(frames / AVFX_FPS, &mut quads);
        quads
    };
    for frames in [0.0_f32, 0.05, 0.1, 0.15, 1.25, 12.5, 102.5, 5.0] {
        let baseline = sample(&file, frames);
        assert!(!baseline.is_empty());
        for accuracy in [[0.0, 0.5, 1.002], [-0.5, -1.0, -1.002], [0.9999; 3]] {
            let mut variant = file.clone();
            variant.particles[0].simple.as_mut().unwrap().coord_accuracy = accuracy;
            let quads = sample(&variant, frames);
            assert_eq!(quads.len(), baseline.len());
            for (index, (quad, original)) in quads.iter().zip(&baseline).enumerate() {
                let mut geometry = quad.clone();
                geometry.position = original.position;
                assert_eq!(geometry, *original, "only motion may change");
                let age = (frames / AVFX_FPS * AVFX_FPS - index as f32 * 10.0) % 100.0;
                if age == 0.0 {
                    assert_eq!(quad.position, original.position);
                    continue;
                }
                for axis in 0..3 {
                    let gravity = 0.5
                        * file.particles[0].simple.as_ref().unwrap().coord_gravity[axis]
                        * age
                        * age;
                    let mut velocity = (original.position[axis] - gravity) as f64 / age as f64;
                    let mut expected = gravity as f64;
                    let steps = (age as f64 * 10.0).floor() as usize;
                    for _ in 0..steps {
                        velocity *= accuracy[axis] as f64;
                        expected += velocity * 0.1;
                    }
                    velocity *= accuracy[axis] as f64;
                    expected += velocity * (age as f64 - steps as f64 * 0.1);
                    assert!(
                        (quad.position[axis] as f64 - expected).abs()
                            < 2.0e-5 * expected.abs().max(1.0),
                        "CAX/Y/Z={accuracy:?}, frame={frames}, slot={index}, axis={axis}: {} != {expected}",
                        quad.position[axis]
                    );
                }
            }
        }
        assert_eq!(
            sample(&file, frames),
            baseline,
            "reverse queries must agree"
        );
    }
}

#[test]
fn powder_simple_expanding_motion_omits_nonfinite_displacement() {
    for speed in [0.0, 2.0] {
        let mut file = powder_emission_fixture();
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.velocity_min = speed;
        simple.velocity_max = speed;
        simple.coord_accuracy = [2.0; 3];
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(50.0 / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), if speed == 0.0 { 3 } else { 0 });
        assert!(quads.iter().flat_map(|q| q.position).all(f32::is_finite));
    }
}

#[test]
fn powder_simple_unbound_motion_ignores_flattery_parameters() {
    let mut file = powder_emission_fixture();
    file.models.clear();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.injection_model_index = -1;
    simple.injection_vertex_bind_model_index = -1;
    // Use an exactly representable direction so the magnitude assertion
    // isolates flattery rather than signed-byte direction quantization.
    simple.injection_direction_type = 2;
    simple.coord_accuracy = [1.0; 3];
    simple.coord_gravity = [0.0, -0.04, 0.02];
    simple.create_new_after_delete = true;
    let sample = |file: &AvfxFile, frames| {
        let mut quads = Vec::new();
        VfxRuntime::new(file).sample(frames / AVFX_FPS, &mut quads);
        quads
    };
    for initial_speed in [0.0, 2.0] {
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.velocity_min = initial_speed;
        simple.velocity_max = initial_speed;
        for frames in [0.0, 0.1, 2.0, 12.0, 102.0, 5.0] {
            let baseline = sample(&file, frames);
            assert!(!baseline.is_empty());
            for (slot, quad) in baseline.iter().enumerate() {
                let age = (frames - slot as f32 * 10.0) % 100.0;
                let displacement = [
                    quad.position[0],
                    quad.position[1] + 0.02 * age * age,
                    quad.position[2] - 0.01 * age * age,
                ];
                let distance = displacement.iter().map(|v| v * v).sum::<f32>().sqrt();
                assert!((distance - initial_speed * age).abs() < 1.0e-3);
            }
            for (rate, speed) in [(0.2, 1.0), (-0.2, 4.0), (2.0, -8.0)] {
                let mut variant = file.clone();
                let simple = variant.particles[0].simple.as_mut().unwrap();
                simple.velocity_flattery_rate = rate;
                simple.velocity_flattery_speed = speed;
                assert_eq!(
                    sample(&variant, frames),
                    baseline,
                    "unbound FltR={rate}, FltS={speed}, age={frames}"
                );
            }
        }
    }
}

#[test]
fn powder_simple_vertex_binding_uses_cosine_flattery_gate() {
    let mut file = powder_emission_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 1;
    simple.create_interval_life = 100;
    simple.injection_vertex_bind_model_index = 1;
    simple.velocity_min = 0.0;
    simple.velocity_max = 0.0;
    simple.coord_gravity = [0.0; 3];
    simple.velocity_flattery_rate = 0.0;
    simple.velocity_flattery_speed = 0.0;
    file.models.push(crate::parser::VfxModelGeometry {
        emit_vertices: vec![
            crate::parser::VfxEmitVertex {
                position: [99.0, 0.0, 0.0],
                ..Default::default()
            },
            crate::parser::VfxEmitVertex {
                position: [5.0, 0.0, 0.0],
                ..Default::default()
            },
        ],
        emit_vertex_numbers: vec![1, 0],
        ..Default::default()
    });
    let sample = |file: &AvfxFile, frames| {
        let mut quads = Vec::new();
        VfxRuntime::new(file).sample(frames / AVFX_FPS, &mut quads);
        quads
    };
    let moving = sample(&file, 0.0);
    assert_eq!(moving.len(), 1);
    assert_eq!(
        moving[0].position,
        powder::packed_position([1.0, 1.0, 3.0], true)
    );

    let mut bound = file.clone();
    bound.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .velocity_flattery_rate = 1.0;
    let attached = sample(&bound, 0.0);
    assert_eq!(attached.len(), 1);
    assert_eq!(attached[0].position, [5.0, 0.0, 0.0]);
}

#[test]
fn powder_bound_motion_does_not_recover_steps_skipped_by_flattery_gate() {
    let mut file = powder_emission_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 1;
    simple.create_interval_life = 100;
    simple.injection_direction_type = 2;
    simple.injection_vertex_bind_model_index = 1;
    simple.velocity_min = 2.0;
    simple.velocity_max = 2.0;
    simple.coord_accuracy = [1.0; 3];
    simple.coord_gravity = [0.0; 3];
    simple.velocity_flattery_rate = -0.5;
    simple.velocity_flattery_speed = 0.5;
    file.models.push(crate::parser::VfxModelGeometry {
        emit_vertices: vec![crate::parser::VfxEmitVertex {
            position: [5.0, 0.0, 0.0],
            ..Default::default()
        }],
        emit_vertex_numbers: vec![0],
        ..Default::default()
    });

    let mut quads = Vec::new();
    let runtime = VfxRuntime::new(&file);
    runtime.sample(1.0 / AVFX_FPS, &mut quads);
    assert_eq!(quads.len(), 1);
    let birth_x = powder::packed_position([1.0, 1.0, 3.0], true)[0];
    assert!((quads[0].position[0] - birth_x).abs() < 1.0e-5);

    runtime.sample(2.0 / AVFX_FPS, &mut quads);
    assert_eq!(quads.len(), 1);
    // The first ten 0.1-frame steps only decay velocity. The next ten
    // move by 2, then the half-strength cosine gate blends toward VBMN.
    assert!((quads[0].position[0] - ((birth_x + 2.0) * 0.5 + 2.5)).abs() < 1.0e-5);

    // SIPT=2 requires an external source before its birth gate opens.
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_position_type = 2;
    let runtime = VfxRuntime::new(&file);
    runtime.sample(1.0 / AVFX_FPS, &mut quads);
    assert!(quads.is_empty());
    runtime.sample(2.0 / AVFX_FPS, &mut quads);
    assert!(quads.is_empty());
}

#[test]
fn powder_position_packing_uses_binding_dependent_width() {
    let mut file = powder_emission_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 1;
    simple.injection_position_type = 1;
    simple.injection_vertex_bind_model_index = -1;
    simple.velocity_min = 0.0;
    simple.velocity_max = 0.0;
    let sample = |file: &AvfxFile| {
        let mut quads = Vec::new();
        VfxRuntime::new(file).sample(0.0, &mut quads);
        assert_eq!(quads.len(), 1);
        quads[0].position
    };
    let expected = |point: [f32; 3], resolution: f32| {
        let length = (point[0] * point[0] + point[1] * point[1] + point[2] * point[2]).sqrt();
        std::array::from_fn(|axis| {
            ((point[axis] / length * resolution).trunc() / resolution) * length
        })
    };
    assert_coordinate(sample(&file), expected([1.0, 1.0, 3.0], 32000.0));

    file.models.push(crate::parser::VfxModelGeometry {
        emit_vertex_numbers: vec![0],
        emit_vertices: vec![crate::parser::VfxEmitVertex {
            position: [-5.0, 2.0, 1.0],
            ..Default::default()
        }],
        ..Default::default()
    });
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_vertex_bind_model_index = 1;
    assert_coordinate(sample(&file), expected([1.0, 1.0, 3.0], 100.0));
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .velocity_flattery_rate = 1.0;
    assert_coordinate(sample(&file), expected([-5.0, 2.0, 1.0], 100.0));
}

#[test]
fn powder_birth_scatter_uses_the_birth_spawner_matrix() {
    for (position_type, model_index) in [(0, -1), (0, 0), (1, 0)] {
        let mut file = powder_emission_fixture();
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.create_count = 1;
        simple.create_area = [0.75, 1.25, 0.5];
        simple.injection_position_type = position_type;
        simple.injection_model_index = model_index;
        simple.injection_vertex_bind_model_index = -1;
        let sample = |file: &AvfxFile| {
            let mut quads = Vec::new();
            VfxRuntime::new(file).sample(0.0, &mut quads);
            assert_eq!(quads.len(), 1);
            quads[0].position
        };
        let local = sample(&file);
        file.emitters[0].position = axis3(Some(10.0), Some(20.0), Some(30.0));
        file.emitters[0].rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
        file.emitters[0].scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
        assert_coordinate(
            sample(&file),
            [
                10.0 - 3.0 * local[1],
                20.0 - 2.0 * local[0],
                30.0 + 4.0 * local[2],
            ],
        );
    }
}

#[test]
fn powder_binding_scatter_uses_an_independent_current_spawner_target() {
    let mut file = powder_emission_fixture();
    let particle = &mut file.particles[0];
    particle.position = axis3(Some(0.0), Some(0.0), Some(0.0));
    particle.rotation = axis3(None, None, Some(0.0));
    particle.scale = axis3(Some(1.0), Some(1.0), Some(1.0));
    for (axis, end) in [
        (&mut particle.position.x, 10.0),
        (&mut particle.position.y, 20.0),
        (&mut particle.position.z, 30.0),
        (&mut particle.rotation.z, std::f32::consts::FRAC_PI_2),
        (&mut particle.scale.x, 2.0),
        (&mut particle.scale.y, 3.0),
        (&mut particle.scale.z, 4.0),
    ] {
        let curve = axis.as_mut().unwrap();
        curve.keys.push(AvfxCurveKey {
            time: 20,
            z: end,
            ..curve.keys[0]
        });
    }
    let simple = particle.simple.as_mut().unwrap();
    simple.create_count = 1;
    simple.create_area = [0.75, 1.25, 0.5];
    simple.injection_position_type = 1;
    simple.injection_vertex_bind_model_index = 1;
    simple.velocity_min = 0.0;
    simple.velocity_max = 0.0;
    simple.velocity_flattery_rate = 0.0;
    file.models.push(crate::parser::VfxModelGeometry {
        emit_vertex_numbers: vec![0],
        emit_vertices: vec![crate::parser::VfxEmitVertex {
            position: [5.0, -2.0, 1.0],
            ..Default::default()
        }],
        ..Default::default()
    });
    let sample = |file: &AvfxFile, frame| {
        let mut quads = Vec::new();
        VfxRuntime::new(file).sample(frame / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), 1);
        quads[0].position
    };
    let birth = sample(&file, 0.0);
    assert_coordinate(sample(&file, 20.0), birth);
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .velocity_flattery_rate = 1.0;
    let bind_local = sample(&file, 0.0);
    let source_scatter: [f32; 3] =
        std::array::from_fn(|axis| birth[axis] - [1.0, 1.0, 3.0][axis]);
    let bind_scatter: [f32; 3] =
        std::array::from_fn(|axis| bind_local[axis] - [5.0, -2.0, 1.0][axis]);
    assert!(
        source_scatter
            .iter()
            .zip(bind_scatter)
            .any(|(a, b)| (a - b).abs() > 1e-4)
    );
    let bind_world = [
        10.0 - 3.0 * bind_local[1],
        20.0 + 2.0 * bind_local[0],
        30.0 + 4.0 * bind_local[2],
    ];
    assert_coordinate(sample(&file, 20.0), bind_world);
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .velocity_flattery_rate = 0.5;
    assert_coordinate(
        sample(&file, 20.0),
        std::array::from_fn(|axis| 0.5 * (birth[axis] + bind_world[axis])),
    );
}

#[test]
fn powder_simple_reuses_slots_only_after_death() {
    let mut file = powder_emission_fixture();
    file.models.clear();
    let particle = &mut file.particles[0];
    particle.position = axis3(Some(0.0), None, None);
    let curve = particle.position.x.as_mut().unwrap();
    curve.keys.push(AvfxCurveKey {
        time: 100,
        z: 100.0,
        ..curve.keys[0]
    });
    let simple = particle.simple.as_mut().unwrap();
    simple.create_count = 2;
    simple.create_interval = 1;
    simple.create_interval_life = 10;
    simple.create_new_after_delete = true;
    let sample = |frames| {
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(frames / AVFX_FPS, &mut quads);
        quads
    };
    let initial = sample(2.0);
    assert_eq!(initial.len(), 2);
    assert_eq!(initial, sample(3.0), "living slots must not be evicted");
    let reborn = sample(10.5);
    assert_eq!(reborn.len(), 2);
    assert!((reborn[0].position[0] - 10.0).abs() < 1.0e-5);
    assert!((reborn[1].position[0] - 1.0).abs() < 1.0e-5);
    assert_eq!(initial[0].orientation, reborn[0].orientation);
}

#[test]
fn powder_simple_uv_loop_sign_controls_death_rebirth_and_hold() {
    let mut file = powder_emission_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 1;
    simple.create_interval_life = 0;
    simple.uv_cell = [3, 1];
    simple.uv_interval = 2;
    let sample = |file: &AvfxFile, frames| {
        let mut quads = Vec::new();
        VfxRuntime::new(file).sample(frames / AVFX_FPS, &mut quads);
        quads
    };
    let step = (32767 / 3) as f32 / 32767.0;
    for (loops, frames, cell) in [(-1, 8.0, 2), (0, 8.0, 1), (-2, 8.0, 1), (-2, 14.0, 2)] {
        file.particles[0].simple.as_mut().unwrap().uv_loop_count = loops;
        let quads = sample(&file, frames);
        assert_eq!(quads.len(), 1, "UvLC={loops}, age={frames}");
        assert!((quads[0].uv_scales[0][0] - step).abs() < 1.0e-7);
        let left = quads[0].uv_origins[0][0] + 0.5 * (1.0 - step);
        assert!((left - cell as f32 * step).abs() < 1.0e-7);
    }
    file.particles[0].simple.as_mut().unwrap().uv_loop_count = 1;
    assert_eq!(sample(&file, 5.5).len(), 1);
    assert!(sample(&file, 6.0).is_empty());
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .create_new_after_delete = true;
    let reborn = sample(&file, 8.0);
    assert_eq!(reborn.len(), 1);
    assert!((reborn[0].uv_origins[0][0] - (step + 0.5 * (step - 1.0))).abs() < 1.0e-7);
}

#[test]
fn powder_simple_uv_random_range_and_horizontal_flip_are_independent() {
    let mut file = powder_emission_fixture();
    file.particles[0].uv_sets[0].scroll.x = Some(linear_curve(0.3));
    file.particles[0].uv_sets[0].scale.y = Some(linear_curve(2.0));
    file.particles[0].uv_sets[0].rotation = linear_curve(0.75);
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 64;
    simple.create_interval_count = 64;
    simple.create_interval_life = 0;
    simple.uv_cell = [8, 1];
    simple.uv_interval = 0;
    simple.uv_no_random = 1;
    simple.uv_reverse = true;
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(1.0, &mut quads);
    assert_eq!(quads.len(), 64);
    let step = (32767 / 8) as f32 / 32767.0;
    let mut cells = [false; 2];
    let mut flips = [false; 2];
    for quad in &quads {
        assert_eq!(quad.uv_rotations[0], 0.0);
        assert_eq!(quad.uv_scales[0][1], 1.0);
        let scale = quad.uv_scales[0][0];
        assert!((scale.abs() - step).abs() < 1.0e-7);
        let left = quad.uv_origins[0][0] + 0.5 * (1.0 - scale.abs());
        let cell = (left / step).round() as usize;
        assert!(cell < 2, "UvNR=1 yielded cell {cell}");
        cells[cell] = true;
        flips[usize::from(scale < 0.0)] = true;
    }
    assert_eq!(cells, [true; 2]);
    assert_eq!(flips, [true; 2]);
    let first = quads.clone();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert_eq!(first, quads, "UvIv=0 must hold the initial UV cell");
}

#[test]
fn powder_simple_lifetime_randomness_shifts_color_and_survives_rebirth() {
    let mut file = powder_emission_fixture();
    file.particles[0].color = color_curve(1.0, 1.0, 1.0, 1.0);
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 64;
    simple.create_interval_count = 64;
    simple.create_interval_life = 10;
    simple.create_life_random = 3;
    simple.create_new_after_delete = true;
    simple.colors = [[0, 0, 0, 255], [255; 4], [255; 4], [255; 4]];
    simple.frames = [0, 10, 10, 10];
    simple.scale_curve = 1.0;
    simple.scale_start = [1.0; 2];
    simple.scale_end = [3.0; 2];
    let mut early = Vec::new();
    let mut later = Vec::new();
    VfxRuntime::new(&file).sample(0.5 / AVFX_FPS, &mut early);
    VfxRuntime::new(&file).sample(14.5 / AVFX_FPS, &mut later);
    assert_eq!(early.len(), 64);
    assert_eq!(later.len(), 64);
    let mut offsets = [false; 7];
    for (a, b) in early.iter().zip(&later) {
        // (0.5 - offset) / 10, followed by the client color packing.
        let possible: Vec<_> = (-3..=3)
            .filter(|offset| {
                let expected = apricot_vertex_color([(0.5 - *offset as f32) / 10.0; 4])[0];
                (a.color[0] - expected).abs() < 1.0e-6
            })
            .collect();
        assert!(
            !possible.is_empty(),
            "non-integer palette offset: {:?}",
            a.color
        );
        assert!((a.size[0] - 1.1).abs() < 1.0e-6, "SC uses nominal CrIL");
        assert!(
            possible.into_iter().any(|offset| {
                let life = 10 + offset;
                let age = 14.5 % life as f32;
                let expected =
                    apricot_vertex_color([((age - offset as f32) / 10.0).min(1.0); 4])[0];
                let matches = (b.color[0] - expected).abs() < 1.0e-6
                    && (b.size[0] - (1.0 + age / 5.0)).abs() < 1.0e-6;
                if matches {
                    offsets[(offset + 3) as usize] = true;
                }
                matches
            }),
            "rebirth rerolled lifetime/color: {a:?} -> {b:?}"
        );
    }
    assert_eq!(offsets, [true; 7]);
}

#[test]
fn powder_simple_scale_exponent_is_not_clamped() {
    let mut file = powder_emission_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 1;
    simple.create_interval_life = 10;
    simple.scale_start = [2.0; 2];
    simple.scale_end = [4.0; 2];
    for (exponent, expected) in [(0.0, 4.0), (-1.0, 6.0), (2.0, 2.5)] {
        file.particles[0].simple.as_mut().unwrap().scale_curve = exponent;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(5.0 / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), 1);
        assert_eq!(quads[0].size, [expected; 2]);
    }
    file.particles[0].simple.as_mut().unwrap().scale_curve = -1.0;
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(quads.is_empty(), "singular scale must not reach the GPU");
}

#[test]
fn powder_simple_zero_creation_interval_births_all_slots() {
    let mut file = powder_emission_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_interval = 0;
    simple.create_interval_life = -1;
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(10.0, &mut quads);
    assert_eq!(quads.len(), 3);
}

#[test]
fn powder_without_simple_emits_one_quad_per_particle() {
    for keep_simple_payload in [false, true] {
        let mut file = powder_emission_fixture();
        file.particles[0].simple_anim_enable = false;
        if !keep_simple_payload {
            file.particles[0].simple = None;
        }
        file.particles[0].scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
        file.emitters[0].scale = axis3(Some(5.0), Some(7.0), Some(11.0));
        let runtime = VfxRuntime::new(&file);
        let mut quads = Vec::new();
        for time in [0.0, 0.5, 1.0] {
            runtime.sample(time, &mut quads);
            assert_eq!(quads.len(), 1, "time={time}, Smpl={keep_simple_payload}");
            assert!(quads[0].powder_single);
            assert_eq!(quads[0].size, [-5.0, 10.5]);
            assert_eq!(quads[0].parent_basis, VFX_IDENTITY_BASIS);
        }
    }
}

#[test]
fn powder_missing_enabled_simple_payload_does_not_emit_single_quad() {
    let mut file = powder_emission_fixture();
    file.particles[0].simple = None;
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.5, &mut quads);
    assert!(quads.is_empty());
}

#[test]
fn disc_sampling_retains_one_instance_and_full_scale() {
    let mut file = powder_emission_fixture();
    file.particles[0].particle_type = Some(ParticleType::Disc);
    file.particles[0].scale = axis3(Some(2.0), Some(3.0), Some(4.0));
    file.particles[0].data = AvfxParticleData::Disc(crate::parser::AvfxParticleDataDisc {
        parts_count: 1,
        parts_count_u: 2,
        parts_count_v: 64,
        angle: linear_curve(std::f32::consts::TAU),
        radius_begin: linear_curve(0.26),
        radius_end: linear_curve(0.26),
        width_begin: linear_curve(0.03),
        width_end: linear_curve(0.03),
        scaling_scale: 100,
        ..Default::default()
    });
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.5, &mut quads);
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].particle_type, Some(ParticleType::Disc));
    let disc = quads[0].disc.unwrap();
    assert_eq!(disc.counts, [1, 2, 64]);
    assert_eq!(disc.vertex_count(), 378);
    assert_eq!(disc.radius, [0.26; 2]);
    assert_eq!(disc.width, [0.03; 2]);
    assert_eq!(disc.scale_z, 4.0);
    assert_eq!(quads[0].size, [1.0, 1.5]);
}

#[test]
fn polygon_sampling_retains_truncated_count_and_full_scale() {
    let mut file = powder_emission_fixture();
    file.particles[0].particle_type = Some(ParticleType::Polygon);
    file.particles[0].scale = axis3(Some(2.0), Some(3.0), Some(4.0));
    file.particles[0].data =
        AvfxParticleData::Polygon(crate::parser::AvfxParticleDataPolygon {
            count: linear_curve(5.9),
            ..Default::default()
        });
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.5, &mut quads);
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].particle_type, Some(ParticleType::Polygon));
    assert_eq!(quads[0].polygon.unwrap().count, 5);
    assert_eq!(quads[0].polygon.unwrap().scale_z, 4.0);
    assert_eq!(quads[0].size, [1.0, 1.5]);
}

#[test]
fn windmill_consumes_uv_type_low_byte_and_keeps_one_instance() {
    let mut file = powder_emission_fixture();
    file.particles[0].particle_type = Some(ParticleType::Windmill);
    for raw in [0, 1, 256, 257, 2, -1] {
        file.particles[0].data = AvfxParticleData::Windmill { uv_type: raw };
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.5, &mut quads);
        if raw as u8 > 1 {
            assert!(quads.is_empty());
        } else {
            assert_eq!(quads.len(), 1);
            assert_eq!(quads[0].windmill_uv_type, raw as u8);
            assert_eq!(quads[0].particle_index, 0);
            assert_eq!(quads[0].particle_type, Some(ParticleType::Windmill));
        }
    }
}

#[test]
fn windmill_uses_single_powder_scale_rotation_and_color_rules() {
    let mut file = powder_emission_fixture();
    file.emitters[0].rotation = axis3(Some(0.8), Some(-0.9), Some(0.7));
    file.emitters[0].scale = axis3(Some(-2.0), Some(3.0), Some(0.5));
    file.emitters[0].particle_items[0].parent_influence_coord = 2;
    let particle = &mut file.particles[0];
    particle.simple_anim_enable = false;
    particle.rotation_order = 5;
    particle.rotation = axis3(Some(0.2), Some(-0.3), Some(0.4));
    particle.rotation_velocity[2] = linear_curve(0.02);
    particle.scale = axis3(Some(1.2), Some(-0.7), Some(2.0));
    particle.color = color_curve(-0.2, 0.1239, 12.0, 0.00399);
    let mut expected = Vec::new();
    VfxRuntime::new(&file).sample(0.5, &mut expected);
    file.particles[0].particle_type = Some(ParticleType::Windmill);
    // Smpl belongs to Powder and must not change Windmill's geometry.
    file.particles[0].simple_anim_enable = true;
    let mut actual = Vec::new();
    VfxRuntime::new(&file).sample(0.5, &mut actual);
    assert_eq!(actual.len(), 1);
    assert_eq!(actual[0].color, expected[0].color);
    assert_eq!(actual[0].size, expected[0].size);
    assert_eq!(actual[0].orientation, expected[0].orientation);
    assert_eq!(actual[0].parent_basis, expected[0].parent_basis);
    assert_eq!(actual[0].position, expected[0].position);
    assert!(!actual[0].powder_single);
}

#[test]
fn powder_single_color_uses_client_fixed_point_range_and_truncation() {
    let mut file = powder_emission_fixture();
    let particle = &mut file.particles[0];
    particle.simple_anim_enable = false;
    particle.color = color_curve(-0.2, 0.1239, 12.0, 0.00399);
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert_eq!(quads.len(), 1);
    for (actual, expected) in quads[0].color.into_iter().zip([0.0, 0.123, 10.0, 0.003]) {
        assert!((actual - expected).abs() < 1.0e-6, "{actual} != {expected}");
    }
}

#[test]
fn powder_simple_color_multiplies_full_particle_color_before_quantization() {
    let mut file = powder_emission_fixture();
    file.particles[0].color = AvfxColorCurve {
        brightness: Some(linear_curve(2.0)),
        scale_rgb: Some(crate::parser::AvfxColorScaleRgb {
            r: Some(linear_curve(0.5)),
            g: Some(linear_curve(2.0)),
            b: Some(linear_curve(-1.0)),
        }),
        scale_alpha: Some(linear_curve(0.25)),
        ..color_curve(0.25, 0.5, 0.75, 0.8)
    };
    file.particles[0].simple.as_mut().unwrap().colors = [[128, 64, 255, 128]; 4];
    for draw_mode in 0..=12 {
        file.particles[0].draw_mode = draw_mode;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert_eq!(quads.len(), 1);
        for (actual, expected) in quads[0].color.into_iter().zip([0.125, 0.501, 0.0, 0.100]) {
            assert!(
                (actual - expected).abs() < 1.0e-6,
                "RMT={draw_mode}: {actual} != {expected}"
            );
        }
    }

    file.particles[0].color = color_curve(30.0, 0.1239, 0.0, 0.00399);
    file.particles[0].simple.as_mut().unwrap().colors = [[128, 255, 255, 255]; 4];
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    for (actual, expected) in quads[0].color.into_iter().zip([10.0, 0.123, 0.0, 0.003]) {
        assert!((actual - expected).abs() < 1.0e-6, "{actual} != {expected}");
    }
}

#[test]
fn powder_simple_color_uses_looped_particle_age_and_each_childs_age() {
    let mut file = powder_emission_fixture();
    let particle = &mut file.particles[0];
    particle.loop_start = 0;
    particle.loop_end = 10;
    particle.color = color_curve(1.0, 0.5, 0.25, 1.0);
    let mut alpha = linear_curve(0.0);
    let mut last = alpha.keys[0].clone();
    last.time = 10;
    last.z = 1.0;
    alpha.keys.push(last);
    particle.color.alpha = Some(alpha);
    let simple = particle.simple.as_mut().unwrap();
    simple.colors = [[0; 4], [255; 4], [0; 4], [255; 4]];
    simple.frames = [0, 10, 20, 30];
    let runtime = VfxRuntime::new(&file);
    let mut quads = Vec::new();
    runtime.sample(0.5, &mut quads);
    assert_eq!(quads.len(), 2);
    // Col is at frame 5; the children are at frames 15 and 5.
    for quad in &quads {
        for (actual, expected) in quad.color.into_iter().zip([0.5, 0.25, 0.125, 0.25]) {
            assert!((actual - expected).abs() < 1.0e-6, "{actual} != {expected}");
        }
    }
    runtime.sample(0.0, &mut quads);
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].color, [0.0; 4]);
}

#[test]
fn powder_simple_color_keeps_particle_random_channels() {
    let mut file = powder_emission_fixture();
    file.particles[0].color = color_curve(0.4, 0.3, 0.2, 0.6);
    file.particles[0].color.random =
        [0.2, 0.3, 0.1, 0.2, 0.5].map(|value| Some(linear_curve(value)));
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert_eq!(quads.len(), 1);
    let actual = quads[0].color;
    // A white Smpl palette must preserve the ordinary Col evaluator's random
    // channels. Non-Smpl Powder uses the same fixed-point vertex format.
    file.particles[0].simple_anim_enable = false;
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert_eq!(actual, quads[0].color);
    assert_ne!(actual, [0.4, 0.3, 0.2, 0.6]);
}

#[test]
fn powder_single_rotates_zxy_and_inherits_only_parent_euler_z() {
    for order in 0..6 {
        for (mode, always, inherited_z) in [
            (6, false, 0.0),
            (1, false, 0.0),
            (3, false, 1.0),
            (2, false, 1.5),
            (1, true, 1.5),
        ] {
            let mut file = powder_emission_fixture();
            let emitter = &mut file.emitters[0];
            emitter.rotation = axis3(Some(0.8), Some(-0.9), None);
            let mut parent_z = linear_curve(1.0);
            parent_z.keys.push(AvfxCurveKey {
                time: 30,
                z: 2.0,
                ..parent_z.keys[0]
            });
            emitter.rotation.z = Some(parent_z);
            emitter.particle_items[0].parent_influence_coord = mode;
            emitter.particle_items[0].influence_coord_rot = always;
            let particle = &mut file.particles[0];
            particle.simple_anim_enable = false;
            particle.rotation_order = order;
            particle.rotation = axis3(Some(0.2), Some(-0.3), Some(0.4));
            particle.rotation_velocity[2] = linear_curve(0.02);
            let mut quads = Vec::new();
            VfxRuntime::new(&file).sample(0.5, &mut quads);
            assert_eq!(quads.len(), 1);
            // Powder VS1 uses Rot plus parent Z; VR does not add drawing angles.
            let (sx, cx) = 0.2_f32.sin_cos();
            let (sy, cy) = (-0.3_f32).sin_cos();
            let (sz, cz) = (0.4_f32 + inherited_z).sin_cos();
            for [x, y, _] in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
                let a = x * cz - y * sz;
                let b = x * sz + y * cz;
                let expected = [a * cy + b * sx * sy, b * cx, b * sx * cy - a * sy];
                let actual = quat_rotate(quads[0].orientation, [x, y, 0.0]);
                for axis in 0..3 {
                    assert!(
                        (actual[axis] - expected[axis]).abs() < 1.0e-5,
                        "ROT={order}, PICd={mode}: {actual:?} != {expected:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn powder_emission_uses_spawner_transform_at_each_birth() {
    let a = std::f32::consts::FRAC_1_SQRT_2;
    let packed = powder::packed_position([1.0, 1.0, 3.0], false);
    for sx in [2.0, -2.0, 0.0] {
        for model_index in [-1, 0] {
            let mut file = powder_emission_fixture();
            let emitter = &mut file.emitters[0];
            emitter.position = axis3(Some(10.0), Some(20.0), Some(30.0));
            emitter.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
            emitter.scale = axis3(Some(sx), Some(3.0), Some(4.0));
            let particle = &mut file.particles[0];
            particle.position = axis3(Some(1.0), Some(2.0), Some(-1.0));
            let curve = particle.position.x.as_mut().unwrap();
            curve.keys.push(AvfxCurveKey {
                time: 20,
                z: 5.0,
                ..curve.keys[0]
            });
            particle.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_4));
            particle.scale = axis3(Some(0.5), Some(2.0), Some(0.0));
            particle.simple.as_mut().unwrap().injection_model_index = model_index;
            let runtime = VfxRuntime::new(&file);
            for frame in [0.0, 25.0, 10.0, 20.0, 35.0] {
                let mut quads = Vec::new();
                runtime.sample(frame / AVFX_FPS, &mut quads);
                assert_eq!(quads.len(), ((frame / 10.0) as usize + 1).min(3));
                for (event, quad) in quads.iter().enumerate() {
                    // T(10,20,30) Rz(90) S(sx,3,4) applied to the
                    // animated position plus Rz(45) S(.5,2,0) packed model point.
                    let px = 1.0 + event as f32 * 2.0;
                    let offset = if model_index < 0 {
                        [0.0; 3]
                    } else {
                        [
                            -3.0 * a * (0.5 * packed[0] + 2.0 * packed[1]),
                            sx * a * (0.5 * packed[0] - 2.0 * packed[1]),
                            0.0,
                        ]
                    };
                    let expected = [4.0 + offset[0], 20.0 + sx * px + offset[1], 26.0];
                    for (actual, expected) in quad.position.into_iter().zip(expected) {
                        assert!(
                            (actual - expected).abs() < 1e-5,
                            "sx={sx}, model={model_index}, frame={frame}, event={event}: {:?} != {expected}",
                            quad.position
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn powder_births_capture_emitter_following_and_spawner_motion() {
    let a = std::f32::consts::FRAC_1_SQRT_2;
    for (influence, expected) in [
        (
            2,
            [[2.0, 0.0, 0.0], [5.0 - a, 9.0 * a, 0.0], [30.0, 6.0, 0.0]],
        ),
        (3, [[2.0, 0.0, 0.0], [2.0, 5.0, 0.0], [2.0, 10.0, 0.0]]),
        (
            4,
            [[2.0, 0.0, 0.0], [5.0 - a, 9.0 * a, 0.0], [30.0, 6.0, 0.0]],
        ),
        (
            1,
            [[2.0, 0.0, 0.0], [1.0 + a, 5.0 + a, 0.0], [1.0, 11.0, 0.0]],
        ),
    ] {
        let mut file = powder_emission_fixture();
        file.models[0].emit_vertices[0].position = [1.0, 0.0, 0.0];
        let emitter = &mut file.emitters[0];
        emitter.particle_items[0].parent_influence_coord = influence;
        emitter.particle_items[0].influence_coord_rot = true;
        emitter.particle_items[0].influence_coord_scale = false;
        emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
            injection_speed: linear_curve(0.5),
            ..upward_cone()
        }));
        emitter.position = axis3(Some(0.0), None, None);
        let curve = emitter.position.x.as_mut().unwrap();
        curve.keys.push(AvfxCurveKey {
            time: 10,
            z: 5.0,
            ..curve.keys[0]
        });
        curve.keys.push(AvfxCurveKey {
            time: 20,
            z: 40.0,
            ..curve.keys[0]
        });
        emitter.scale = axis3(Some(1.0), Some(1.0), Some(1.0));
        let curve = emitter.scale.x.as_mut().unwrap();
        curve.keys.push(AvfxCurveKey {
            time: 20,
            z: 3.0,
            ..curve.keys[0]
        });
        emitter.rotation = axis3(None, None, Some(0.0));
        let curve = emitter.rotation.z.as_mut().unwrap();
        curve.keys.push(AvfxCurveKey {
            time: 20,
            z: std::f32::consts::FRAC_PI_2,
            ..curve.keys[0]
        });
        file.particles[0].position = axis3(Some(1.0), None, None);
        let runtime = VfxRuntime::new(&file);
        for frame in [20.0, 35.0, 10.0, 0.0] {
            let mut quads = Vec::new();
            runtime.sample(frame / AVFX_FPS, &mut quads);
            assert_eq!(quads.len(), ((frame / 10.0) as usize + 1).min(3));
            for (quad, expected) in quads.iter().zip(expected) {
                for (actual, expected) in quad.position.into_iter().zip(expected) {
                    assert!(
                        (actual - expected).abs() < 1e-5,
                        "influence={influence}, frame={frame}: {:?} != {expected}",
                        quad.position
                    );
                }
            }
        }
    }
}

#[test]
fn powder_births_keep_emitter_and_looping_particle_clocks_separate() {
    let mut file = powder_emission_fixture();
    file.models[0].emit_vertices[0].position = [1.0, 0.0, 0.0];
    let emitter = &mut file.emitters[0];
    emitter.create_interval = linear_curve(10.0);
    emitter.create_count = frame_ramp(0.0, 1.0, 0, 10);
    emitter.create_count.keys[1].interpolation = AvfxCurveKey::INTERPOLATION_STEP;
    emitter.particle_items[0].parent_influence_coord = 2;
    emitter.position = axis3(Some(0.0), None, None);
    let curve = emitter.position.x.as_mut().unwrap();
    curve.keys.push(AvfxCurveKey {
        time: 100,
        z: 100.0,
        ..curve.keys[0]
    });
    let particle = &mut file.particles[0];
    particle.life = AvfxLife {
        enabled: true,
        value: 50.0,
        ..Default::default()
    };
    particle.loop_end = 15;
    particle.position = axis3(None, Some(0.0), None);
    let curve = particle.position.y.as_mut().unwrap();
    curve.keys.push(AvfxCurveKey {
        time: 30,
        z: 30.0,
        ..curve.keys[0]
    });
    let runtime = VfxRuntime::new(&file);
    for frame in [35.0, 15.0, 25.0] {
        let mut quads = Vec::new();
        runtime.sample(frame / AVFX_FPS, &mut quads);
        let expected: Vec<_> = (1..=frame as usize / 10)
            .flat_map(|parent_event| {
                (0..3).filter_map(move |child_event| {
                    let birth = (parent_event + child_event) as f32 * 10.0;
                    (birth <= frame).then_some([
                        birth + 1.0,
                        (child_event * 10 % 15) as f32,
                        0.0,
                    ])
                })
            })
            .collect();
        assert_eq!(quads.len(), expected.len());
        for (quad, expected) in quads.iter().zip(expected) {
            for (actual, expected) in quad.position.into_iter().zip(expected) {
                assert!(
                    (actual - expected).abs() < 1e-5,
                    "frame={frame}: {:?} != {expected}",
                    quad.position
                );
            }
        }
    }
}

#[test]
fn tc1_null_texture_list_entry_does_not_use_ignored_scalar_texture() {
    let mut file = fixture_file();
    for index in [-1, 2, 255] {
        let texture = file.particles[0].texture_color1.as_mut().unwrap();
        texture.texture_list = vec![255, 1];
        texture.mask_texture_index = 255;
        texture.texture_index = index;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert!(!quads.is_empty());
        assert!(
            quads
                .iter()
                .all(|quad| quad.texture_indexes[0] == -1 && !quad.texture1_is_shape_mask)
        );
    }
}

#[test]
fn tc1_animated_texture_selection_uses_client_integer_and_signed_byte_rules() {
    let mut texture = crate::parser::AvfxParticleTexture {
        enabled: true,
        texture_index: 7,
        mask_texture_index: -1,
        texture_list: vec![2, 3, 255, 128],
        tex_n: Some(crate::parser::AvfxCurve {
            keys: vec![crate::parser::AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: 0.0,
                y: 0.0,
                z: 2.9,
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(
        tc1_texture_index(
            &texture,
            CurveAges {
                local: 0.0,
                total: 0.0
            },
            1
        ),
        -1
    );
    texture.tex_n.as_mut().unwrap().keys[0].z = 3.9;
    assert_eq!(
        tc1_texture_index(
            &texture,
            CurveAges {
                local: 0.0,
                total: 0.0
            },
            1
        ),
        -128
    );
    texture.texture_list.push(253);
    texture.tex_n.as_mut().unwrap().keys[0].z = 4.9;
    assert_eq!(
        tc1_texture_index(
            &texture,
            CurveAges {
                local: 0.0,
                total: 0.0
            },
            1
        ),
        -3
    );
    texture.tex_n.as_mut().unwrap().keys[0].z = -1.9;
    assert_eq!(
        tc1_texture_index(
            &texture,
            CurveAges {
                local: 0.0,
                total: 0.0
            },
            1
        ),
        -3
    );
    texture.texture_list = vec![10, 11];
    texture.tex_n.as_mut().unwrap().keys[0].z = 0.75;
    texture.tex_n_random = Some(crate::parser::AvfxCurve {
        random_type: 1,
        keys: vec![crate::parser::AvfxCurveKey {
            time: 0,
            interpolation: 1,
            x: 0.0,
            y: 0.0,
            z: 1.0,
        }],
        ..Default::default()
    });
    assert_eq!(
        tc1_texture_index(
            &texture,
            CurveAges {
                local: 0.0,
                total: 0.0
            },
            1
        ),
        11
    );
    texture.tex_n = None;
    texture.tex_n_random = None;
    texture.texture_index = 1;
    assert_eq!(
        tc1_texture_index(
            &texture,
            CurveAges {
                local: 0.0,
                total: 0.0
            },
            1
        ),
        10
    );
}

#[test]
fn tc1_builtin_texture_sources_precede_list_selection() {
    let mut texture = crate::parser::AvfxParticleTexture {
        enabled: true,
        texture_index: 7,
        texture_list: vec![2],
        use_screen_copy: true,
        ..Default::default()
    };
    let ages = CurveAges {
        local: 0.0,
        total: 0.0,
    };
    assert_eq!(tc1_texture_index(&texture, ages, 1), -2);
    texture.previous_frame_copy = true;
    assert_eq!(tc1_texture_index(&texture, ages, 1), -3);
    texture.use_screen_copy = false;
    texture.use_chara_portrait = true;
    assert_eq!(tc1_texture_index(&texture, ages, 1), -5);
    texture.use_chara_portrait = false;
    texture.texture_list.clear();
    assert_eq!(tc1_texture_index(&texture, ages, 1), -1);
}

#[test]
fn tc1_builtin_list_entries_keep_color_conversion_and_sampler_state() {
    let mut particle = quad_particle();
    let tc1 = particle.texture_color1.as_mut().unwrap();
    tc1.color_to_alpha = true;
    tc1.texture_border_u = 2;
    tc1.texture_border_v = 1;
    tc1.calculate_color = 1;
    tc1.calculate_alpha = 1;

    for (entry, source) in [(254, -2), (253, -3), (251, -5)] {
        let tc1 = particle.texture_color1.as_mut().unwrap();
        tc1.texture_list = vec![entry];
        tc1.mask_texture_index = entry;
        let resolved = ResolvedTexture::of(&particle, 0.0, 1);
        assert_eq!(resolved.texture_indexes[0], source);
        assert!(resolved.color_to_alpha[0]);
        assert_eq!(resolved.texture_borders[0], [2, 1]);
        assert!(!resolved.texture1_use_screen_copy);
    }

    let tc1 = particle.texture_color1.as_mut().unwrap();
    tc1.use_screen_copy = true;
    tc1.previous_frame_copy = true;
    let resolved = ResolvedTexture::of(&particle, 0.0, 1);
    assert_eq!(resolved.texture_indexes[0], -3);
    assert!(resolved.color_to_alpha[0]);
    assert!(resolved.texture1_use_screen_copy);
}

#[test]
fn signed_model_list_entries_and_document_count_bound_the_draw() {
    let mut file = fixture_file();
    file.models = vec![
        crate::parser::VfxModelGeometry {
            draw: Some(crate::parser::VfxDrawModel::default()),
            ..Default::default()
        };
        256
    ];
    file.particles[0].particle_type = Some(ParticleType::Model);
    file.particles[0].data = AvfxParticleData::Model {
        model_number_random_value: 0,
        model_number_random_type: 0,
        model_number_random_interval: 0,
        fresnel_type: 0,
        directional_light_type: 0,
        point_light_type: 0,
        is_lightning: false,
        is_morph: false,
        model_indexes: vec![255, 254],
        animation_number: None,
        morph: None,
        fresnel_curve: None,
        fresnel_curve_random: None,
        fresnel_rotation: None,
        color_begin: Default::default(),
        color_end: Default::default(),
    };
    let mut meshes = Vec::new();
    VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
    assert!(meshes.is_empty());

    for (count, index, drawn) in [
        (256, 127, false),
        (128, 0, false),
        (127, 126, true),
        (127, 127, false),
        (127, 128, false),
        (127, 254, false),
    ] {
        file.models.truncate(count);
        let AvfxParticleData::Model { model_indexes, .. } = &mut file.particles[0].data else {
            unreachable!();
        };
        model_indexes[0] = index;
        meshes.clear();
        VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
        assert_eq!(!meshes.is_empty(), drawn, "MdNo={index}");
        if drawn {
            assert!(meshes.iter().all(|mesh| mesh.model_index == index as usize));
        }
    }

    // LightModel compiles the low byte of its scalar MNO.
    file.particles[0].particle_type = Some(ParticleType::LightModel);
    file.particles[0].data = AvfxParticleData::LightModel { model_index: 255 };
    VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
    assert!(meshes.is_empty());
}

#[test]
fn later_color_layers_use_txno_even_when_tlst_is_present() {
    let mut particle = quad_particle();
    for (layer, texture_index) in [
        (&mut particle.texture_color2, 3),
        (&mut particle.texture_color3, 4),
        (&mut particle.texture_color4, 5),
    ] {
        *layer = Some(AvfxParticleTexture {
            enabled: true,
            texture_index,
            mask_texture_index: 0,
            texture_list: vec![0],
            ..Default::default()
        });
    }
    let texture = ResolvedTexture::of(&particle, 0.0, 1);
    assert_eq!(texture.texture_indexes, [2, 3, 4, 5]);
    assert!(texture.texture1_is_shape_mask);
}

#[test]
fn model_number_curve_selects_the_static_model_pool_subset() {
    let mut particle = AvfxParticle {
        data: AvfxParticleData::Model {
            model_number_random_value: 0,
            model_number_random_type: 5,
            model_number_random_interval: 0,
            fresnel_type: 0,
            directional_light_type: 0,
            point_light_type: 0,
            is_lightning: false,
            is_morph: false,
            model_indexes: vec![10, 11, 255],
            animation_number: Some(linear_curve(-1.9)),
            morph: None,
            fresnel_curve: None,
            fresnel_curve_random: None,
            fresnel_rotation: None,
            color_begin: Default::default(),
            color_end: Default::default(),
        },
        ..Default::default()
    };
    let ages = CurveAges {
        local: 0.0,
        total: 0.0,
    };
    assert_eq!(model_particle_index(&particle, ages, 0), 11);

    let set_model_number = |particle: &mut AvfxParticle, value| {
        let AvfxParticleData::Model {
            animation_number, ..
        } = &mut particle.data
        else {
            unreachable!();
        };
        *animation_number = Some(linear_curve(value));
    };
    set_model_number(&mut particle, 2.9);
    assert_eq!(model_particle_index(&particle, ages, 0), -1);
    set_model_number(&mut particle, f32::NAN);
    assert_eq!(model_particle_index(&particle, ages, 0), -1);
    set_model_number(&mut particle, 2_147_483_648.0);
    assert_eq!(model_particle_index(&particle, ages, 0), -1);

    set_model_number(&mut particle, 1.0);
    let AvfxParticleData::Model {
        model_number_random_value,
        ..
    } = &mut particle.data
    else {
        unreachable!();
    };
    *model_number_random_value = 1;
    // Always variants do not initialize the Model-number birth cache.
    assert_eq!(model_particle_index(&particle, ages, 0), 11);
    let AvfxParticleData::Model {
        model_number_random_value,
        model_number_random_interval,
        ..
    } = &mut particle.data
    else {
        unreachable!();
    };
    *model_number_random_value = 0;
    *model_number_random_interval = 1;
    assert_eq!(model_particle_index(&particle, ages, 0), 10);
}

#[test]
fn model_number_first_random_types_use_client_integer_ranges() {
    assert_eq!(model_number_random_base_from_unit(4, 0, 0), -4);
    assert_eq!(model_number_random_base_from_unit(4, 0, u16::MAX), 4);
    assert_eq!(model_number_random_base_from_unit(4, 1, 0), 0);
    assert_eq!(model_number_random_base_from_unit(4, 1, u16::MAX), 4);
    assert_eq!(model_number_random_base_from_unit(4, 2, 0), -4);
    assert_eq!(model_number_random_base_from_unit(4, 2, u16::MAX), 0);
    for random_type in 3..=5 {
        assert_eq!(
            model_number_random_base_from_unit(4, random_type, u16::MAX),
            0
        );
    }
    assert_eq!(model_number_random_base_from_unit(0, 0, u16::MAX), 0);
    assert_eq!(model_number_random_base_from_unit(-4, 0, u16::MAX), 0);
    assert_eq!(model_number_random_base_from_unit(4, 99, u16::MAX), 0);

    for random_type in 0..=5 {
        let first = model_number_random_base(9, random_type, 1234);
        let repeated = model_number_random_base(9, random_type, 1234);
        assert_eq!(first, repeated);
    }
}

#[test]
fn particle_color_uses_channel_scales_and_brightness_for_every_draw_mode() {
    let mut file = fixture_file();
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(crate::parser::VfxDrawModel::default()),
        ..Default::default()
    });
    file.particles[0].color = AvfxColorCurve {
        brightness: Some(linear_curve(2.0)),
        scale_rgb: Some(crate::parser::AvfxColorScaleRgb {
            r: Some(linear_curve(0.5)),
            g: Some(linear_curve(2.0)),
            b: Some(linear_curve(-1.0)),
        }),
        scale_alpha: Some(linear_curve(0.25)),
        ..color_curve(0.25, 0.5, 0.75, 0.8)
    };
    let expected = [0.25, 2.0, -1.5, 0.2];
    for draw_mode in 0..=12 {
        file.particles[0].draw_mode = draw_mode;
        file.particles[0].particle_type = Some(ParticleType::Quad);
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert!(!quads.is_empty());
        for quad in quads {
            assert_eq!(quad.color, expected, "RMT={draw_mode}");
        }

        file.particles[0].particle_type = Some(ParticleType::LightModel);
        file.particles[0].data = AvfxParticleData::LightModel { model_index: 0 };
        let mut meshes = Vec::new();
        VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
        assert!(!meshes.is_empty());
        for mesh in meshes {
            assert_eq!(mesh.color, expected, "RMT={draw_mode}");
        }
    }
}

#[test]
fn color_scales_include_random_offsets_and_preserve_empty_defaults() {
    let mut cc = color_curve(0.25, 0.5, 0.75, 0.8);
    cc.brightness = Some(linear_curve(2.0));
    cc.random = [0.2, 0.3, 0.4, 0.1, 0.5].map(|value| Some(linear_curve(value)));
    for seed in [0, 17, 999] {
        let base = color_curve_seeded(&cc, 5.0, seed);
        let mut scaled = cc.clone();
        scaled.scale_rgb = Some(crate::parser::AvfxColorScaleRgb {
            r: Some(linear_curve(0.5)),
            g: Some(AvfxCurve::default()),
            b: Some(linear_curve(-2.0)),
        });
        scaled.scale_alpha = Some(linear_curve(0.25));
        let actual = color_curve_seeded(&scaled, 5.0, seed);
        for (actual, expected) in
            actual
                .into_iter()
                .zip([base[0] * 0.5, base[1], base[2] * -2.0, base[3] * 0.25])
        {
            assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
        }
    }
}

#[test]
fn preview_color_skips_single_zero_and_disabled_random_additions() {
    let mut color = color_curve(-0.0, -0.0, -0.0, -0.0);
    for mode in [0, 1, 2, 3, 4, 5, 6, 7, 14, 15] {
        color.random = std::array::from_fn(|_| {
            Some(AvfxCurve {
                random_type: mode,
                ..linear_curve(-0.0)
            })
        });
        for seed in 0..8 {
            assert_eq!(
                color_curve_seeded(&color, 0.0, seed).map(f32::to_bits),
                [0x8000_0000; 4]
            );
        }
        if mode & 7 >= 6 {
            color.random = std::array::from_fn(|_| {
                Some(AvfxCurve {
                    random_type: mode,
                    ..linear_curve(2.0)
                })
            });
            assert_eq!(
                color_curve_seeded(&color, 0.0, 17).map(f32::to_bits),
                [0x8000_0000; 4]
            );
        }
    }
    let mut file = fixture_file();
    file.particles[0].color = color;
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(!quads.is_empty());
    assert!(
        quads
            .iter()
            .all(|quad| quad.color.map(f32::to_bits) == [0x8000_0000; 4])
    );
}

fn animated_parent_color() -> AvfxColorCurve {
    let mut color = color_curve(1.0, 0.25, 0.5, 0.8);
    let rgb = color.rgb.as_mut().unwrap();
    rgb.keys.push(AvfxCurveKey {
        time: 30,
        x: 4.0,
        ..rgb.keys[0]
    });
    color
}

fn assert_color(actual: [f32; 4], expected: [f32; 4]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1.0e-5, "{actual} != {expected}");
    }
}

#[test]
fn parent_color_modes_apply_to_quad_mesh_powder_and_windmill() {
    let mut file = fixture_file();
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(crate::parser::VfxDrawModel::default()),
        ..Default::default()
    });
    file.emitters[0].life.value = 120.0;
    file.emitters[0].create_count = linear_curve(1.0);
    file.emitters[0].create_interval = linear_curve(10.0);
    file.emitters[0].particle_items[0].create_count = 1;
    file.emitters[0].color = animated_parent_color();
    file.emitters[0].color.brightness = Some(linear_curve(2.0));
    file.emitters[0].color.scale_alpha = Some(linear_curve(0.5));
    file.particles[0].color = color_curve(2.0, -0.5, 12.0, 0.6);
    // A particle's local curve loop must not rewind its parent color clock.
    file.particles[0].loop_start = 3;
    file.particles[0].loop_end = 7;
    for kind in [
        ParticleType::Quad,
        ParticleType::LightModel,
        ParticleType::Powder,
        ParticleType::Windmill,
    ] {
        file.particles[0].particle_type = Some(kind);
        file.particles[0].data = if kind == ParticleType::LightModel {
            AvfxParticleData::LightModel { model_index: 0 }
        } else {
            AvfxParticleData::None
        };
        for mode in [0, 1, 2, 8] {
            file.emitters[0].particle_items[0].parent_influence_color = mode;
            let runtime = VfxRuntime::new(&file);
            for frame in [12.0, 18.0, 12.0] {
                let colors: Vec<_> = if kind == ParticleType::LightModel {
                    let mut meshes = Vec::new();
                    runtime.sample_mesh(frame / AVFX_FPS, &mut meshes);
                    meshes.into_iter().map(|m| m.color).collect()
                } else {
                    let mut quads = Vec::new();
                    runtime.sample(frame / AVFX_FPS, &mut quads);
                    quads.into_iter().map(|q| q.color).collect()
                };
                assert_eq!(colors.len(), 2);
                for (birth, actual) in [0.0, 10.0].into_iter().zip(colors) {
                    let mut expected = if mode == 0 {
                        [2.0, -0.5, 12.0, 0.6]
                    } else {
                        let parent_age = if mode == 1 { birth } else { frame };
                        [4.0 * (1.0 + parent_age / 10.0), -0.25, 12.0, 0.24]
                    };
                    if matches!(kind, ParticleType::Powder | ParticleType::Windmill) {
                        expected = expected
                            .map(|v: f32| (v * 1000.0).clamp(0.0, 10000.0).trunc() * 0.001);
                    }
                    assert_color(actual, expected);
                }
            }
        }
    }
}

#[test]
fn parent_color_follows_nested_emitter_clocks_and_snapshots() {
    let mut file = fixture_file();
    let mut child = file.emitters[0].clone();
    child.life.value = 100.0;
    child.child_limit = 1;
    child.create_count = frame_ramp(0.0, 1.0, 0, 4);
    child.create_count.keys[1].interpolation = AvfxCurveKey::INTERPOLATION_STEP;
    child.create_interval = linear_curve(4.0);
    child.particle_items[0].create_count = 1;
    child.color = animated_parent_color();
    let root = &mut file.emitters[0];
    root.life.value = 100.0;
    root.child_limit = 1;
    root.create_interval = linear_curve(5.0);
    root.create_count = frame_ramp(0.0, 1.0, 0, 5);
    root.create_count.keys[1].interpolation = AvfxCurveKey::INTERPOLATION_STEP;
    root.particle_items.clear();
    root.color = animated_parent_color();
    root.emitter_items = vec![AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        create_count: 1,
        create_probability: 100,
        ..Default::default()
    }];
    file.emitters.push(child);
    file.particles[0].color = color_curve(2.0, 2.0, 2.0, 0.5);
    for emitter_mode in 0..=2 {
        file.emitters[0].emitter_items[0].parent_influence_color = emitter_mode;
        for particle_mode in 0..=2 {
            file.emitters[1].particle_items[0].parent_influence_color = particle_mode;
            let mut quads = Vec::new();
            VfxRuntime::new(&file).sample(0.5, &mut quads);
            assert_eq!(quads.len(), 1);
            let mut expected = [2.0, 2.0, 2.0, 0.5];
            if particle_mode != 0 {
                let frame = if particle_mode == 1 { 9.0 } else { 15.0 };
                let child_color = [1.0 + (frame - 5.0) / 10.0, 0.25, 0.5, 0.8];
                expected = std::array::from_fn(|i| expected[i] * child_color[i]);
                if emitter_mode != 0 {
                    let parent_frame = if emitter_mode == 1 { 5.0 } else { frame };
                    let root_color = [1.0 + parent_frame / 10.0, 0.25, 0.5, 0.8];
                    expected = std::array::from_fn(|i| expected[i] * root_color[i]);
                }
            }
            assert_color(quads[0].color, expected);
        }
    }
}

#[test]
fn parent_color_always_uses_continuous_timeline_root_age() {
    let mut file = fixture_file();
    file.emitters[0].life.value = 10.0;
    file.emitters[0].create_interval = linear_curve(20.0);
    file.emitters[0].create_count = linear_curve(1.0);
    file.emitters[0].particle_items[0].create_count = 1;
    file.emitters[0].color = animated_parent_color();
    file.particles[0].color = color_curve(1.0, 1.0, 1.0, 1.0);
    for mode in [1, 2] {
        file.emitters[0].particle_items[0].parent_influence_color = mode;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.5, &mut quads);
        assert_eq!(quads.len(), 1);
        for quad in quads {
            assert_color(
                quad.color,
                [if mode == 1 { 1.0 } else { 2.5 }, 0.25, 0.5, 0.8],
            );
        }
    }
}

#[test]
fn parent_color_randomness_belongs_to_emitter_instance() {
    let mut file = fixture_file();
    file.emitters[0].color = color_curve(0.5, 0.5, 0.5, 0.5);
    file.emitters[0].color.random = [Some(linear_curve(0.4)), None, None, None, None];
    file.emitters[0].particle_items[0].parent_influence_color = 2;
    file.particles[0].color = color_curve(1.0, 1.0, 1.0, 1.0);
    let runtime = VfxRuntime::new(&file);
    let mut first = Vec::new();
    runtime.sample(0.5, &mut first);
    assert_eq!(first.len(), 4);
    assert_eq!(first[0].color[1..], [0.5; 3]);
    assert!(first[0].color[0] != 0.5);
    assert!(first.iter().all(|q| q.color == first[0].color));
    let mut later = Vec::new();
    runtime.sample(1.5, &mut later);
    assert!(later.iter().all(|q| q.color == later[0].color));
    assert_eq!(first[0].color, later[0].color);
    runtime.sample(0.5, &mut later);
    assert_eq!(first, later);
}

#[test]
fn parent_color_powder_children_use_spawner_color_before_palette_quantization() {
    let mut file = powder_emission_fixture();
    file.emitters[0].color = animated_parent_color();
    file.particles[0].color = color_curve(12.0, 0.2, 0.3, 0.1);
    file.particles[0].loop_start = 0;
    file.particles[0].loop_end = 4;
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_count = 3;
    simple.create_interval = 5;
    simple.create_interval_life = 0;
    simple.colors = [[51, 128, 255, 128]; 4];
    for mode in [1, 2] {
        file.emitters[0].particle_items[0].parent_influence_color = mode;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.5, &mut quads);
        assert_eq!(quads.len(), 3);
        for quad in quads {
            // All slots, including delayed births, use the current spawner's
            // inherited color. PICo Initial belongs to the spawner's birth.
            assert_color(
                quad.color,
                [if mode == 1 { 2.4 } else { 6.0 }, 0.025, 0.15, 0.040],
            );
        }
    }
}

#[test]
fn client_fresnel_axes_use_distinct_reference_directions() {
    let quarter = std::f32::consts::FRAC_PI_2;
    for (kind, rotation, expected) in [
        (2, [0.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        (2, [quarter, 0.0, 0.0], [0.0, 0.0, -1.0]),
        (2, [quarter, quarter, 0.0], [-1.0, 0.0, 0.0]),
        (2, [0.0, 0.0, quarter], [1.0, 0.0, 0.0]),
        (3, [0.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        (3, [quarter, 0.0, 0.0], [0.0, 1.0, 0.0]),
        (3, [0.0, quarter, 0.0], [-1.0, 0.0, 0.0]),
        (3, [quarter, 0.0, quarter], [-1.0, 0.0, 0.0]),
    ] {
        for (actual, expected) in fresnel_axis(kind, rotation).into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-6, "{kind}: {rotation:?}");
        }
    }
}

#[test]
fn model_colors_are_particle_color_times_fresnel_not_lifetime_lerp() {
    let mut file = fixture_file();
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(crate::parser::VfxDrawModel::default()),
        ..Default::default()
    });
    let color = |rgb: [f32; 3], alpha| crate::parser::AvfxColorCurve {
        rgb: Some(AvfxCurve {
            keys: vec![AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: rgb[0],
                y: rgb[1],
                z: rgb[2],
            }],
            ..Default::default()
        }),
        alpha: Some(linear_curve(alpha)),
        ..Default::default()
    };
    file.particles[0].color = color([0.2, 0.4, 0.8], 0.5);
    file.particles[0].particle_type = Some(ParticleType::Model);
    for kind in 0..=3 {
        file.particles[0].data = AvfxParticleData::Model {
            model_number_random_value: 0,
            model_number_random_type: 0,
            model_number_random_interval: 0,
            fresnel_type: kind,
            directional_light_type: 0,
            point_light_type: 0,
            is_lightning: false,
            is_morph: false,
            model_indexes: vec![0],
            animation_number: None,
            morph: None,
            fresnel_curve: Some(linear_curve(2.0)),
            fresnel_curve_random: None,
            fresnel_rotation: None,
            color_begin: AvfxColorCurve {
                scale_rgb: Some(crate::parser::AvfxColorScaleRgb {
                    r: Some(linear_curve(2.0)),
                    ..Default::default()
                }),
                scale_alpha: Some(linear_curve(0.5)),
                ..color([1.0, 0.0, 0.0], 0.25)
            },
            color_end: AvfxColorCurve {
                scale_rgb: Some(crate::parser::AvfxColorScaleRgb {
                    b: Some(linear_curve(3.0)),
                    ..Default::default()
                }),
                scale_alpha: Some(linear_curve(0.5)),
                ..color([0.0, 0.0, 1.0], 0.75)
            },
        };
        for time in [0.0, 0.25, 0.125] {
            let mut meshes = Vec::new();
            VfxRuntime::new(&file).sample_mesh(time, &mut meshes);
            assert!(!meshes.is_empty());
            for mesh in meshes {
                assert_eq!(mesh.color, [0.2, 0.4, 0.8, 0.5], "FrsT={kind}, t={time}");
                if kind == 0 {
                    assert_eq!(mesh.fresnel, None);
                } else {
                    let fresnel = mesh.fresnel.expect("enabled Fresnel");
                    assert_eq!(fresnel.kind, kind);
                    assert_eq!(fresnel.exponent, 2.0);
                    assert_eq!(fresnel.color_begin, [2.0, 0.0, 0.0, 0.125]);
                    assert_eq!(fresnel.color_end, [0.0, 0.0, 3.0, 0.375]);
                    if kind == 2 {
                        assert_eq!(fresnel.direction, [0.0, -1.0, 0.0]);
                    } else if kind == 3 {
                        assert_eq!(fresnel.direction, [0.0, 0.0, -1.0]);
                    }
                }
            }
        }
    }
}

#[test]
fn quads_and_models_share_injection_gravity_air_resistance_and_parent_scale() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.particle_items[0].create_count = 1;
    emitter.particle_items[0].parent_influence_coord = 3;
    emitter.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    emitter.scale = axis3(Some(2.0), Some(3.0), Some(4.0));
    emitter.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
    emitter.gravity = linear_curve(0.02);
    emitter.air_resistance = linear_curve(0.1);
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(0.25),
        ..upward_cone()
    }));
    let particle = &mut file.particles[0];
    particle.position = axis3(Some(2.0), Some(1.0), Some(0.5));
    particle.gravity = linear_curve(0.03);
    particle.air_resistance = linear_curve(0.15);
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(4.0 / AVFX_FPS, &mut quads);
    assert_eq!(quads.len(), 1);
    // Rz(90) * S(2,3,4) * local(2,1,0.5) = (-3,4,2).
    // Injection v=(-0.25,0,0), travel=0.15*4; emitter ARs is independent.
    // Particle gravity adds to world Y; Initial captures emitter Y at birth.
    let expected = [-2.15, 6.24, 5.0];
    for (actual, expected) in quads[0].position.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
    }
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(crate::parser::VfxDrawModel::default()),
        ..Default::default()
    });
    for (kind, data) in [
        (
            ParticleType::LightModel,
            AvfxParticleData::LightModel { model_index: 0 },
        ),
        (
            ParticleType::Model,
            AvfxParticleData::Model {
                model_number_random_value: 0,
                model_number_random_type: 0,
                model_number_random_interval: 0,
                fresnel_type: 0,
                directional_light_type: 0,
                point_light_type: 0,
                is_lightning: false,
                is_morph: false,
                model_indexes: vec![0],
                animation_number: None,
                morph: None,
                fresnel_curve: None,
                fresnel_curve_random: None,
                fresnel_rotation: None,
                color_begin: Default::default(),
                color_end: Default::default(),
            },
        ),
    ] {
        file.particles[0].particle_type = Some(kind);
        file.particles[0].data = data;
        let mut meshes = Vec::new();
        VfxRuntime::new(&file).sample_mesh(4.0 / AVFX_FPS, &mut meshes);
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].position, quads[0].position);
    }
}

#[test]
fn emitter_gravity_moves_births_and_following_particles_in_world_y() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(2.0);
    emitter.particle_items[0].create_count = 1;
    emitter.data = None;
    emitter.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    emitter.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
    emitter.scale = axis3(Some(2.0), Some(-3.0), Some(0.0));
    emitter.gravity = linear_curve(0.0);
    emitter.gravity.keys.push(AvfxCurveKey {
        time: 6,
        z: 6.0,
        ..emitter.gravity.keys[0]
    });
    file.particles[0].position = axis3(Some(1.0), None, None);
    file.particles[0].gravity = linear_curve(-0.5);
    file.particles[0].rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    file.particles[0].loop_end = 2;
    for mode in [2, 3, 4, 5] {
        file.emitters[0].particle_items[0].parent_influence_coord = mode;
        let runtime = VfxRuntime::new(&file);
        for frame in [6.0_f32, 2.0, 4.0, 0.0, 6.0] {
            let mut quads = Vec::new();
            runtime.sample(frame / AVFX_FPS, &mut quads);
            assert_eq!(quads.len(), (frame / 2.0) as usize + 1);
            for (event, quad) in quads.iter().enumerate() {
                let birth = event as f32 * 2.0;
                let age = frame - birth;
                let emitter_age = if matches!(mode, 2 | 4) { frame } else { birth };
                // Continuous preview: emitter g(t)=t, particle g=-0.5.
                let expected = [1.0, 4.0 + emitter_age.powi(3) / 6.0 - 0.25 * age * age, 3.0];
                for (actual, expected) in quad.position.into_iter().zip(expected) {
                    assert!(
                        (actual - expected).abs() < 1e-5,
                        "PICd={mode}, frame={frame}, birth={birth}: {actual} != {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn emitter_gravity_random_is_shared_by_births_and_stable_when_resampling() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(2.0);
    emitter.particle_items[0].create_count = 1;
    emitter.particle_items[0].parent_influence_coord = 2;
    emitter.position = Default::default();
    emitter.data = None;
    emitter.gravity_random = AvfxCurve {
        random_type: 1,
        ..linear_curve(1.0)
    };
    let mut quads = Vec::new();
    let runtime = VfxRuntime::new(&file);
    runtime.sample(4.0 / AVFX_FPS, &mut quads);
    assert_eq!(quads.len(), 3);
    let displacement = quads[0].position[1];
    assert!(displacement > 0.0 && displacement < 8.0);
    for frame in [6.0_f32, 2.0, 4.0, 0.0] {
        runtime.sample(frame / AVFX_FPS, &mut quads);
        for quad in &quads {
            assert!((quad.position[1] - displacement * (frame / 4.0).powi(2)).abs() < 1e-5);
        }
    }
    file.emitters[0].particle_items[0].parent_influence_coord = 3;
    let runtime = VfxRuntime::new(&file);
    for frame in [6.0_f32, 2.0, 4.0] {
        runtime.sample(frame / AVFX_FPS, &mut quads);
        for (event, quad) in quads.iter().enumerate() {
            let birth = event as f32 * 2.0;
            assert!((quad.position[1] - displacement * (birth / 4.0).powi(2)).abs() < 1e-5);
        }
    }
}

#[test]
fn nested_emitter_gravity_keeps_parent_birth_offset_and_world_axis() {
    let mut file = fixture_file();
    let child = &mut file.emitters[0];
    child.life.value = 100.0;
    child.create_count = linear_curve(1.0);
    child.create_interval = linear_curve(2.0);
    child.particle_items[0].create_count = 1;
    child.particle_items[0].parent_influence_coord = 3;
    child.data = None;
    child.position = axis3(Some(1.0), None, None);
    child.gravity = linear_curve(1.0);
    let child = child.clone();
    file.emitters.push(child);
    let parent = &mut file.emitters[0];
    parent.life.enabled = false;
    parent.child_limit = 1;
    parent.particle_items.clear();
    parent.position = Default::default();
    parent.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
    parent.scale = axis3(Some(2.0), Some(3.0), Some(0.0));
    parent.gravity = linear_curve(0.5);
    parent.create_count = frame_ramp(0.0, 1.0, 0, 2);
    parent.create_count.keys[1].interpolation = AvfxCurveKey::INTERPOLATION_STEP;
    parent.emitter_items = vec![AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        create_count: 1,
        create_probability: 100,
        parent_influence_coord: 3,
        ..Default::default()
    }];
    let runtime = VfxRuntime::new(&file);
    for frame in [6.0_f32, 2.0, 4.0] {
        let mut quads = Vec::new();
        runtime.sample(frame / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), (frame / 2.0) as usize);
        for (quad, expected_y) in quads.iter().zip([3.0, 5.0, 11.0]) {
            assert!((quad.position[1] - expected_y).abs() < 1e-5);
            assert!(quad.position[0].abs() < 1e-5);
            assert_eq!(quad.position[2], 0.0);
        }
    }
}

#[test]
fn powder_births_capture_emitter_and_particle_gravity_separately() {
    let mut file = powder_emission_fixture();
    file.emitters[0].gravity = linear_curve(0.02);
    file.particles[0].gravity = linear_curve(-0.01);
    let packed = powder::packed_position([1.0, 1.0, 3.0], false);
    for model in [0, -1] {
        file.particles[0]
            .simple
            .as_mut()
            .unwrap()
            .injection_model_index = model;
        for mode in [2, 3] {
            file.emitters[0].particle_items[0].parent_influence_coord = mode;
            let runtime = VfxRuntime::new(&file);
            for frame in [25.0, 10.0, 20.0, 0.0] {
                let mut quads = Vec::new();
                runtime.sample(frame / AVFX_FPS, &mut quads);
                assert_eq!(quads.len(), ((frame / 10.0) as usize + 1).min(3));
                for (event, quad) in quads.iter().enumerate() {
                    let birth = event as f32 * 10.0;
                    let mut expected = if model == 0 { packed } else { [0.0; 3] };
                    expected[1] += if mode == 2 { 0.005 } else { -0.005 } * birth * birth;
                    for (actual, expected) in quad.position.into_iter().zip(expected) {
                        assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
                    }
                }
            }
        }
    }
}

#[test]
fn particle_air_resistance_scales_injection_without_clamping_or_emitter_sum() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.particle_items[0].create_count = 1;
    emitter.position = Default::default();
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(1.0),
        ..upward_cone()
    }));
    file.particles[0].position = axis3(Some(1.0), Some(2.0), Some(3.0));
    file.particles[0].gravity = linear_curve(0.25);
    for emitter_resistance in [0.0, 0.5, 1.0, 2.0, -1.0] {
        file.emitters[0].air_resistance = linear_curve(emitter_resistance);
        for multiplier in [None, Some(0.0), Some(0.5), Some(1.0), Some(2.0), Some(-0.5)] {
            file.particles[0].air_resistance =
                multiplier.map_or_else(Default::default, linear_curve);
            let runtime = VfxRuntime::new(&file);
            for age in [4.0, 0.0, 1.5, 2.0] {
                let mut quads = Vec::new();
                runtime.sample(age / AVFX_FPS, &mut quads);
                assert_eq!(quads.len(), 1);
                let expected_y = 2.0 + age * multiplier.unwrap_or(1.0) + 0.125 * age * age;
                assert_coordinate(quads[0].position, [1.0, expected_y, 3.0]);
            }
        }
    }
}

#[test]
fn particle_air_resistance_integrates_history_and_particle_loops() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.particle_items[0].create_count = 1;
    emitter.position = Default::default();
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(1.0),
        ..upward_cone()
    }));
    let curve = &mut file.particles[0].air_resistance;
    *curve = linear_curve(1.0);
    curve.keys.push(AvfxCurveKey {
        time: 4,
        z: 0.0,
        ..curve.keys[0]
    });
    for looping in [false, true] {
        file.particles[0].loop_end = if looping { 4 } else { 0 };
        let runtime = VfxRuntime::new(&file);
        for (age, travel) in [
            (9.5, if looping { 5.21875 } else { 2.0 }),
            (1.0, 0.875),
            (4.0, 2.0),
            (0.0, 0.0),
            (5.0, if looping { 2.875 } else { 2.0 }),
            (2.0, 1.5),
        ] {
            let mut quads = Vec::new();
            runtime.sample(age / AVFX_FPS, &mut quads);
            assert_eq!(quads.len(), 1);
            assert!((quads[0].position[1] - travel).abs() < 1.0e-6);
        }
    }
}

#[test]
fn particle_air_resistance_random_only_uses_zero_main_when_active() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.particle_items[0].create_count = 1;
    emitter.position = Default::default();
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(1.0),
        ..upward_cone()
    }));
    let sample = |file: &AvfxFile, age| {
        let mut quads = Vec::new();
        VfxRuntime::new(file).sample(age / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), 1);
        quads[0].position[1]
    };
    for random_type in [1, 4] {
        file.particles[0].air_resistance_random = AvfxCurve {
            random_type,
            ..linear_curve(0.5)
        };
        let mut cumulative = Vec::new();
        for age in [1.0, 2.0, 3.0] {
            file.particles[0].air_resistance = Default::default();
            let empty = sample(&file, age);
            file.particles[0].air_resistance = linear_curve(0.0);
            assert_eq!(empty, sample(&file, age));
            file.particles[0].air_resistance = linear_curve(1.0);
            assert!((sample(&file, age) - empty - age).abs() < 1.0e-6);
            assert!(empty > 0.0 && empty < 0.5 * age);
            cumulative.push(empty);
        }
        let increments = [
            cumulative[0],
            cumulative[1] - cumulative[0],
            cumulative[2] - cumulative[1],
        ];
        assert!(increments.iter().all(|&v| v > 0.0 && v < 0.5));
        if random_type == 1 {
            assert!((increments[0] - increments[1]).abs() < 1.0e-6);
            assert!((increments[0] - increments[2]).abs() < 1.0e-6);
        } else {
            assert!((increments[0] - increments[1]).abs() > 1.0e-4);
        }
    }
    file.particles[0].air_resistance = Default::default();
    file.particles[0].air_resistance_random = linear_curve(0.0);
    assert_eq!(sample(&file, 3.0), 3.0);
    // The client bypass tests key count, not whether an animated curve is constant.
    let random = &mut file.particles[0].air_resistance_random;
    random.keys.push(AvfxCurveKey {
        time: 4,
        ..random.keys[0]
    });
    assert_eq!(sample(&file, 3.0), 0.0);
}

#[test]
fn powder_births_capture_air_resistance_history() {
    let mut file = powder_emission_fixture();
    file.emitters[0].data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(1.0),
        ..upward_cone()
    }));
    let curve = &mut file.particles[0].air_resistance;
    *curve = linear_curve(1.0);
    curve.keys.push(AvfxCurveKey {
        time: 20,
        z: 0.0,
        ..curve.keys[0]
    });
    let runtime = VfxRuntime::new(&file);
    let packed = powder::packed_position([1.0, 1.0, 3.0], false);
    for age in [25.0, 10.0, 20.0, 0.0] {
        let mut quads = Vec::new();
        runtime.sample(age / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), ((age / 10.0) as usize + 1).min(3));
        for (quad, travel) in quads.iter().zip([0.0, 7.5, 10.0]) {
            assert_coordinate(quad.position, [packed[0], packed[1] + travel, packed[2]]);
        }
    }
}

#[test]
fn particles_accumulate_animated_gravity_across_keys_and_loops() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.particle_items[0].create_count = 1;
    emitter.life.enabled = false;
    emitter.position = Default::default();
    emitter.data = None;
    let particle = &mut file.particles[0];
    particle.gravity = linear_curve(0.0);
    particle.gravity.keys[0].interpolation = AvfxCurveKey::INTERPOLATION_STEP;
    particle.gravity.keys.push(AvfxCurveKey {
        time: 2,
        z: 0.5,
        ..particle.gravity.keys[0]
    });
    particle.loop_end = 4;
    let runtime = VfxRuntime::new(&file);
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(Default::default()),
        ..Default::default()
    });
    file.particles[0].particle_type = Some(ParticleType::LightModel);
    file.particles[0].data = AvfxParticleData::LightModel { model_index: 0 };
    let mesh_runtime = VfxRuntime::new(&file);
    for (age, displacement) in [
        (7.0, 4.25),
        (2.0, 0.0),
        (4.0, 1.0),
        (0.0, 0.0),
        (5.0, 2.0),
        (3.0, 0.25),
    ] {
        let mut quads = Vec::new();
        let mut meshes = Vec::new();
        runtime.sample(age / AVFX_FPS, &mut quads);
        mesh_runtime.sample_mesh(age / AVFX_FPS, &mut meshes);
        assert_eq!(quads.len(), 1);
        assert_eq!(meshes.len(), 1);
        assert!((quads[0].position[1] - displacement).abs() < 1e-5);
        assert_eq!(quads[0].orientation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(meshes[0].position, quads[0].position);
        assert_eq!(meshes[0].orientation, quads[0].orientation);
    }
}

#[test]
fn vr_direction_integrates_turning_with_air_resistance() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.position = Default::default();
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.particle_items[0].create_count = 1;
    emitter.particle_items[0].parent_influence_coord = 1;
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(2.0),
        ..upward_cone()
    }));
    let particle = &mut file.particles[0];
    particle.life.enabled = false;
    particle.air_resistance = linear_curve(0.0);
    particle.air_resistance.keys.push(AvfxCurveKey {
        time: 4,
        z: 1.0,
        ..particle.air_resistance.keys[0]
    });
    particle.rotation_velocity[1] = linear_curve(0.0);
    particle.rotation_velocity[1].keys.push(AvfxCurveKey {
        time: 4,
        z: std::f32::consts::FRAC_PI_2,
        ..particle.rotation_velocity[1].keys[0]
    });
    // Injection +Y, parent up +Y: the alternate up +Z makes basis X=-X.
    // Integrate 2*(t/4)*(-sin(w*t), cos(w*t), 0), w=pi/8.
    let w = std::f32::consts::PI / 8.0;
    for lodr in [0, 1] {
        file.emitters[0].particle_items[0].local_direction = lodr;
        let runtime = VfxRuntime::new(&file);
        for frame in [4.0, 1.0, 0.0, 2.5, 3.0] {
            let mut out = Vec::new();
            runtime.sample(frame / AVFX_FPS, &mut out);
            let (s, c) = (w * frame).sin_cos();
            let expected = [
                0.5 * (frame * c / w - s / (w * w)),
                0.5 * (frame * s / w + (c - 1.0) / (w * w)),
                0.0,
            ];
            for (actual, expected) in out[0].position.into_iter().zip(expected) {
                assert!(
                    (actual - expected).abs() < 2e-5,
                    "LoDr={lodr}: {actual} != {expected}"
                );
            }
        }
    }
}

#[test]
fn injection_follows_current_parent_linear_transform_only_in_always_mode() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.position = Default::default();
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.particle_items[0].create_count = 1;
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        inner_size: linear_curve(1.0),
        outer_size: linear_curve(1.0),
        injection_speed: linear_curve(0.5),
        ..upward_cone()
    }));
    emitter.rotation = axis3(None, None, Some(0.0));
    emitter
        .rotation
        .z
        .as_mut()
        .unwrap()
        .keys
        .push(AvfxCurveKey {
            time: 4,
            z: std::f32::consts::FRAC_PI_2,
            ..linear_curve(0.0).keys[0]
        });
    emitter.scale = axis3(Some(2.0), Some(3.0), Some(4.0));
    emitter.scale.y.as_mut().unwrap().keys.push(AvfxCurveKey {
        time: 4,
        z: 6.0,
        ..linear_curve(0.0).keys[0]
    });
    for mode in [0, 1, 2, 3] {
        file.emitters[0].particle_items[0].parent_influence_coord = mode;
        let runtime = VfxRuntime::new(&file);
        let mut birth = Vec::new();
        let mut out = Vec::new();
        runtime.sample(0.0, &mut birth);
        runtime.sample(4.0 / AVFX_FPS, &mut out);
        let [x, y, z] = birth[0].position;
        let expected = if mode == 2 {
            [-2.0 * (y + 2.0), x, z]
        } else {
            [x, y + 2.0, z]
        };
        for (actual, expected) in out[0].position.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 2e-5,
                "PICd={mode}: {actual} != {expected}"
            );
        }
    }
}

#[test]
fn sphere_model_births_use_discrete_latitudes_and_method_origin() {
    use crate::parser::{EmitterDataRotation, SphereModelEmitterData};
    for children in [false, true] {
        for method in [1, 3, 5, 7, 257, 259] {
            let indices: &[i32] = if method & 4 == 0 {
                &[0, 4, 5, 6, 7, 8, 0, 4]
            } else {
                &[4, 5, 6, 7, 4, 5, 6, 7]
            };
            let mut file = creation_count_fixture(children, 1, 8, 0.0);
            let emitter = &mut file.emitters[0];
            emitter.position = axis3(Some(1.0), Some(2.0), Some(3.0));
            emitter.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
            emitter.data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
                generate_method: method,
                divide_x: 260,
                divide_y: 258,
                radius: linear_curve(-2.0),
                injection_speed: linear_curve(-0.25),
                rotation: EmitterDataRotation {
                    angles: [
                        Default::default(),
                        Default::default(),
                        linear_curve(std::f32::consts::FRAC_PI_2),
                    ],
                    ..Default::default()
                },
                ..Default::default()
            }));
            if children {
                file.emitters[1].data = None;
                file.emitters[1].position = Default::default();
                file.emitters[1].particle_items[0].parent_influence_coord = 2;
            }
            for frame in [0.0, 1.0] {
                let mut out = Vec::new();
                VfxRuntime::new(&file).sample(frame / AVFX_FPS, &mut out);
                assert_eq!(out.len(), 8);
                for (quad, &index) in out.iter().zip(indices) {
                    let normal = match index {
                        0 => [0.0, 1.0, 0.0],
                        4 => [0.0, 0.0, 1.0],
                        5 => [1.0, 0.0, 0.0],
                        6 => [0.0, 0.0, -1.0],
                        7 => [-1.0, 0.0, 0.0],
                        8 => [0.0, -1.0, 0.0],
                        _ => unreachable!(),
                    };
                    let dir = [2.0 * normal[1], 3.0 * normal[0], 4.0 * normal[2]];
                    let norm = dir.iter().map(|v| v * v).sum::<f32>().sqrt();
                    assert_coordinate(
                        quad.position,
                        std::array::from_fn(|axis| {
                            [1.0, 2.0, 3.0][axis]
                                + if method & 2 != 0 {
                                    -2.0 * dir[axis]
                                } else {
                                    0.0
                                }
                                - 0.25 * frame * dir[axis] / norm
                        }),
                    );
                }
            }
        }
    }
}

#[test]
fn sphere_model_random_births_keep_the_client_pole_ranges() {
    use crate::parser::SphereModelEmitterData;
    for method in [0, 2, 4, 6] {
        let mut file = creation_count_fixture(false, 1, 128, 0.0);
        file.emitters[0].position = Default::default();
        file.emitters[0].data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
            generate_method: method,
            divide_x: 4,
            divide_y: 2,
            radius: linear_curve(2.0),
            injection_speed: linear_curve(1.0),
            ..Default::default()
        }));
        let mut out = Vec::new();
        VfxRuntime::new(&file).sample(1.0 / AVFX_FPS, &mut out);
        assert_eq!(out.len(), 128);
        let distance = if method & 2 != 0 { 3.0 } else { 1.0 };
        let axes = [
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        ];
        let mut seen = [false; 6];
        for quad in out {
            let selected = axes
                .iter()
                .position(|axis| {
                    quad.position
                        .iter()
                        .zip(axis)
                        .all(|(a, b)| (a - b * distance).abs() < 1e-5)
                })
                .expect("sphere birth must use a discrete latitude vertex");
            seen[selected] = true;
        }
        assert_eq!(seen[0], method < 4);
        // RandomOnVertexWithoutSingularPoint still includes the south pole.
        assert_eq!(seen[1], method != 4);
        assert!(seen[2..].iter().all(|v| *v));
    }
}

#[test]
fn sphere_model_binding_tracks_radius_rotation_and_center_sentinel() {
    use crate::parser::{EmitterDataRotation, SphereModelEmitterData};
    for children in [false, true] {
        for method in [1, 3, 5, 7] {
            for follow in [false, true] {
                let mut file = creation_count_fixture(children, 1, 1, 0.0);
                let emitter = &mut file.emitters[0];
                emitter.position = axis3(Some(1.0), Some(2.0), Some(3.0));
                emitter.position.x = Some(frame_ramp(1.0, 5.0, 0, 20));
                emitter.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
                emitter.data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
                    generate_method: method,
                    divide_x: 4,
                    divide_y: 2,
                    radius: frame_ramp(2.0, 3.0, 0, 20),
                    rotation: EmitterDataRotation {
                        angles: [
                            frame_ramp(0.0, std::f32::consts::FRAC_PI_2, 0, 20),
                            Default::default(),
                            Default::default(),
                        ],
                        ..Default::default()
                    },
                    ..Default::default()
                }));
                let item = if children {
                    &mut emitter.emitter_items[0]
                } else {
                    &mut emitter.particle_items[0]
                };
                item.parent_influence_coord = 1;
                item.influence_coord_pos = follow;
                if children {
                    file.emitters[1].data = None;
                    file.emitters[1].position = Default::default();
                    file.emitters[1].particle_items[0].parent_influence_coord = 2;
                }
                file.particles[0].life.enabled = false;
                file.particles[0].loop_end = 4;
                for frame in [20.0, 0.0, 10.0, 20.0] {
                    let age = if follow { frame } else { 0.0 };
                    let radius = 2.0 + age / 20.0;
                    let (s, c) = (age / 20.0 * std::f32::consts::FRAC_PI_2).sin_cos();
                    let local = match method {
                        3 => [0.0, radius * c, radius * s],
                        7 => [0.0, -radius * s, radius * c],
                        _ => [0.0; 3],
                    };
                    let mut out = Vec::new();
                    VfxRuntime::new(&file).sample(frame / AVFX_FPS, &mut out);
                    assert_eq!(out.len(), 1);
                    assert_coordinate(
                        out[0].position,
                        [1.0 + age / 5.0, 2.0 + 3.0 * local[1], 3.0 + 4.0 * local[2]],
                    );
                }
            }
        }
    }
}

#[test]
fn sphere_model_direction_override_is_on_vertex_only_and_precedes_shape_rotation() {
    use crate::parser::{EmitterDataRotation, SphereModelEmitterData};
    for method in [1, 3, 5, 7] {
        for enabled in [false, true] {
            let mut file = creation_count_fixture(false, 1, 1, 0.0);
            let emitter = &mut file.emitters[0];
            emitter.position = Default::default();
            emitter.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
            emitter.rotation_order = 5;
            emitter.any_direction = enabled;
            let angles = [0.2, -0.4, 0.7];
            emitter.injection_angle = angles.map(linear_curve);
            emitter.data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
                generate_method: method,
                divide_x: 4,
                divide_y: 2,
                radius: linear_curve(2.0),
                injection_speed: linear_curve(-0.25),
                rotation: EmitterDataRotation {
                    angles: [
                        Default::default(),
                        Default::default(),
                        linear_curve(std::f32::consts::FRAC_PI_2),
                    ],
                    ..Default::default()
                },
                ..Default::default()
            }));
            let normal = if method < 4 {
                [0.0, 1.0, 0.0]
            } else {
                [0.0, 0.0, 1.0]
            };
            let dir = if enabled && method & 2 != 0 {
                rotate_axes([0.0, 0.0, 1.0], angles, [0, 1, 2])
            } else {
                normal
            };
            let dir = [2.0 * dir[1], 3.0 * dir[0], 4.0 * dir[2]];
            let norm = dir.iter().map(|v| v * v).sum::<f32>().sqrt();
            let point = [4.0 * normal[1], 6.0 * normal[0], 8.0 * normal[2]];
            let mut out = Vec::new();
            VfxRuntime::new(&file).sample(1.0 / AVFX_FPS, &mut out);
            assert_eq!(out.len(), 1);
            assert_coordinate(
                out[0].position,
                std::array::from_fn(|axis| {
                    (if method & 2 != 0 { point[axis] } else { 0.0 }) - 0.25 * dir[axis] / norm
                }),
            );
        }
    }
}

#[test]
fn sphere_model_random_angles_and_speed_share_first_and_redraw_always() {
    use crate::parser::{EmitterDataRotation, SphereModelEmitterData};
    for mode in [1, 4, 5] {
        let mut file = creation_count_fixture(false, 1, 8, 0.0);
        file.emitters[0].position = Default::default();
        let random_curve = |z| AvfxCurve {
            random_type: mode,
            ..linear_curve(z)
        };
        file.emitters[0].data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
            generate_method: 7,
            divide_x: 1,
            divide_y: 1,
            radius: linear_curve(2.0),
            injection_speed_random: random_curve(0.2),
            rotation: EmitterDataRotation {
                angles_random: [random_curve(0.7), Default::default(), Default::default()],
                ..Default::default()
            },
            ..Default::default()
        }));
        let mut birth = Vec::new();
        let mut moved = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut birth);
        VfxRuntime::new(&file).sample(1.0 / AVFX_FPS, &mut moved);
        assert_eq!(birth.len(), 8);
        assert_eq!(moved.len(), 8);
        let mut angles = Vec::new();
        let mut speeds = Vec::new();
        for (birth, moved) in birth.iter().zip(&moved) {
            let [x, y, z] = birth.position;
            assert!(x.abs() < 1e-6);
            assert!((y.hypot(z) - 2.0).abs() < 1e-5);
            let angle = (-z).atan2(-y);
            let speed = moved.position[1].hypot(moved.position[2]) - 2.0;
            for coefficient in [angle / 0.7, speed / 0.2] {
                assert!(coefficient.abs() <= 1.0001);
                if mode == 1 {
                    assert!((coefficient * 100.0 - (coefficient * 100.0).round()).abs() < 1e-3);
                }
                assert!(if mode == 5 {
                    coefficient <= 1e-5
                } else {
                    coefficient >= -1e-5
                });
            }
            assert_coordinate(
                moved.position,
                birth.position.map(|v| v * (1.0 + speed / 2.0)),
            );
            angles.push(angle);
            speeds.push(speed);
        }
        assert_eq!(
            angles.windows(2).any(|a| (a[0] - a[1]).abs() > 1e-4),
            mode != 1
        );
        assert_eq!(
            speeds.windows(2).any(|a| (a[0] - a[1]).abs() > 1e-4),
            mode != 1
        );
        if mode == 1 {
            file.emitters[0].particle_items[0].influence_coord_pos = true;
            let mut bound = Vec::new();
            VfxRuntime::new(&file).sample(1.0 / AVFX_FPS, &mut bound);
            assert_eq!(bound, moved);
        }
    }
}

#[test]
fn sphere_model_signed_fields_preserve_negative_y_and_skip_unwritten_directions() {
    use crate::parser::SphereModelEmitterData;
    for (x, y, method, valid) in [
        (260, 254, 259, true),
        (4, 0, 3, false),
        (128, 2, 3, false),
        (256, 2, 3, false),
        (4, 2, 8, false),
    ] {
        let mut file = creation_count_fixture(false, 1, 2, 0.0);
        file.emitters[0].position = Default::default();
        file.emitters[0].data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
            generate_method: method,
            divide_x: x,
            divide_y: y,
            radius: linear_curve(2.0),
            ..Default::default()
        }));
        let mut out = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut out);
        assert_eq!(out.len(), if valid { 2 } else { 0 });
        if valid {
            assert_coordinate(out[0].position, [0.0, 2.0, 0.0]);
            assert_coordinate(out[1].position, [0.0, 0.0, -2.0]);
        }
    }
}

#[test]
fn cylinder_model_births_use_height_side_normals_and_method_origin() {
    use crate::parser::{CylinderModelEmitterData, EmitterDataRotation};
    for children in [false, true] {
        for method in [1, 3, 5, 7, 257, 259] {
            for y in [0, 2] {
                let count = 4 * (y + 1);
                let mut file = creation_count_fixture(children, 1, count, 0.0);
                let emitter = &mut file.emitters[0];
                emitter.position = axis3(Some(1.0), Some(2.0), Some(3.0));
                emitter.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
                emitter.data = Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
                    generate_method: method,
                    divide_x: 260,
                    divide_y: y + 256,
                    length: linear_curve(4.0),
                    radius: linear_curve(-2.0),
                    injection_speed: linear_curve(-0.25),
                    rotation: EmitterDataRotation {
                        angles: [
                            Default::default(),
                            Default::default(),
                            linear_curve(std::f32::consts::FRAC_PI_2),
                        ],
                        ..Default::default()
                    },
                    ..Default::default()
                }));
                if children {
                    file.emitters[1].data = None;
                    file.emitters[1].position = Default::default();
                    file.emitters[1].particle_items[0].parent_influence_coord = 2;
                }
                for frame in [0.0, 1.0] {
                    let mut out = Vec::new();
                    VfxRuntime::new(&file).sample(frame / AVFX_FPS, &mut out);
                    assert_eq!(out.len(), count as usize);
                    for (index, quad) in out.iter().enumerate() {
                        let angle = (index % 4) as f32 * std::f32::consts::FRAC_PI_2;
                        let (sin, cos) = angle.sin_cos();
                        let height = if y == 0 {
                            0.0
                        } else {
                            (index / 4) as f32 * 2.0 - 2.0
                        };
                        let point = [2.0 * height, -6.0 * sin, -8.0 * cos];
                        let on_vertex = method & 2 != 0;
                        let dir = if on_vertex {
                            [0.0, 3.0 * sin, 4.0 * cos]
                        } else {
                            point
                        };
                        let length = dir.iter().map(|x| x * x).sum::<f32>().sqrt();
                        let expected = std::array::from_fn(|axis| {
                            [1.0, 2.0, 3.0][axis] + if on_vertex { point[axis] } else { 0.0 }
                                - 0.25 * frame * dir[axis] / length
                        });
                        assert_coordinate(quad.position, expected);
                    }
                }
            }
        }
    }
}

#[test]
fn cylinder_model_random_births_select_discrete_vertices() {
    use crate::parser::CylinderModelEmitterData;
    for method in [0, 2, 4, 6] {
        let mut file = creation_count_fixture(false, 1, 64, 0.0);
        file.emitters[0].position = Default::default();
        file.emitters[0].data =
            Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
                generate_method: method,
                divide_x: 4,
                divide_y: 2,
                length: linear_curve(4.0),
                radius: linear_curve(2.0),
                injection_speed: linear_curve(1.0),
                ..Default::default()
            }));
        let mut out = Vec::new();
        VfxRuntime::new(&file).sample(1.0 / AVFX_FPS, &mut out);
        assert_eq!(out.len(), 64);
        let mut seen = [false; 12];
        for particle in out {
            let index = (0..12)
                .find(|&index| {
                    let angle = (index % 4) as f32 * std::f32::consts::FRAC_PI_2;
                    let (sin, cos) = angle.sin_cos();
                    let point = [2.0 * sin, (index / 4) as f32 * 2.0 - 2.0, 2.0 * cos];
                    let expected = if method & 2 != 0 {
                        [3.0 * sin, point[1], 3.0 * cos]
                    } else {
                        let length = point.iter().map(|x| x * x).sum::<f32>().sqrt();
                        point.map(|x| x / length)
                    };
                    particle
                        .position
                        .into_iter()
                        .zip(expected)
                        .all(|(a, b)| (a - b).abs() < 1e-5)
                })
                .expect("cylinder birth must select a discrete vertex");
            seen[index] = true;
        }
        assert!(seen[..4].iter().any(|v| *v));
        assert!(seen[8..].iter().any(|v| *v));
    }
}

#[test]
fn cylinder_model_binding_tracks_height_radius_rotation_and_signed_index() {
    use crate::parser::{CylinderModelEmitterData, EmitterDataRotation};
    for children in [false, true] {
        for method in [1, 3] {
            for x in [1, 4] {
                for follow in [false, true] {
                    let mut file = creation_count_fixture(children, 1, 3 * x, 0.0);
                    let emitter = &mut file.emitters[0];
                    emitter.position = axis3(Some(1.0), Some(2.0), Some(3.0));
                    emitter.position.x = Some(frame_ramp(1.0, 5.0, 0, 20));
                    emitter.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
                    emitter.data =
                        Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
                            generate_method: method,
                            divide_x: x,
                            divide_y: 2,
                            radius: frame_ramp(2.0, 3.0, 0, 20),
                            length: frame_ramp(4.0, 8.0, 0, 20),
                            rotation: EmitterDataRotation {
                                angles: [
                                    Default::default(),
                                    Default::default(),
                                    frame_ramp(0.0, std::f32::consts::FRAC_PI_2, 0, 20),
                                ],
                                ..Default::default()
                            },
                            ..Default::default()
                        }));
                    let item = if children {
                        &mut emitter.emitter_items[0]
                    } else {
                        &mut emitter.particle_items[0]
                    };
                    item.parent_influence_coord = 1;
                    item.influence_coord_pos = follow;
                    if children {
                        file.emitters[1].data = None;
                        file.emitters[1].position = Default::default();
                        file.emitters[1].particle_items[0].parent_influence_coord = 2;
                    }
                    file.particles[0].life.enabled = false;
                    file.particles[0].loop_end = 4;
                    for frame in [20.0, 0.0, 10.0, 20.0] {
                        let age = if follow { frame } else { 0.0 };
                        let (s, c) = (age / 20.0 * std::f32::consts::FRAC_PI_2).sin_cos();
                        let radius = 2.0 + age / 20.0;
                        let length = 4.0 + age / 5.0;
                        let mut out = Vec::new();
                        VfxRuntime::new(&file).sample(frame / AVFX_FPS, &mut out);
                        assert_eq!(out.len(), (3 * x) as usize);
                        for (index, particle) in out.iter().enumerate() {
                            let index = if method == 1 { -1 } else { index as i32 };
                            let angle = (index % x) as f32 * std::f32::consts::TAU / x as f32;
                            let local = if method == 1 && !follow {
                                [0.0; 3]
                            } else {
                                [
                                    radius * angle.sin(),
                                    (index / x) as f32 * length / 2.0 - length / 2.0,
                                    radius * angle.cos(),
                                ]
                            };
                            assert_coordinate(
                                particle.position,
                                [
                                    1.0 + age / 5.0 - 2.0 * (c * local[0] - s * local[1]),
                                    2.0 + 3.0 * (s * local[0] + c * local[1]),
                                    3.0 + 4.0 * local[2],
                                ],
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn cylinder_model_direction_override_is_on_vertex_only_and_precedes_shape_rotation() {
    use crate::parser::{CylinderModelEmitterData, EmitterDataRotation};
    for method in [1, 3, 5, 7] {
        for enabled in [false, true] {
            let mut file = creation_count_fixture(false, 1, 1, 0.0);
            let emitter = &mut file.emitters[0];
            emitter.position = Default::default();
            emitter.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
            emitter.rotation_order = 5;
            emitter.any_direction = enabled;
            let angles = [0.2, -0.4, 0.7];
            emitter.injection_angle = angles.map(linear_curve);
            emitter.data = Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
                generate_method: method,
                divide_x: 4,
                divide_y: 2,
                length: linear_curve(4.0),
                radius: linear_curve(2.0),
                injection_speed: linear_curve(-0.25),
                rotation: EmitterDataRotation {
                    angles: [
                        Default::default(),
                        Default::default(),
                        linear_curve(std::f32::consts::FRAC_PI_2),
                    ],
                    ..Default::default()
                },
                ..Default::default()
            }));
            let on_vertex = method & 2 != 0;
            let dir = if !on_vertex {
                [0.0, -2.0, 2.0]
            } else if enabled {
                rotate_axes([0.0, 0.0, 1.0], angles, [0, 1, 2])
            } else {
                [0.0, 0.0, 1.0]
            };
            let dir = [2.0 * dir[1], 3.0 * dir[0], 4.0 * dir[2]];
            let norm = dir.iter().map(|v| v * v).sum::<f32>().sqrt();
            let mut out = Vec::new();
            VfxRuntime::new(&file).sample(1.0 / AVFX_FPS, &mut out);
            assert_eq!(out.len(), 1);
            assert_coordinate(
                out[0].position,
                std::array::from_fn(|axis| {
                    (if on_vertex {
                        [-4.0, 0.0, 8.0][axis]
                    } else {
                        0.0
                    }) - 0.25 * dir[axis] / norm
                }),
            );
        }
    }
}

#[test]
fn cylinder_model_random_angles_and_speed_share_first_and_redraw_always() {
    use crate::parser::{CylinderModelEmitterData, EmitterDataRotation};
    for mode in [1, 4, 5] {
        let mut file = creation_count_fixture(false, 1, 8, 0.0);
        file.emitters[0].position = Default::default();
        let random_curve = |z| AvfxCurve {
            random_type: mode,
            ..linear_curve(z)
        };
        file.emitters[0].data =
            Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
                generate_method: 3,
                divide_x: 1,
                divide_y: 0,
                radius: linear_curve(2.0),
                injection_speed_random: random_curve(0.2),
                rotation: EmitterDataRotation {
                    angles_random: [random_curve(0.7), Default::default(), Default::default()],
                    ..Default::default()
                },
                ..Default::default()
            }));
        let runtime = VfxRuntime::new(&file);
        let mut birth = Vec::new();
        let mut moved = Vec::new();
        runtime.sample(0.0, &mut birth);
        runtime.sample(1.0 / AVFX_FPS, &mut moved);
        assert_eq!(birth.len(), 8);
        assert_eq!(moved.len(), 8);
        let mut angles = Vec::new();
        let mut speeds = Vec::new();
        for (birth, moved) in birth.iter().zip(&moved) {
            let [x, y, z] = birth.position;
            assert!(x.abs() < 1e-6);
            assert!((y.hypot(z) - 2.0).abs() < 1e-5);
            let angle = (-y).atan2(z);
            let speed = moved.position[1].hypot(moved.position[2]) - 2.0;
            for coefficient in [angle / 0.7, speed / 0.2] {
                assert!(coefficient.abs() <= 1.0001);
                if mode == 1 {
                    assert!((coefficient * 100.0 - (coefficient * 100.0).round()).abs() < 1e-3);
                }
                assert!(if mode == 5 {
                    coefficient <= 1e-5
                } else {
                    coefficient >= -1e-5
                });
            }
            assert_coordinate(
                moved.position,
                birth.position.map(|v| v * (1.0 + speed / 2.0)),
            );
            angles.push(angle);
            speeds.push(speed);
        }
        assert_eq!(
            angles.windows(2).any(|a| (a[0] - a[1]).abs() > 1e-4),
            mode != 1
        );
        assert_eq!(
            speeds.windows(2).any(|a| (a[0] - a[1]).abs() > 1e-4),
            mode != 1
        );
        let mut again = Vec::new();
        runtime.sample(0.0, &mut again);
        assert_eq!(again, birth);
    }
}

#[test]
fn cylinder_model_binding_for_powder_uses_each_child_birth_time() {
    use crate::parser::{CylinderModelEmitterData, EmitterDataRotation};
    let mut file = powder_emission_fixture();
    let emitter = &mut file.emitters[0];
    emitter.data = Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
        generate_method: 3,
        divide_x: 4,
        divide_y: 2,
        radius: frame_ramp(2.0, 4.0, 0, 20),
        length: frame_ramp(4.0, 8.0, 0, 20),
        rotation: EmitterDataRotation {
            angles: [
                Default::default(),
                frame_ramp(0.0, std::f32::consts::FRAC_PI_2, 0, 20),
                Default::default(),
            ],
            ..Default::default()
        },
        ..Default::default()
    }));
    emitter.position.x = Some(frame_ramp(0.0, 4.0, 0, 20));
    emitter.particle_items[0].parent_influence_coord = 1;
    emitter.particle_items[0].influence_coord_pos = true;
    file.particles[0].loop_end = 4;
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_model_index = -1;
    for frame in [30.0, 20.0, 0.0, 30.0] {
        let mut out = Vec::new();
        VfxRuntime::new(&file).sample(frame / AVFX_FPS, &mut out);
        assert_eq!(out.len(), if frame == 0.0 { 1 } else { 3 });
        for (i, particle) in out.iter().enumerate() {
            let birth = i as f32 * 10.0;
            let angle = birth / 20.0 * std::f32::consts::FRAC_PI_2;
            let radius = 2.0 + birth / 10.0;
            assert_coordinate(
                particle.position,
                [
                    birth / 5.0 + radius * angle.sin(),
                    -radius,
                    radius * angle.cos(),
                ],
            );
        }
    }
}

#[test]
fn cone_model_binding_tracks_shape_and_parent_for_particles_and_child_emitters() {
    use crate::parser::{ConeModelEmitterData, EmitterDataRotation};
    for children in [false, true] {
        for follow in [false, true] {
            let mut file = creation_count_fixture(children, 1, 9, 0.0);
            let emitter = &mut file.emitters[0];
            emitter.position = axis3(Some(1.0), Some(2.0), Some(3.0));
            emitter.position.x = Some(frame_ramp(1.0, 5.0, 0, 20));
            emitter.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
            emitter.data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
                generate_method: 3,
                divide_x: 4,
                divide_y: 2,
                radius: frame_ramp(2.0, 3.0, 0, 20),
                injection_angle: frame_ramp(
                    std::f32::consts::FRAC_PI_4,
                    std::f32::consts::FRAC_PI_2,
                    0,
                    20,
                ),
                rotation: EmitterDataRotation {
                    angles: [
                        Default::default(),
                        Default::default(),
                        frame_ramp(0.0, std::f32::consts::FRAC_PI_2, 0, 20),
                    ],
                    ..Default::default()
                },
                ..Default::default()
            }));
            let item = if children {
                &mut emitter.emitter_items[0]
            } else {
                &mut emitter.particle_items[0]
            };
            item.parent_influence_coord = 1;
            item.influence_coord_pos = follow;
            if children {
                file.emitters[1].data = None;
                file.emitters[1].position = Default::default();
                file.emitters[1].particle_items[0].parent_influence_coord = 2;
            }
            file.particles[0].life.enabled = false;
            file.particles[0].loop_end = 4;
            let runtime = VfxRuntime::new(&file);
            for frame in [20.0, 0.0, 10.0, 20.0] {
                let age = if follow { frame } else { 0.0 };
                let rotation = age / 20.0 * std::f32::consts::FRAC_PI_2;
                let radius = 2.0 + age / 20.0;
                let spread = std::f32::consts::FRAC_PI_4 * (1.0 + age / 20.0);
                let mut out = Vec::new();
                runtime.sample(frame / AVFX_FPS, &mut out);
                assert_eq!(out.len(), 9);
                for (index, particle) in out.iter().enumerate() {
                    let (ring, sector) = if index == 0 {
                        (0, 0)
                    } else {
                        ((index - 1) / 4 + 1, (index - 1) % 4)
                    };
                    let azimuth = sector as f32 * std::f32::consts::FRAC_PI_2 + rotation;
                    let polar = ring as f32 * spread / 2.0;
                    let expected = [
                        1.0 + age / 5.0 - 2.0 * radius * polar.sin() * azimuth.sin(),
                        2.0 - 3.0 * radius * polar.sin() * azimuth.cos(),
                        3.0 + 4.0 * radius * polar.cos(),
                    ];
                    assert_coordinate(particle.position, expected);
                }
            }
        }
    }
}

#[test]
fn cone_model_to_vertex_binding_keeps_negative_index_arithmetic() {
    use crate::parser::ConeModelEmitterData;
    for x in [1, 4] {
        let mut file = creation_count_fixture(false, 1, 1, 0.0);
        file.emitters[0].position = Default::default();
        file.emitters[0].data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
            generate_method: 1,
            divide_x: x,
            divide_y: 2,
            radius: frame_ramp(1.0, 3.0, 0, 8),
            injection_angle: linear_curve(std::f32::consts::FRAC_PI_2),
            ..Default::default()
        }));
        file.emitters[0].particle_items[0].parent_influence_coord = 1;
        for follow in [false, true] {
            file.emitters[0].particle_items[0].influence_coord_pos = follow;
            for frame in [0.0, 8.0] {
                let mut out = Vec::new();
                VfxRuntime::new(&file).sample(frame / AVFX_FPS, &mut out);
                assert_eq!(out.len(), 1);
                let radius = if follow { 1.0 + frame / 4.0 } else { 0.0 };
                let angle: f32 = if x == 1 {
                    std::f32::consts::FRAC_PI_4
                } else {
                    0.0
                };
                assert_coordinate(
                    out[0].position,
                    [0.0, radius * angle.sin(), radius * angle.cos()],
                );
            }
        }
    }
}

#[test]
fn cone_model_binding_preserves_first_coefficients_across_shape_animation() {
    use crate::parser::{ConeModelEmitterData, EmitterDataRotation};
    let mut file = creation_count_fixture(false, 1, 9, 0.0);
    file.emitters[0].position = Default::default();
    file.emitters[0].data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
        generate_method: 3,
        divide_x: 4,
        divide_y: 2,
        radius_random: AvfxCurve {
            random_type: 1,
            ..frame_ramp(1.0, 3.0, 0, 10)
        },
        rotation: EmitterDataRotation {
            angles_random: [
                AvfxCurve {
                    random_type: 1,
                    ..frame_ramp(0.25, 0.5, 0, 10)
                },
                Default::default(),
                Default::default(),
            ],
            ..Default::default()
        },
        ..Default::default()
    }));
    file.emitters[0].particle_items[0].parent_influence_coord = 1;
    file.emitters[0].particle_items[0].influence_coord_pos = true;
    file.particles[0].loop_end = 4;
    let runtime = VfxRuntime::new(&file);
    let mut first = None;
    for frame in [0.0, 10.0, 2.0, 10.0] {
        let mut out = Vec::new();
        runtime.sample(frame / AVFX_FPS, &mut out);
        assert_eq!(out.len(), 9);
        for particle in out {
            let [x, y, z] = particle.position;
            assert!(x.abs() < 1e-6);
            let coefficients = [
                y.hypot(z) / (1.0 + 0.2 * frame),
                (-y).atan2(z) / (0.25 + 0.025 * frame),
            ];
            let expected = *first.get_or_insert(coefficients);
            for (a, b) in coefficients.into_iter().zip(expected) {
                assert!(a > 0.0 && a <= 1.0);
                assert!((a - b).abs() < 1e-5, "{coefficients:?} != {expected:?}");
            }
        }
    }
}

#[test]
fn cone_model_binding_for_powder_uses_each_child_birth_time() {
    use crate::parser::{ConeModelEmitterData, EmitterDataRotation};
    let mut file = powder_emission_fixture();
    let emitter = &mut file.emitters[0];
    emitter.data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
        generate_method: 3,
        divide_x: 4,
        divide_y: 2,
        radius: frame_ramp(2.0, 4.0, 0, 20),
        rotation: EmitterDataRotation {
            angles: [
                Default::default(),
                frame_ramp(0.0, std::f32::consts::FRAC_PI_2, 0, 20),
                Default::default(),
            ],
            ..Default::default()
        },
        ..Default::default()
    }));
    emitter.position.x = Some(frame_ramp(0.0, 4.0, 0, 20));
    emitter.particle_items[0].parent_influence_coord = 1;
    emitter.particle_items[0].influence_coord_pos = true;
    file.particles[0].loop_end = 4;
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_model_index = -1;
    let runtime = VfxRuntime::new(&file);
    for frame in [30.0, 20.0, 0.0, 30.0] {
        let mut out = Vec::new();
        runtime.sample(frame / AVFX_FPS, &mut out);
        assert_eq!(out.len(), if frame == 0.0 { 1 } else { 3 });
        for (i, particle) in out.iter().enumerate() {
            let birth = i as f32 * 10.0;
            let angle = birth / 20.0 * std::f32::consts::FRAC_PI_2;
            let radius = 2.0 + birth / 10.0;
            assert_coordinate(
                particle.position,
                [
                    birth / 5.0 + radius * angle.sin(),
                    0.0,
                    radius * angle.cos(),
                ],
            );
        }
    }
}

#[test]
fn cone_model_ordered_births_use_two_dimensional_vertices_and_method_origin() {
    use crate::parser::ConeModelEmitterData;
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let directions = [
        [0.0, 0.0, 1.0],
        [0.0, -h, h],
        [h, 0.0, h],
        [0.0, h, h],
        [-h, 0.0, h],
        [0.0, -1.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
    ];
    for method in [1, 3, 5, 7, 259] {
        let mut file = creation_count_fixture(false, 1, 18, 0.0);
        file.emitters[0].position = Default::default();
        file.emitters[0].data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
            generate_method: method,
            divide_x: 260,
            divide_y: 258,
            radius: linear_curve(2.0),
            injection_angle: linear_curve(std::f32::consts::FRAC_PI_2),
            injection_speed: linear_curve(-0.25),
            ..Default::default()
        }));
        let runtime = VfxRuntime::new(&file);
        for frame in [0.0, 2.0, 0.0] {
            let mut out = Vec::new();
            runtime.sample(frame / AVFX_FPS, &mut out);
            assert_eq!(out.len(), 18);
            let distance = if method % 4 < 2 { 0.0 } else { 2.0 } - 0.25 * frame;
            for (index, quad) in out.iter().enumerate() {
                assert_coordinate(quad.position, directions[index % 9].map(|v| v * distance));
            }
        }
    }
}

#[test]
fn cone_model_random_births_stay_on_discrete_vertices() {
    use crate::parser::ConeModelEmitterData;
    let mut file = creation_count_fixture(false, 1, 100, 0.0);
    file.emitters[0].position = Default::default();
    file.emitters[0].data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
        generate_method: 2,
        divide_x: 4,
        divide_y: 1,
        radius: linear_curve(1.0),
        injection_angle: linear_curve(std::f32::consts::FRAC_PI_2),
        ..Default::default()
    }));
    let mut out = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut out);
    assert_eq!(out.len(), 100);
    let vertices = [
        [0., 0., 1.],
        [0., -1., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [-1., 0., 0.],
    ];
    for particle in &out {
        assert!(
            vertices.iter().any(|vertex| {
                vertex
                    .iter()
                    .zip(particle.position)
                    .all(|(a, b)| (a - b).abs() < 1e-5)
            }),
            "{:?}",
            particle.position
        );
    }
    for vertex in vertices {
        assert!(out.iter().any(|p| {
            p.position
                .iter()
                .zip(vertex)
                .all(|(a, b)| (a - b).abs() < 1e-5)
        }));
    }
}

#[test]
fn cone_model_direction_override_uses_xyz_and_preserves_birth_point() {
    use crate::parser::{ConeModelEmitterData, EmitterDataRotation};
    for method in [1, 3] {
        let mut file = creation_count_fixture(true, 1, 1, 0.0);
        file.emitters[0].position = axis3(Some(1.0), Some(2.0), Some(3.0));
        file.emitters[0].scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
        file.emitters[0].data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
            generate_method: method,
            divide_x: 4,
            divide_y: 2,
            radius: linear_curve(0.5),
            injection_speed: linear_curve(0.5),
            rotation: EmitterDataRotation {
                angles: [
                    Default::default(),
                    linear_curve(std::f32::consts::FRAC_PI_2),
                    Default::default(),
                ],
                ..Default::default()
            },
            ..Default::default()
        }));
        file.emitters[0].emitter_items[0].parent_influence_coord = 0;
        file.emitters[1].position = Default::default();
        file.emitters[1].data = None;
        file.emitters[1].particle_items[0].parent_influence_coord = 2;
        let mut before = Vec::new();
        VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut before);
        assert_eq!(before.len(), 1);
        let birth_x = if method == 3 { 0.0 } else { 1.0 };
        assert_coordinate(before[0].position, [birth_x - 1.0, 2.0, 3.0]);
        file.emitters[0].injection_angle = [
            linear_curve(std::f32::consts::FRAC_PI_2),
            linear_curve(std::f32::consts::FRAC_PI_2),
            linear_curve(std::f32::consts::FRAC_PI_2),
        ];
        file.emitters[0].rotation_order = 5;
        let mut disabled = Vec::new();
        VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut disabled);
        assert_eq!(disabled, before);
        file.emitters[0].any_direction = true;
        let mut enabled = Vec::new();
        VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut enabled);
        if method == 1 {
            assert_eq!(enabled, before);
        } else {
            assert_coordinate(enabled[0].position, [birth_x, 2.0, 2.0]);
        }
    }
}

#[test]
fn cone_model_first_radius_and_speed_randomness_belong_to_emitter() {
    use crate::parser::ConeModelEmitterData;
    for mode in [1, 4] {
        let mut file = creation_count_fixture(false, 1, 16, 0.0);
        file.emitters[0].position = Default::default();
        file.emitters[0].data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
            generate_method: 3,
            divide_x: 4,
            divide_y: 2,
            radius: linear_curve(1.0),
            radius_random: AvfxCurve {
                random_type: mode,
                ..linear_curve(1.0)
            },
            injection_speed: linear_curve(2.0),
            injection_speed_random: AvfxCurve {
                random_type: mode,
                ..linear_curve(1.0)
            },
            ..Default::default()
        }));
        let runtime = VfxRuntime::new(&file);
        let mut birth = Vec::new();
        let mut later = Vec::new();
        runtime.sample(0.0, &mut birth);
        runtime.sample(1.0 / AVFX_FPS, &mut later);
        let values: Vec<_> = birth
            .iter()
            .zip(&later)
            .map(|(a, b)| [a.position[2], b.position[2] - a.position[2]])
            .collect();
        assert_eq!(values.len(), 16);
        assert!(
            values
                .iter()
                .all(|v| (1.0..=2.0).contains(&v[0]) && (2.0..=3.0).contains(&v[1]))
        );
        assert!(values.iter().any(|v| v[0] > 1.01 && v[1] > 2.01));
        if mode == 1 {
            assert!(values.iter().all(|v| *v == values[0]));
        } else {
            assert!(values.iter().any(|v| *v != values[0]));
        }
    }
}

#[test]
fn cone_birth_distance_and_velocity_share_the_scattered_direction() {
    let mut file = creation_count_fixture(false, 1, 32, 0.0);
    let emitter = &mut file.emitters[0];
    emitter.position = Default::default();
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        inner_size: linear_curve(2.0),
        outer_size: linear_curve(2.0),
        injection_speed: linear_curve(-0.5),
        injection_angle: linear_curve(0.7),
        ..Default::default()
    }));
    file.particles[0].life.enabled = false;
    let runtime = VfxRuntime::new(&file);
    let mut birth = Vec::new();
    let mut later = Vec::new();
    runtime.sample(0.0, &mut birth);
    runtime.sample(2.0 / AVFX_FPS, &mut later);
    assert_eq!(birth.len(), 32);
    assert_eq!(later.len(), 32);
    for (start, end) in birth.iter().zip(&later) {
        assert!((start.position.iter().map(|x| x * x).sum::<f32>() - 4.0).abs() < 2e-5);
        assert!(start.position[2] >= 2.0 * 0.7f32.cos() - 2e-5);
        assert_coordinate(end.position, start.position.map(|x| x * 0.5));
    }
    assert!(birth.iter().any(|p| p.position[0].abs() > 0.1));
    assert!(birth.iter().any(|p| p.position[1].abs() > 0.1));
    let mut repeated = Vec::new();
    runtime.sample(0.0, &mut repeated);
    assert_eq!(repeated, birth);
}

#[test]
fn cone_shape_rotation_precedes_parent_matrix_and_ignores_emitter_iax() {
    let mut file = creation_count_fixture(true, 1, 1, 0.0);
    let root = &mut file.emitters[0];
    root.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    root.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
    root.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        rotation: crate::parser::EmitterDataRotation {
            angles: [
                linear_curve(std::f32::consts::FRAC_PI_2),
                Default::default(),
                Default::default(),
            ],
            ..Default::default()
        },
        inner_size: linear_curve(2.0),
        outer_size: linear_curve(2.0),
        injection_speed: linear_curve(0.5),
        ..Default::default()
    }));
    root.emitter_items[0].parent_influence_coord = 0;
    file.emitters[1].data = None;
    file.emitters[1].position = Default::default();
    file.emitters[1].particle_items[0].parent_influence_coord = 2;
    file.particles[0].life.enabled = false;
    let mut expected = Vec::new();
    VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut expected);
    assert_eq!(expected.len(), 1);
    assert_coordinate(expected[0].position, [1.0, -5.0, 3.0]);
    file.emitters[0].injection_angle =
        [linear_curve(0.4), linear_curve(-0.7), linear_curve(1.2)];
    file.emitters[0].injection_angle_random =
        [linear_curve(0.1), linear_curve(0.2), linear_curve(0.3)];
    file.emitters[0].any_direction = true;
    let mut actual = Vec::new();
    VfxRuntime::new(&file).sample(2.0 / AVFX_FPS, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn cone_random_speed_is_shared_for_first_and_redrawn_for_always() {
    let mut file = creation_count_fixture(false, 1, 16, 0.0);
    file.emitters[0].position = Default::default();
    file.particles[0].life.enabled = false;
    for mode in 0..6 {
        file.emitters[0].data = Some(AvfxEmitterData::Cone(ConeEmitterData {
            injection_speed: linear_curve(2.0),
            injection_speed_random: AvfxCurve {
                random_type: mode,
                ..linear_curve(1.0)
            },
            ..Default::default()
        }));
        let runtime = VfxRuntime::new(&file);
        let mut out = Vec::new();
        runtime.sample(1.0 / AVFX_FPS, &mut out);
        assert_eq!(out.len(), 16);
        let speeds: Vec<_> = out.iter().map(|p| p.position[2]).collect();
        let (min, max) = match mode % 3 {
            1 => (2.0, 3.0),
            2 => (1.0, 2.0),
            _ => (1.0, 3.0),
        };
        assert!(
            speeds.iter().all(|s| (min..=max).contains(s)),
            "mode={mode}: {speeds:?}"
        );
        assert!(
            speeds.iter().any(|s| (*s - 2.0).abs() > 0.01),
            "mode={mode}: random speed ignored"
        );
        if mode < 3 {
            assert!(speeds.iter().all(|s| *s == speeds[0]));
            let percent = (speeds[0] - 2.0) * 100.0;
            assert!((percent - percent.round()).abs() < 2e-5);
        } else {
            assert!(speeds.iter().any(|s| *s != speeds[0]));
        }
    }
}

#[test]
fn cone_first_rotation_and_speed_share_coefficients_across_birth_ages() {
    let mut file = creation_count_fixture(false, 0, 1, 1.0);
    let emitter = &mut file.emitters[0];
    emitter.position = Default::default();
    emitter.create_interval = linear_curve(2.0);
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        rotation: crate::parser::EmitterDataRotation {
            angles_random: [
                AvfxCurve {
                    random_type: 1,
                    ..frame_ramp(0.1, 0.6, 0, 10)
                },
                Default::default(),
                Default::default(),
            ],
            ..Default::default()
        },
        inner_size: linear_curve(1.0),
        outer_size: linear_curve(1.0),
        injection_speed: linear_curve(2.0),
        injection_speed_random: AvfxCurve {
            random_type: 1,
            ..frame_ramp(1.0, 3.5, 0, 10)
        },
        ..Default::default()
    }));
    file.particles[0].life.enabled = false;
    let runtime = VfxRuntime::new(&file);
    let mut coefficients = None::<[f32; 2]>;
    let mut first_sample = Vec::new();
    for frame in [5.0, 9.0, 5.0] {
        let mut out = Vec::new();
        runtime.sample(frame / AVFX_FPS, &mut out);
        assert_eq!(out.len(), (frame / 2.0) as usize + 1);
        for (index, particle) in out.iter().enumerate() {
            let birth = index as f32 * 2.0;
            let age = frame - birth;
            let [x, y, z] = particle.position;
            assert!(x.abs() < 1e-6);
            // Rotation around X tilts +Z toward -Y. Birth radius is 1,
            // then the particle moves at its fixed birth speed.
            let length = (y * y + z * z).sqrt();
            let angle = (-y).atan2(z);
            let speed = (length - 1.0) / age;
            let actual = [
                angle / (0.1 + 0.05 * birth),
                (speed - 2.0) / (1.0 + 0.25 * birth),
            ];
            let expected = coefficients.get_or_insert(actual);
            for (actual, expected) in actual.into_iter().zip(*expected) {
                assert!(actual > 0.0 && actual <= 1.0);
                assert!((actual - expected).abs() < 2e-6);
                assert!((actual * 100.0 - (actual * 100.0).round()).abs() < 2e-4);
            }
        }
        if frame == 5.0 {
            if first_sample.is_empty() {
                first_sample = out;
            } else {
                assert_eq!(out, first_sample);
            }
        }
    }
}

#[test]
fn child_emitter_shape_birth_uses_current_initial_and_optional_parent_spaces() {
    let mut file = creation_count_fixture(true, 1, 1, 0.0);
    file.models.push(crate::parser::VfxModelGeometry {
        emit_vertices: vec![crate::parser::VfxEmitVertex {
            position: [1.0, 0.0, 0.0],
            normal: [0.0, 1.0, 0.0],
            color: [255; 4],
        }],
        emit_vertex_numbers: vec![0],
        ..Default::default()
    });
    let parent = &mut file.emitters[0];
    parent.data = Some(AvfxEmitterData::Model(crate::parser::ModelEmitterData {
        model_index: 0,
        generate_method: 3,
        ..Default::default()
    }));
    parent.position = axis3(Some(10.0), None, None);
    parent.position.x = Some(frame_ramp(10.0, 14.0, 0, 4));
    parent.rotation.z = Some(frame_ramp(0.0, std::f32::consts::FRAC_PI_2, 0, 4));
    parent.scale = axis3(Some(2.0), Some(3.0), Some(4.0));
    parent.scale.x = Some(frame_ramp(2.0, 4.0, 0, 4));
    file.emitters[1].data = None;
    file.emitters[1].position = axis3(Some(0.5), None, None);
    file.emitters[1].particle_items[0].parent_influence_coord = 2;
    file.particles[0].position = Default::default();
    for (mode, follow, birth, later) in [
        (0, false, [12.5, 0.0, 0.0], [12.5, 0.0, 0.0]),
        (1, false, [12.5, 0.0, 0.0], [12.5, 0.0, 0.0]),
        (1, true, [12.5, 0.0, 0.0], [14.5, 4.0, 0.0]),
        (2, false, [13.0, 0.0, 0.0], [14.0, 6.0, 0.0]),
        (3, false, [13.0, 0.0, 0.0], [13.0, 0.0, 0.0]),
    ] {
        let item = &mut file.emitters[0].emitter_items[0];
        item.parent_influence_coord = mode;
        item.influence_coord_pos = follow;
        item.influence_coord_rot = false;
        item.influence_coord_scale = false;
        let runtime = VfxRuntime::new(&file);
        for (frame, expected) in [(0.0, birth), (4.0, later), (0.0, birth)] {
            let mut out = Vec::new();
            runtime.sample(frame / AVFX_FPS, &mut out);
            assert_eq!(out.len(), 1, "PICd={mode} follow={follow} frame={frame}");
            assert_coordinate(out[0].position, expected);
        }
    }
}

#[test]
fn child_emitter_local_direction_applies_after_ccot_and_before_birth_point() {
    let mut file = creation_count_fixture(true, 1, 1, 0.0);
    file.emitters[0].position = Default::default();
    file.emitters[0].data = Some(AvfxEmitterData::Cone(upward_cone()));
    file.emitters[0].emitter_items[0].local_direction = 1;
    let child = &mut file.emitters[1];
    child.data = None;
    child.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    child.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
    child.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
    child.particle_items[0].parent_influence_coord = 2;
    file.particles[0].position = Default::default();
    let positions = [
        [1.0, 2.0, 3.0],
        [-6.0, -2.0, 12.0],
        [-2.0, 6.0, 12.0],
        [4.0, 3.0, 12.0],
        [-2.0, 1.0, 3.0],
        [1.0, 2.0, 3.0],
    ];
    for mode in [0, 1, 2, 3] {
        file.emitters[0].emitter_items[0].parent_influence_coord = mode;
        for order in 0..6 {
            file.emitters[1].coord_compute_order = order;
            let runtime = VfxRuntime::new(&file);
            let mut count = 0;
            runtime.sample_ambient(0.0, &mut |ctx, _, _| {
                count += 1;
                let world = ctx.emitter.world();
                let [x, y, z] = positions[order as usize];
                assert_coordinate(world.position, [-x, z, y]);
                let basis = if matches!(order, 2 | 3 | 5) {
                    [[0.0, 0.0, 3.0], [-2.0, 0.0, 0.0], [0.0, 4.0, 0.0]]
                } else {
                    [[0.0, 0.0, -2.0], [3.0, 0.0, 0.0], [0.0, 4.0, 0.0]]
                };
                for (actual, expected) in world.linear.into_iter().zip(basis) {
                    assert_coordinate(actual, expected);
                }
            });
            assert_eq!(count, 1);
        }
    }
}

#[test]
fn child_emitter_injected_motion_uses_own_resistance_and_parent_following() {
    let mut file = creation_count_fixture(true, 1, 1, 0.0);
    let parent = &mut file.emitters[0];
    parent.position = Default::default();
    parent.rotation.z = Some(frame_ramp(0.0, std::f32::consts::FRAC_PI_2, 0, 4));
    parent.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(2.0),
        ..upward_cone()
    }));
    parent.air_resistance = linear_curve(50.0);
    let child = &mut file.emitters[1];
    child.data = None;
    child.position = Default::default();
    child.air_resistance = frame_ramp(1.0, 3.0, 0, 4);
    child.gravity = linear_curve(0.5);
    child.particle_items[0].parent_influence_coord = 2;
    for mode in [0, 2, 3] {
        for local in [0, 1] {
            let item = &mut file.emitters[0].emitter_items[0];
            item.parent_influence_coord = mode;
            item.local_direction = local;
            let runtime = VfxRuntime::new(&file);
            let mut out = Vec::new();
            runtime.sample(4.0 / AVFX_FPS, &mut out);
            assert_eq!(out.len(), 1);
            assert_coordinate(
                out[0].position,
                if mode == 2 {
                    [-16.0, 4.0, 0.0]
                } else {
                    [0.0, 20.0, 0.0]
                },
            );
        }
    }
}

#[test]
fn child_particle_ipbv_uses_world_position_change_at_birth() {
    fn sample(inherit: bool, initial_y: f32) -> [f32; 3] {
        let mut file = creation_count_fixture(true, 1, 1, 0.0);
        let parent = &mut file.emitters[0];
        parent.position = axis3(None, Some(initial_y), None);
        parent.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
            injection_speed: linear_curve(2.0),
            ..upward_cone()
        }));
        parent.air_resistance = linear_curve(50.0);
        let child = &mut file.emitters[1];
        child.data = None;
        child.position = Default::default();
        child.particle_items[0].inherit_parent_velocity = inherit;
        let mut out = Vec::new();
        VfxRuntime::new(&file).sample(4.0 / AVFX_FPS, &mut out);
        assert_eq!(out.len(), 1);
        out[0].position
    }

    // The child emitter is born at frame zero. Its injection is nonzero in
    // both cases, but the last transform began at the world origin.
    assert_eq!(sample(true, 0.), sample(false, 0.));
    let without = sample(false, 3.);
    let with = sample(true, 3.);
    assert_coordinate(
        std::array::from_fn(|axis| with[axis] - without[axis]),
        [0., 12., 0.],
    );
}

#[test]
fn child_emitter_optional_components_are_separate_from_position_following() {
    let mut file = creation_count_fixture(true, 1, 1, 0.0);
    let parent = &mut file.emitters[0];
    parent.data = None;
    parent.position = Default::default();
    parent.position.x = Some(frame_ramp(0.0, 4.0, 0, 4));
    parent.rotation.z = Some(frame_ramp(0.0, std::f32::consts::FRAC_PI_2, 0, 4));
    parent.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
    let child = &mut file.emitters[1];
    child.data = None;
    child.position = axis3(Some(1.0), Some(2.0), Some(3.0));
    child.rotation.z = Some(linear_curve(std::f32::consts::FRAC_PI_2));
    child.scale = axis3(Some(0.5), Some(2.0), Some(1.0));
    child.particle_items[0].parent_influence_coord = 2;
    for bits in 0..8 {
        let item = &mut file.emitters[0].emitter_items[0];
        item.parent_influence_coord = 1;
        item.influence_coord_scale = bits & 1 != 0;
        item.influence_coord_rot = bits & 2 != 0;
        item.influence_coord_pos = bits & 4 != 0;
        let runtime = VfxRuntime::new(&file);
        let mut count = 0;
        runtime.sample_ambient(4.0, &mut |ctx, _, _| {
            count += 1;
            let world = ctx.emitter_now.world();
            assert_coordinate(
                world.position,
                [if bits & 4 != 0 { 5.0 } else { 1.0 }, 2.0, 3.0],
            );
            let [sx, sy, sz] = if bits & 1 != 0 {
                [-1.0, 6.0, 4.0]
            } else {
                [0.5, 2.0, 1.0]
            };
            let basis = if bits & 2 != 0 {
                [[-sx, 0.0, 0.0], [0.0, -sy, 0.0], [0.0, 0.0, sz]]
            } else {
                [[0.0, sx, 0.0], [-sy, 0.0, 0.0], [0.0, 0.0, sz]]
            };
            for (actual, expected) in world.linear.into_iter().zip(basis) {
                assert_coordinate(actual, expected);
            }
        });
        assert_eq!(count, 1);
    }
}

#[test]
fn child_emitter_prewarm_and_finish_freeze_external_parent_without_resetting_motion() {
    let mut file = creation_count_fixture(true, 1, 1, 0.0);
    let parent = &mut file.emitters[0];
    parent.position = Default::default();
    parent.position.x = Some(frame_ramp(0.0, 10.0, 0, 10));
    parent.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(2.0),
        ..upward_cone()
    }));
    parent.emitter_items[0].parent_influence_coord = 2;
    parent.emitter_items[0].start_frame = 2;
    let child = &mut file.emitters[1];
    child.data = None;
    child.life.enabled = true;
    child.life.value = 6.0;
    child.position = Default::default();
    child.position.y = Some(frame_ramp(0.0, 10.0, 0, 10));
    child.particle_items[0].parent_influence_coord = 2;
    for prewarm in [false, true] {
        file.emitters[0].emitter_items[0].start_frame_null_update = prewarm;
        let runtime = VfxRuntime::new(&file);
        for (frame, expected) in if prewarm {
            [
                (0.0, [0.0, 6.0, 0.0]),
                (1.0, [1.0, 9.0, 0.0]),
                (8.0, [4.0, 18.0, 0.0]),
                (0.0, [0.0, 6.0, 0.0]),
            ]
        } else {
            [
                (0.0, [0.0, 0.0, 0.0]),
                (1.0, [1.0, 5.0, 0.0]),
                (8.0, [4.0, 14.0, 0.0]),
                (0.0, [0.0, 0.0, 0.0]),
            ]
        } {
            let mut out = Vec::new();
            runtime.sample(frame / AVFX_FPS, &mut out);
            assert_eq!(out.len(), 1);
            assert_coordinate(out[0].position, expected);
        }
    }
}

#[test]
fn point_root_preserves_zero_direction_in_all_coordinate_modes() {
    let mut file = creation_count_fixture(false, 1, 1, 0.0);
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(Default::default()),
        ..Default::default()
    });
    file.emitters[0].emitter_type = Some(EmitterType::Point);
    file.emitters[0].rotation = axis3(Some(0.7), Some(-0.4), Some(0.9));
    file.emitters[0].scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
    file.particles[0].rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    file.particles[0].position = axis3(Some(0.2), Some(0.3), Some(0.4));
    for data in [None, Some(AvfxEmitterData::None)] {
        file.emitters[0].data = data;
        for mode in [0, 1, 2, 3, 8] {
            file.emitters[0].particle_items[0].parent_influence_coord = mode;
            for kind in [ParticleType::Quad, ParticleType::LightModel] {
                file.particles[0].particle_type = Some(kind);
                file.particles[0].data = if kind == ParticleType::LightModel {
                    AvfxParticleData::LightModel { model_index: 0 }
                } else {
                    AvfxParticleData::None
                };
                let sample = |local| {
                    let mut file = file.clone();
                    file.emitters[0].particle_items[0].local_direction = local;
                    let runtime = VfxRuntime::new(&file);
                    let mut result = (Vec::new(), Vec::new());
                    runtime.sample(0.1, &mut result.0);
                    runtime.sample_mesh(0.1, &mut result.1);
                    assert_eq!(result.0.len() + result.1.len(), 1);
                    result
                };
                assert_eq!(sample(1), sample(0), "{kind:?} PICd={mode}");
            }
        }
    }
}

#[test]
fn point_chain_forwards_shape_direction_without_reapplying_inverse() {
    let mut file = creation_count_fixture(true, 1, 1, 0.0);
    file.emitters[0].data = Some(AvfxEmitterData::Cone(upward_cone()));
    file.emitters[0].position = Default::default();
    file.emitters[0].emitter_items[0].parent_influence_coord = 2;
    let point = &mut file.emitters[1];
    point.emitter_type = Some(EmitterType::Point);
    point.data = None;
    point.position = Default::default();
    point.rotation = axis3(Some(0.6), Some(-0.5), Some(0.7));
    point.scale = axis3(Some(-2.0), Some(3.0), Some(4.0));
    point.particle_items[0].local_direction = 1;
    point.particle_items[0].parent_influence_coord = 2;
    let leaf = point.clone();
    let mut item = file.emitters[1].particle_items.remove(0);
    item.local_direction = 0;
    item.target_index = 2;
    file.emitters[1].emitter_items.push(item);
    file.emitters.push(leaf);
    file.particles[0].position = axis3(Some(0.2), Some(0.3), Some(0.4));
    file.particles[0].rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    let expected = [[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]];
    for frame in [0.0, 4.0, 0.0] {
        let runtime = VfxRuntime::new(&file);
        let mut count = 0;
        runtime.sample_ambient(frame, &mut |ctx, item, particle| {
            count += 1;
            for (actual, expected) in ctx
                .motion
                .drawing_parent(VFX_IDENTITY_BASIS)
                .into_iter()
                .zip(expected)
            {
                assert_coordinate(actual, expected);
            }
            let mut quads = Vec::new();
            runtime.push_quad(ctx, item, particle, &mut quads);
            assert_coordinate(
                quads[0].position,
                ctx.emitter.world().transform_point([-0.2, 0.4, 0.3]),
            );
        });
        assert_eq!(count, 1);
    }
}

#[test]
fn emitter_vr_does_not_inject_random_velocity_into_particles() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.position = Default::default();
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.particle_items[0].create_count = 1;
    emitter.data = None;
    emitter.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(Default::default()),
        ..Default::default()
    });
    file.particles[0].rotation_velocity[0] = linear_curve(0.7);
    for shape in [
        None,
        Some(AvfxEmitterData::Cone(ConeEmitterData {
            injection_speed: linear_curve(0.5),
            ..Default::default()
        })),
    ] {
        file.emitters[0].data = shape;
        for kind in [ParticleType::Quad, ParticleType::LightModel] {
            file.particles[0].particle_type = Some(kind);
            file.particles[0].data = if kind == ParticleType::LightModel {
                AvfxParticleData::LightModel { model_index: 0 }
            } else {
                AvfxParticleData::None
            };
            let baseline = VfxRuntime::new(&file);
            let mut steered = file.clone();
            for axis in 0..3 {
                steered.emitters[0].rotation_velocity[axis] = linear_curve(0.2 + axis as f32);
                steered.emitters[0].rotation_velocity_random[axis] = linear_curve(0.8);
                steered.emitters[0].rotation_velocity_random[axis].random_type = 1;
            }
            let steered = VfxRuntime::new(&steered);
            for frame in [0.0, 4.0, 12.0, 4.0] {
                let (mut expected_quads, mut expected_meshes) = (Vec::new(), Vec::new());
                let (mut actual_quads, mut actual_meshes) = (Vec::new(), Vec::new());
                baseline.sample(frame / AVFX_FPS, &mut expected_quads);
                baseline.sample_mesh(frame / AVFX_FPS, &mut expected_meshes);
                steered.sample(frame / AVFX_FPS, &mut actual_quads);
                steered.sample_mesh(frame / AVFX_FPS, &mut actual_meshes);
                assert_eq!(expected_quads.len() + expected_meshes.len(), 1);
                assert_eq!(actual_quads, expected_quads, "{kind:?} frame={frame}");
                assert_eq!(actual_meshes, expected_meshes, "{kind:?} frame={frame}");
            }
        }
    }
}

#[test]
fn injection_direction_uses_normalized_full_parent_matrix() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.life.enabled = false;
    emitter.position = Default::default();
    emitter.create_count = linear_curve(1.0);
    emitter.create_interval = linear_curve(1000.0);
    emitter.particle_items[0].create_count = 1;
    let mut shape = upward_cone();
    shape.rotation.angles[2] = linear_curve(-std::f32::consts::FRAC_PI_4);
    emitter.data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(0.5),
        ..shape
    }));
    for scale in [[2.0_f32, 3.0, 4.0], [-2.0, 3.0, 4.0], [0.0; 3]] {
        file.emitters[0].scale = axis3(Some(scale[0]), Some(scale[1]), Some(scale[2]));
        let mut out = Vec::new();
        VfxRuntime::new(&file).sample(4.0 / AVFX_FPS, &mut out);
        let expected = if scale == [0.0; 3] {
            [0.0; 3]
        } else {
            [2.0 * scale[0] / 13.0_f32.sqrt(), 6.0 / 13.0_f32.sqrt(), 0.0]
        };
        for (actual, expected) in out[0].position.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 1e-5,
                "{scale:?}: {actual} != {expected}"
            );
        }
    }
}

#[test]
fn vr_motion_reaches_meshes_and_each_powder_child_birth() {
    let mut file = powder_emission_fixture();
    file.models[0].emit_vertices[0].position = [0.0; 3];
    file.models[0].draw = Some(Default::default());
    file.emitters[0].data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        injection_speed: linear_curve(0.5),
        ..upward_cone()
    }));
    // The +Y injection basis maps a +90 degree X angle to world -Z.
    file.particles[0].rotation_velocity[0] = linear_curve(std::f32::consts::FRAC_PI_2);
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(25.0 / AVFX_FPS, &mut quads);
    assert_eq!(quads.len(), 3);
    for (quad, z) in quads.iter().zip([0.0, -5.0, -10.0]) {
        assert!(quad.position[0].abs() < 1e-5 && quad.position[1].abs() < 1e-5);
        assert!((quad.position[2] - z).abs() < 1e-5);
    }
    for kind in [
        ParticleType::Quad,
        ParticleType::Powder,
        ParticleType::Windmill,
        ParticleType::LightModel,
    ] {
        let particle = &mut file.particles[0];
        particle.particle_type = Some(kind);
        particle.simple_anim_enable = false;
        particle.data = match kind {
            ParticleType::LightModel => AvfxParticleData::LightModel { model_index: 0 },
            ParticleType::Windmill => AvfxParticleData::Windmill { uv_type: 0 },
            _ => Default::default(),
        };
        let runtime = VfxRuntime::new(&file);
        let mut meshes = Vec::new();
        runtime.sample(20.0 / AVFX_FPS, &mut quads);
        runtime.sample_mesh(20.0 / AVFX_FPS, &mut meshes);
        let position = quads
            .first()
            .map(|q| q.position)
            .or_else(|| meshes.first().map(|m| m.position))
            .unwrap();
        assert!(position[0].abs() < 1e-5 && position[1].abs() < 1e-5);
        assert!((position[2] + 10.0).abs() < 1e-5, "{kind:?}: {position:?}");
    }
}

#[test]
fn vr_curves_do_not_add_drawing_rotation() {
    for kind in [
        ParticleType::Quad,
        ParticleType::Powder,
        ParticleType::Windmill,
        ParticleType::LightModel,
    ] {
        let mut baseline = powder_emission_fixture();
        baseline.models[0].draw = Some(Default::default());
        let particle = &mut baseline.particles[0];
        particle.particle_type = Some(kind);
        particle.simple_anim_enable = false;
        particle.data = match kind {
            ParticleType::LightModel => AvfxParticleData::LightModel { model_index: 0 },
            ParticleType::Windmill => AvfxParticleData::Windmill { uv_type: 0 },
            _ => Default::default(),
        };
        particle.rotation = axis3(Some(0.2), Some(-0.3), Some(0.4));
        particle.rotation.random_z = Some(linear_curve(0.2));
        let rotation_y = particle.rotation.y.as_mut().unwrap();
        rotation_y.keys.push(AvfxCurveKey {
            time: 4,
            z: 0.6,
            ..rotation_y.keys[0]
        });
        particle.loop_end = 4;
        let baseline = VfxRuntime::new(&baseline);
        for random in [false, true] {
            for axis in 0..3 {
                let mut changed = baseline.file.clone();
                let particle = &mut changed.particles[0];
                let curve = if random {
                    &mut particle.rotation_velocity_random[axis]
                } else {
                    &mut particle.rotation_velocity[axis]
                };
                *curve = linear_curve(0.2);
                curve.keys.push(AvfxCurveKey {
                    time: 4,
                    z: 0.8,
                    ..curve.keys[0]
                });
                let changed = VfxRuntime::new(&changed);
                for frame in [7.0, 2.0, 4.0, 0.0, 5.0, 3.0] {
                    let mut expected_quads = Vec::new();
                    let mut actual_quads = Vec::new();
                    let mut expected_meshes = Vec::new();
                    let mut actual_meshes = Vec::new();
                    baseline.sample(frame / AVFX_FPS, &mut expected_quads);
                    changed.sample(frame / AVFX_FPS, &mut actual_quads);
                    baseline.sample_mesh(frame / AVFX_FPS, &mut expected_meshes);
                    changed.sample_mesh(frame / AVFX_FPS, &mut actual_meshes);
                    assert_eq!(expected_quads.len() + expected_meshes.len(), 1);
                    assert_eq!(actual_quads.len(), expected_quads.len());
                    assert_eq!(actual_meshes.len(), expected_meshes.len());
                    for (actual, expected) in actual_quads.iter().zip(&expected_quads) {
                        assert_eq!(
                            actual.orientation, expected.orientation,
                            "{kind:?}, random={random}, axis={axis}, frame={frame}"
                        );
                    }
                    for (actual, expected) in actual_meshes.iter().zip(&expected_meshes) {
                        assert_eq!(
                            actual.orientation, expected.orientation,
                            "{kind:?}, random={random}, axis={axis}, frame={frame}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn powder_births_capture_integrated_spawner_motion() {
    let mut file = powder_emission_fixture();
    file.models[0].emit_vertices[0].position = [1.0, 0.0, 0.0];
    let particle = &mut file.particles[0];
    particle.gravity = linear_curve(0.0);
    particle.gravity.keys.push(AvfxCurveKey {
        time: 20,
        z: 0.06,
        ..particle.gravity.keys[0]
    });
    particle.rotation_velocity[1] = linear_curve(0.0);
    let rotation = &mut particle.rotation_velocity[1];
    rotation.keys.push(AvfxCurveKey {
        time: 20,
        z: 0.02,
        ..rotation.keys[0]
    });
    particle.rotation.y = Some(rotation.clone());
    let runtime = VfxRuntime::new(&file);
    for age in [25.0, 10.0, 20.0, 0.0] {
        let mut quads = Vec::new();
        runtime.sample(age / AVFX_FPS, &mut quads);
        assert_eq!(quads.len(), ((age / 10.0) as usize + 1).min(3));
        for (birth, quad) in quads.iter().enumerate() {
            let t = birth as f32 * 10.0;
            let angle = 0.001 * t;
            let expected = [angle.cos(), 0.0005 * t.powi(3), -angle.sin()];
            for (actual, expected) in quad.position.into_iter().zip(expected) {
                assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
            }
        }
    }
}

#[test]
fn sampled_instances_preserve_raw_draw_modes() {
    for draw_mode in [0, 1, 2, 4, 12, 1000] {
        let mut file = fixture_file();
        file.particles[0].draw_mode = draw_mode;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert!(!quads.is_empty());
        assert!(quads.iter().all(|quad| quad.draw_mode == draw_mode));

        file.particles[0].particle_type = Some(ParticleType::LightModel);
        file.particles[0].data = AvfxParticleData::LightModel { model_index: 0 };
        file.models.push(crate::parser::VfxModelGeometry {
            draw: Some(crate::parser::VfxDrawModel::default()),
            ..Default::default()
        });
        let mut meshes = Vec::new();
        VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
        assert!(!meshes.is_empty());
        assert!(meshes.iter().all(|mesh| mesh.draw_mode == draw_mode));
    }
}

#[test]
fn facing_preserves_local_rotation_and_signed_scale_for_quads_and_meshes() {
    let mut file = fixture_file();
    let emitter = &mut file.emitters[0];
    emitter.create_count = linear_curve(1.0);
    emitter.particle_items[0].create_count = 1;
    emitter.particle_items[0].parent_influence_coord = 3;
    emitter.rotation = axis3(None, Some(std::f32::consts::FRAC_PI_2), None);
    emitter.scale = axis3(Some(2.0), Some(3.0), Some(4.0));
    file.particles[0].rotation = axis3(Some(std::f32::consts::FRAC_PI_2), None, None);
    file.particles[0].scale = axis3(Some(-0.4), Some(0.2), Some(0.3));
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(crate::parser::VfxDrawModel::default()),
        ..Default::default()
    });
    for mode in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 1000] {
        let particle = &mut file.particles[0];
        particle.rotation_direction_base = mode;
        particle.particle_type = Some(ParticleType::Quad);
        let billboard = particle.is_billboard();
        let expected = if mode == crate::parser::rotation_direction_base::MOVE_DIRECTION {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            [
                std::f32::consts::FRAC_1_SQRT_2,
                0.0,
                0.0,
                std::f32::consts::FRAC_1_SQRT_2,
            ]
        };
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert_eq!(quads.len(), 1);
        assert_eq!(quads[0].rotation_direction_base, mode);
        for (actual, expected) in quads[0].facing_parent_basis.into_iter().flatten().zip(
            [[0.0, 0.0, -2.0], [0.0, 3.0, 0.0], [4.0, 0.0, 0.0]]
                .into_iter()
                .flatten(),
        ) {
            assert!((actual - expected).abs() < 1e-6, "mode={mode}");
        }
        let expected_size = if billboard { [-0.4, 0.3] } else { [-0.2, 0.1] };
        for (actual, expected) in quads[0].size.into_iter().zip(expected_size) {
            assert!((actual - expected).abs() < 1e-6, "mode={mode}");
        }
        let expected_parent = if billboard {
            VFX_IDENTITY_BASIS
        } else {
            [[0.0, 0.0, -2.0], [0.0, 3.0, 0.0], [4.0, 0.0, 0.0]]
        };
        for (actual, expected) in quads[0]
            .parent_basis
            .into_iter()
            .flatten()
            .zip(expected_parent.into_iter().flatten())
        {
            assert!((actual - expected).abs() < 1e-6, "mode={mode}");
        }
        for (actual, expected) in quads[0].orientation.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-6, "mode={mode}");
        }

        file.particles[0].particle_type = Some(ParticleType::LightModel);
        file.particles[0].data = AvfxParticleData::LightModel { model_index: 0 };
        let mut meshes = Vec::new();
        VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].rotation_direction_base, mode);
        assert_eq!(meshes[0].orientation, quads[0].orientation);
        assert_eq!(meshes[0].parent_basis, quads[0].parent_basis);
        assert_eq!(meshes[0].position, quads[0].position);
        assert_eq!(meshes[0].scale[0], quads[0].size[0] * 2.0);
        assert_eq!(meshes[0].scale[1], quads[0].size[1] * 2.0);
    }
}

#[test]
fn nested_emitters_preserve_shear_for_spawn_points_and_particle_transforms() {
    let a = std::f32::consts::FRAC_1_SQRT_2;
    for sx in [2.0, -2.0, 0.0] {
        let mut file = fixture_file();
        let mut child = file.emitters[0].clone();
        child.life.enabled = false;
        child.create_count = linear_curve(1.0);
        child.create_interval = linear_curve(1000.0);
        child.particle_items[0].create_count = 1;
        child.particle_items[0].parent_influence_coord = 3;
        child.position = axis3(Some(1.0), Some(2.0), None);
        child.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_4));
        child.scale = axis3(Some(0.5), Some(2.0), Some(1.0));
        child.emitter_type = Some(EmitterType::Model);
        child.data = Some(AvfxEmitterData::Model(crate::parser::ModelEmitterData {
            model_index: 0,
            generate_method: 3,
            ..Default::default()
        }));
        file.emitters.push(child);
        let root = &mut file.emitters[0];
        root.life.enabled = false;
        root.create_count = linear_curve(1.0);
        root.create_interval = linear_curve(1000.0);
        root.position = axis3(Some(1.0), Some(2.0), Some(3.0));
        root.rotation = axis3(None, None, Some(std::f32::consts::FRAC_PI_2));
        root.scale = axis3(Some(sx), Some(3.0), Some(4.0));
        root.data = None;
        let mut item = root.particle_items.remove(0);
        item.target_index = 1;
        item.create_count = 1;
        item.parent_influence_coord = 3;
        root.emitter_items.push(item);
        file.models.push(crate::parser::VfxModelGeometry {
            emit_vertex_numbers: vec![0],
            emit_vertices: vec![crate::parser::VfxEmitVertex {
                position: [1.0, 1.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                color: [255; 4],
            }],
            draw: Some(crate::parser::VfxDrawModel::default()),
            ..Default::default()
        });
        file.particles[0].rotation_direction_base =
            crate::parser::rotation_direction_base::NONE;
        file.particles[0].position = axis3(Some(0.5), Some(-0.25), Some(0.75));
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(0.0, &mut quads);
        assert_eq!(quads.len(), 1);
        // T(1,2,3) Rz(90) S(sx,3,4) T(1,2,0) Rz(45) S(.5,2,1)
        // applied to the emission point (1,1,0) plus the particle offset.
        let expected_position = if sx == 0.0 {
            // Singular birth inverse uses identity linear: M * M * emission
            // offset, followed by M * particle offset and parent translation.
            [0.625 + 0.75 * a, 2.0, 6.0]
        } else {
            [-5.0 - 6.75 * a, 2.0 + sx - 0.75 * a * sx, 6.0]
        };
        let expected_parent = [
            [-1.5 * a, 0.5 * sx * a, 0.0],
            [-6.0 * a, -2.0 * sx * a, 0.0],
            [0.0, 0.0, 4.0],
        ];
        for (actual, expected) in quads[0].position.into_iter().zip(expected_position).chain(
            quads[0]
                .parent_basis
                .into_iter()
                .flatten()
                .zip(expected_parent.into_iter().flatten()),
        ) {
            assert!(
                (actual - expected).abs() < 1e-5,
                "sx={sx}: {actual} != {expected}"
            );
        }
        file.particles[0].particle_type = Some(ParticleType::LightModel);
        file.particles[0].data = AvfxParticleData::LightModel { model_index: 0 };
        let mut meshes = Vec::new();
        VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].position, quads[0].position);
        assert_eq!(meshes[0].parent_basis, quads[0].parent_basis);
    }
}

#[test]
fn optional_inheritance_parent_links_stop_independently_and_snapshot_initial() {
    let mut file = powder_emission_fixture();
    let mut child = file.emitters[0].clone();
    child.rotation = axis3(Some(0.2), Some(-0.3), Some(0.4));
    child.scale = axis3(Some(3.0), Some(2.0), Some(1.0));
    child.particle_items[0].parent_influence_coord = 1;
    child.particle_items[0].influence_coord_scale = true;
    child.particle_items[0].influence_coord_rot = true;
    file.emitters.push(child);
    let root = &mut file.emitters[0];
    root.particle_items.clear();
    root.rotation = axis3(Some(0.7), Some(-0.6), Some(0.9));
    let curve = root.rotation.z.as_mut().unwrap();
    curve.keys.push(AvfxCurveKey {
        time: 10,
        z: 1.9,
        ..curve.keys[0]
    });
    root.scale = axis3(Some(2.0), Some(-3.0), Some(0.0));
    let curve = root.scale.x.as_mut().unwrap();
    curve.keys.push(AvfxCurveKey {
        time: 10,
        z: 4.0,
        ..curve.keys[0]
    });
    root.emitter_items = vec![AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        create_count: 1,
        create_probability: 100,
        influence_coord_rot: true,
        influence_coord_scale: false,
        ..Default::default()
    }];
    file.models[0].draw = Some(Default::default());
    let particle = &mut file.particles[0];
    particle.simple_anim_enable = false;
    particle.particle_type = Some(ParticleType::LightModel);
    particle.data = AvfxParticleData::LightModel { model_index: 0 };
    particle.rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    particle.loop_end = 4;
    for mode in [0, 1, 2, 3] {
        file.emitters[0].emitter_items[0].parent_influence_coord = mode;
        let runtime = VfxRuntime::new(&file);
        for frame in [10.0, 2.0, 0.0] {
            let mut meshes = Vec::new();
            runtime.sample_mesh(frame / AVFX_FPS, &mut meshes);
            assert_eq!(meshes.len(), 1);
            let time = if mode == 3 { 0.0 } else { frame };
            let scale = if matches!(mode, 2 | 3) {
                [6.0 + 0.6 * time, -6.0, 0.0]
            } else {
                [3.0, 2.0, 1.0]
            };
            let euler = if mode == 0 {
                [0.2, -0.3, 0.4]
            } else {
                [0.9, -0.9, 1.3 + 0.1 * time]
            };
            let mesh = &meshes[0];
            assert_coordinate(mesh.scale, scale);
            assert_eq!(mesh.parent_basis, VFX_IDENTITY_BASIS);
            for axis in VFX_IDENTITY_BASIS {
                assert_coordinate(
                    quat_rotate(mesh.orientation, axis),
                    quat_rotate(quat_from_euler(0, euler), axis),
                );
            }
        }
    }
}

#[test]
fn immortal_periodic_particles_keep_all_creation_events() {
    let mut file = fixture_file();
    file.particles[0].life = AvfxLife::default(); // 永生
    let runtime = VfxRuntime::new(&file);
    let mut quads = Vec::new();
    runtime.sample(2.0, &mut quads);
    // Five CrTm=0 events at 0/15/30/45/60, each using CrC=2.
    assert_eq!(quads.len(), 10);
    let mut repeated = Vec::new();
    runtime.sample(2.0, &mut repeated);
    assert_eq!(quads, repeated);
}

#[test]
fn cone_zero_spread_birth_distance_and_motion_stay_on_positive_z() {
    let file = fixture_file();
    let runtime = VfxRuntime::new(&file);
    let mut quads = Vec::new();
    runtime.sample(0.9, &mut quads);
    assert!(!quads.is_empty());
    for (index, quad) in quads.into_iter().enumerate() {
        let age = if index < 2 { 27.0 } else { 12.0 };
        assert_eq!(quad.position[0], 0.0);
        assert_eq!(quad.position[1], 0.5);
        assert!((0.1 - 1e-5..=0.5 + 1e-5).contains(&(quad.position[2] - 0.03 * age)));
    }
}

#[test]
fn repeated_timeline_references_start_separate_instances() {
    let mut file = fixture_file();
    file.schedulers[0].items.push(AvfxSchedulerItem {
        enabled: true,
        start_time: 15,
        timeline_index: 0,
    });
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.75, &mut quads);
    assert_eq!(quads.len(), 6); // Ages 22.5 and 7.5: two events plus one.
}

#[test]
fn animated_interval_does_not_rewrite_particle_or_child_births() {
    for (initial, later, expected) in [
        (30.0, 10.0, vec![0.0, 30.0, 40.0, 50.0, 60.0]),
        (10.0, 30.0, vec![0.0, 10.0, 20.0, 30.0, 60.0]),
    ] {
        let mut file = fixture_file();
        file.emitters[0].life.enabled = false;
        file.emitters[0].create_count = linear_curve(1.0);
        file.emitters[0].particle_items[0].create_count = 1;
        file.emitters[0].create_interval = AvfxCurve {
            keys: vec![
                AvfxCurveKey {
                    time: 0,
                    interpolation: AvfxCurveKey::INTERPOLATION_STEP,
                    z: initial,
                    x: 0.0,
                    y: 0.0,
                },
                AvfxCurveKey {
                    time: 30,
                    z: later,
                    interpolation: AvfxCurveKey::INTERPOLATION_STEP,
                    x: 0.0,
                    y: 0.0,
                },
            ],
            ..Default::default()
        };
        file.particles[0].life.value = 120.0;
        for children in [false, true] {
            let mut fixture = file.clone();
            if children {
                let mut child = fixture.emitters[0].clone();
                child.create_interval = linear_curve(1000.0);
                child.life.enabled = true;
                child.life.value = 1000.0;
                fixture.emitters.push(child);
                let mut item = fixture.emitters[0].particle_items.remove(0);
                item.target_index = 1;
                fixture.emitters[0].emitter_items.push(item);
            }
            let runtime = VfxRuntime::new(&fixture);
            for frame in [29.0, 30.0, 31.0, 60.0, 30.0] {
                let mut births = Vec::new();
                runtime.sample_ambient(frame, &mut |ctx, _, _| births.push(frame - ctx.age));
                assert_eq!(
                    births,
                    expected
                        .iter()
                        .copied()
                        .filter(|birth| *birth <= frame)
                        .collect::<Vec<_>>(),
                    "children={children}, frame={frame}, interval={initial}->{later}"
                );
            }
        }
    }
}

#[test]
fn invalid_intervals_terminate_without_erasing_prior_events() {
    for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let mut emitter = fixture_file().emitters.remove(0);
        emitter.create_interval = linear_curve(invalid);
        assert_eq!(
            emitter_events(&emitter, 0.0, 60.0).collect::<Vec<_>>(),
            vec![(0, 0.0)]
        );
        emitter.create_interval.keys[0].z = 30.0;
        emitter.create_interval.keys[0].interpolation = AvfxCurveKey::INTERPOLATION_STEP;
        emitter.create_interval.keys.push(AvfxCurveKey {
            time: 30,
            z: invalid,
            ..emitter.create_interval.keys[0]
        });
        assert_eq!(
            emitter_events(&emitter, 0.0, 60.0)
                .map(|(_, age)| age)
                .collect::<Vec<_>>(),
            vec![0.0, 30.0]
        );
    }
}

#[test]
fn random_intervals_are_latched_per_event_and_window_stable() {
    let mut emitter = fixture_file().emitters.remove(0);
    emitter.create_interval = linear_curve(10.0);
    emitter.create_interval_random = linear_curve(2.0);
    emitter.create_interval_random.random_type = 3;
    let clock = InstanceClock::root(&emitter, -1.0);
    let full: Vec<_> = clock_emitter_events(&emitter, clock, 0.0, 60.0, 0x1234).collect();
    assert!(full.len() > 4);
    assert!(full.windows(2).all(|events| events[1].1 > events[0].1));
    assert!(
        full.windows(2)
            .any(|events| (events[1].1 - events[0].1 - 10.0).abs() > 1e-4)
    );
    let window: Vec<_> = clock_emitter_events(&emitter, clock, 25.0, 60.0, 0x1234)
        .filter(|(_, birth)| *birth >= 25.0)
        .collect();
    assert_eq!(
        window,
        full.iter()
            .copied()
            .filter(|(_, birth)| *birth >= 25.0)
            .collect::<Vec<_>>()
    );
    let other_seed: Vec<_> = clock_emitter_events(&emitter, clock, 0.0, 60.0, 0x5678).collect();
    assert_ne!(other_seed, full);
}

#[test]
fn first_random_interval_keeps_one_coefficient_across_events() {
    let mut emitter = fixture_file().emitters.remove(0);
    emitter.create_interval = linear_curve(10.0);
    emitter.create_interval_random = linear_curve(2.0);
    emitter.create_interval_random.random_type = 1;
    let events: Vec<_> = emitter_events(&emitter, 0.0, 80.0).take(6).collect();
    let intervals = events
        .windows(2)
        .map(|pair| pair[1].1 - pair[0].1)
        .collect::<Vec<_>>();
    assert_eq!(intervals.len(), 5);
    assert!(
        intervals
            .iter()
            .all(|interval| (*interval - intervals[0]).abs() < 1.0e-4),
        "intervals={intervals:?}"
    );
}

#[test]
fn always_random_intervals_keep_long_window_event_history() {
    let mut emitter = fixture_file().emitters.remove(0);
    emitter.create_interval = linear_curve(10.0);
    emitter.create_interval_random = linear_curve(3.0);
    emitter.create_interval_random.random_type = 3;
    let clock = InstanceClock::root(&emitter, -1.0);
    let full: Vec<_> = clock_emitter_events(&emitter, clock, 0.0, 180.0, 0x1234).collect();
    assert!(full.len() > 12);
    for oldest in [40.0, 90.0, 130.0] {
        let window: Vec<_> =
            clock_emitter_events(&emitter, clock, oldest, 180.0, 0x1234).collect();
        let expected = full
            .iter()
            .copied()
            .skip_while(|(_, birth)| *birth < oldest)
            .collect::<Vec<_>>();
        assert_eq!(
            window
                .into_iter()
                .filter(|(_, birth)| *birth >= oldest)
                .collect::<Vec<_>>(),
            expected,
            "oldest={oldest}"
        );
    }
}

#[test]
fn first_random_interval_const_tail_keeps_window_phase() {
    let mut emitter = fixture_file().emitters.remove(0);
    emitter.create_interval = linear_curve(10.0);
    emitter.create_interval_random = linear_curve(1.0);
    emitter.create_interval_random.random_type = 1;
    emitter.create_interval_random.keys.push(AvfxCurveKey {
        time: 30,
        z: 3.0,
        ..emitter.create_interval_random.keys[0]
    });
    let clock = InstanceClock::root(&emitter, -1.0);
    let full: Vec<_> = clock_emitter_events(&emitter, clock, 0.0, 300.0, 0x1234).collect();
    let oldest = 180.0;
    let window: Vec<_> = clock_emitter_events(&emitter, clock, oldest, 300.0, 0x1234)
        .filter(|(_, birth)| *birth >= oldest)
        .collect();
    assert_eq!(
        window,
        full.into_iter()
            .filter(|(_, birth)| *birth >= oldest)
            .collect::<Vec<_>>()
    );
}

#[test]
fn constant_interval_windows_match_history_enumeration() {
    for interval in [0.1, 0.25, 1.0, 15.0, 31.3] {
        let mut emitter = fixture_file().emitters.remove(0);
        emitter.create_interval = linear_curve(interval);
        // The fast path also covers redundant keys at the same value.
        emitter.create_interval.keys.push(AvfxCurveKey {
            time: 30,
            ..emitter.create_interval.keys[0]
        });
        for oldest in [0.0, 40.75, 90.0] {
            let window: Vec<_> = emitter_events(&emitter, oldest, 100.0)
                .filter(|(_, birth)| *birth >= oldest)
                .collect();
            let history: Vec<_> = emitter_events(&emitter, 0.0, 100.0)
                .filter(|(_, birth)| *birth >= oldest)
                .collect();
            assert_eq!(window, history, "interval={interval}, oldest={oldest}");
        }
    }
}

#[test]
fn constant_interval_seeks_directly_to_live_events_after_a_day() {
    let mut file = fixture_file();
    file.emitters[0].life.enabled = false;
    let frame = AVFX_FPS * 60.0 * 60.0 * 24.0;
    let events: Vec<_> = emitter_events(&file.emitters[0], frame - 30.0, frame).collect();
    assert_eq!(
        events,
        vec![
            (172_798, frame - 30.0),
            (172_799, frame - 15.0),
            (172_800, frame)
        ]
    );
    let runtime = VfxRuntime::new(&file);
    let mut quads = Vec::new();
    runtime.sample(frame / AVFX_FPS, &mut quads);
    assert_eq!(quads.len(), 6);
    let expected = quads.clone();
    runtime.sample(0.8, &mut quads);
    runtime.sample(frame / AVFX_FPS, &mut quads);
    assert_eq!(quads, expected);
}

#[test]
fn animated_interval_with_constant_tail_seeks_to_live_events_after_a_day() {
    for interpolation in [
        AvfxCurveKey::INTERPOLATION_STEP,
        AvfxCurveKey::INTERPOLATION_LINEAR,
        AvfxCurveKey::INTERPOLATION_SPLINE,
    ] {
        let mut emitter = fixture_file().emitters.remove(0);
        emitter.create_interval = linear_curve(2.5);
        emitter.create_interval.keys[0].interpolation = interpolation;
        emitter.create_interval.keys[0].x = 0.3;
        emitter.create_interval.keys[0].y = 1.2;
        emitter.create_interval.keys.push(AvfxCurveKey {
            time: 30,
            z: 0.1,
            ..emitter.create_interval.keys[0]
        });
        let until = AVFX_FPS * 86_400.0;
        let oldest = until - 30.0;
        let (_, first) = emitter_events(&emitter, oldest, until).next().unwrap();
        assert!(
            (oldest - 0.5..=oldest).contains(&first),
            "interpolation={interpolation}, first={first}, oldest={oldest}"
        );
        for oldest in [0.0, 20.0, 30.0, 100.0, 1_000.0] {
            let until = oldest + 30.0;
            let actual: Vec<_> = emitter_events(&emitter, oldest, until)
                .filter(|(_, birth)| *birth >= oldest)
                .collect();
            let expected: Vec<_> = emitter_events(&emitter, 0.0, until)
                .filter(|(_, birth)| *birth >= oldest)
                .collect();
            assert_eq!(
                actual, expected,
                "interpolation={interpolation}, oldest={oldest}"
            );
        }
    }
}

#[test]
fn constant_event_seek_matches_rounded_additions_at_exponent_boundaries() {
    for exponent in [-140, -30, -5, 0, 10, 40, 52, 53, 80, 120] {
        let boundary = 2.0_f64.powi(exponent);
        for start in [
            boundary.next_down(),
            boundary,
            boundary.next_up(),
            boundary + (boundary.next_up() - boundary) * 3.0,
        ] {
            for interval in [
                f32::from_bits(1),
                0.01,
                0.1,
                1.0,
                1.5,
                2.5,
                31.3,
                (boundary * f64::EPSILON * 1.5) as f32,
            ] {
                if interval == 0.0 {
                    continue;
                }
                let mut target = start;
                for _ in 0..257 {
                    target += f64::from(interval);
                }
                for oldest in [target.next_down(), target, target.next_up()] {
                    let mut expected = (123, start);
                    loop {
                        let next = expected.1 + f64::from(interval);
                        if next <= expected.1 || next > oldest {
                            break;
                        }
                        expected = (expected.0 + 1, next);
                        assert!(expected.0 < 1_000);
                    }
                    assert_eq!(
                        seek_constant_event((123, start), interval, oldest),
                        expected,
                        "start={start:?}, interval={interval:?}, oldest={oldest:?}"
                    );
                }
            }
        }
    }
    assert_eq!(
        seek_constant_event((u64::MAX - 3, 0.0), 1.0, 100.0),
        (u64::MAX, 3.0)
    );
    // The first addition establishes even parity; subsequent increments
    // round to 2, so interval * event_number would produce the wrong ID.
    let start = 2.0_f64.powi(52) + 1.0;
    assert_eq!(
        seek_constant_event((0, start), 1.5, start + 1_000_000_001.0),
        (500_000_001, start + 1_000_000_001.0)
    );
}

#[test]
fn constant_tail_seek_preserves_terminal_events_and_repeat_behavior() {
    let mut emitter = fixture_file().emitters.remove(0);
    for post_behavior in [
        crate::parser::BEHAVIOR_CONST,
        crate::parser::BEHAVIOR_REPEAT,
    ] {
        for last_value in [0.0, -1.0, f32::NAN, f32::INFINITY, 7.3] {
            emitter.create_interval = AvfxCurve {
                post_behavior,
                keys: vec![
                    AvfxCurveKey {
                        time: 5,
                        z: 4.0,
                        interpolation: AvfxCurveKey::INTERPOLATION_STEP,
                        x: 0.0,
                        y: 0.0,
                    },
                    AvfxCurveKey {
                        time: 30,
                        z: last_value,
                        interpolation: AvfxCurveKey::INTERPOLATION_STEP,
                        x: 0.0,
                        y: 0.0,
                    },
                ],
                ..Default::default()
            };
            for oldest in [29.0, 30.0, 31.0, 32.0, 100.0] {
                let until = oldest + 100.0;
                let actual: Vec<_> = emitter_events(&emitter, oldest, until)
                    .filter(|(_, birth)| *birth >= oldest)
                    .collect();
                let expected: Vec<_> = emitter_events(&emitter, 0.0, until)
                    .filter(|(_, birth)| *birth >= oldest)
                    .collect();
                assert_eq!(
                    actual, expected,
                    "behavior={post_behavior}, last={last_value}, oldest={oldest}"
                );
            }
        }
    }
}

#[test]
fn child_limit_does_not_allocate_all_historical_emitter_loops() {
    let mut file = fixture_file();
    let mut child = file.emitters[0].clone();
    child.life.value = 5.0;
    child.create_count = linear_curve(1.0);
    child.particle_items[0].create_count = 1;
    file.emitters.push(child);
    let parent = &mut file.emitters[0];
    parent.life.value = 30.0;
    parent.child_limit = 2;
    let mut item = parent.particle_items.remove(0);
    item.target_index = 1;
    item.create_count = 1;
    parent.emitter_items.push(item);
    file.particles[0].life.value = -1.0;
    let runtime = VfxRuntime::new(&file);
    let mut quads = Vec::new();
    // Collecting the parent loop range here would require > 4 GB, despite
    // the child cap admitting only its first two creation events.
    runtime.sample(2.0_f32.powi(30), &mut quads);
    assert_eq!(quads.len(), 2);
    let expected = quads.clone();
    runtime.sample(0.8, &mut quads);
    runtime.sample(2.0_f32.powi(30), &mut quads);
    assert_eq!(quads, expected);
    for probability in [0, -1] {
        file.emitters[0].emitter_items[0].create_probability = probability;
        VfxRuntime::new(&file).sample(2.0_f32.powi(30), &mut quads);
        assert!(quads.is_empty());
    }
}

#[test]
fn animated_interval_tail_preserves_complete_instances_and_random_lifetimes() {
    for interpolation in [
        AvfxCurveKey::INTERPOLATION_LINEAR,
        AvfxCurveKey::INTERPOLATION_SPLINE,
    ] {
        let mut file = random_position_fixture();
        let emitter = &mut file.emitters[0];
        emitter.life.enabled = false;
        emitter.create_interval = linear_curve(3.0);
        emitter.create_interval.keys[0].interpolation = interpolation;
        emitter.create_interval.keys[0].x = 1.2;
        emitter.create_interval.keys[0].y = 0.3;
        emitter.create_interval.keys.push(AvfxCurveKey {
            time: 31,
            z: 0.3,
            interpolation,
            x: 0.0,
            y: 0.0,
            ..emitter.create_interval.keys[0]
        });
        emitter.particle_items[0].create_probability = 63;
        file.particles[0].life.value = 5.0;
        file.particles[0].life.value_random = 2.0;
        let particle = AvfxParticle {
            particle_type: Some(ParticleType::LightModel),
            data: AvfxParticleData::LightModel { model_index: 0 },
            ..file.particles[0].clone()
        };
        file.particles.push(particle);
        let mesh_item = AvfxEmitterItem {
            target_index: 1,
            ..file.emitters[0].particle_items[0].clone()
        };
        file.emitters[0].particle_items.push(mesh_item);
        file.models.push(crate::parser::VfxModelGeometry {
            draw: Some(crate::parser::VfxDrawModel::default()),
            ..Default::default()
        });
        let mut history = file.clone();
        // Keep the same animated prefix and constant values at every tested
        // event, but postpone the tail so the reference enumerates history.
        let last = *history.emitters[0].create_interval.keys.last().unwrap();
        history.emitters[0].create_interval.keys.push(AvfxCurveKey {
            time: 16_000,
            z: 10.0,
            interpolation: AvfxCurveKey::INTERPOLATION_STEP,
            ..last
        });
        let runtime = VfxRuntime::new(&file);
        let reference = VfxRuntime::new(&history);
        let mut actual = Vec::new();
        let mut expected = Vec::new();
        let mut actual_meshes = Vec::new();
        let mut expected_meshes = Vec::new();
        let mut saw_quad = false;
        let mut saw_mesh = false;
        for time in [0.0, 0.8, 1.0, 1.1, 3.7, 100.0, 500.0, 3.7] {
            runtime.sample(time, &mut actual);
            reference.sample(time, &mut expected);
            assert_eq!(
                actual, expected,
                "interpolation={interpolation}, time={time}"
            );
            runtime.sample_mesh(time, &mut actual_meshes);
            reference.sample_mesh(time, &mut expected_meshes);
            assert_eq!(
                actual_meshes, expected_meshes,
                "interpolation={interpolation}, time={time}"
            );
            saw_quad |= !actual.is_empty();
            saw_mesh |= !actual_meshes.is_empty();
        }
        assert!(saw_quad && saw_mesh);
    }
}

#[test]
fn event_fast_forward_preserves_random_lifetimes_and_spawn_identity() {
    let mut file = random_position_fixture();
    file.emitters[0].life.enabled = false;
    file.emitters[0].particle_items[0].create_probability = 63;
    file.particles[0].life.value = 30.0;
    file.particles[0].life.value_random = 12.0;
    let mut history = file.clone();
    // A future change prevents fast-forward but leaves all sampled intervals
    // identical, providing the full-history reference for complete instances.
    history.emitters[0].create_interval.keys[0].interpolation =
        AvfxCurveKey::INTERPOLATION_STEP;
    let first_key = history.emitters[0].create_interval.keys[0];
    history.emitters[0].create_interval.keys.push(AvfxCurveKey {
        time: 16_000,
        z: 100.0,
        ..first_key
    });
    let runtime = VfxRuntime::new(&file);
    let reference = VfxRuntime::new(&history);
    let mut actual = Vec::new();
    let mut expected = Vec::new();
    for time in [0.0, 0.8, 3.7, 10.0, 100.0, 3.7] {
        runtime.sample(time, &mut actual);
        reference.sample(time, &mut expected);
        assert_eq!(actual, expected, "time={time}");
    }
}

#[test]
fn event_fast_forward_keeps_lifetime_boundaries_with_scaled_child_clock() {
    let mut file = random_position_fixture();
    file.emitters[0].life.value = 10_000.0;
    file.emitters[0].create_count = linear_curve(1.0);
    file.emitters[0].particle_items[0].create_count = 1;
    file.particles[0].life.value = 2000.0;
    // The child's slow clock keeps the reference's full replay bounded,
    // while its real birth times exercise large f32 lifetime boundaries.
    file.emitters.insert(
        0,
        AvfxEmitter {
            create_count: linear_curve(1.0),
            create_interval: linear_curve(10_000_000.0),
            emitter_items: vec![AvfxEmitterItem {
                enabled: true,
                target_index: 1,
                create_time: 1,
                create_count: 1,
                create_probability: 100,
                override_life: true,
                override_life_value: 10_000_000,
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    for interval in [0.01, 0.03, 0.1, 0.25, 1.0] {
        file.emitters[1].create_interval = linear_curve(interval);
        let mut history = file.clone();
        history.emitters[1].create_interval.keys[0].interpolation =
            AvfxCurveKey::INTERPOLATION_STEP;
        let first_key = history.emitters[1].create_interval.keys[0];
        history.emitters[1].create_interval.keys.push(AvfxCurveKey {
            time: 16_000,
            z: 100.0,
            ..first_key
        });
        let runtime = VfxRuntime::new(&file);
        let reference = VfxRuntime::new(&history);
        let mut actual = Vec::new();
        let mut expected = Vec::new();
        for time in [86_400.0, 86_400.04, 86_400.125] {
            runtime.sample(time, &mut actual);
            reference.sample(time, &mut expected);
            assert!(!expected.is_empty());
            assert!(
                actual == expected,
                "interval={interval}, time={time}: {} actual, {} expected",
                actual.len(),
                expected.len()
            );
        }
    }
}

fn random_position_fixture() -> AvfxFile {
    let mut file = fixture_file();
    file.emitters[0].create_count = linear_curve(1.0);
    file.emitters[0].particle_items[0].create_count = 1;
    file.emitters[0].data = None;
    file.emitters[0].position = AvfxCurve3Axis::default();
    file.emitters[0].position.random_x = Some(linear_curve(1.0));
    file.particles[0].position.random_y = Some(linear_curve(1.0));
    file
}

#[test]
fn repeated_instance_paths_have_independent_random_positions() {
    for level in [
        "scheduler",
        "scheduler_item",
        "timeline_item",
        "particle_item",
        "child_item",
        "child_copy",
    ] {
        let mut file = random_position_fixture();
        match level {
            "scheduler" => file.schedulers.push(file.schedulers[0].clone()),
            "scheduler_item" => {
                let item = file.schedulers[0].items[0];
                file.schedulers[0].items.push(item);
            }
            "timeline_item" => {
                let item = file.timelines[0].items[0];
                file.timelines[0].items.push(item);
            }
            "particle_item" => {
                let item = file.emitters[0].particle_items[0];
                file.emitters[0].particle_items.push(item);
            }
            _ => {
                let child = file.emitters[0].clone();
                file.emitters.push(child);
                let mut item = file.emitters[0].particle_items.remove(0);
                item.target_index = 1;
                if level == "child_copy" {
                    item.create_time = 1;
                    item.create_count = 2;
                }
                file.emitters[0].emitter_items.push(item);
                if level == "child_item" {
                    file.emitters[0].emitter_items.push(item);
                }
            }
        }
        let runtime = VfxRuntime::new(&file);
        let mut quads = Vec::new();
        runtime.sample(0.0, &mut quads);
        assert_eq!(quads.len(), 2, "{level}");
        assert_ne!(quads[0].position[1], quads[1].position[1], "{level}");
        if level != "particle_item" {
            assert_ne!(quads[0].position[0], quads[1].position[0], "{level}");
        }
        let mut repeated = Vec::new();
        runtime.sample(1.0, &mut repeated);
        runtime.sample(0.0, &mut repeated);
        assert_eq!(
            quads, repeated,
            "random access must be deterministic: {level}"
        );
    }
}

#[test]
fn timeline_loops_get_distinct_random_instances() {
    let mut file = random_position_fixture();
    file.timelines[0].loop_end = 30;
    let runtime = VfxRuntime::new(&file);
    let mut first = Vec::new();
    let mut second = Vec::new();
    runtime.sample(0.0, &mut first);
    runtime.sample(1.0, &mut second);
    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert_ne!(first[0].position[0], second[0].position[0]);
    assert_ne!(first[0].position[1], second[0].position[1]);
}

#[test]
fn finite_direct_timeline_loops_keep_particles_from_previous_roots() {
    let mut file = fixture_file();
    file.timelines[0].binder_index = -1;
    file.timelines[0].loop_end = 10;
    file.timelines[0].items[0].end_time = 15;
    file.emitters[0].effector_index = -1;
    file.emitters[0].create_interval = linear_curve(100.0);
    file.emitters[0].particle_items[0].parameter_link = -1;
    file.particles[0].collision_type = -1;

    let runtime = VfxRuntime::new(&file);
    let mut quads = Vec::new();
    for (frame, count) in [(0.0, 2), (10.0, 4), (20.0, 6), (30.0, 8), (40.0, 8)] {
        runtime.sample(frame / 30.0, &mut quads);
        assert_eq!(quads.len(), count, "at frame {frame}");
    }

    file.timelines[0].binder_index = 255;
    file.timelines[0].items[0].binder_index = 255;
    VfxRuntime::new(&file).sample(20.0 / 30.0, &mut quads);
    assert_eq!(quads.len(), 6);
    file.timelines[0].items[0].emitter_index = 256;
    file.timelines[0].items[0].effector_index = 254;
    file.timelines[0].items[0].clip_index = 253;
    VfxRuntime::new(&file).sample(20.0 / 30.0, &mut quads);
    assert_eq!(quads.len(), 6);
    file.timelines[0].items[0].emitter_index = 0;
    file.timelines[0].items[0].effector_index = -1;
    file.timelines[0].items[0].clip_index = -1;
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].binder_index = -1;

    runtime.sample(20.0 / 30.0, &mut quads);
    let previous_roots = quads.clone();
    file.timelines[0].loop_end = 0;
    let mut first_root = Vec::new();
    VfxRuntime::new(&file).sample(20.0 / 30.0, &mut first_root);
    assert_eq!(&previous_roots[..first_root.len()], first_root);
    runtime.sample(20.0 / 30.0, &mut quads);
    assert_eq!(quads, previous_roots);

    file.timelines[0].loop_end = 10;
    let automatic_item = file.timelines[0].items[0];
    file.timelines[0].items.push(AvfxTimelineItem {
        start_time: 15,
        end_time: 30,
        ..automatic_item
    });
    VfxRuntime::new(&file).sample(20.0 / 30.0, &mut quads);
    assert_eq!(quads, previous_roots);
}

#[test]
fn finite_timeline_replay_does_not_cross_clip_only_items() {
    let mut file = fixture_file();
    file.timelines[0].binder_index = -1;
    file.timelines[0].loop_end = 10;
    file.timelines[0].items[0].end_time = 15;
    file.emitters[0].effector_index = -1;
    file.emitters[0].create_interval = linear_curve(100.0);
    file.emitters[0].particle_items[0].parameter_link = -1;
    file.particles[0].collision_type = -1;
    let automatic_item = file.timelines[0].items[0];
    file.timelines[0].items.push(AvfxTimelineItem {
        emitter_index: -1,
        clip_index: 0,
        ..automatic_item
    });

    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(10.0 / 30.0, &mut quads);
    assert_eq!(quads.len(), 2);
}

#[test]
fn finite_timeline_replay_ignores_effector_only_items() {
    let mut baseline = fixture_file();
    baseline.timelines[0].loop_end = 10;
    baseline.timelines[0].items[0].end_time = 15;
    baseline.emitters[0].effector_index = -1;
    baseline.emitters[0].create_interval = linear_curve(100.0);
    baseline.emitters[0].particle_items[0].parameter_link = -1;
    baseline.particles[0].collision_type = -1;

    let mut with_effector = baseline.clone();
    with_effector.effectors.push(AvfxEffector::default());
    with_effector.timelines[0].items.push(AvfxTimelineItem {
        emitter_index: 0,
        effector_index: 0,
        ..baseline.timelines[0].items[0]
    });
    let mut expected = Vec::new();
    let mut actual = Vec::new();
    for frame in [0.0, 10.0, 20.0] {
        VfxRuntime::new(&baseline).sample(frame / 30.0, &mut expected);
        VfxRuntime::new(&with_effector).sample(frame / 30.0, &mut actual);
        assert_eq!(actual, expected, "at frame {frame}");
    }
}

#[test]
fn initialization_only_timeline_loop_has_finite_tails_with_unlimited_root() {
    let mut file = fixture_file();
    file.timelines[0].binder_index = -1;
    file.timelines[0].loop_end = 10;
    file.emitters[0].effector_index = -1;
    file.emitters[0].particle_items[0].create_time = 1;
    file.emitters[0].particle_items[0].create_count = 2;
    file.emitters[0].particle_items[0].parameter_link = -1;
    file.particles[0].collision_type = -1;

    let runtime = VfxRuntime::new(&file);
    let mut quads = Vec::new();
    for (frame, count) in [(0.0, 2), (10.0, 4), (20.0, 6), (30.0, 8), (40.0, 8)] {
        runtime.sample(frame / 30.0, &mut quads);
        assert_eq!(quads.len(), count, "at frame {frame}");
    }
}

#[test]
fn finite_child_emitter_timeline_loop_retains_grandchild_tails() {
    let mut file = fixture_file();
    file.timelines[0].binder_index = -1;
    file.timelines[0].loop_end = 10;
    file.particles[0].collision_type = -1;

    let mut child = file.emitters[0].clone();
    child.emitter_type = Some(EmitterType::Point);
    child.data = None;
    child.effector_index = -1;
    child.life.value = 15.0;
    child.create_interval = linear_curve(100.0);
    child.particle_items[0].parameter_link = -1;
    file.emitters[0].emitter_type = Some(EmitterType::Point);
    file.emitters[0].data = None;
    file.emitters[0].effector_index = -1;
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items.push(AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        create_time: 1,
        create_count: 1,
        create_probability: 100,
        parameter_link: -1,
        ..Default::default()
    });
    file.emitters.push(child);

    let runtime = VfxRuntime::new(&file);
    let mut quads = Vec::new();
    for (frame, count) in [(0.0, 2), (10.0, 4), (20.0, 6), (30.0, 8), (40.0, 8)] {
        runtime.sample(frame / 30.0, &mut quads);
        assert_eq!(quads.len(), count, "at frame {frame}");
    }

    runtime.sample(20.0 / 30.0, &mut quads);
    let previous_roots = quads.clone();
    file.timelines[0].loop_end = 0;
    let mut first_root = Vec::new();
    VfxRuntime::new(&file).sample(20.0 / 30.0, &mut first_root);
    assert_eq!(&previous_roots[..first_root.len()], first_root);
}

#[test]
fn finite_repeat_segment_timeline_loop_retains_previous_roots() {
    let mut file = fixture_file();
    file.timelines[0].binder_index = -1;
    file.timelines[0].loop_start = 30;
    file.timelines[0].loop_end = 60;
    file.timelines[0].items[0].start_time = 35;
    file.timelines[0].items[0].end_time = 50;
    file.emitters[0].effector_index = -1;
    file.emitters[0].create_interval = linear_curve(100.0);
    file.emitters[0].particle_items[0].parameter_link = -1;
    file.particles[0].collision_type = -1;
    file.particles[0].life.value = 40.0;

    let runtime = VfxRuntime::new(&file);
    let mut quads = Vec::new();
    for (frame, count) in [
        (34.0, 0),
        (35.0, 2),
        (59.0, 2),
        (60.0, 2),
        (64.0, 2),
        (65.0, 4),
        (75.0, 4),
        (76.0, 2),
        (95.0, 4),
    ] {
        runtime.sample(frame / 30.0, &mut quads);
        assert_eq!(quads.len(), count, "at frame {frame}");
    }
    runtime.sample(65.0 / 30.0, &mut quads);
    let retained = quads.clone();
    let mut single = file.clone();
    single.timelines[0].loop_start = 0;
    single.timelines[0].loop_end = 0;
    let mut first_root = Vec::new();
    VfxRuntime::new(&single).sample(65.0 / 30.0, &mut first_root);
    assert_eq!(&retained[..first_root.len()], first_root);
    runtime.sample(95.0 / 30.0, &mut quads);
    runtime.sample(65.0 / 30.0, &mut quads);
    assert_eq!(quads, retained);

    let item = file.timelines[0].items[0];
    file.timelines[0].items.push(AvfxTimelineItem {
        start_time: 10,
        emitter_index: -1,
        ..item
    });
    assert!(
        VfxRuntime::new(&file)
            .finite_timeline_tail_bound(&file.timelines[0])
            .is_some()
    );

    file.timelines[0].items[0].start_time = 10;
    file.timelines[0].items[0].end_time = 25;
    file.particles[0].life.value = 100.0;
    assert!(
        VfxRuntime::new(&file)
            .finite_timeline_tail_bound(&file.timelines[0])
            .is_none()
    );
    VfxRuntime::new(&file).sample(60.0 / 30.0, &mut quads);
    assert_eq!(quads.len(), 2, "intro items retain the single-cycle path");
}

#[test]
fn finite_multilevel_timeline_loop_retains_tails_after_emitter_deaths() {
    let mut file = fixture_file();
    file.timelines[0].binder_index = -1;
    file.timelines[0].loop_end = 10;
    file.timelines[0].items[0].end_time = 12;
    file.particles[0].life.value = 20.0;
    file.particles[0].collision_type = -1;

    let mut grandchild = file.emitters[0].clone();
    grandchild.emitter_type = Some(EmitterType::Point);
    grandchild.data = None;
    grandchild.life.value = 10.0;
    grandchild.effector_index = -1;
    grandchild.particle_items[0].create_time = 2;
    grandchild.particle_items[0].create_count = 2;
    grandchild.particle_items[0].parameter_link = -1;

    let mut child = grandchild.clone();
    child.particle_items.clear();
    child.emitter_items.push(AvfxEmitterItem {
        enabled: true,
        target_index: 2,
        create_time: 2,
        create_count: 1,
        create_probability: 100,
        parameter_link: -1,
        ..Default::default()
    });

    file.emitters[0].emitter_type = Some(EmitterType::Point);
    file.emitters[0].data = None;
    file.emitters[0].effector_index = -1;
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items.push(AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        create_time: 1,
        create_count: 1,
        create_probability: 100,
        parameter_link: -1,
        ..Default::default()
    });
    file.emitters.extend([child, grandchild]);

    let runtime = VfxRuntime::new(&file);
    assert!(
        runtime
            .finite_timeline_tail_bound(&file.timelines[0])
            .is_some()
    );
    let mut quads = Vec::new();
    for (frame, count) in [(19.0, 0), (21.0, 2), (31.0, 4), (40.0, 4), (41.0, 4)] {
        runtime.sample(frame / 30.0, &mut quads);
        assert_eq!(quads.len(), count, "at frame {frame}");
    }
}

#[test]
fn initialization_only_infinite_child_has_finite_timeline_tail() {
    let mut file = fixture_file();
    file.timelines[0].binder_index = -1;
    file.timelines[0].loop_end = 10;
    file.particles[0].collision_type = -1;

    let mut child = file.emitters[0].clone();
    child.emitter_type = Some(EmitterType::Point);
    child.data = None;
    child.effector_index = -1;
    child.life.enabled = false;
    child.particle_items[0].create_time = 1;
    child.particle_items[0].create_count = 2;
    child.particle_items[0].parameter_link = -1;
    file.emitters[0].emitter_type = Some(EmitterType::Point);
    file.emitters[0].data = None;
    file.emitters[0].effector_index = -1;
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items.push(AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        create_time: 1,
        create_count: 1,
        create_probability: 100,
        parameter_link: -1,
        ..Default::default()
    });
    file.emitters.push(child);

    let runtime = VfxRuntime::new(&file);
    assert!(
        runtime
            .finite_timeline_tail_bound(&file.timelines[0])
            .is_some()
    );
    let mut quads = Vec::new();
    for (frame, count) in [(0.0, 2), (10.0, 4), (20.0, 6), (30.0, 8), (40.0, 8)] {
        runtime.sample(frame / 30.0, &mut quads);
        assert_eq!(quads.len(), count, "at frame {frame}");
    }

    file.emitters[1].particle_items[0].create_time = 0;
    file.emitters[1].create_interval = linear_curve(10.0);
    assert!(
        VfxRuntime::new(&file)
            .finite_timeline_tail_bound(&file.timelines[0])
            .is_none()
    );
    file.emitters[1].particle_items[0].create_time = 1;
    file.emitters[1].effector_index = 0;
    assert!(
        VfxRuntime::new(&file)
            .finite_timeline_tail_bound(&file.timelines[0])
            .is_none()
    );
    file.emitters[1].effector_index = -1;
    file.particles[0].collision_type = 0;
    assert!(
        VfxRuntime::new(&file)
            .finite_timeline_tail_bound(&file.timelines[0])
            .is_none()
    );
    file.particles[0].collision_type = -1;
    file.emitters[1].particle_items[0].parameter_link = 0;
    assert!(
        VfxRuntime::new(&file)
            .finite_timeline_tail_bound(&file.timelines[0])
            .is_none()
    );
    file.emitters[1].particle_items[0].parameter_link = -1;
    file.particles[0].life.enabled = false;
    assert!(
        VfxRuntime::new(&file)
            .finite_timeline_tail_bound(&file.timelines[0])
            .is_none()
    );
}

#[test]
fn loops_preserve_the_intro_before_loop_start() {
    let mut file = fixture_file();
    file.timelines[0].loop_start = 30;
    file.timelines[0].loop_end = 60;
    file.timelines[0].items[0].start_time = 30;
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(quads.is_empty());
    VfxRuntime::new(&file).sample(2.0, &mut quads);
    assert_eq!(quads.len(), 2);
    file.particles[0].loop_start = 30;
    file.particles[0].loop_end = 60;
    for (age, expected) in [
        (0.0, 0.0),
        (29.0, 29.0),
        (59.0, 59.0),
        (60.0, 30.0),
        (91.0, 31.0),
    ] {
        assert_eq!(VfxRuntime::particle_age(&file.particles[0], age), expected);
    }
}

#[test]
fn missing_binder_does_not_select_binder_zero() {
    let mut file = fixture_file();
    file.binders.push(crate::parser::AvfxBinder {
        bind_point_id: 3,
        ..Default::default()
    });
    let runtime = VfxRuntime::with_bind_points(
        &file,
        &[crate::parser::VfxBindPoint {
            parent_bone: None,
            id: 3,
            translate: [1.0, 2.0, 3.0],
            rotate: [0.0; 3],
        }],
    );
    assert_eq!(runtime.bind_offset(-1), [0.0; 3]);
    assert_eq!(runtime.bind_offset(0), [1.0, 2.0, 3.0]);
    assert_eq!(runtime.bind_offset(1), [0.0; 3]);
}

#[test]
fn binder_without_follow_orientation_keeps_offsets_in_unrotated_target_axes() {
    use crate::parser::{AvfxBinder, AvfxBinderData, AvfxBinderProperties, VfxBindPoint};
    let mut file = fixture_file();
    file.timelines[0].items[0].binder_index = 0;
    file.binders.push(AvfxBinder {
        bind_point_id: 3,
        life: -1,
        transform_scale: 1,
        properties_start: Some(AvfxBinderProperties {
            bind_target_point_type: 3,
            bind_point_id: 3,
            coord_update_frame: -1,
            position: axis3(Some(2.0), Some(-3.0), Some(4.0)),
            ..Default::default()
        }),
        data: Some(AvfxBinderData {
            spring_strength: Some(linear_curve(1.0)),
            ..Default::default()
        }),
        ..Default::default()
    });
    let points = [VfxBindPoint {
        parent_bone: None,
        id: 3,
        translate: [10.0, 20.0, 30.0],
        rotate: [0.7, -0.4, 1.2],
    }];
    let runtime = VfxRuntime::with_bind_points(&file, &points);
    let base = runtime.bind_base(0);
    assert_eq!(base.linear, VFX_IDENTITY_BASIS);
    assert_eq!(base.position, [12.0, 17.0, 34.0]);
    assert_eq!(base.transform_point([1.0, 2.0, 3.0]), [13.0, 19.0, 37.0]);

    let mut unrotated = points.clone();
    unrotated[0].rotate = [0.0; 3];
    let mut actual = Vec::new();
    let mut reference = Vec::new();
    runtime.sample(0.0, &mut actual);
    VfxRuntime::with_bind_points(&file, &unrotated).sample(0.0, &mut reference);
    assert!(!actual.is_empty());
    assert_eq!(actual, reference);
}

#[test]
fn following_binder_uses_client_normalization_in_sampled_parent_basis() {
    let mut file = fixture_file();
    file.timelines[0].items[0].binder_index = 0;
    file.emitters[0].particle_items[0].parent_influence_coord = 2;
    file.emitters[0].effector_index = -1;
    file.emitters[0].particle_items[0].parameter_link = -1;
    file.particles[0].collision_type = -1;
    file.binders.push(crate::parser::AvfxBinder {
        bind_point_id: 3,
        life: -1,
        transform_scale: 1,
        following_target_orientation: true,
        properties_start: Some(crate::parser::AvfxBinderProperties {
            bind_point_id: 3,
            bind_target_point_type: 3,
            coord_update_frame: -1,
            ..Default::default()
        }),
        data: Some(crate::parser::AvfxBinderData {
            spring_strength: Some(linear_curve(1.0)),
            ..Default::default()
        }),
        ..Default::default()
    });
    file.emitters[0].position = Default::default();
    file.emitters[0].rotation = Default::default();
    file.emitters[0].scale = Default::default();
    file.particles[0].rotation_direction_base = 0;
    let runtime = VfxRuntime::with_bind_points(
        &file,
        &[crate::parser::VfxBindPoint {
            parent_bone: None,
            id: 3,
            translate: [0.0; 3],
            rotate: [0.0; 3],
        }],
    );
    let inverse = 1.0 / (1.0 + f32::EPSILON);
    let expected = [
        [inverse, 0.0, 0.0],
        [0.0, inverse, 0.0],
        [0.0, 0.0, inverse],
    ];
    assert_eq!(runtime.bind_base(0).linear, expected);
    let mut quads = Vec::new();
    runtime.sample(0.0, &mut quads);
    assert!(!quads.is_empty());
    assert!(quads.iter().all(|q| q.parent_basis == expected));
    let staged = VfxPlayback::new(runtime.clone());
    assert_eq!(staged.fallback_reason(), None);
    staged.sample(&mut quads, &mut Vec::new());
    assert!(!quads.is_empty());
    assert!(quads.iter().all(|q| q.parent_basis == expected));
    file.binders[0].following_target_orientation = false;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &runtime.bind_points))
            .fallback_reason(),
        None
    );
}

#[test]
fn point_factory_direction_is_zero_independently_of_target_orientation() {
    let mut file = fixture_file();
    file.binders.push(crate::parser::AvfxBinder {
        bind_point_id: 3,
        ..Default::default()
    });
    let runtime = VfxRuntime::with_bind_points(
        &file,
        &[crate::parser::VfxBindPoint {
            parent_bone: None,
            id: 3,
            translate: [0.0; 3],
            rotate: [std::f32::consts::FRAC_PI_2, 0.0, 0.0],
        }],
    );
    let direction = runtime.root_direction(0);
    assert_eq!(direction, [0.0; 3]);
    assert_eq!(runtime.bind_base(0).linear, VFX_IDENTITY_BASIS);
    file.binders[0].following_target_orientation = true;
    let runtime = VfxRuntime::with_bind_points(&file, &runtime.bind_points);
    let transformed = runtime.bind_base(0).transform_point([0.0, 0.0, 1.0]);
    assert_eq!(runtime.root_direction(0), [0.0; 3]);
    assert!((transformed[1] + 1.0).abs() < 1e-5);
    assert!(transformed[0].abs() < 1e-5);
    assert!(transformed[2].abs() < 1e-5);
}

#[test]
fn static_linear_without_follow_orientation_blends_only_target_translations() {
    use crate::parser::{AvfxBinder, AvfxBinderData, AvfxBinderProperties, VfxBindPoint};

    let point = |id| AvfxBinderProperties {
        bind_target_point_type: 3,
        binder_name: "null".into(),
        bind_point_id: id,
        coord_update_frame: -1,
        ..Default::default()
    };
    let mut file = fixture_file();
    file.binders.push(AvfxBinder {
        binder_type: 1,
        bind_point_id: 3,
        life: -1,
        transform_scale: 255,
        properties_start: Some(point(3)),
        properties_goal: Some(point(4)),
        data: Some(AvfxBinderData {
            carry_over_factor: Some(linear_curve(0.5)),
            ..Default::default()
        }),
        ..Default::default()
    });
    let points = [
        VfxBindPoint {
            parent_bone: None,
            id: 3,
            translate: [2.0, 4.0, 6.0],
            rotate: [0.0; 3],
        },
        VfxBindPoint {
            parent_bone: None,
            id: 4,
            translate: [6.0, 8.0, 10.0],
            rotate: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
        },
    ];
    let runtime = VfxRuntime::with_bind_points(&file, &points);
    let base = runtime.bind_base(0);
    assert_eq!(base.position, [4.0, 6.0, 8.0]);
    assert_eq!(runtime.root_direction(0), [4.0, 4.0, 4.0]);
    assert_eq!(base.linear, VFX_IDENTITY_BASIS);

    file.binders[0]
        .data
        .as_mut()
        .unwrap()
        .carry_over_factor
        .as_mut()
        .unwrap()
        .keys[0]
        .z = 0.0;
    assert_eq!(
        VfxRuntime::with_bind_points(&file, &points).root_direction(0),
        [4.0, 4.0, 4.0]
    );

    file.binders[0]
        .data
        .as_mut()
        .unwrap()
        .carry_over_factor_random = Some(linear_curve(0.1));
    assert!(static_linear_binder_factor(&file.binders[0]).is_none());
    assert_eq!(
        VfxRuntime::with_bind_points(&file, &points).root_direction(0),
        [0.0, 0.0, 1.0]
    );
    assert_eq!(
        VfxRuntime::with_bind_points(&file, &points)
            .bind_base(0)
            .position,
        points[0].translate
    );
}

#[test]
fn local_linear_preview_consumes_native_direction_scale_and_depth_without_admitting_staged() {
    use crate::parser::{AvfxBinder, AvfxBinderData, AvfxBinderProperties, VfxBindPoint};
    let point = |id| AvfxBinderProperties {
        bind_target_point_type: 3,
        binder_name: "null".into(),
        bind_point_id: id,
        coord_update_frame: -1,
        ..Default::default()
    };
    let mut file = fixture_file();
    file.binders.push(AvfxBinder {
        binder_type: 1,
        bind_point_id: 3,
        life: -1,
        transform_scale: 255,
        start_to_global_direction: true,
        vfx_scale_enabled: true,
        vfx_scale_bias: 0.5,
        vfx_scale_depth_offset: true,
        vfx_scale_interpolation: true,
        transform_scale_depth_offset: true,
        transform_scale_interpolation: true,
        properties_start: Some(point(3)),
        properties_goal: Some(point(4)),
        data: Some(AvfxBinderData {
            carry_over_factor: Some(linear_curve(1.25)),
            ..Default::default()
        }),
        ..Default::default()
    });
    let points = [
        VfxBindPoint {
            id: 3,
            parent_bone: None,
            translate: [0.0, 0.0, 1.0],
            rotate: [0.0; 3],
        },
        VfxBindPoint {
            id: 4,
            parent_bone: None,
            translate: [0.0, 0.0, -1.0],
            rotate: [0.0; 3],
        },
    ];
    let runtime = VfxRuntime::with_bind_points(&file, &points)
        .with_document_scale([2.0, 3.0, 4.0])
        .unwrap()
        .with_vfx_scale(2.0)
        .unwrap()
        .with_camera_position([0.0, 0.0, 3.0])
        .unwrap();
    let base = runtime.bind_base(0);
    assert_eq!(base.position, [0.0, 0.0, -1.5]);
    assert_eq!(
        base.linear,
        [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]]
    );
    assert_eq!(base.orientation, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(base.scale, [3.0, 4.5, 6.0]);
    assert_eq!(
        base.auxiliary_matrix,
        VfxBinderMatrix::scale_matrix([3.0, 4.5, 6.0])
    );
    assert_eq!(base.depth_offset_multiplier, 2.0);
    assert_eq!(runtime.root_direction(0), [0.0, 0.0, -2.0]);
    assert!(local_linear_binder_factor(&file.binders[0]).is_some());
    assert!(static_linear_binder_factor(&file.binders[0]).is_none());

    file.global.ags_enabled = true;
    file.global.revised_rotation = [0.0, 0.0, std::f32::consts::FRAC_PI_2];
    file.global.revised_position = [10.0, 20.0, 30.0];
    let runtime = VfxRuntime::with_bind_points(&file, &points)
        .with_document_scale([2.0, 3.0, 4.0])
        .unwrap()
        .with_vfx_scale(2.0)
        .unwrap()
        .with_camera_position([0.0, 0.0, 3.0])
        .unwrap();
    let (state, initialized) = runtime
        .fixed_linear_binder_initialization(&file.binders[0])
        .unwrap();
    assert_eq!(
        initialized.queries,
        [Some(VfxBinderQueryStatus::Refreshed); 2]
    );
    assert_eq!(
        initialized.update,
        Some([VfxBinderQueryStatus::Refreshed; 2])
    );
    assert_eq!(initialized.child_direction, Some([0.0, 0.0, -2.0]));
    let revised = runtime.bind_base(0);
    assert_eq!(revised.position, base.position);
    assert_eq!(revised.linear, base.linear);
    assert_eq!(revised.scale, [3.0, 4.5, 6.0]);
    assert_eq!(revised.auxiliary_matrix, state.auxiliary_matrix);
    // Root revision consumes raw Document scale, without query/VFX bias.
    let literal = [[0.0, -2.0, 0.0], [3.0, 0.0, 0.0], [0.0, 0.0, 4.0]];
    for (actual, expected) in revised
        .auxiliary_matrix
        .basis
        .iter()
        .flatten()
        .zip(literal.iter().flatten())
    {
        assert!((actual - expected).abs() < 1e-6);
    }
    assert_eq!(revised.auxiliary_matrix.position, [10.0, 20.0, 30.0]);
}

#[test]
fn static_linear_root_direction_uses_start_axis_for_near_coincident_targets() {
    use crate::parser::{AvfxBinder, AvfxBinderData, AvfxBinderProperties, VfxBindPoint};

    let point = |id| AvfxBinderProperties {
        bind_target_point_type: 3,
        binder_name: "null".into(),
        bind_point_id: id,
        coord_update_frame: -1,
        ..Default::default()
    };
    let mut file = fixture_file();
    file.binders.push(AvfxBinder {
        binder_type: 1,
        bind_point_id: 3,
        life: -1,
        transform_scale: 1,
        properties_start: Some(point(3)),
        properties_goal: Some(point(4)),
        data: Some(AvfxBinderData {
            carry_over_factor: Some(linear_curve(0.5)),
            ..Default::default()
        }),
        ..Default::default()
    });
    let mut points = [
        VfxBindPoint {
            parent_bone: None,
            id: 3,
            translate: [0.0; 3],
            rotate: [std::f32::consts::FRAC_PI_2, 0.0, 0.0],
        },
        VfxBindPoint {
            parent_bone: None,
            id: 4,
            translate: [0.009, 0.0, 0.0],
            rotate: [0.0; 3],
        },
    ];
    let direction = VfxRuntime::with_bind_points(&file, &points).root_direction(0);
    assert!(direction[0].abs() < 1e-6);
    assert_eq!(direction, [0.0, 0.0, 1.0]);

    points[1].translate[0] = 0.01;
    assert_eq!(
        VfxRuntime::with_bind_points(&file, &points).root_direction(0),
        [0.01, 0.0, 0.0]
    );

    file.emitters[0].data = None;
    file.timelines[0].items[0].binder_index = 0;
    let mut quads = Vec::new();
    VfxRuntime::with_bind_points(&file, &points).sample(0.0, &mut quads);
    assert!(!quads.is_empty());
    assert!(
        quads
            .iter()
            .all(|quad| quad.movement_direction == [0.01, 0.0, 0.0])
    );
}

#[test]
fn uv_random_axes_follow_their_own_connection() {
    let mut curve = crate::parser::AvfxCurve2Axis {
        axis_connect_random: 1,
        random_x: Some(linear_curve(1.0)),
        ..Default::default()
    };
    let values = eval2_seeded(&curve, 0.0, 0.0, 19);
    assert_ne!(values[0], 0.0);
    assert_eq!(values[0], values[1]);
    curve.axis_connect_random = 2;
    curve.random_y = curve.random_x.take();
    let values = eval2_seeded(&curve, 0.0, 0.0, 19);
    assert_ne!(values[1], 0.0);
    assert_eq!(values[0], values[1]);
}

#[test]
fn distortion_keeps_the_selected_uv_rotation() {
    let mut particle = quad_particle();
    particle.uv_sets[0].rotation = linear_curve(0.75);
    particle.texture_distortion = Some(crate::parser::AvfxParticleDistortion {
        enabled: true,
        texture_index: 0,
        uv_set_index: 0,
        ..Default::default()
    });
    assert_eq!(ResolvedTexture::of(&particle, 0.0, 0).uvd_rotation, 0.75);
}

#[test]
fn texture_uv_high_bit_aliases_use_client_low_three_bits() {
    let mut particle = quad_particle();
    particle.uv_sets.push(AvfxUvSet {
        calculate_uv: 1,
        scroll: crate::parser::AvfxCurve2Axis {
            x: Some(linear_curve(0.25)),
            ..Default::default()
        },
        scale: crate::parser::AvfxCurve2Axis {
            x: Some(linear_curve(2.0)),
            ..Default::default()
        },
        rotation: linear_curve(0.75),
        ..Default::default()
    });
    particle.texture_color1.as_mut().unwrap().uv_set_index = 9;
    particle.texture_color2 = Some(AvfxParticleTexture {
        enabled: true,
        texture_index: 0,
        uv_set_index: 9,
        ..Default::default()
    });
    particle.texture_distortion = Some(crate::parser::AvfxParticleDistortion {
        enabled: true,
        texture_index: 0,
        uv_set_index: 9,
        target_uv: [false, true, false, false],
        ..Default::default()
    });
    particle.texture_normal = Some(crate::parser::AvfxParticleTextureNormal {
        enabled: true,
        texture_index: 0,
        uv_set_index: 9,
        ..Default::default()
    });

    let texture = ResolvedTexture::of(&particle, 0.0, 0);
    assert_eq!(texture.texture_uv_sets[..2], [1, 1]);
    assert_eq!(texture.uv_origins[..2], [[0.25, 0.0]; 2]);
    assert_eq!(texture.uv_scales[..2], [[2.0, 1.0]; 2]);
    assert_eq!(texture.uv_rotations[..2], [0.75; 2]);
    assert_eq!(texture.uv_by_pixel_position[..2], [true; 2]);
    assert_eq!(texture.distortion_uv_set, 1);
    assert_eq!(texture.distortion_targets, 0b11);
    assert_eq!(texture.uvd_origin, [0.25, 0.0]);
    assert_eq!(texture.normal_uv_set, 1);
    assert_eq!(texture.normal_uv_origin, [0.25, 0.0]);
}

#[test]
fn pixel_position_uv_mode_follows_each_referenced_set() {
    let mut particle = quad_particle();
    particle.uv_sets.push(AvfxUvSet {
        calculate_uv: 1,
        ..Default::default()
    });
    particle.texture_color2 = particle.texture_color1.clone();
    particle.texture_color2.as_mut().unwrap().uv_set_index = 1;
    particle.texture_distortion = Some(crate::parser::AvfxParticleDistortion {
        enabled: true,
        texture_index: 0,
        uv_set_index: 1,
        ..Default::default()
    });

    let texture = ResolvedTexture::of(&particle, 0.0, 0);
    assert_eq!(texture.uv_by_pixel_position, [false, true, false, false]);
    assert!(texture.uvd_by_pixel_position);

    particle.texture_color2.as_mut().unwrap().uv_set_index = 99;
    particle.texture_distortion.as_mut().unwrap().uv_set_index = -1;
    let texture = ResolvedTexture::of(&particle, 0.0, 0);
    assert_eq!(texture.uv_by_pixel_position, [false; 4]);
    assert!(!texture.uvd_by_pixel_position);
}

#[test]
fn normal_texture_keeps_its_uv_sampler_and_power_curve() {
    let mut particle = quad_particle();
    particle.uv_sets.push(AvfxUvSet {
        calculate_uv: 1,
        scroll: crate::parser::AvfxCurve2Axis {
            x: Some(linear_curve(0.25)),
            y: Some(linear_curve(-0.5)),
            ..Default::default()
        },
        scale: crate::parser::AvfxCurve2Axis {
            x: Some(linear_curve(2.0)),
            y: Some(linear_curve(3.0)),
            ..Default::default()
        },
        rotation: linear_curve(0.75),
        ..Default::default()
    });
    particle.texture_normal = Some(crate::parser::AvfxParticleTextureNormal {
        enabled: true,
        uv_set_index: 1,
        texture_filter: 4,
        texture_border_u: 2,
        texture_border_v: 1,
        texture_index: 7,
        power: linear_curve(3.5),
    });

    let texture = ResolvedTexture::of(&particle, 0.0, 19);
    assert_eq!(texture.texture_normal_index, 7);
    assert_eq!(texture.normal_uv_set, 1);
    assert_eq!(texture.normal_uv_origin, [0.25, -0.5]);
    assert_eq!(texture.normal_uv_scale, [2.0, 3.0]);
    assert_eq!(texture.normal_uv_rotation, 0.75);
    assert!(texture.normal_uv_by_pixel_position);
    assert_eq!(texture.normal_texture_borders, [2, 1]);
    assert_eq!(texture.normal_texture_filter, 4);
    assert_eq!(texture.normal_power, 3.5);

    particle.texture_normal.as_mut().unwrap().enabled = false;
    let texture = ResolvedTexture::of(&particle, 0.0, 19);
    assert_eq!(texture.texture_normal_index, -1);
    assert_eq!(texture.normal_power, 0.0);
}

#[test]
fn reflection_texture_evaluates_rate_power_and_screen_source() {
    let mut particle = quad_particle();
    particle.texture_reflection = Some(crate::parser::AvfxParticleTextureReflection {
        enabled: true,
        use_screen_copy: true,
        texture_filter: 4,
        calculate_color: 1,
        texture_index: 23,
        rate: linear_curve(0.75),
        power: linear_curve(2.0),
    });
    let texture = ResolvedTexture::of(&particle, 0.0, 0);
    assert!(texture.reflection_enabled);
    assert!(texture.reflection_use_screen_copy);
    assert_eq!(texture.reflection_texture_index, 23);
    assert_eq!(texture.reflection_texture_filter, 4);
    assert_eq!(texture.reflection_calculate_color, 1);
    assert_eq!(texture.reflection_rate, 0.75);
    assert_eq!(texture.reflection_power, 2.0);

    particle.texture_reflection.as_mut().unwrap().enabled = false;
    let texture = ResolvedTexture::of(&particle, 0.0, 0);
    assert!(!texture.reflection_enabled);
    assert_eq!(texture.reflection_texture_index, -1);
    assert_eq!(texture.reflection_texture_filter, 1);
    assert_eq!(texture.reflection_rate, 0.0);
    assert_eq!(texture.reflection_power, 0.0);
}

#[test]
fn uv_sets_have_independent_random_curves_but_shared_references_match() {
    let mut particle = quad_particle();
    let set = &mut particle.uv_sets[0];
    set.scroll.random_x = Some(linear_curve(1.0));
    set.scale.random_y = Some(linear_curve(0.5));
    set.rotation_random = linear_curve(1.0);
    particle.uv_sets.push(particle.uv_sets[0].clone());
    particle.texture_color2 = particle.texture_color1.clone();
    particle.texture_color2.as_mut().unwrap().uv_set_index = 1;
    particle.texture_color3 = particle.texture_color1.clone();
    particle.texture_distortion = Some(crate::parser::AvfxParticleDistortion {
        enabled: true,
        texture_index: 0,
        uv_set_index: 1,
        ..Default::default()
    });

    let texture = ResolvedTexture::of(&particle, 3.0, 19);
    assert_ne!(texture.uv_origins[0], texture.uv_origins[1]);
    assert_ne!(texture.uv_scales[0], texture.uv_scales[1]);
    assert_ne!(texture.uv_rotations[0], texture.uv_rotations[1]);
    assert_eq!(texture.uv_origins[0], texture.uv_origins[2]);
    assert_eq!(texture.uv_scales[0], texture.uv_scales[2]);
    assert_eq!(texture.uv_rotations[0], texture.uv_rotations[2]);
    assert_eq!(texture.uvd_origin, texture.uv_origins[1]);
    assert_eq!(texture.uvd_scale, texture.uv_scales[1]);
    assert_eq!(texture.uvd_rotation, texture.uv_rotations[1]);

    let again = ResolvedTexture::of(&particle, 3.0, 19);
    assert_eq!(texture.uv_origins, again.uv_origins);
    assert_eq!(texture.uv_scales, again.uv_scales);
    assert_eq!(texture.uv_rotations, again.uv_rotations);
}

#[test]
fn invalid_uv_set_does_not_borrow_set_zero_animation() {
    let mut particle = quad_particle();
    particle.uv_sets[0].scroll.x = Some(linear_curve(0.5));
    particle.uv_sets[0].scale.y = Some(linear_curve(2.0));
    particle.uv_sets[0].rotation = linear_curve(0.75);
    for index in [-1, 1, 4, i32::MAX] {
        particle.texture_color1.as_mut().unwrap().uv_set_index = index;
        particle.texture_distortion = Some(crate::parser::AvfxParticleDistortion {
            enabled: true,
            texture_index: 0,
            uv_set_index: index,
            ..Default::default()
        });
        let texture = ResolvedTexture::of(&particle, 0.0, 0);
        assert_eq!(texture.texture_uv_sets[0], index & 7);
        assert_eq!(texture.distortion_uv_set, index & 7);
        assert_eq!(texture.uv_origins[0], [0.0; 2]);
        assert_eq!(texture.uv_scales[0], [1.0; 2]);
        assert_eq!(texture.uv_rotations[0], 0.0);
        assert_eq!(texture.uvd_origin, [0.0; 2]);
        assert_eq!(texture.uvd_scale, [1.0; 2]);
        assert_eq!(texture.uvd_rotation, 0.0);
    }
}

#[test]
fn quad_distortion_uses_client_byte_conversion_while_meshes_keep_floats() {
    for kind in [
        ParticleType::Quad,
        ParticleType::Model,
        ParticleType::LightModel,
    ] {
        for (raw, byte) in [
            (0.0, 0),
            (0.25, 63),
            (0.5, 127),
            (1.0, 255),
            (2.0, 254),
            (-0.5, 129),
            (-1.0, 1),
            (f32::MAX, 0),
            (f32::INFINITY, 0),
            (f32::NEG_INFINITY, 0),
        ] {
            let particle = AvfxParticle {
                particle_type: Some(kind),
                texture_distortion: Some(crate::parser::AvfxParticleDistortion {
                    enabled: true,
                    texture_index: 0,
                    power: linear_curve(raw),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let actual = ResolvedTexture::of(&particle, 0.0, 0).distortion_power;
            assert_eq!(
                actual,
                if kind == ParticleType::Quad {
                    byte as f32 / 255.0
                } else {
                    raw
                },
                "{kind:?}: {raw}"
            );
        }
    }
}

#[test]
fn texture_palette_uses_seeded_offset_and_client_byte_conversion() {
    let ages = CurveAges {
        local: 3.0,
        total: 13.0,
    };
    let seed = 19;
    let mut random = linear_curve(0.5);
    random.random_type = 4;
    let mut particle = quad_particle();
    particle.texture_palette = Some(crate::parser::AvfxParticleTexturePalette {
        enabled: true,
        texture_filter: 0,
        texture_border: 2,
        texture_index: 7,
        offset: linear_curve(0.25),
        offset_random: random.clone(),
    });
    let texture = ResolvedTexture::at_times(&particle, ages, ages, seed);
    let expected = quantize_palette_offset(
        0.25 + curve_random_value_at(&random, ages, seed ^ 0x5041_4C45),
    );
    assert_eq!(texture.texture_palette_index, 7);
    assert_eq!(texture.palette_offset, expected);
    assert_eq!(texture.palette_border, 2);
    assert_eq!(texture.palette_filter, 0);

    particle.texture_palette.as_mut().unwrap().enabled = false;
    let texture = ResolvedTexture::at_times(&particle, ages, ages, seed);
    assert_eq!(texture.texture_palette_index, -1);
    assert_eq!(texture.palette_offset, 0.0);
}

#[test]
fn palette_offset_matches_client_low_byte_conversion() {
    for (raw, byte) in [
        (0.0, 0),
        (0.25, 63),
        (0.5, 127),
        (1.0, 255),
        (2.0, 254),
        (-0.5, 129),
        (-1.0, 1),
        (f32::NAN, 0),
        (f32::INFINITY, 0),
        (f32::MAX, 0),
    ] {
        assert_eq!(quantize_palette_offset(raw), byte as f32 / 255.0, "{raw}");
    }
}

#[test]
fn texture_filters_survive_particle_sampling() {
    let mut file = fixture_file();
    let particle = &mut file.particles[0];
    particle.texture_color1.as_mut().unwrap().use_screen_copy = true;
    particle.texture_color1.as_mut().unwrap().texture_filter = 0;
    particle.texture_color2 = particle.texture_color1.clone();
    particle.texture_color2.as_mut().unwrap().texture_filter = 1;
    particle.texture_color3 = particle.texture_color1.clone();
    particle.texture_color3.as_mut().unwrap().texture_filter = 3;
    particle.texture_color4 = particle.texture_color1.clone();
    particle.texture_color4.as_mut().unwrap().texture_filter = 4;
    particle.texture_distortion = Some(crate::parser::AvfxParticleDistortion {
        enabled: true,
        texture_index: 0,
        texture_filter: 0,
        ..Default::default()
    });
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(!quads.is_empty());
    for quad in quads {
        assert_eq!(quad.texture_filters, [0, 1, 3, 4]);
        assert_eq!(quad.distortion_filter, 0);
        assert!(quad.texture1_use_screen_copy);
    }
    file.models.push(crate::parser::VfxModelGeometry {
        draw: Some(crate::parser::VfxDrawModel::default()),
        ..Default::default()
    });
    file.particles[0].particle_type = Some(ParticleType::LightModel);
    file.particles[0].data = AvfxParticleData::LightModel { model_index: 0 };
    let mut meshes = Vec::new();
    VfxRuntime::new(&file).sample_mesh(0.0, &mut meshes);
    assert!(!meshes.is_empty());
    assert!(meshes.iter().all(|mesh| mesh.texture1_use_screen_copy));
}

#[test]
fn color_flipbook_handles_full_i16_frame_range() {
    let colors = [[0; 4], [255; 4], [0; 4], [255; 4]];
    assert_eq!(
        sample_flipbook(&colors, &[i16::MAX; 4], i16::MAX as f32 + 0.5),
        [1.0; 4]
    );
    assert_eq!(
        sample_flipbook(&colors, &[i16::MAX; 4], i16::MAX as f32 + 2.0),
        [1.0; 4]
    );
    assert_eq!(
        sample_flipbook(&colors, &[i16::MIN, i16::MAX, i16::MAX, i16::MAX], -0.5),
        [0.5; 4]
    );
    assert_eq!(sample_flipbook(&colors, &[0, 10, 20, 30], 5.0), [0.5; 4]);
    assert_eq!(sample_flipbook(&colors, &[0, 10, 10, 20], 10.0), [0.0; 4]);
    assert_eq!(sample_flipbook(&colors, &[0, 10, 10, 20], 15.0), [0.5; 4]);
    assert_eq!(sample_flipbook(&colors, &[0; 4], 0.0), [0.0; 4]);
    assert_eq!(sample_flipbook(&colors, &[0; 4], 0.5), [1.0; 4]);
}

#[test]
fn scalar_random_constant_key_count_does_not_change_value() {
    for mode in 0..16 {
        let single = AvfxCurve {
            random_type: mode,
            ..linear_curve(1.0)
        };
        let mut multiple = single.clone();
        multiple.keys.push(AvfxCurveKey {
            time: 10,
            ..single.keys[0]
        });
        for seed in 0..16 {
            for age in [0.0, 0.25, 5.0, 10.0, 1000.0] {
                assert_eq!(
                    curve_random_value(&single, age, seed),
                    curve_random_value(&multiple, age, seed),
                    "mode={mode}, seed={seed}, age={age}"
                );
            }
        }
    }
}

#[test]
fn scalar_random_first_offsets_use_integer_percentages() {
    for mode in 0..3 {
        let curve = AvfxCurve {
            random_type: mode,
            ..linear_curve(1.0)
        };
        for seed in 0..256 {
            let value = curve_random_value(&curve, 2.5, seed);
            let percent = value * 100.0;
            assert!(
                (percent - percent.round()).abs() < 1e-5,
                "{mode}: {percent}"
            );
            let range = match mode {
                1 => 0.0..=1.0,
                2 => -1.0..=0.0,
                _ => -1.0..=1.0,
            };
            assert!(range.contains(&value));
        }
    }
}

#[test]
fn scalar_random_unknown_modes_have_no_offset() {
    for mode in [6, 7, 14, 15] {
        let curve = AvfxCurve {
            random_type: mode,
            ..linear_curve(2.0)
        };
        for age in [0.0, 3.5, 100.0] {
            assert_eq!(curve_random_value(&curve, age, 4), 0.0);
        }
    }
}

#[test]
fn seeded_scalar_pair_keeps_main_zero_sign_when_random_is_absent_or_disabled() {
    let ages = CurveAges {
        local: 2.0,
        total: 2.0,
    };
    let main = linear_curve(-0.0);
    for random in [
        AvfxCurve::default(),
        AvfxCurve {
            random_type: 7,
            ..linear_curve(f32::NAN)
        },
    ] {
        assert_eq!(
            curve_value_seeded_at(&main, &random, ages, 0.0, 4).to_bits(),
            0x8000_0000
        );
    }
}

#[test]
fn random_curve_preserves_repeat_and_step() {
    let mut curve = linear_curve(1.0);
    curve.keys[0].interpolation = crate::parser::AvfxCurveKey::INTERPOLATION_STEP;
    curve.keys.push(crate::parser::AvfxCurveKey {
        time: 10,
        z: 4.0,
        ..curve.keys[0]
    });
    curve.post_behavior = crate::parser::BEHAVIOR_REPEAT;
    assert_eq!(
        curve_random_value(&curve, 0.0, 4),
        curve_random_value(&curve, 5.0, 4)
    );
    assert_eq!(
        curve_random_value(&curve, 5.0, 4),
        curve_random_value(&curve, 15.0, 4)
    );
    assert_ne!(
        curve_random_value(&curve, 0.0, 4),
        curve_random_value(&curve, 10.0, 4)
    );
}

#[test]
fn random_curve_scales_spline_after_interpolating_amplitude() {
    let mut curve = linear_curve(1.0);
    curve.keys = [(0, 1.0), (2, 4.0), (5, 2.0), (9, 8.0)]
        .map(|(time, z)| crate::parser::AvfxCurveKey {
            time,
            z,
            x: 0.0,
            y: 0.0,
            interpolation: 0,
        })
        .to_vec();
    curve.keys[1].x = 2.0;
    curve.keys[1].y = 1.0;
    curve.keys[2].x = 1.0;
    for random_type in 0..6 {
        curve.random_type = random_type;
        let unit = AvfxCurve {
            random_type,
            ..linear_curve(1.0)
        };
        let coefficient = curve_random_value(&unit, 3.5, 4);
        // Hermite amplitude at u=0.5: 3 + (-3/5 - 18/7)/8.
        let expected = coefficient * (729.0 / 280.0);
        assert!((curve_random_value(&curve, 3.5, 4) - expected).abs() < 1e-6);
    }
}

#[test]
fn empty_file_samples_nothing() {
    let runtime = VfxRuntime::new(&AvfxFile::default());
    let mut quads = Vec::new();
    runtime.sample(1.0, &mut quads);
    assert!(quads.is_empty());
}
