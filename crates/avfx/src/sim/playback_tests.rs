use super::*;
use crate::parser::*;

#[test]
fn point_spring_playback_obeys_authored_coordinate_query_deadline() {
    for (deadline, at_deadline, after_deadline) in [
        (1, 1.0, 1.0),
        (65537, 1.0, 1.0),
        (32768, 1.0, 10.0),
        (0, -3.0, -3.0),
    ] {
        let mut file = AvfxFile::default();
        file.binders.push(AvfxBinder {
            bind_point_id: 3,
            properties_start: Some(AvfxBinderProperties {
                coord_update_frame: deadline,
                ..Default::default()
            }),
            data: Some(AvfxBinderData {
                spring_strength: Some(curve(&[(0, 1.0)])),
                ..Default::default()
            }),
            ..Default::default()
        });
        let matrix = VfxBinderMatrix {
            basis: super::super::VFX_IDENTITY_BASIS,
            position: [-3.0, 0.0, 0.0],
        };
        let mut state = PointSpringState {
            binder_index: 0,
            transform: VfxPointBinderState {
                auxiliary_matrix: VfxBinderMatrix::IDENTITY,
                target: matrix,
                ..VfxPointBinderState::new(matrix)
            },
            offset: [0.0; 3],
            age: 0.0,
        };
        let mut base = EmitterBase::root(matrix.position);
        for (now, target, expected) in [(1.0, 1.0, at_deadline), (2.0, 10.0, after_deadline)] {
            let points = [VfxBindPoint {
                parent_bone: None,
                id: 3,
                translate: [target, 0.0, 0.0],
                rotate: [0.0; 3],
            }];
            let runtime = VfxRuntime::with_bind_points(&file, &points);
            state.advance(&runtime, &mut base, 1.0).unwrap();
            assert_eq!(
                base.position,
                [expected, 0.0, 0.0],
                "CoUF={deadline}, age={now}"
            );
        }
    }
}

#[test]
fn point_spring_playback_copies_small_target_at_one() {
    let mut file = AvfxFile::default();
    file.binders.push(AvfxBinder {
        data: Some(AvfxBinderData {
            spring_strength: Some(curve(&[(0, 1.0)])),
            ..Default::default()
        }),
        ..Default::default()
    });
    let target = VfxBinderMatrix {
        basis: super::super::VFX_IDENTITY_BASIS,
        position: [0.25, 1.0, -1.0],
    };
    let initial = VfxBinderMatrix {
        basis: target.basis,
        position: [1e20; 3],
    };
    let mut state = PointSpringState {
        binder_index: 0,
        transform: VfxPointBinderState {
            matrix: initial,
            auxiliary_matrix: VfxBinderMatrix::IDENTITY,
            target,
            scale: [1.0; 3],
            vfx_scale: 1.0,
            transform_depth_scale: 1.0,
        },
        offset: [0.5, 0.0, 0.0],
        age: 0.0,
    };
    let mut base = EmitterBase::root(initial.position);
    state
        .advance(&VfxRuntime::new(&file), &mut base, 0.0)
        .unwrap();
    assert_eq!(base.position, [0.75, 1.0, -1.0]);
    assert_eq!(state.transform.matrix.position, base.position);
    assert_ne!(1e20f32 + (0.25f32 - 1e20f32) + 0.5, base.position[0]);
}

fn curve(values: &[(i16, f32)]) -> AvfxCurve {
    AvfxCurve {
        keys: values
            .iter()
            .map(|&(time, z)| AvfxCurveKey {
                time,
                z,
                interpolation: 1,
                x: 0.0,
                y: 0.0,
            })
            .collect(),
        ..Default::default()
    }
}

fn fixture() -> AvfxFile {
    AvfxFile {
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
            emitter_type: Some(EmitterType::Point),
            effector_index: -1,
            create_count: curve(&[(0, 1.0)]),
            create_interval: curve(&[(0, 2.0)]),
            position: AvfxCurve3Axis {
                x: Some(curve(&[(0, 0.0), (20, 20.0)])),
                ..Default::default()
            },
            particle_items: vec![AvfxEmitterItem {
                enabled: true,
                target_index: 0,
                parameter_link: -1,
                create_probability: 100,
                create_count: 1,
                ..Default::default()
            }],
            ..Default::default()
        }],
        particles: vec![AvfxParticle {
            particle_type: Some(ParticleType::Quad),
            collision_type: -1,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn playback(file: &AvfxFile) -> VfxPlayback {
    let value = VfxPlayback::new(VfxRuntime::new(file));
    assert!(
        value.fallback_reason().is_none(),
        "{:?}",
        value.fallback_reason()
    );
    value
}

fn client_color_playback_file() -> AvfxFile {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].particle_items[0].create_time = 1;
    file.emitters[0].particle_items[0].parent_influence_color = 2;
    let mut always = curve(&[(0, 0.25)]);
    always.random_type = 4;
    file.emitters[0].color.random[0] = Some(always.clone());
    file.particles[0].color.random[0] = Some(always);
    let mut first = curve(&[(0, 0.25)]);
    first.random_type = 1;
    file.particles[0].color.random[1] = Some(first);
    file
}

fn client_color_runtime(file: &AvfxFile) -> VfxRuntime {
    VfxRuntime::new(file)
        .with_client_binder_random_state(
            super::super::VfxClientRandomState::from_words([1, 2, 3, 4]),
            super::super::VfxClientTrigMode::Sse2,
        )
        .with_client_color_curve_defaults(super::super::VfxClientColorCurveDefaults {
            empty_random_type: 4,
            empty_rgba: [1.0; 4],
        })
}

#[test]
fn particle_xyz_cached_properties_reach_quad_draw_without_resampling() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].position = Default::default();
    let particle = &mut file.particles[0];
    particle.rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    let main = [[2.0, 3.0, 4.0], [0.0; 3], [10.0, 20.0, 30.0]];
    let amplitude = [[0.5, 0.25, 0.125], [0.0, 0.0, 0.25], [0.5, 0.25, 0.125]];
    let vectors: [_; 3] = std::array::from_fn(|index| {
        let mut random = amplitude[index].map(|value| curve(&[(0, value)]));
        for c in &mut random {
            c.random_type = if index == 2 { 3 } else { 0 };
        }
        AvfxCurve3Axis {
            x: Some(curve(&[(0, main[index][0])])),
            y: Some(curve(&[(0, main[index][1])])),
            z: Some(curve(&[(0, main[index][2])])),
            random_x: Some(random[0].clone()),
            random_y: Some(random[1].clone()),
            random_z: Some(random[2].clone()),
            ..Default::default()
        }
    });
    particle.scale = vectors[0].clone();
    particle.rotation = vectors[1].clone();
    particle.position = vectors[2].clone();
    let rotation_order = particle.rotation_order;
    for warm in [None, Some(false), Some(true)] {
        let mut file = file.clone();
        if let Some(prewarm) = warm {
            let item = &mut file.emitters[0].particle_items[0];
            item.start_frame = 4;
            item.start_frame_null_update = prewarm;
        }
        let runtime = VfxRuntime::new(&file)
            .with_client_binder_random_state(
                VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                VfxClientTrigMode::Sse2,
            )
            .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                empty_random_type: 0,
                empty_rgba: [1.0; 4],
            })
            .with_client_particle_constructor();
        let mut value = VfxPlayback::new(runtime);
        assert_eq!(value.fallback_reason(), None);
        // Original full base + Quad 3fd5e0 constructor/property capture,
        // with Common and geometry controlled; no original draw matrix/GPU.
        let capture: serde_json::Value =
            serde_json::from_str(include_str!("fixtures/particle-xyz-draw.json")).unwrap();
        for (index, expected) in capture["steps"].as_array().unwrap().iter().enumerate() {
            if index > 0 {
                step(&mut value, 0.0);
            }
            let number = |i| f32::from_bits(expected["xyz"][i].as_u64().unwrap() as u32);
            let before = value.client_binder_random_state().unwrap();
            assert_eq!(serde_json::json!(before.words()), expected["state"]);
            let output = quads(&value);
            assert_eq!(output.len(), 1);
            assert_eq!(
                output[0].position.map(f32::to_bits),
                [number(6), number(7), number(8)].map(f32::to_bits)
            );
            assert_eq!(
                output[0].size.map(f32::to_bits),
                [number(0) * 0.5, number(1) * 0.5].map(f32::to_bits)
            );
            assert_eq!(
                output[0].orientation,
                super::super::quat_from_euler(rotation_order, [number(3), number(4), number(5)])
            );
            assert_eq!(quads(&value), output);
            assert_eq!(value.client_binder_random_state(), Some(before));
        }
        value.reset();
        assert_eq!(
            quads(&value)[0].position.map(f32::to_bits),
            [1092960461, 1100931761, 1106189136]
        );
    }
}

fn set_texture_shape(particle: &mut AvfxParticle, shape: u64) {
    let (kind, data) = match shape {
        0 => (
            ParticleType::Disc,
            AvfxParticleData::Disc(AvfxParticleDataDisc {
                parts_count: 1,
                parts_count_u: 2,
                parts_count_v: 2,
                scaling_scale: 100,
                angle: curve(&[(0, 1.0)]),
                ..Default::default()
            }),
        ),
        1 => (
            ParticleType::Laser,
            AvfxParticleData::Laser(AvfxParticleDataLaser {
                length: curve(&[(0, 1.0)]),
                width: curve(&[(0, 1.0)]),
                ..Default::default()
            }),
        ),
        2 => (
            ParticleType::Polygon,
            AvfxParticleData::Polygon(AvfxParticleDataPolygon {
                count: curve(&[(0, 3.0)]),
                ..Default::default()
            }),
        ),
        3 => (
            ParticleType::Windmill,
            AvfxParticleData::Windmill { uv_type: 0 },
        ),
        _ => panic!("unknown texture shape"),
    };
    particle.particle_type = Some(kind);
    particle.data = data;
}

#[test]
fn default_disc_polygon_geometry_color_and_textures_reach_packets_and_replay() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/disc-polygon-geometry.json")).unwrap();
    for case in cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["geometry"] == 4)
    {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.particles[0] = super::super::particle_curves::tests::disc_polygon_fixture(case);
        // The native resource provider supplies a palette handle. Give the
        // playback packet a resource index too; -1 intentionally hides it.
        file.particles[0]
            .texture_palette
            .as_mut()
            .unwrap()
            .texture_index = 0;
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let check = |value: &VfxPlayback, row: &serde_json::Value| {
            assert_eq!(value.fallback_reason(), None, "{case}");
            let output = quads(value);
            assert_eq!(output.len(), 1, "{case}");
            if let Some(disc) = output[0].disc {
                let values = [
                    disc.angle,
                    disc.height_inner[0],
                    disc.height_inner[1],
                    disc.height_outer[0],
                    disc.height_outer[1],
                    disc.width[0],
                    disc.width[1],
                    disc.radius[0],
                    disc.radius[1],
                ];
                assert_eq!(
                    serde_json::json!(values.map(f32::to_bits)),
                    row["geometryValues"],
                    "{case}"
                );
                assert_eq!(
                    serde_json::json!(
                        disc.color_inner
                            .into_iter()
                            .chain(disc.color_outer)
                            .map(f32::to_bits)
                            .collect::<Vec<_>>()
                    ),
                    row["colors"],
                    "{case}"
                );
            } else {
                assert_eq!(
                    serde_json::json!([output[0].polygon.unwrap().count]),
                    row["geometryValues"],
                    "{case}"
                );
            }
            assert_eq!(
                serde_json::json!(output[0].texture_indexes[0]),
                row["texture"]
            );
            assert_eq!(
                output[0].palette_offset.to_bits(),
                (row["paletteByte"].as_u64().unwrap() as f32 / 255.0).to_bits()
            );
            let random = value.client_binder_random_state();
            assert_eq!(
                serde_json::json!(random.unwrap().words()),
                row["state"],
                "{case}"
            );
            assert_eq!(quads(value), output);
            assert_eq!(value.client_binder_random_state(), random);
        };
        for (i, delta) in [0.0, 3.5, 6.5, 0.0].into_iter().enumerate() {
            step(&mut value, delta);
            check(&value, &case["instances"][0]["steps"][i]);
        }
        value.reset();
        step(&mut value, 0.0);
        check(&value, &case["instances"][0]["steps"][0]);
    }
}

#[test]
fn default_polyline_widths_colors_and_textures_reach_packets_and_replay() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/polyline-geometry.json")).unwrap();
    for case in cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["geometry"] == 4 && c["warm"] == false)
    {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.particles[0] = super::super::particle_curves::tests::polyline_fixture(case);
        file.particles[0]
            .texture_palette
            .as_mut()
            .unwrap()
            .texture_index = 0;
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let check = |value: &VfxPlayback, row: &serde_json::Value| {
            assert_eq!(value.fallback_reason(), None, "{case}");
            let output = quads(value);
            assert_eq!(output.len(), 1, "{case}");
            let polyline = output[0].polyline.as_deref().unwrap();
            let raw = row["geometryValues"].as_array().unwrap();
            let read = |i: usize| f32::from_bits(raw[i].as_u64().unwrap() as u32);
            assert_eq!(
                polyline.widths.map(f32::to_bits),
                [5, 6, 7].map(|i| (read(i) * read(4)).to_bits()),
                "{case}"
            );
            assert_eq!(
                serde_json::json!(output[0].texture_indexes[0]),
                row["texture"]
            );
            assert_eq!(
                output[0].palette_offset.to_bits(),
                (row["paletteByte"].as_u64().unwrap() as f32 / 255.0).to_bits()
            );
            assert_eq!(
                serde_json::json!(
                    polyline
                        .colors
                        .into_iter()
                        .chain(polyline.edge_colors)
                        .flatten()
                        .map(f32::to_bits)
                        .collect::<Vec<_>>()
                ),
                row["colors"],
                "{case}"
            );
            let random = value.client_binder_random_state();
            assert_eq!(
                serde_json::json!(random.unwrap().words()),
                row["state"],
                "{case}"
            );
            assert_eq!(quads(value), output);
            assert_eq!(value.client_binder_random_state(), random);
        };
        for (i, delta) in [0.0, 3.5, 6.5, 0.0].into_iter().enumerate() {
            step(&mut value, delta);
            check(&value, &case["instances"][0]["steps"][i]);
        }
        value.reset();
        step(&mut value, 0.0);
        check(&value, &case["instances"][0]["steps"][0]);
    }
}

#[test]
fn default_polyline_prewarm_retains_original_property_colors_and_random_state() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/polyline-geometry.json")).unwrap();
    for case in cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["geometry"] == 8 && c["warm"] == true)
    {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.emitters[0].particle_items[0].start_frame = 3;
        file.emitters[0].particle_items[0].start_frame_null_update = true;
        file.particles[0] = super::super::particle_curves::tests::polyline_fixture(case);
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let warm = &case["instances"][0]["prewarm"][2];
        assert_eq!(value.fallback_reason(), None, "{case}");
        assert_eq!(
            serde_json::json!(value.client_binder_random_state().unwrap().words()),
            warm["state"],
            "{case}"
        );
        let output = quads(&value);
        let polyline = output[0].polyline.as_deref().unwrap();
        assert_eq!(
            serde_json::json!(
                polyline
                    .colors
                    .into_iter()
                    .chain(polyline.edge_colors)
                    .flatten()
                    .map(f32::to_bits)
                    .collect::<Vec<_>>()
            ),
            warm["colors"],
            "{case}"
        );
        let random = value.client_binder_random_state();
        assert_eq!(quads(&value), output);
        assert_eq!(value.client_binder_random_state(), random);
        value.reset();
        assert_eq!(
            serde_json::json!(value.client_binder_random_state().unwrap().words()),
            warm["state"]
        );
        assert_eq!(quads(&value), output);
        assert_eq!(value.client_binder_random_state(), random);
    }
}

#[test]
fn default_line_length_and_endpoint_colors_reach_packets_and_replay() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/line-geometry.json")).unwrap();
    for case in cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["geometry"] == 4 && c["simple"] == false && c["warm"] == false)
    {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.particles[0] = super::super::particle_curves::tests::line_fixture(case);
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let check = |value: &VfxPlayback, row: &serde_json::Value| {
            assert_eq!(value.fallback_reason(), None, "{case}");
            let output = quads(value);
            assert_eq!(output.len(), 1, "{case}");
            let line = output[0].line.unwrap();
            assert_eq!(
                serde_json::json!(line.length.to_bits()),
                row["length"],
                "{case}"
            );
            assert_eq!(
                serde_json::json!(
                    line.color_begin
                        .into_iter()
                        .chain(line.color_end)
                        .map(f32::to_bits)
                        .collect::<Vec<_>>()
                ),
                row["colors"],
                "{case}"
            );
            let random = value.client_binder_random_state();
            assert_eq!(
                serde_json::json!(random.unwrap().words()),
                row["state"],
                "{case}"
            );
            assert_eq!(quads(value), output);
            assert_eq!(value.client_binder_random_state(), random);
        };
        for (i, delta) in [0.0, 3.5, 6.5, 0.0].into_iter().enumerate() {
            step(&mut value, delta);
            check(&value, &case["instances"][0]["steps"][i]);
        }
        value.reset();
        step(&mut value, 0.0);
        check(&value, &case["instances"][0]["steps"][0]);
    }
}

#[test]
fn default_line_prewarm_retains_original_endpoint_colors_and_random_state() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/line-geometry.json")).unwrap();
    for case in cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["geometry"] == 8 && c["simple"] == false && c["warm"] == true)
    {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.emitters[0].particle_items[0].start_frame = 3;
        file.emitters[0].particle_items[0].start_frame_null_update = true;
        file.particles[0] = super::super::particle_curves::tests::line_fixture(case);
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let warm = &case["instances"][0]["prewarm"][2];
        assert_eq!(value.fallback_reason(), None, "{case}");
        assert_eq!(
            serde_json::json!(value.client_binder_random_state().unwrap().words()),
            warm["state"],
            "{case}"
        );
        let output = quads(&value);
        let line = output[0].line.unwrap();
        assert_eq!(
            serde_json::json!(
                line.color_begin
                    .into_iter()
                    .chain(line.color_end)
                    .map(f32::to_bits)
                    .collect::<Vec<_>>()
            ),
            warm["colors"],
            "{case}"
        );
        let random = value.client_binder_random_state();
        assert_eq!(quads(&value), output);
        assert_eq!(value.client_binder_random_state(), random);
        value.reset();
        assert_eq!(
            serde_json::json!(value.client_binder_random_state().unwrap().words()),
            warm["state"]
        );
        assert_eq!(quads(&value), output);
        assert_eq!(value.client_binder_random_state(), random);
    }
}

#[test]
fn default_smpl_line_endpoint_cache_reaches_slots_without_length_draw_random() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/line-geometry.json")).unwrap();
    for case in cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["geometry"] == 4 && c["simple"] == true && c["warm"] == false)
    {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.particles[0] = super::super::particle_curves::tests::line_fixture(case);
        file.particles[0].simple = simple_line_fixture().particles.remove(0).simple;
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.create_count = 2;
        // The endpoint-color capture did not call the active slot lifetime sampler.
        simple.create_interval_life = 0;
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    // The endpoint oracle used a controlled Smpl heap and skipped slot
                    // sampling. Start 28 transitions earlier for these two one-slot
                    // blocks so the original endpoint constructor sees its recorded input.
                    VfxClientRandomState::from_words([
                        2486955342, 2675961454, 1229872655, 182525239,
                    ]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let check = |value: &VfxPlayback, row: &serde_json::Value, active_slots| {
            assert_eq!(value.fallback_reason(), None, "{case}");
            let output = quads(value);
            assert_eq!(output.len(), active_slots, "{case}");
            // Original endpoint cache enters the existing byte-color pack;
            // white slot colors leave it unchanged before quantization.
            let expected: Vec<_> = row["colors"]
                .as_array()
                .unwrap()
                .chunks_exact(4)
                .flat_map(|rgba| {
                    super::super::apricot_vertex_color(std::array::from_fn(|i| {
                        f32::from_bits(rgba[i].as_u64().unwrap() as u32)
                    }))
                })
                .map(f32::to_bits)
                .collect();
            for quad in &output {
                let line = quad.line.unwrap();
                assert!(line.endpoint_offset.is_some());
                assert_eq!(
                    serde_json::json!(
                        line.color_begin
                            .into_iter()
                            .chain(line.color_end)
                            .map(f32::to_bits)
                            .collect::<Vec<_>>()
                    ),
                    serde_json::json!(expected),
                    "{case}"
                );
            }
            let random = value.client_binder_random_state();
            assert_eq!(
                serde_json::json!(random.unwrap().words()),
                row["state"],
                "{case}"
            );
            assert_eq!(quads(value), output);
            assert_eq!(value.client_binder_random_state(), random);
        };
        for (i, delta) in [0.0, 3.5, 6.5, 0.0].into_iter().enumerate() {
            step(&mut value, delta);
            // A positive input allows both slots to enter the drawn set.
            check(
                &value,
                &case["instances"][0]["steps"][i],
                if i == 0 { 0 } else { 2 },
            );
        }
        value.reset();
        step(&mut value, 0.0);
        check(&value, &case["instances"][0]["steps"][0], 0);
    }
}

#[test]
fn default_disc_prewarm_retains_original_edge_colors_and_random_state() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/disc-polygon-geometry.json")).unwrap();
    for case in cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["shape"] == 0 && c["geometry"] == 8)
    {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.emitters[0].particle_items[0].start_frame = 3;
        file.emitters[0].particle_items[0].start_frame_null_update = true;
        file.particles[0] = super::super::particle_curves::tests::disc_polygon_fixture(case);
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let original = &case["instances"][0];
        assert_eq!(value.fallback_reason(), None, "{case}");
        // Compare before Draw: native +e8 skips CEI/CEO but still refreshes
        // active XYZ. The native capture executes three prewarm inputs.
        assert_eq!(
            serde_json::json!(value.client_binder_random_state().unwrap().words()),
            original["prewarm"][2]["state"],
            "{case}"
        );
        let output = quads(&value);
        assert_eq!(output.len(), 1, "{case}");
        let disc = output[0].disc.unwrap();
        assert_eq!(
            serde_json::json!(
                disc.color_inner
                    .into_iter()
                    .chain(disc.color_outer)
                    .map(f32::to_bits)
                    .collect::<Vec<_>>()
            ),
            original["prewarm"][2]["colors"],
            "{case}"
        );
        let random = value.client_binder_random_state();
        assert_eq!(quads(&value), output);
        assert_eq!(value.client_binder_random_state(), random);
        value.reset();
        assert_eq!(
            serde_json::json!(value.client_binder_random_state().unwrap().words()),
            original["prewarm"][2]["state"],
            "{case}"
        );
        assert_eq!(quads(&value), output);
        assert_eq!(value.client_binder_random_state(), random);
    }
}

#[test]
fn default_laser_geometry_and_texture_draw_reaches_packets_and_replay() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/laser-geometry-draw.json")).unwrap();
    for case in cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["geometry"] == 4)
    {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        set_texture_shape(&mut file.particles[0], 1);
        let mode = case["mode"].as_u64().unwrap() as u32;
        let mut length_random = curve(&[(0, 0.75)]);
        length_random.random_type = mode;
        let mut width_random = curve(&[(0, -0.25), (10, -0.125)]);
        width_random.random_type = (mode + 3) & 7;
        file.particles[0].data = AvfxParticleData::Laser(AvfxParticleDataLaser {
            length: curve(&[(0, 2.0)]),
            length_random,
            width: curve(&[(0, 1.0), (10, 1.125)]),
            width_random,
            ..Default::default()
        });
        let source = case["source"].as_u64().unwrap();
        let mut random_texture = curve(&[(0, 0.5)]);
        random_texture.random_type = mode;
        let mut random_palette = curve(&[(0, 0.25)]);
        random_palette.random_type = mode;
        file.particles[0].texture_color1 = Some(crate::parser::AvfxParticleTexture {
            enabled: source != 4,
            use_screen_copy: source == 1,
            use_chara_portrait: source == 3,
            texture_list: vec![0, 1, 255, 254],
            tex_n: Some(curve(&[(0, 1.25)])),
            tex_n_random: Some(random_texture),
            ..Default::default()
        });
        file.particles[0].texture_palette = Some(crate::parser::AvfxParticleTexturePalette {
            enabled: true,
            texture_index: 7,
            offset: curve(&[(0, -0.5)]),
            offset_random: random_palette,
            ..Default::default()
        });
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let check = |value: &VfxPlayback, row: &serde_json::Value| {
            let output = quads(value);
            assert_eq!(value.fallback_reason(), None);
            assert_eq!(output.len(), 1);
            let dimensions = output[0].laser.unwrap();
            assert_eq!(
                serde_json::json!([dimensions.length, dimensions.width].map(f32::to_bits)),
                row["dimensions"],
                "{case}"
            );
            assert_eq!(
                serde_json::json!(output[0].texture_indexes[0]),
                row["texture"],
                "{case}"
            );
            assert_eq!(
                output[0].palette_offset.to_bits(),
                (row["paletteByte"].as_u64().unwrap() as f32 / 255.0).to_bits()
            );
            assert_eq!(
                serde_json::json!(value.client_binder_random_state().unwrap().words()),
                row["state"],
                "{case}"
            );
            assert_eq!(quads(value), output);
            assert_eq!(
                serde_json::json!(value.client_binder_random_state().unwrap().words()),
                row["state"]
            );
        };
        for (i, delta) in [0.0, 3.5, 6.5, 0.0].into_iter().enumerate() {
            step(&mut value, delta);
            check(&value, &case["instances"][0]["steps"][i]);
        }
        value.reset();
        step(&mut value, 0.0);
        check(&value, &case["instances"][0]["steps"][0]);
    }
}

#[test]
fn default_four_shape_texture_draw_reaches_packets_and_replay() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/shape-texture-draw.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        set_texture_shape(&mut file.particles[0], case["shape"].as_u64().unwrap());
        let mode = case["mode"].as_u64().unwrap() as u32;
        let source = case["source"].as_u64().unwrap();
        let mut random_texture = curve(&[(0, 0.5)]);
        random_texture.random_type = mode;
        let mut random_palette = curve(&[(0, 0.25)]);
        random_palette.random_type = mode;
        file.particles[0].texture_color1 = Some(crate::parser::AvfxParticleTexture {
            enabled: source != 4,
            use_screen_copy: source == 1,
            use_chara_portrait: source == 3,
            texture_list: vec![0, 1, 255, 254],
            tex_n: Some(curve(&[(0, 1.25)])),
            tex_n_random: Some(random_texture),
            ..Default::default()
        });
        file.particles[0].texture_palette = Some(crate::parser::AvfxParticleTexturePalette {
            enabled: true,
            texture_index: 7,
            offset: curve(&[(0, -0.5)]),
            offset_random: random_palette,
            ..Default::default()
        });
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let check = |value: &VfxPlayback, row: &serde_json::Value| {
            let output = quads(value);
            assert_eq!(value.fallback_reason(), None);
            assert_eq!(output.len(), 1);
            assert_eq!(
                serde_json::json!(output[0].texture_indexes[0]),
                row["texture"],
                "{case}"
            );
            assert_eq!(
                output[0].palette_offset.to_bits(),
                (row["paletteByte"].as_u64().unwrap() as f32 / 255.0).to_bits()
            );
            assert_eq!(
                serde_json::json!(value.client_binder_random_state().unwrap().words()),
                row["state"],
                "{case}"
            );
            assert_eq!(quads(value), output);
            assert_eq!(
                serde_json::json!(value.client_binder_random_state().unwrap().words()),
                row["state"]
            );
        };
        for (i, delta) in [0.0, 3.5, 6.5, 0.0].into_iter().enumerate() {
            step(&mut value, delta);
            check(&value, &case["instances"][0]["steps"][i]);
        }
        value.reset();
        step(&mut value, 0.0);
        check(&value, &case["instances"][0]["steps"][0]);
    }
}

#[test]
fn default_quad_texture_first_and_draw_random_reach_packets_and_replay() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/particle-textures.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        let mode = case["mode"].as_u64().unwrap() as u32;
        let source = case["source"].as_u64().unwrap();
        let mut random_texture = curve(&[(0, 0.5)]);
        random_texture.random_type = mode;
        let mut random_palette = curve(&[(0, 0.25)]);
        random_palette.random_type = mode;
        file.particles[0].texture_color1 = Some(crate::parser::AvfxParticleTexture {
            enabled: source != 4,
            use_screen_copy: source == 1,
            use_chara_portrait: source == 3,
            texture_list: vec![0, 1, 255, 254],
            tex_n: Some(curve(&[(0, 1.25)])),
            tex_n_random: Some(random_texture),
            ..Default::default()
        });
        file.particles[0].texture_palette = Some(crate::parser::AvfxParticleTexturePalette {
            enabled: true,
            texture_index: 7,
            offset: curve(&[(0, -0.5)]),
            offset_random: random_palette,
            ..Default::default()
        });
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let check = |value: &VfxPlayback, row: &serde_json::Value| {
            let output = quads(value);
            assert_eq!(value.fallback_reason(), None);
            assert_eq!(output.len(), 1);
            assert_eq!(
                serde_json::json!(output[0].texture_indexes[0]),
                row["texture"],
                "{case}"
            );
            assert_eq!(
                output[0].palette_offset.to_bits(),
                (row["paletteByte"].as_u64().unwrap() as f32 / 255.0).to_bits()
            );
            assert_eq!(
                serde_json::json!(value.client_binder_random_state().unwrap().words()),
                row["state"],
                "{case}"
            );
            assert_eq!(quads(value), output);
            assert_eq!(
                serde_json::json!(value.client_binder_random_state().unwrap().words()),
                row["state"]
            );
        };
        for (i, delta) in [0.0, 3.5, 6.5, 0.0].into_iter().enumerate() {
            step(&mut value, delta);
            check(&value, &case["instances"][0]["steps"][i]);
        }
        value.reset();
        step(&mut value, 0.0);
        check(&value, &case["instances"][0]["steps"][0]);
    }
}

/// VR/ARS oracles start at the particle factory with a fixed +Z injection.
/// One ordered vertex and disabled shape companions preserve that entry stream.
fn particle_oracle_cone() -> ConeModelEmitterData {
    let disabled = AvfxCurve {
        random_type: 6,
        ..curve(&[(0, 0.0)])
    };
    ConeModelEmitterData {
        rotation: crate::parser::EmitterDataRotation {
            angles_random: std::array::from_fn(|_| disabled.clone()),
            ..Default::default()
        },
        generate_method: 1,
        divide_x: 1,
        divide_y: 1,
        injection_speed: curve(&[(0, 0.125)]),
        radius_random: disabled.clone(),
        injection_speed_random: disabled.clone(),
        injection_angle_random: disabled,
        ..Default::default()
    }
}

#[test]
fn default_vr_birth_before_prewarm_reaches_positions_and_replays() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/particle-vr-default-draw.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let mut file = fixture();
        let emitter = &mut file.emitters[0];
        emitter.create_interval = curve(&[(0, 1000.0)]);
        emitter.position = Default::default();
        emitter.emitter_type = Some(EmitterType::ConeModel);
        emitter.data = Some(AvfxEmitterData::ConeModel(particle_oracle_cone()));
        let mode = case["mode"].as_u64().unwrap() as u32;
        let item = &mut emitter.particle_items[0];
        item.local_direction = case["localDirection"].as_i64().unwrap() as i32;
        item.start_frame = if case["prewarm"] == true { 4 } else { 0 };
        item.start_frame_null_update = case["prewarm"] == true;
        let particle = &mut file.particles[0];
        if item.start_frame_null_update {
            particle.particle_type = Some(ParticleType::Laser);
            particle.data = AvfxParticleData::Laser(AvfxParticleDataLaser {
                length: curve(&[(0, 1.0)]),
                width: curve(&[(0, 1.0)]),
                ..Default::default()
            });
        }
        particle.air_resistance = curve(&[(0, 0.5)]);
        particle.air_resistance_random = curve(&[(0, 0.25)]);
        particle.air_resistance_random.random_type = mode;
        particle.rotation_velocity = [0.25, -0.5, 0.75].map(|v| curve(&[(0, v)]));
        particle.rotation_velocity_random = std::array::from_fn(|_| {
            let mut c = curve(&[(0, 0.125)]);
            c.random_type = mode;
            c
        });
        let crt = if case["crt"] == 0 {
            VfxClientTrigMode::Sse2
        } else {
            VfxClientTrigMode::AvxFma
        };
        let runtime = VfxRuntime::new(&file)
            .with_client_binder_random_state(
                VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                crt,
            )
            .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                empty_random_type: 0,
                empty_rgba: [1.0; 4],
            })
            .with_client_particle_constructor();
        let mut value = VfxPlayback::new(runtime);
        assert_eq!(value.fallback_reason(), None, "{case}");
        let initial = quads(&value);
        assert_eq!(initial.len(), 1);
        assert_eq!(
            serde_json::json!(initial[0].position.map(f32::to_bits)),
            case["initialOffset"]
        );
        assert_eq!(
            serde_json::json!(value.client_binder_random_state().unwrap().words()),
            case["initialState"]
        );
        for (i, row) in case["steps"].as_array().unwrap().iter().enumerate() {
            step(&mut value, if i == 0 { 0.0 } else { 3.75 });
            assert_eq!(value.fallback_reason(), None, "{case}");
            let output = quads(&value);
            assert_eq!(output.len(), 1);
            assert_eq!(
                serde_json::json!(output[0].position.map(f32::to_bits)),
                row["offset"],
                "case {case} input {i}"
            );
            let random = value.client_binder_random_state().unwrap();
            assert_eq!(serde_json::json!(random.words()), row["state"]);
            assert_eq!(quads(&value), output);
            assert_eq!(value.client_binder_random_state(), Some(random));
        }
        value.reset();
        step(&mut value, 0.0);
        step(&mut value, 3.75);
        assert_eq!(
            serde_json::json!(quads(&value)[0].position.map(f32::to_bits)),
            case["steps"][1]["offset"]
        );
        assert_eq!(
            serde_json::json!(value.client_binder_random_state().unwrap().words()),
            case["steps"][1]["state"]
        );
    }
}

#[test]
fn default_vr_end_birth_prewarm_preserves_native_random_order() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/particle-vr-default-draw.json")).unwrap();
    for case in cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["prewarm"] == true)
    {
        let mut file = fixture();
        let emitter = &mut file.emitters[0];
        emitter.position = Default::default();
        emitter.emitter_type = Some(EmitterType::ConeModel);
        emitter.data = Some(AvfxEmitterData::ConeModel(particle_oracle_cone()));
        let item = &mut emitter.particle_items[0];
        item.create_time = 2;
        item.local_direction = case["localDirection"].as_i64().unwrap() as i32;
        item.start_frame = 4;
        item.start_frame_null_update = true;
        let mode = case["mode"].as_u64().unwrap() as u32;
        let particle = &mut file.particles[0];
        particle.particle_type = Some(ParticleType::Laser);
        particle.data = AvfxParticleData::Laser(AvfxParticleDataLaser {
            length: curve(&[(0, 1.0)]),
            width: curve(&[(0, 1.0)]),
            ..Default::default()
        });
        particle.air_resistance = curve(&[(0, 0.5)]);
        particle.air_resistance_random = curve(&[(0, 0.25)]);
        particle.air_resistance_random.random_type = mode;
        particle.rotation_velocity = [0.25, -0.5, 0.75].map(|v| curve(&[(0, v)]));
        particle.rotation_velocity_random = std::array::from_fn(|_| {
            let mut c = curve(&[(0, 0.125)]);
            c.random_type = mode;
            c
        });
        let runtime = VfxRuntime::new(&file)
            .with_client_binder_random_state(
                VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                if case["crt"] == 0 {
                    VfxClientTrigMode::Sse2
                } else {
                    VfxClientTrigMode::AvxFma
                },
            )
            .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                empty_random_type: 0,
                empty_rgba: [1.0; 4],
            })
            .with_client_particle_constructor();
        let mut value = VfxPlayback::new(runtime);
        assert_eq!(value.fallback_reason(), None);
        assert!(quads(&value).is_empty());
        let state = value.state.as_mut().unwrap();
        state
            .instances
            .control_roots(&file, |p| end_owned_root(&mut state.roots[0], 0, p))
            .unwrap();
        // END creates and prewarms the forced particle before recursively
        // retiring it. Its callbacks must consume the original shared stream
        // even though that particle will never be drawn.
        assert_eq!(
            serde_json::json!(value.client_binder_random_state().unwrap().words()),
            case["initialState"],
            "{case}"
        );
        assert!(quads(&value).is_empty());
        let random = value.client_binder_random_state();
        step(&mut value, 0.0);
        assert_eq!(value.fallback_reason(), None);
        assert_eq!(value.client_binder_random_state(), random);
    }
}

#[test]
fn client_particle_ars_first_reaches_staged_positions_without_draw_sampling() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].position = Default::default();
    file.emitters[0].emitter_type = Some(EmitterType::ConeModel);
    file.emitters[0].data = Some(AvfxEmitterData::ConeModel(particle_oracle_cone()));
    file.particles[0].air_resistance = curve(&[(0, 0.5)]);
    file.particles[0].air_resistance_random = curve(&[(0, 0.25)]);
    file.particles[0].air_resistance_random.random_type = 0;
    let runtime = VfxRuntime::new(&file)
        .with_client_binder_random_state(
            VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
            VfxClientTrigMode::Sse2,
        )
        .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
            empty_random_type: 0,
            empty_rgba: [1.0; 4],
        })
        .with_client_particle_constructor();
    let mut playback = VfxPlayback::new(runtime);
    let native: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/particle-ars-draw.json")).unwrap();
    for (index, row) in native["steps"].as_array().unwrap().iter().enumerate() {
        step(&mut playback, if index == 0 { 0.0 } else { 3.75 });
        assert_eq!(playback.fallback_reason(), None);
        let output = quads(&playback);
        assert_eq!(output.len(), 1);
        assert_eq!(
            serde_json::json!(output[0].position.map(f32::to_bits)),
            row["offset"]
        );
        let random = playback.client_binder_random_state().unwrap();
        assert_eq!(serde_json::json!(random.words()), row["state"]);
        assert_eq!(quads(&playback), output);
        assert_eq!(playback.client_binder_random_state(), Some(random));
    }
    playback.reset();
    step(&mut playback, 0.0);
    step(&mut playback, 3.75);
    assert_eq!(quads(&playback)[0].position[2].to_bits(), 1040489382);
}

#[test]
fn client_particle_gravity_first_reaches_world_y_without_draw_sampling() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].position = Default::default();
    file.particles[0].gravity = curve(&[(0, 0.5)]);
    file.particles[0].gravity_random = curve(&[(0, 0.25)]);
    file.particles[0].gravity_random.random_type = 0;
    let runtime = VfxRuntime::new(&file)
        .with_client_binder_random_state(
            VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
            VfxClientTrigMode::Sse2,
        )
        .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
            empty_random_type: 0,
            empty_rgba: [1.0; 4],
        })
        .with_client_particle_constructor();
    let mut playback = VfxPlayback::new(runtime);
    assert_eq!(playback.fallback_reason(), None);
    let capture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/particle-gravity-draw.json")).unwrap();
    for (index, row) in capture["steps"].as_array().unwrap().iter().enumerate() {
        step(&mut playback, if index == 0 { 0.0 } else { 3.75 });
        let output = quads(&playback);
        assert_eq!(output.len(), 1);
        assert_eq!(
            serde_json::json!(output[0].position[1].to_bits()),
            row["offset"]
        );
        let random = playback.client_binder_random_state().unwrap();
        assert_eq!(serde_json::json!(random.words()), row["state"]);
        assert_eq!(quads(&playback), output);
        assert_eq!(playback.client_binder_random_state(), Some(random));
    }
    playback.reset();
    step(&mut playback, 0.0);
    step(&mut playback, 3.75);
    assert_eq!(quads(&playback)[0].position[1].to_bits(), 1081430823);
}

#[test]
fn client_color_playback_owns_first_and_keeps_quad_reads_pure() {
    use super::super::{VfxClientColorCurveState, VfxClientRandomState};
    let file = client_color_playback_file();
    let runtime = client_color_runtime(&file);
    let independent_runtime = runtime.clone();
    let mut value = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    let mut expected = VfxClientRandomState::from_words([1, 2, 3, 4]);
    let defaults = super::super::VfxClientColorCurveDefaults {
        empty_random_type: 4,
        empty_rgba: [1.0; 4],
    };
    let emitter =
        VfxClientColorCurveState::construct(&file.emitters[0].color, defaults, &mut expected);
    let mut parent = emitter.evaluate(&file.emitters[0].color, 0.0, 0.0, &mut expected);
    let particle =
        VfxClientColorCurveState::construct(&file.particles[0].color, defaults, &mut expected);
    particle.evaluate(&file.particles[0].color, 0.0, 0.0, &mut expected);
    let mut child = particle.evaluate(&file.particles[0].color, 0.0, 0.0, &mut expected);
    let initial = expected;
    let initial_color: [f32; 4] = std::array::from_fn(|axis| parent[axis] * child[axis]);
    assert_eq!(value.client_binder_random_state(), Some(initial));
    assert_eq!(quads(&value)[0].color, initial_color);
    assert_eq!(quads(&value)[0].color, initial_color);
    assert_eq!(value.client_binder_random_state(), Some(initial));
    let independent = VfxPlayback::new(independent_runtime);
    assert_eq!(independent.client_binder_random_state(), Some(initial));
    assert_eq!(quads(&independent)[0].color, initial_color);
    for _ in 0..3 {
        step(&mut value, 0.0);
        parent = emitter.evaluate(&file.emitters[0].color, 0.0, 0.0, &mut expected);
        child = particle.evaluate(&file.particles[0].color, 0.0, 0.0, &mut expected);
        assert_eq!(value.client_binder_random_state(), Some(expected));
        assert_eq!(
            quads(&value)[0].color,
            std::array::from_fn(|axis| parent[axis] * child[axis])
        );
        assert_eq!(value.client_binder_random_state(), Some(expected));
        assert_eq!(independent.client_binder_random_state(), Some(initial));
    }
    value.reset();
    assert_eq!(value.client_binder_random_state(), Some(initial));
    assert_eq!(quads(&value)[0].color, initial_color);
}

#[test]
fn client_color_document_rest_keeps_stream_and_rebuilds_first() {
    let mut file = client_color_playback_file();
    file.timelines[0].clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::Reset),
        raw_ints: Some([0; 4]),
        raw_floats: Some([0.0, -1.0, -1.0, -1.0]),
        ..Default::default()
    });
    let mut rest = file.timelines[0].items[0];
    rest.emitter_index = -1;
    rest.binder_index = -1;
    rest.clip_index = 0;
    rest.start_time = 1;
    file.timelines[0].items.push(rest);
    let mut value = VfxPlayback::new(
        client_color_runtime(&file)
            .with_binder_target_snapshot(&[])
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    let initial = value.client_binder_random_state().unwrap();
    step(&mut value, 1.0);
    assert!(value.state.as_ref().unwrap().document_reset_pending);
    let before_rest = value.client_binder_random_state().unwrap();
    let old_color = quads(&value)[0].color;
    assert_eq!(value.client_binder_random_state(), Some(before_rest));
    step(&mut value, 0.0);
    assert_eq!(value.document_generation(), Some(1));
    let mut expected = before_rest;
    // The replacement Timeline dispatches this new emitter in Prepare,
    // after its Time traversal. One emitter Always, particle First and
    // both particle constructor Always calls consume the retained stream.
    for _ in 0..4 {
        expected.next_u16();
    }
    assert_eq!(value.client_binder_random_state(), Some(expected));
    assert_ne!(quads(&value)[0].color, old_color);
    assert_eq!(value.client_binder_random_state(), Some(expected));
    value.reset();
    assert_eq!(value.document_generation(), Some(0));
    assert_eq!(value.client_binder_random_state(), Some(initial));
}

#[test]
fn client_color_playback_requires_an_explicit_stream() {
    let file = client_color_playback_file();
    let value = VfxPlayback::new(VfxRuntime::new(&file).with_client_color_curve_defaults(
        super::super::VfxClientColorCurveDefaults {
            empty_random_type: 4,
            empty_rgba: [1.0; 4],
        },
    ));
    assert_eq!(
        value.fallback_reason(),
        Some("client Color replay requires an explicit shared random snapshot")
    );
}

#[test]
fn shared_preview_stream_continues_constructors_and_runtime_clone_isolates_replay() {
    use super::super::{
        VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode, VfxSharedRandomStream,
    };
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].particle_items[0].parent_influence_color = 2;
    let mut amplitude = curve(&[(0, 0.75)]);
    amplitude.random_type = 4;
    file.emitters[0].color.random[0] = Some(amplitude);
    let seed = VfxClientRandomState::from_words([1, 2, 3, 4]);
    let stream = VfxSharedRandomStream::new(seed);
    let source = || {
        VfxRuntime::new(&file)
            .with_shared_client_random_stream(&stream, VfxClientTrigMode::Sse2)
            .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                empty_random_type: 6,
                empty_rgba: [1.0; 4],
            })
    };
    let first = VfxPlayback::new(source());
    assert_eq!(first.fallback_reason(), None);
    let first_state = stream.snapshot();
    let second = VfxPlayback::new(source());
    assert_eq!(second.fallback_reason(), None);
    assert_ne!(
        stream.snapshot(),
        first_state,
        "second constructor must continue the first document's stream"
    );
    assert_eq!(first.client_binder_random_state(), Some(stream.snapshot()));
    assert_eq!(second.client_binder_random_state(), Some(stream.snapshot()));
    assert_ne!(quads(&first)[0].color, quads(&second)[0].color);
    let shared_state = stream.snapshot();
    let independent = VfxPlayback::new(first.runtime.clone());
    assert_eq!(
        quads(&independent),
        quads(&first),
        "isolated Clone retains owned seed reset"
    );
    assert_eq!(
        stream.snapshot(),
        shared_state,
        "independent replay cannot rewind the live group"
    );
    assert_eq!(independent.client_binder_random_state(), Some(first_state));
    let independent_second = VfxPlayback::new(second.runtime.clone());
    assert_eq!(
        quads(&independent_second),
        quads(&second),
        "each document clone retains its own constructor prefix"
    );
    assert_eq!(stream.snapshot(), shared_state);
}

#[test]
fn shared_preview_document_rest_preserves_peer_stream_and_reset_rejects_invalid_sources() {
    use super::super::{
        VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode, VfxSharedRandomStream,
    };
    let mut file = rest_fixture(0.0);
    let mut amplitude = curve(&[(0, 0.5)]);
    amplitude.random_type = 1;
    file.particles[0].color.random[1] = Some(amplitude);
    let seed = VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]);
    let stream = VfxSharedRandomStream::new(seed);
    let source = || {
        VfxRuntime::new(&file)
            .with_shared_client_random_stream(&stream, VfxClientTrigMode::Sse2)
            .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                empty_random_type: 0,
                empty_rgba: [1.0; 4],
            })
            .with_binder_target_snapshot(&[])
            .unwrap()
    };
    let mut first = VfxPlayback::new(source());
    let mut peer = VfxPlayback::new(source());
    assert_eq!(first.fallback_reason(), None);
    assert!(first.update_to(0.125));
    assert!(peer.update_to(0.125));
    let before = stream.snapshot();
    let before_time = first.seconds;
    assert!(
        first
            .reset_preview_binder_sources(
                None,
                None,
                Some(super::super::VfxBinderCameraSnapshot {
                    position: [f32::NAN, 0.0, 0.0],
                    basis: super::super::VFX_IDENTITY_BASIS,
                    parallel_direction: [0.0, 0.0, 1.0],
                })
            )
            .is_err()
    );
    assert_eq!(stream.snapshot(), before);
    assert_eq!(first.seconds, before_time);
    assert!(first.trigger_document(0, 1).unwrap());
    first.advance(0.0).unwrap();
    let pending_state = stream.snapshot();
    assert!(first.state.as_ref().unwrap().document_reset_pending);
    first.advance(0.0).unwrap();
    assert_eq!(first.document_generation(), Some(1));
    assert_ne!(
        stream.snapshot(),
        pending_state,
        "new First bytes consume the continuing group stream"
    );
    assert_ne!(stream.snapshot(), seed);
    assert_eq!(peer.client_binder_random_state(), Some(stream.snapshot()));
    let before_read = stream.snapshot();
    peer.sample(&mut Vec::new(), &mut Vec::new());
    assert_eq!(stream.snapshot(), before_read);
}

fn modelskin_curve_runtime(file: &AvfxFile) -> VfxRuntime {
    client_color_runtime(file).with_client_model_skin_curve_defaults(
        super::super::VfxClientModelSkinCurveDefaults {
            vector_random_fallback: [0.0; 3],
        },
    )
}

fn modelskin_host_input(generation: u32, present: bool) -> super::super::VfxModelSkinTargetInput {
    use super::super::{
        VfxModelSkinCharacterTargets, VfxModelSkinSurface, VfxModelSkinTargetInput,
    };
    VfxModelSkinTargetInput {
        listener_present: present,
        character: Some(VfxModelSkinCharacterTargets {
            generation,
            surfaces: [
                None,
                Some(VfxModelSkinSurface {
                    identity: 2,
                    type_code: 3,
                }),
                None,
                None,
            ],
        }),
        ..Default::default()
    }
}

fn modelskin_host_file() -> AvfxFile {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::ModelSkin);
    particle.color.alpha = Some(curve(&[(0, 1.0), (20, 0.25)]));
    particle.data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        aura_target: 2,
        fresnel_type: 3,
        sem: curve(&[(0, 1.0), (20, 4.0)]),
        fresnel_curve: curve(&[(0, 0.1), (20, 0.9)]),
        fresnel_rotation: AvfxCurve3Axis {
            y: Some(curve(&[(0, 0.0), (20, 1.0)])),
            ..Default::default()
        },
        uv_point_density: AvfxCurve3Axis {
            x: Some(curve(&[(0, 1.0), (20, 3.0)])),
            ..Default::default()
        },
        ..Default::default()
    });
    particle.uv_sets = vec![AvfxUvSet {
        scale: AvfxCurve2Axis {
            x: Some(curve(&[(0, 1.0), (20, 2.0)])),
            ..Default::default()
        },
        ..Default::default()
    }];
    particle.texture_color2 = Some(AvfxParticleTexture {
        enabled: true,
        uv_set_index: 0,
        ..Default::default()
    });
    file
}

fn modelskin_host_runtime(file: &AvfxFile, present: bool) -> VfxRuntime {
    VfxRuntime::new(file).with_model_skin_target_snapshot(
        super::super::VfxModelSkinTargetSnapshot {
            selector: -1,
            input: modelskin_host_input(1, present),
        },
    )
}

#[test]
fn dissolve_registers_the_native_23_rows_after_target_numeric_and_retains_them() {
    let mut file = modelskin_host_file();
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::Dissolve);
    particle.scale = AvfxCurve3Axis {
        x: Some(curve(&[(0, 3.)])),
        y: Some(curve(&[(0, 4.)])),
        z: Some(curve(&[(0, 5.)])),
        ..Default::default()
    };
    particle.uv_sets.clear();
    particle.position = AvfxCurve3Axis {
        x: Some(curve(&[(0, 6.)])),
        y: Some(curve(&[(0, 7.)])),
        z: Some(curve(&[(0, 8.)])),
        ..Default::default()
    };
    particle.data = AvfxParticleData::Dissolve(crate::parser::AvfxParticleDataDissolve {
        dissolve_target: 2,
        bst: 3,
        reverse: true,
        erosion_rate: curve(&[(0, 0.21)]),
        end_color_width: curve(&[(0, 0.31)]),
        start_color_width: curve(&[(0, 0.33)]),
        mid_color_width: curve(&[(0, 0.22)]),
        intensity: curve(&[(0, 0.44)]),
        ..Default::default()
    });
    let mut playback =
        VfxPlayback::new_with_model_surfaces(modelskin_host_runtime(&file, false), &[0]);
    assert_eq!(playback.fallback_reason(), None);
    playback.update_to(0.);
    assert!(playback.observed_dissolve_instances().next().is_none());
    playback
        .set_model_skin_target_input(modelskin_host_input(1, true))
        .unwrap();
    playback.update_to(0.);
    let first = *playback.observed_dissolve_instances().next().unwrap();
    assert_eq!(first.registered_target_slots, 2);
    assert_eq!(first.parameters[3], [0.21, 0.31, 0.33, 0.22]);
    assert_eq!(first.parameters[4], [1., 0.44, 0., 0.]);
    assert_eq!(first.parameters[5].map(f32::to_bits), [3, 0, 0, 1]);
    assert_eq!(first.parameters[6], [3., 4., 5., 1.]);
    for (i, expected) in [1. / 3., 0.25, 0.2].into_iter().enumerate() {
        assert!((first.parameters[9 + i][i] - expected).abs() < 1e-5);
    }
    for (value, expected) in first.parameters[12].into_iter().zip([-2., -1.75, -1.6, 1.]) {
        assert!((value - expected).abs() < 1e-5);
    }
    assert_eq!(first.parameters[22], [0.31 / 3., 0.31 / 4., 0.31 / 5., 0.]);
    let mut quads = Vec::new();
    let mut meshes = Vec::new();
    playback.sample(&mut quads, &mut meshes);
    assert!(quads.is_empty() && meshes.is_empty());
    playback
        .set_model_skin_target_input(modelskin_host_input(1, false))
        .unwrap();
    playback.update_to(0.1);
    assert_eq!(playback.observed_dissolve_instances().next(), Some(&first));
}

#[test]
fn modelskin_host_query_freezes_complete_packets_and_retries_once_at_the_same_time() {
    let file = modelskin_host_file();
    let mut value =
        VfxPlayback::new_with_model_surfaces(modelskin_host_runtime(&file, false), &[0]);
    assert_eq!(value.fallback_reason(), None);
    assert!(value.model_skin_instances().is_empty());
    assert!(value.update_to(0.0));
    assert!(value.model_skin_instances().is_empty());
    assert!(value.observed_model_skin_instances().is_empty());
    value
        .set_model_skin_target_input(modelskin_host_input(1, true))
        .unwrap();
    assert!(
        value.model_skin_instances().is_empty(),
        "setting a host is not an input update"
    );
    assert!(value.update_to(0.0));
    let first = value.model_skin_instances();
    assert_eq!(first.len(), 1);
    let update = value.state.as_ref().unwrap().instances.input_update();
    value
        .set_model_skin_target_input(modelskin_host_input(1, true))
        .unwrap();
    assert!(value.update_to(0.0));
    assert_eq!(
        value.state.as_ref().unwrap().instances.input_update(),
        update
    );
    assert_eq!(value.model_skin_instances(), first);

    value
        .set_model_skin_target_input(modelskin_host_input(1, false))
        .unwrap();
    assert!(!value.update_to(f32::NAN));
    assert!(
        value.host_input_pending,
        "invalid time must not consume the queued input"
    );
    assert!(value.update_to(0.125));
    assert_eq!(
        value.model_skin_instances(),
        first,
        "including color, UV matrices, direction and metadata"
    );
    assert_eq!(value.observed_model_skin_instances(), first);
    let child = value
        .state
        .as_ref()
        .unwrap()
        .instances
        .common_tree_states(0)
        .pop()
        .unwrap();
    assert!(
        child.age > first[0].age,
        "base Time still advances when the query is missing"
    );
    value
        .set_model_skin_target_input(modelskin_host_input(1, true))
        .unwrap();
    assert!(value.update_to(0.125));
    let restored = value.model_skin_instances();
    assert_eq!(restored[0].instance_id, first[0].instance_id);
    assert_ne!(restored[0].color, first[0].color);
    assert_ne!(restored[0].aura_sem, first[0].aura_sem);
    assert_ne!(restored[0].aura_texture_uv, first[0].aura_texture_uv);
    assert_ne!(restored[0].aura_fresnel, first[0].aura_fresnel);
    assert_eq!(restored, value.model_skin_instances());
}

#[test]
fn modelskin_host_generation_retires_old_callbacks_and_reset_accepts_current_host() {
    let file = modelskin_host_file();
    let runtime = modelskin_host_runtime(&file, true);
    let mut independent = VfxPlayback::new_with_model_surfaces(runtime.clone(), &[0]);
    let mut value = VfxPlayback::new_with_model_surfaces(runtime, &[0]);
    assert!(value.update_to(0.0));
    let first = value.model_skin_instances();
    value
        .set_model_skin_target_input(modelskin_host_input(2, true))
        .unwrap();
    assert!(value.update_to(0.125));
    assert_eq!(value.model_skin_instances(), first);
    let child = value
        .state
        .as_ref()
        .unwrap()
        .instances
        .common_tree_states(0)
        .pop()
        .unwrap();
    assert_eq!(child.flags & 0x3f00_0000, 0);
    assert_ne!(child.flags & 0x40000, 0);
    value
        .set_model_skin_target_input(modelskin_host_input(1, true))
        .unwrap();
    assert!(value.update_to(0.25));
    assert_eq!(
        value.model_skin_instances(),
        first,
        "cleared callbacks cannot revive the old instance"
    );
    assert!(independent.update_to(0.125));
    assert!(
        independent.model_skin_instances()[0].age > first[0].age,
        "cloning the runtime isolates host updates"
    );
    value
        .set_model_skin_target_input(modelskin_host_input(2, true))
        .unwrap();
    value.reset();
    assert!(value.model_skin_instances().is_empty());
    assert!(value.update_to(0.0));
    assert_eq!(value.model_skin_instances(), first);
    assert!(value.update_to(0.125));
    assert!(value.model_skin_instances()[0].age > first[0].age);
}

#[test]
fn modelskin_host_query_skips_numeric_random_draws_but_preserves_property_updates() {
    let mut file = modelskin_host_file();
    let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.fresnel_type = 1;
    data.sem_random = curve(&[(0, 1.0)]);
    data.sem_random.random_type = 4;
    let mut color_random = curve(&[(0, 0.5)]);
    color_random.random_type = 4;
    file.particles[0].color.random[0] = Some(color_random);
    let runtime = modelskin_host_runtime(&file, false)
        .with_client_binder_random_state(
            super::super::VfxClientRandomState::from_words([1, 2, 3, 4]),
            super::super::VfxClientTrigMode::Sse2,
        )
        .with_client_color_curve_defaults(super::super::VfxClientColorCurveDefaults {
            empty_random_type: 6,
            empty_rgba: [1.0; 4],
        })
        .with_client_model_skin_curve_defaults(super::super::VfxClientModelSkinCurveDefaults {
            vector_random_fallback: [0.0; 3],
        });
    let mut value = VfxPlayback::new_with_model_surfaces(runtime, &[0]);
    assert_eq!(value.fallback_reason(), None);
    let mut expected = value.client_binder_random_state().unwrap();
    assert!(value.update_to(0.0));
    expected.next_u16(); // Col properties run even on a zero input; Aura is skipped.
    assert_eq!(value.client_binder_random_state(), Some(expected));
    assert!(value.model_skin_instances().is_empty());
    value
        .set_model_skin_target_input(modelskin_host_input(1, true))
        .unwrap();
    assert!(value.update_to(0.0));
    let first = value.model_skin_instances();
    assert_eq!(first.len(), 1);
    expected.next_u16(); // Col property callback on this zero input.
    expected.next_u16(); // SEM's active Always channel in Aura Numeric.
    assert_eq!(value.client_binder_random_state(), Some(expected));
    let before = expected;
    value
        .set_model_skin_target_input(modelskin_host_input(1, false))
        .unwrap();
    assert!(value.update_to(0.125));
    expected.next_u16(); // Col property remains active; SEM Numeric is skipped.
    assert_eq!(value.client_binder_random_state(), Some(expected));
    assert_eq!(value.model_skin_instances(), first);
    assert_ne!(expected, before);
    assert_eq!(value.observed_model_skin_instances(), first);
    assert_eq!(
        value.client_binder_random_state(),
        Some(expected),
        "reads consume neither curve"
    );
    value
        .set_model_skin_target_input(modelskin_host_input(1, true))
        .unwrap();
    assert!(value.update_to(0.125));
    expected.next_u16(); // Col property callback.
    expected.next_u16(); // SEM Numeric after the query recovers.
    assert_eq!(value.client_binder_random_state(), Some(expected));
    assert!(value.model_skin_instances()[0].age > first[0].age);
    assert!(value.update_to(0.125));
    assert_eq!(
        value.client_binder_random_state(),
        Some(expected),
        "same host and time do not redraw Always"
    );
}

#[test]
fn modelskin_shared_creation_order_continues_documents_and_isolates_clones() {
    let file = modelskin_host_file();
    let order = super::super::VfxModelSkinCreationOrder::new();
    let source =
        || modelskin_host_runtime(&file, true).with_shared_model_skin_creation_order(&order);
    let mut first = VfxPlayback::new_with_model_surfaces(source(), &[0]);
    let mut second = VfxPlayback::new_with_model_surfaces(source(), &[0]);
    assert!(first.update_to(0.0));
    assert!(second.update_to(0.0));
    assert_eq!(first.model_skin_instances()[0].aura_creation_order, Some(0));
    assert_eq!(
        second.model_skin_instances()[0].aura_creation_order,
        Some(1)
    );
    assert_eq!(order.snapshot(), 2);
    let mut independent = VfxPlayback::new_with_model_surfaces(second.runtime.clone(), &[0]);
    assert!(independent.update_to(0.0));
    assert_eq!(
        independent.model_skin_instances(),
        second.model_skin_instances()
    );
    assert_eq!(order.snapshot(), 2);
    independent.reset();
    assert!(independent.update_to(0.0));
    assert_eq!(
        independent.model_skin_instances(),
        second.model_skin_instances()
    );
    assert_eq!(order.snapshot(), 2);
    let old_time = first.seconds;
    assert!(
        first
            .reset_preview_binder_sources(
                None,
                None,
                Some(super::super::VfxBinderCameraSnapshot {
                    position: [f32::NAN, 0.0, 0.0],
                    basis: super::super::VFX_IDENTITY_BASIS,
                    parallel_direction: [0.0, 0.0, 1.0],
                })
            )
            .is_err()
    );
    assert_eq!(order.snapshot(), 2);
    assert_eq!(first.seconds, old_time);
    order.reset();
    first.reset();
    second.reset();
    assert!(first.update_to(0.0));
    assert!(second.update_to(0.0));
    assert_eq!(first.model_skin_instances()[0].aura_creation_order, Some(0));
    assert_eq!(
        second.model_skin_instances()[0].aura_creation_order,
        Some(1)
    );
    assert_eq!(order.snapshot(), 2);
}

#[test]
fn modelskin_shared_creation_order_document_rest_preserves_peer_order() {
    let mut file = rest_fixture(0.0);
    file.particles[0] = modelskin_host_file().particles.remove(0);
    let order = super::super::VfxModelSkinCreationOrder::new();
    let source = || {
        modelskin_host_runtime(&file, true)
            .with_shared_model_skin_creation_order(&order)
            .with_binder_target_snapshot(&[])
            .unwrap()
    };
    let mut first = VfxPlayback::new_with_model_surfaces(source(), &[0]);
    let mut peer = VfxPlayback::new_with_model_surfaces(source(), &[0]);
    assert!(first.update_to(0.0));
    assert!(peer.update_to(0.0));
    let initial = first.model_skin_instances()[0];
    let peer_initial = peer.model_skin_instances()[0];
    assert_eq!(initial.aura_creation_order, Some(0));
    assert_eq!(peer_initial.aura_creation_order, Some(1));
    assert!(first.trigger_document(0, 1).unwrap());
    first.advance(0.0).unwrap();
    first.advance(0.0).unwrap();
    assert_eq!(first.document_generation(), Some(1));
    let new = first.model_skin_instances()[0];
    assert_eq!(new.aura_creation_order, Some(2));
    assert_ne!(new.instance_id, initial.instance_id);
    assert_eq!(peer.model_skin_instances(), vec![peer_initial]);
    assert_eq!(order.snapshot(), 3);
    assert_eq!(first.model_skin_instances(), vec![new]);
    assert_eq!(order.snapshot(), 3);
}

#[test]
fn modelskin_host_document_rest_rebuilds_query_generation_and_discards_old_packets() {
    let mut file = rest_fixture(0.0);
    file.particles[0] = modelskin_host_file().particles.remove(0);
    let mut value = VfxPlayback::new_with_model_surfaces(
        modelskin_host_runtime(&file, true)
            .with_binder_target_snapshot(&[])
            .unwrap(),
        &[0],
    );
    assert_eq!(value.fallback_reason(), None);
    assert!(value.update_to(0.0));
    let first = value.model_skin_instances();
    value
        .set_model_skin_target_input(modelskin_host_input(2, true))
        .unwrap();
    assert!(value.update_to(0.125));
    assert_eq!(value.model_skin_instances(), first);
    assert!(value.trigger_document(0, 1).unwrap());
    value.advance(0.0).unwrap(); // deferred request
    assert_eq!(value.document_generation(), Some(0));
    value.advance(0.0).unwrap(); // replacement uses current generation 2
    assert_eq!(value.document_generation(), Some(1));
    let next = value.model_skin_instances();
    assert_eq!(next.len(), 1);
    assert_ne!(next[0].instance_id, first[0].instance_id);
    assert_eq!(value.observed_model_skin_instances(), next);
    assert_eq!(
        value
            .state
            .as_ref()
            .unwrap()
            .model_skin_packets
            .borrow()
            .len(),
        1
    );
    value.advance(0.125).unwrap();
    assert!(value.model_skin_instances()[0].age > next[0].age);
}

#[test]
fn modelskin_curve_public_outputs_match_original_numeric_golden_and_reads_are_pure() {
    let original: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/modelskin_curves_golden.json")).unwrap();
    for case in original["cases"].as_array().unwrap() {
        let mut file = trace::model_skin_phases_tests::file_for(case);
        file.timelines = fixture().timelines;
        file.particles[0].rotation_direction_base = crate::parser::rotation_direction_base::NONE;
        let runtime = VfxRuntime::new(&file)
            .with_client_binder_random_state(
                super::super::VfxClientRandomState::from_words(std::array::from_fn(|i| {
                    case["seed"][i].as_u64().unwrap() as u32
                })),
                super::super::VfxClientTrigMode::Sse2,
            )
            .with_client_color_curve_defaults(super::super::VfxClientColorCurveDefaults {
                empty_random_type: case["emptyRandomType"].as_u64().unwrap() as u32,
                empty_rgba: std::array::from_fn(|i| {
                    f32::from_bits(case["emptyRgba"][i].as_u64().unwrap() as u32)
                }),
            })
            .with_client_model_skin_curve_defaults(super::super::VfxClientModelSkinCurveDefaults {
                vector_random_fallback: std::array::from_fn(|i| {
                    f32::from_bits(case["fallback"][i].as_u64().unwrap() as u32)
                }),
            });
        let mut value = VfxPlayback::new_with_model_surfaces(runtime, &[0]);
        assert_eq!(value.fallback_reason(), None);
        // The constructor prepares curves, but Aura has no successful
        // numeric application until the first explicit input.
        assert!(value.model_skin_instances().is_empty());
        assert!(value.observed_model_skin_instances().is_empty());
        assert_eq!(
            value.client_binder_random_state().unwrap().words(),
            std::array::from_fn(|i| case["initialState"][i].as_u64().unwrap() as u32)
        );
        step(&mut value, 0.0);
        let snapshot = value.client_binder_random_state();
        assert_eq!(
            snapshot.unwrap().words(),
            std::array::from_fn(
                |i| case["steps"][0]["afterNumericState"][i].as_u64().unwrap() as u32
            )
        );
        let output = value.model_skin_instances();
        assert_eq!(output.len(), 2);
        for (index, actual) in output.iter().enumerate() {
            let expected = &case["steps"][0]["afterNumeric"][index];
            let floats: Vec<f32> = expected["values"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| f32::from_bits(v.as_u64().unwrap() as u32))
                .collect();
            let color: [f32; 4] = std::array::from_fn(|i| {
                f32::from_bits(expected["color"][i].as_u64().unwrap() as u32)
            });
            assert_eq!(actual.color, color);
            for axis in 0..4 {
                assert_eq!(
                    actual.aura_color_begin[axis].to_bits(),
                    (if axis < 3 {
                        color[axis] * floats[axis]
                    } else {
                        floats[axis]
                    })
                    .to_bits()
                );
                assert_eq!(
                    actual.aura_color_end[axis].to_bits(),
                    (if axis < 3 {
                        color[axis] * floats[4 + axis]
                    } else {
                        floats[4 + axis]
                    })
                    .to_bits()
                );
            }
            assert_eq!(actual.aura_fresnel[3].to_bits(), floats[11].to_bits());
            assert_eq!(actual.aura_sem.to_bits(), floats[12].to_bits());
            assert_eq!(actual.aura_eem.to_bits(), floats[13].to_bits());
            for axis in 0..3 {
                assert_eq!(
                    actual.aura_uv_point_density[axis].to_bits(),
                    floats[14 + axis].max(0.0).to_bits()
                );
            }
        }
        let read_signature = serde_json::to_value(&output).unwrap();
        assert_eq!(
            serde_json::to_value(value.model_skin_instances()).unwrap(),
            read_signature
        );
        assert_eq!(value.client_binder_random_state(), snapshot);
        assert_eq!(value.observed_model_skin_instances().len(), 1);
        assert_eq!(value.client_binder_random_state(), snapshot);
        let mut independent = VfxPlayback::new_with_model_surfaces(value.runtime.clone(), &[0]);
        step(&mut independent, 0.0);
        assert_eq!(
            serde_json::to_value(independent.model_skin_instances()).unwrap(),
            read_signature
        );
        assert_eq!(value.client_binder_random_state(), snapshot);
        value.reset();
        assert!(value.model_skin_instances().is_empty());
        step(&mut value, 0.0);
        assert_eq!(value.client_binder_random_state(), snapshot);
        assert_eq!(
            serde_json::to_value(value.model_skin_instances()).unwrap(),
            read_signature
        );
    }
}

#[test]
fn modelskin_curve_rest_keeps_compiled_pair_dispatch_and_stream() {
    let mut file = client_color_playback_file();
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 1,
        ..Default::default()
    });
    file.timelines[0].clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::Reset),
        raw_ints: Some([0; 4]),
        raw_floats: Some([0.0, -1.0, -1.0, -1.0]),
        ..Default::default()
    });
    let mut rest = file.timelines[0].items[0];
    rest.emitter_index = -1;
    rest.binder_index = -1;
    rest.clip_index = 0;
    rest.start_time = 1;
    file.timelines[0].items.push(rest);
    let mut value = VfxPlayback::new_with_model_surfaces(
        modelskin_curve_runtime(&file)
            .with_binder_target_snapshot(&[])
            .unwrap(),
        &[0],
    );
    assert_eq!(value.fallback_reason(), None);
    step(&mut value, 0.0);
    let after_first = value.client_binder_random_state().unwrap();
    assert_eq!(
        value
            .runtime
            .client_model_skin_curves
            .as_ref()
            .unwrap()
            .dispatch_codes(0),
        [4; 3]
    );
    step(&mut value, 1.0);
    assert!(value.state.as_ref().unwrap().document_reset_pending);
    let before_rest = value.client_binder_random_state().unwrap();
    step(&mut value, 0.0);
    let mut expected = before_rest;
    // Four Col constructor draws. All three empty scalar-pair dispatches
    // stay cached Empty across Document replacement, consuming no lazy draw.
    for _ in 0..4 {
        expected.next_u16();
    }
    assert_eq!(value.client_binder_random_state(), Some(expected));
    assert_eq!(value.document_generation(), Some(1));
    assert_eq!(value.model_skin_instances().len(), 1);
    assert_eq!(
        value
            .runtime
            .client_model_skin_curves
            .as_ref()
            .unwrap()
            .dispatch_codes(0),
        [4; 3]
    );
    value.reset();
    assert_eq!(
        value
            .runtime
            .client_model_skin_curves
            .as_ref()
            .unwrap()
            .dispatch_codes(0),
        [0; 3]
    );
    step(&mut value, 0.0);
    assert_eq!(value.client_binder_random_state(), Some(after_first));
}

#[test]
fn modelskin_curve_replay_requires_color_environment_and_valid_connections() {
    let mut file = client_color_playback_file();
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin::default());
    let value = VfxPlayback::new_with_model_surfaces(
        VfxRuntime::new(&file).with_client_model_skin_curve_defaults(
            super::super::VfxClientModelSkinCurveDefaults {
                vector_random_fallback: [0.0; 3],
            },
        ),
        &[0],
    );
    assert_eq!(
        value.fallback_reason(),
        Some("ModelSkin curve replay requires an explicit Color environment")
    );
    let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.fresnel_rotation.axis_connect_random = 10;
    let value = VfxPlayback::new_with_model_surfaces(modelskin_curve_runtime(&file), &[0]);
    assert_eq!(
        value.fallback_reason(),
        Some("ModelSkin curve replay requires valid XYZ connection codes")
    );
    assert_eq!(
        value.client_binder_random_state().unwrap().words(),
        [1, 2, 3, 4]
    );
}

fn quads(playback: &VfxPlayback) -> Vec<VfxQuad> {
    let mut quads = Vec::new();
    let mut meshes = Vec::new();
    playback.sample(&mut quads, &mut meshes);
    assert!(meshes.is_empty());
    quads
}

fn step(playback: &mut VfxPlayback, frames: f32) {
    playback.advance(frames / 30.0).unwrap();
    assert!(
        playback.fallback_reason().is_none(),
        "{:?}",
        playback.fallback_reason()
    );
}

#[test]
fn ipbv_copies_the_emitter_delta_after_picd_and_before_lodr_at_construction() {
    for mode in [0, 2, 3] {
        for local in [0, 1] {
            let mut f = fixture();
            let emitter = &mut f.emitters[0];
            emitter.position.x = Some(curve(&[(0, 4.)]));
            emitter.position.y = Some(curve(&[(0, 2.)]));
            emitter.position.z = Some(curve(&[(0, -3.)]));
            emitter.scale.x = Some(curve(&[(0, 2.)]));
            emitter.scale.y = Some(curve(&[(0, 3.)]));
            emitter.rotation.z = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
            let item = &mut emitter.particle_items[0];
            item.create_time = 1;
            item.parent_influence_coord = mode;
            item.local_direction = local;
            item.inherit_parent_velocity = true;
            let mut p = playback(&f);
            assert!(p.fallback_reason().is_none(), "{:?}", p.fallback_reason());
            let base = quads(&p)[0].position;
            // These are literal world-matrix differences. A matrix-coordinate
            // child consequently rotates/scales the already-world delta.
            let delta = if mode == 0 {
                [4., 2., -3.]
            } else {
                [-6., 8., -3.]
            };
            for (elapsed, age) in [(1., 1.), (0.5, 1.5), (2., 3.5)] {
                step(&mut p, elapsed);
                let pos = quads(&p)[0].position;
                for axis in 0..3 {
                    near(pos[axis], base[axis] + delta[axis] * age);
                }
            }
        }
    }
}

#[test]
fn ipbv_child_emitter_integrates_the_inherited_velocity_on_its_own_clock() {
    let mut file = fixture();
    let mut child = file.emitters[0].clone();
    child.position = Default::default();
    child.particle_items[0].create_time = 1;
    child.particle_items[0].parent_influence_coord = 2;
    let root = &mut file.emitters[0];
    root.position.x = Some(curve(&[(0, 3.)]));
    let mut item = root.particle_items.remove(0);
    item.create_time = 1;
    item.target_index = 1;
    item.inherit_parent_velocity = true;
    root.emitter_items.push(item);
    file.emitters.push(child);
    let run = |file: &AvfxFile| {
        let mut p = VfxPlayback::new(client_color_runtime(file).with_client_particle_constructor());
        assert!(p.fallback_reason().is_none(), "{:?}", p.fallback_reason());
        [0.5, 2., 0.].map(|dt| {
            step(&mut p, dt);
            quads(&p)[0].position[0]
        })
    };
    assert_eq!(run(&file), [4.5, 10.5, 10.5]);

    let mut linked = AvfxParticle {
        particle_type: Some(ParticleType::Parameter),
        ..Default::default()
    };
    linked.position.x = Some(curve(&[(0, 100.), (4, 200.)]));
    file.particles.push(linked);
    file.emitters[0].emitter_items[0].parameter_link = 1;
    let on = run(&file);
    file.emitters[0].emitter_items[0].inherit_parent_velocity = false;
    let off = run(&file);
    assert!(off[1] > off[0]);
    assert_eq!(
        std::array::from_fn::<_, 3, _>(|i| on[i] - off[i]),
        [1.5, 7.5, 7.5]
    );
}

#[test]
fn ipbv_with_prlk_uses_the_emitter_for_velocity_and_the_parameter_for_position() {
    let mut file = fixture();
    let emitter = &mut file.emitters[0];
    emitter.position.x = Some(curve(&[(0, 3.)]));
    emitter.particle_items[0].create_time = 1;
    emitter.particle_items[0].parameter_link = 1;
    let mut linked = AvfxParticle {
        particle_type: Some(ParticleType::Parameter),
        ..Default::default()
    };
    linked.position.x = Some(curve(&[(0, 100.), (4, 200.)]));
    file.particles.push(linked);
    let run = |file: &AvfxFile| {
        let mut p = VfxPlayback::new(client_color_runtime(file).with_client_particle_constructor());
        assert!(p.fallback_reason().is_none(), "{:?}", p.fallback_reason());
        [1., 0.5, 2.].map(|dt| {
            step(&mut p, dt);
            quads(&p)[0].position[0]
        })
    };
    let off = run(&file);
    file.emitters[0].particle_items[0].inherit_parent_velocity = true;
    let on = run(&file);
    assert!(off[1] > off[0]);
    assert_eq!(
        std::array::from_fn::<_, 3, _>(|i| on[i] - off[i]),
        [3., 4.5, 10.5]
    );
}

#[test]
fn ipbv_periodic_birth_uses_the_last_completed_transform_and_freezes_its_delta() {
    let mut f = fixture();
    f.emitters[0].create_interval = curve(&[(0, 1.)]);
    f.emitters[0].position.x = Some(curve(&[(0, 0.), (8, 8.)]));
    f.emitters[0].particle_items[0].inherit_parent_velocity = true;
    let mut p = VfxPlayback::new(client_color_runtime(&f).with_client_particle_constructor());
    assert!(p.fallback_reason().is_none(), "{:?}", p.fallback_reason());
    // Prepare reads the property cache from before the Time age writeback.
    // A two-frame input changes the next emitted velocity by 2, with no dt division.
    for d in [2., 1., 1., 1.] {
        step(&mut p, d);
    }
    let x = quads(&p)
        .into_iter()
        .map(|q| q.position[0])
        .collect::<Vec<_>>();
    assert_eq!(x, vec![0., 0., 6., 4., 4.]);
}

#[test]
fn nested_emitter_applies_the_parameter_cache_to_its_children() {
    let mut file = fixture();
    file.emitters[0].position = Default::default();
    let mut child = file.emitters[0].clone();
    child.particle_items[0].create_time = 1;
    child.particle_items[0].parent_influence_coord = 2;
    child.particle_items[0].parent_influence_color = 2;
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items.push(AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        parameter_link: 1,
        create_count: 1,
        create_probability: 100,
        create_time: 1,
        ..Default::default()
    });
    file.emitters.push(child);
    let mut source = AvfxParticle::default();
    source.scale.x = Some(curve(&[(0, 2.)]));
    source.position.x = Some(curve(&[(0, 7.)]));
    source.color.alpha = Some(curve(&[(0, 0.25)]));
    file.particles.push(source);
    let mut player = playback(&file);
    for _ in 0..2 {
        step(&mut player, 1.);
        let quads = quads(&player);
        assert_eq!(quads.len(), 1);
        assert_eq!(quads[0].position, [7., 0., 0.]);
        assert_eq!(quads[0].size[0] * quads[0].parent_basis[0][0], 1.);
        assert_eq!(quads[0].color[3], 0.25);
        player.reset();
    }
}

#[test]
fn staged_parameter_link_shares_animated_scale_position_and_alpha_across_a_batch() {
    let mut file = fixture();
    file.emitters[0].position = Default::default();
    let item = &mut file.emitters[0].particle_items[0];
    item.create_time = 1;
    item.create_count = 2;
    item.parameter_link = 1;
    let mut source = AvfxParticle {
        particle_type: Some(ParticleType::Parameter),
        ..Default::default()
    };
    source.scale.axis_connect = 1;
    source.scale.x = Some(curve(&[(0, 2.), (2, 4.)]));
    source.position.x = Some(curve(&[(0, 7.)]));
    source.color.alpha = Some(curve(&[(0, 0.5)]));
    file.particles.push(source);
    let mut player = playback(&file);
    for _ in 0..2 {
        for half_size in [1., 1.5] {
            step(&mut player, 1.);
            let draws = quads(&player);
            assert_eq!(draws.len(), 2);
            for draw in draws {
                assert_eq!(draw.position, [7., 0., 0.]);
                assert_eq!(draw.size, [half_size; 2]);
                assert_eq!(draw.color[3], 0.5);
            }
        }
        player.reset();
    }
}

#[test]
fn staged_nested_color_uses_cached_emitter_inheritance_and_birth_snapshot() {
    for emitter_mode in [0, 1, 2, 8] {
        for particle_mode in [0, 1, 2, 8] {
            let mut file = fixture();
            file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
            file.emitters[0].color.alpha = Some(curve(&[(0, 0.5), (4, 1.0)]));
            let mut child = file.emitters[0].clone();
            child.color.alpha = Some(curve(&[(0, 0.8)]));
            child.particle_items[0].create_time = 1;
            child.particle_items[0].parent_influence_color = particle_mode;
            file.emitters[0].particle_items.clear();
            file.emitters[0].emitter_items.push(AvfxEmitterItem {
                enabled: true,
                target_index: 1,
                parameter_link: -1,
                create_probability: 100,
                create_count: 1,
                create_time: 1,
                parent_influence_color: emitter_mode,
                ..Default::default()
            });
            file.emitters.push(child);
            file.particles[0].color.alpha = Some(curve(&[(0, 0.6)]));
            let mut value = playback(&file);
            for _ in 0..3 {
                step(&mut value, 2.0);
                let root_age = value
                    .state
                    .as_ref()
                    .unwrap()
                    .instances
                    .particles(0)
                    .next()
                    .unwrap()
                    .emitter_path[0]
                    .curve_age;
                let root_alpha = file.emitters[0]
                    .color
                    .alpha
                    .as_ref()
                    .unwrap()
                    .value_at(root_age, root_age, 1.0);
                let emitter_alpha = match emitter_mode {
                    1 => 0.5 * 0.8,
                    2 | 8 => root_alpha * 0.8,
                    _ => 0.8,
                };
                let expected = match particle_mode {
                    // Constructor snapshot precedes the child's first +70
                    // color composition. Do not recompute it at draw time.
                    1 => 0.8 * 0.6,
                    2 | 8 => emitter_alpha * 0.6,
                    _ => 0.6,
                };
                let samples = quads(&value);
                assert_eq!(samples.len(), 1);
                near(samples[0].color[3], expected);
            }
        }
    }
}

#[test]
fn particle_prewarm_keeps_inherited_cache_until_normal_time() {
    for skin in [false, true] {
        for mode in [0, 1, 2, 8] {
            let mut file = fixture();
            let color = |rgba: [f32; 4]| AvfxColorCurve {
                scale_rgb: Some(crate::parser::AvfxColorScaleRgb {
                    r: Some(curve(&[(0, rgba[0])])),
                    g: Some(curve(&[(0, rgba[1])])),
                    b: Some(curve(&[(0, rgba[2])])),
                }),
                alpha: Some(curve(&[(0, rgba[3])])),
                ..Default::default()
            };
            let parent = [0.5, 0.75, 1.5, 0.5];
            let local = [0.75, 0.5, 1.0, 0.6];
            file.emitters[0].color = color(parent);
            let item = &mut file.emitters[0].particle_items[0];
            item.create_time = 1;
            item.parent_influence_color = mode;
            item.start_frame = 4;
            item.start_frame_null_update = true;
            file.particles[0].color = color(local);
            if skin {
                file.particles[0].particle_type = Some(ParticleType::ModelSkin);
                file.particles[0].data =
                    AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin::default());
            }
            file.global.revised_color = [0.5, 1.25, 0.75];
            let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
            assert_eq!(value.fallback_reason(), None);
            let observed = |value: &VfxPlayback| {
                if skin {
                    let instances = value.model_skin_instances();
                    assert_eq!(instances.len(), 1);
                    instances[0].color
                } else {
                    let instances = quads(value);
                    assert_eq!(instances.len(), 1);
                    instances[0].color
                }
            };
            let expected = |prewarmed: bool| {
                std::array::from_fn::<_, 4, _>(|axis| {
                    let inherited = if mode == 0 { 1.0 } else { parent[axis] };
                    let cached = local[axis] * if prewarmed && skin { inherited } else { 1.0 };
                    cached
                        * inherited
                        * if axis < 3 {
                            file.global.revised_color[axis]
                        } else {
                            1.0
                        }
                })
            };
            let initial = observed(&value);
            assert_eq!(observed(&value), initial);
            for (actual, expected) in initial.into_iter().zip(expected(true)) {
                near(actual, expected);
            }
            // Even a zero-delta normal Time calls +f0 and replaces Col.
            step(&mut value, 0.0);
            for (actual, expected) in observed(&value).into_iter().zip(expected(false)) {
                near(actual, expected);
            }
        }
    }
}

#[test]
fn nested_hdr_color_and_prewarm_reach_quad_and_model_skin_once() {
    let mut file = fixture();
    let rgb = |value: [f32; 3]| AvfxCurve {
        keys: vec![AvfxCurveKey {
            time: 0,
            interpolation: 1,
            x: value[0],
            y: value[1],
            z: value[2],
        }],
        ..Default::default()
    };
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].color = AvfxColorCurve {
        rgb: Some(rgb([0.25, 0.5, 0.75])),
        brightness: Some(curve(&[(0, 2.0)])),
        alpha: Some(curve(&[(0, 0.5)])),
        ..Default::default()
    };
    let mut child = file.emitters[0].clone();
    child.color.rgb = Some(rgb([0.75, 0.5, 0.25]));
    child.color.alpha = Some(curve(&[(0, 0.8)]));
    child.particle_items[0].create_time = 1;
    child.particle_items[0].parent_influence_color = 2;
    child.particle_items.push(AvfxEmitterItem {
        target_index: 1,
        ..child.particle_items[0]
    });
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items.push(AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        parameter_link: -1,
        create_probability: 100,
        create_count: 1,
        create_time: 1,
        parent_influence_color: 2,
        start_frame: 4,
        start_frame_null_update: true,
        ..Default::default()
    });
    file.emitters.push(child);
    file.particles[0].color = AvfxColorCurve {
        rgb: Some(rgb([0.5, 0.75, 1.0])),
        alpha: Some(curve(&[(0, 0.6)])),
        ..Default::default()
    };
    let mut aura = file.particles[0].clone();
    aura.particle_type = Some(ParticleType::ModelSkin);
    aura.data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin::default());
    file.particles.push(aura);
    file.global.revised_color = [0.5, 1.25, 0.75];
    let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[1]);
    assert_eq!(value.fallback_reason(), None);
    for frames in [0.0, 1.0, 2.0] {
        step(&mut value, frames);
        let quad = quads(&value);
        let aura = value.model_skin_instances();
        assert_eq!((quad.len(), aura.len()), (1, 1));
        for color in [quad[0].color, aura[0].color] {
            for (actual, expected) in color.into_iter().zip([0.1875, 0.9375, 0.5625, 0.24]) {
                near(actual, expected);
            }
        }
    }
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
}

fn document_history_fixture(mode: i32) -> AvfxFile {
    let mut file = fixture();
    file.emitters[0].position.x = Some(curve(&[(0, 0.125)]));
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.emitters[0].particle_items[0].parent_influence_coord = mode;
    file.particles[0].position.x = Some(curve(&[(0, 0.25)]));
    file
}

fn document_history_hosts() -> [VfxBinderMatrix; 2] {
    [
        VfxBinderMatrix {
            basis: [[2.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 1.0]],
            position: [0.1, 0.2, 0.0],
        },
        VfxBinderMatrix {
            basis: [[0.0, 4.0, 0.0], [-2.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            position: [0.7, -0.3, 0.0],
        },
    ]
}

fn dynamic_linear_fixture(mode: i32) -> AvfxFile {
    let mut file = document_history_fixture(mode);
    file.timelines[0].items[0].binder_index = 0;
    let property = |id| AvfxBinderProperties {
        bind_target_point_type: 3,
        bind_point_id: id,
        coord_update_frame: -1,
        ..Default::default()
    };
    file.binders.push(AvfxBinder {
        binder_type: 1,
        bind_point_id: 4,
        life: -1,
        transform_scale: 255,
        following_target_orientation: true,
        vfx_scale_bias: 1.0,
        properties_start: Some(property(4)),
        properties_goal: Some(property(7)),
        data: Some(AvfxBinderData {
            carry_over_factor: Some(curve(&[(0, 0.5)])),
            ..Default::default()
        }),
        ..Default::default()
    });
    file
}

fn dynamic_linear_targets(moved: bool) -> Vec<VfxBinderTargetSnapshot> {
    let basis = if moved {
        [[0.0, 3.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]
    } else {
        [[2.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
    };
    [4, 7]
        .into_iter()
        .enumerate()
        .map(|(endpoint, id)| VfxBinderTargetSnapshot {
            id,
            matrix: VfxBinderMatrix {
                basis,
                position: [
                    if moved { 4.0 } else { 0.0 } + endpoint as f32 * 2.0,
                    if moved { -1.0 } else { 0.0 },
                    0.0,
                ],
            },
        })
        .collect()
}

fn dynamic_point_fixture(mode: i32) -> AvfxFile {
    let mut file = dynamic_linear_fixture(mode);
    file.binders[0].binder_type = 0;
    file.binders[0].properties_goal = None;
    file.binders[0].data = Some(AvfxBinderData {
        spring_strength: Some(curve(&[(0, 1.0)])),
        ..Default::default()
    });
    file
}

#[test]
fn character_named_point_uses_a_numeric_element_when_bpid_is_nonzero() {
    for id in [0, 16] {
        let mut file = dynamic_point_fixture(0);
        file.emitters[0].position = Default::default();
        file.particles[0].position = Default::default();
        file.binders[0].bind_point_id = id;
        let point = file.binders[0].properties_start.as_mut().unwrap();
        point.binder_name = "n_root".into();
        point.bind_point_id = id;
        let source = VfxBinderTargetSnapshot {
            id: id as u32,
            matrix: VfxBinderMatrix {
                position: [1., 2., 3.],
                ..VfxBinderMatrix::IDENTITY
            },
        };
        let runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&[source])
            .unwrap()
            .with_binder_listener(VfxBinderListener::Character)
            .unwrap();
        let playback = VfxPlayback::new(runtime);
        if id == 0 {
            assert!(
                playback
                    .fallback_reason()
                    .unwrap()
                    .contains("requires Character bone \"n_root\" by name")
            );
        } else {
            assert_eq!(playback.fallback_reason(), None);
            assert_eq!(quads(&playback)[0].position, source.matrix.position);
        }
    }
}

#[test]
fn object_binder_source_is_independent_of_element_zero_and_legacy_points() {
    use super::super::VfxBinderObjectSnapshot;
    let mut file = dynamic_point_fixture(2);
    file.binders[0].bind_point_id = 0;
    let properties = file.binders[0].properties_start.as_mut().unwrap();
    properties.bind_target_point_type = 0;
    properties.bind_point_id = 65535;
    properties.bct = -1;
    let object = VfxBinderObjectSnapshot {
        logical_position: None,
        position: [3.0, -2.0, 1.0],
        quaternion: [0.0, 0.0, 0.6, 0.8],
        scale: [2.0, 3.0, 4.0],
    };
    let conflicting = [VfxBinderTargetSnapshot {
        id: 0,
        matrix: VfxBinderMatrix {
            position: [100.0, 200.0, 300.0],
            ..VfxBinderMatrix::IDENTITY
        },
    }];
    let source = VfxRuntime::new(&file)
        .with_binder_target_snapshot(&conflicting)
        .unwrap();
    assert!(VfxPlayback::new(source.clone()).fallback_reason().is_some());
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_some()
    );
    let mut value = VfxPlayback::new(source.with_binder_object_snapshot(object).unwrap());
    let independent = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_object_snapshot(object)
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(independent.fallback_reason(), None);
    assert_eq!(quads(&value), quads(&independent));
    assert_eq!(
        value.state.as_ref().unwrap().roots[0].base.position,
        object.position
    );
    let before = quads(&value);
    let moved = VfxBinderObjectSnapshot {
        position: [6.0, 2.0, -1.0],
        ..object
    };
    value
        .advance_with(
            0.125,
            VfxFrameInputs::default().sources(Some(&[]), Some(moved)),
        )
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    assert_ne!(quads(&value), before);
    assert_eq!(
        value.state.as_ref().unwrap().roots[0].base.position,
        moved.position
    );
    // BTPT=3 does not borrow the object when its ElementId is missing.
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .bind_target_point_type = 3;
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .bind_point_id = 0;
    file.binders[0].properties_start.as_mut().unwrap().bct = 0;
    let missing = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_object_snapshot(object)
            .unwrap(),
    );
    assert_eq!(missing.fallback_reason(), None);
    assert!(quads(&missing).is_empty());
}

#[test]
fn mixed_linear_object_and_element_endpoints_update_atomically() {
    use super::super::VfxBinderObjectSnapshot;
    let mut file = dynamic_linear_fixture(2);
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .bind_target_point_type = 0;
    let object = VfxBinderObjectSnapshot::IDENTITY;
    let targets = dynamic_linear_targets(false);
    let make = |object, targets: &[VfxBinderTargetSnapshot]| {
        VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_binder_target_snapshot(targets)
                .unwrap()
                .with_binder_object_snapshot(object)
                .unwrap(),
        )
    };
    let mut value = make(object, &targets);
    assert_eq!(value.fallback_reason(), None);
    let moved = VfxBinderObjectSnapshot {
        position: [1.0, -1.0, 0.0],
        ..object
    };
    let moved_targets = dynamic_linear_targets(true);
    value
        .advance_with(
            0.125,
            VfxFrameInputs::default().sources(Some(&moved_targets), Some(moved)),
        )
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(
        value.state.as_ref().unwrap().roots[0].base.position,
        [3.5, -1.0, 0.0]
    );
    let before = quads(&value);
    let mut invalid = moved;
    invalid.quaternion[0] = 1e20; // finite fields, nonfinite resulting matrix
    for (seconds, object, targets) in [
        (0.25, invalid, targets.clone()),
        (f32::NAN, object, targets.clone()),
        (0.25, object, vec![targets[0], targets[0]]),
    ] {
        assert!(
            value
                .advance_with(
                    seconds,
                    VfxFrameInputs::default().sources(Some(&targets), Some(object))
                )
                .is_err()
        );
        assert!(!value.update_to_with(
            seconds,
            VfxFrameInputs::default().sources(Some(&targets), Some(object))
        ));
        assert_eq!(quads(&value), before);
        assert_eq!(value.runtime.binder_object, Some(moved));
        assert_eq!(
            value.runtime.binder_targets.as_deref(),
            Some(moved_targets.as_slice())
        );
        assert_eq!(value.seconds, 0.125);
    }
    assert!(value.update_to_with(
        0.0,
        VfxFrameInputs::default().sources(Some(&targets), Some(object))
    ));
    assert_eq!(quads(&value), quads(&make(object, &targets)));
}

#[test]
fn object_point_delayed_birth_and_preview_zero_delta_keep_history() {
    use super::super::VfxBinderObjectSnapshot;
    for coord in 0..=3 {
        let mut file = dynamic_point_fixture(coord);
        file.binders[0]
            .properties_start
            .as_mut()
            .unwrap()
            .bind_target_point_type = 0;
        file.binders[0]
            .properties_start
            .as_mut()
            .unwrap()
            .generate_delay = 2;
        file.binders[0].life = 20;
        let object = VfxBinderObjectSnapshot::IDENTITY;
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_binder_object_snapshot(object)
                .unwrap(),
        );
        assert_eq!(value.fallback_reason(), None);
        assert!(quads(&value).is_empty());
        let moved = VfxBinderObjectSnapshot {
            position: [3.0, 1.0, 0.0],
            ..object
        };
        value
            .advance_with(
                3.0 / 30.0,
                VfxFrameInputs::default().sources(None, Some(moved)),
            )
            .unwrap();
        assert_eq!(value.fallback_reason(), None);
        assert_eq!(quads(&value).len(), 1);
        let first = quads(&value);
        let current = VfxBinderObjectSnapshot {
            position: [6.0, 2.0, 0.0],
            ..object
        };
        assert!(
            value.update_to_with(
                3.0 / 30.0,
                VfxFrameInputs::default()
                    .sources(None, Some(current))
                    .scene()
            )
        );
        assert_eq!(value.fallback_reason(), None);
        assert_eq!(quads(&value).len(), 1);
        if coord == 3 {
            assert_eq!(quads(&value), first);
        }
        if coord == 2 {
            assert_ne!(quads(&value)[0].position, first[0].position);
        }
        let state = quads(&value);
        assert!(
            value.update_to_with(
                3.0 / 30.0,
                VfxFrameInputs::default()
                    .sources(None, Some(current))
                    .scene()
            )
        );
        assert_eq!(quads(&value), state);
    }
}

fn dynamic_linear_playback(file: &AvfxFile) -> VfxPlayback {
    let value = VfxPlayback::new(
        VfxRuntime::new(file)
            .with_binder_target_snapshot(&dynamic_linear_targets(false))
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    value
}

fn shared_timeline_fixture(mode: i32) -> AvfxFile {
    let mut file = binder_factory_fixture(true, -1, 0, 12);
    file.timelines[0].binder_index = 0;
    file.timelines[0].items[0].binder_index = -1;
    file.emitters[0].particle_items[0].parent_influence_coord = mode;
    file.particles[0].life.value = 30.0;
    file
}

fn point_targets(x: f32) -> Vec<VfxBinderTargetSnapshot> {
    vec![VfxBinderTargetSnapshot {
        id: 4,
        matrix: VfxBinderMatrix {
            position: [x, 0.0, 0.0],
            ..VfxBinderMatrix::IDENTITY
        },
    }]
}

#[test]
fn shared_timeline_loop_wraps_once_per_input_and_keeps_old_item_tails() {
    let mut file = shared_timeline_fixture(3);
    file.timelines[0].loop_start = 2;
    file.timelines[0].loop_end = 5;
    let mut late = file.timelines[0].items[0];
    late.start_time = 3;
    file.timelines[0].items.push(late);
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(0.0))
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    assert!(
        value.state.as_ref().unwrap().loops.is_empty(),
        "shared loops do not split an input into fake updates"
    );
    step(&mut value, 0.0);
    let first_id = value.state.as_ref().unwrap().instances.root_id(0);
    value
        .advance_with(
            8.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(4.0)),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    let timeline = state.timeline_parents[0].child.unwrap();
    assert_eq!(timeline.clock.local_age, 2.0);
    assert_eq!(timeline.clock.total_age, 8.0);
    assert_eq!(timeline.loop_generation(), 2);
    assert_eq!(
        state.roots.len(),
        2,
        "missed loops do not replay intermediate Item births"
    );
    assert_eq!(state.instances.root_id(0), first_id);
    assert_ne!(state.instances.root_id(1), first_id);
    assert_eq!(state.instances.particles(0).next().unwrap().age, 8.0);
    assert_eq!(state.instances.particles(1).next().unwrap().age, 0.0);
    assert_eq!(state.instances.curve_ages(1).local, 2.0);
    assert_eq!(
        quads(&value)
            .iter()
            .map(|q| q.position[0])
            .collect::<Vec<_>>(),
        [0.0, 4.0]
    );
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(6.0)),
        )
        .unwrap();
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 3);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(8.0)),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 4);
    assert_eq!(
        state.timeline_parents[0].child.unwrap().loop_generation(),
        3
    );
    assert_eq!(
        state.timeline_parents[0]
            .child
            .unwrap()
            .registered_children(),
        4
    );
    assert_eq!(
        quads(&value)
            .iter()
            .map(|q| q.position[0])
            .collect::<Vec<_>>(),
        [0.0, 4.0, 6.0, 8.0]
    );
}

#[test]
fn shared_timeline_loop_releases_dead_items_and_preserves_one_parent_over_many_cycles() {
    let mut file = shared_timeline_fixture(2);
    file.timelines[0].loop_start = 0;
    file.timelines[0].loop_end = 2;
    file.timelines[0].items[0].end_time = 1;
    file.particles[0].life.value = 1.0;
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(0.0))
            .unwrap(),
    );
    step(&mut value, 0.0);
    for _ in 0..600 {
        step(&mut value, 1.0);
        let state = value.state.as_ref().unwrap();
        assert_eq!(state.timeline_parents.len(), 1);
        assert_eq!(
            state.timeline_parents[0]
                .point
                .as_ref()
                .unwrap()
                .instance
                .lifecycle
                .registered_children(),
            1
        );
        assert!(state.roots.len() <= 3, "empty tails must release slots");
    }
    let timeline = value.state.as_ref().unwrap().timeline_parents[0]
        .child
        .unwrap();
    assert_eq!(timeline.loop_generation(), 300);
    assert_eq!(timeline.clock.total_age, 600.0);
    assert_eq!(timeline.clock.local_age, 0.0);
    assert!(!timeline.retired());
}

#[test]
fn shared_timeline_loop_keeps_retired_inner_tails_and_creates_new_binders() {
    let mut file = shared_timeline_fixture(2);
    file.timelines[0].loop_start = 0;
    file.timelines[0].loop_end = 2;
    let mut inner = file.binders[0].clone();
    inner.life = 1;
    file.binders.push(inner);
    file.timelines[0].items[0].binder_index = 1;
    let mut other = file.timelines[0].clone();
    other.loop_end = 0;
    other.items[0].binder_index = -1;
    file.timelines.push(other);
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(2.0))
            .unwrap(),
    );
    step(&mut value, 0.0);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(4.0)),
        )
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 3);
    assert!(binder_lifecycle(&state.roots[0]).retired());
    assert_eq!(binder_lifecycle(&state.roots[2]).clock.local_age, 0.0);
    assert!(!binder_lifecycle(&state.roots[2]).retired());
    assert_eq!(
        quads(&value)
            .iter()
            .map(|q| q.position[0])
            .collect::<Vec<_>>(),
        [2.0, 4.0, 4.0]
    );
}

#[test]
fn shared_timeline_inner_linear_uses_its_own_endpoints_and_birth_clock() {
    for binder_type in [1, 4] {
        for mode in [2, 3] {
            let mut file = shared_timeline_fixture(mode);
            let mut inner = dynamic_linear_fixture(mode).binders[0].clone();
            inner.binder_type = binder_type;
            inner.bind_point_id = 7;
            inner.properties_start.as_mut().unwrap().bind_point_id = 7;
            inner.properties_goal.as_mut().unwrap().bind_point_id = 9;
            // Ordinary Linear ignores Point's authored GenD.
            inner.properties_start.as_mut().unwrap().generate_delay = 9;
            file.binders.push(inner);
            file.timelines[0].items[0].binder_index = 1;
            file.timelines[0].items[0].start_time = 2;
            let targets = |left, right| {
                let mut targets = point_targets(100.0);
                for (id, x) in [(7, left), (9, right)] {
                    targets.push(VfxBinderTargetSnapshot {
                        id,
                        matrix: VfxBinderMatrix {
                            position: [x, 0.0, 0.0],
                            ..VfxBinderMatrix::IDENTITY
                        },
                    });
                }
                targets
            };
            let mut value = VfxPlayback::new(
                VfxRuntime::new(&file)
                    .with_binder_target_snapshot(&targets(0.0, 2.0))
                    .unwrap(),
            );
            assert_eq!(value.fallback_reason(), None);
            assert!(
                value.state.as_ref().unwrap().roots.is_empty(),
                "no Item slot allocated before dispatch"
            );
            value
                .advance_with(
                    3.0 / 30.0,
                    VfxFrameInputs::default().targets(&targets(2.0, 6.0)),
                )
                .unwrap();
            assert_eq!(value.fallback_reason(), None);
            let root = &value.state.as_ref().unwrap().roots[0];
            assert_eq!(
                root.linear_binder
                    .as_ref()
                    .unwrap()
                    .instance
                    .lifecycle
                    .clock
                    .local_age,
                1.0
            );
            assert_eq!(quads(&value)[0].position, [4.0, 0.0, 0.0]);
            value
                .advance_with(
                    1.0 / 30.0,
                    VfxFrameInputs::default().targets(&targets(4.0, 10.0)),
                )
                .unwrap();
            assert_eq!(
                quads(&value)[0].position,
                [if mode == 2 { 7.0 } else { 4.0 }, 0.0, 0.0]
            );
            assert_eq!(
                value.state.as_ref().unwrap().roots[0]
                    .linear_binder
                    .as_ref()
                    .unwrap()
                    .instance
                    .lifecycle
                    .clock
                    .local_age,
                2.0
            );
        }
    }
}

#[test]
fn shared_timeline_inner_binder_time_controls_delay_retirement_and_live_tails() {
    for point in [false, true] {
        let mut file = shared_timeline_fixture(2);
        let mut inner = if point {
            dynamic_point_fixture(2)
        } else {
            dynamic_linear_fixture(2)
        }
        .binders
        .remove(0);
        inner.life = 3;
        inner.properties_start.as_mut().unwrap().generate_delay = 1;
        file.binders.push(inner);
        file.timelines[0].items[0].binder_index = 1;
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_binder_target_snapshot(&dynamic_linear_targets(false))
                .unwrap(),
        );
        step(&mut value, 0.0);
        assert_eq!(
            quads(&value).is_empty(),
            point,
            "Point GenD is separate from normal Linear"
        );
        step(&mut value, 2.0);
        assert_eq!(value.fallback_reason(), None);
        assert_eq!(quads(&value).len(), 1);
        let state = value.state.as_ref().unwrap();
        let life = binder_lifecycle(&state.roots[0]);
        assert_eq!(life.clock.local_age, if point { 1.0 } else { 2.0 });
        assert_eq!(
            state.instances.particles(0).next().unwrap().age,
            if point { 0.0 } else { 2.0 }
        );
        step(&mut value, if point { 2.0 } else { 1.0 });
        assert!(
            !binder_lifecycle(&value.state.as_ref().unwrap().roots[0]).retired(),
            "strict life equality"
        );
        let frozen = quads(&value)[0].position;
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        assert!(binder_lifecycle(&value.state.as_ref().unwrap().roots[0]).retired());
        assert_eq!(
            quads(&value)[0].position,
            frozen,
            "retired inner Binder freezes while emitter tail advances"
        );
        assert!(
            value
                .state
                .as_ref()
                .unwrap()
                .instances
                .particles(0)
                .next()
                .unwrap()
                .age
                > 0.0
        );
    }
}

#[test]
fn shared_timeline_scheduler_delay_and_seek_use_current_provider() {
    let mut file = shared_timeline_fixture(3);
    file.binders[0].life = 20;
    file.schedulers.push(AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            timeline_index: 0,
            start_time: 2,
        }],
        ..Default::default()
    });
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .generate_delay = 1;
    file.timelines[0].items[0].start_time = 2;
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(0.0))
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    assert!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .point
            .is_none()
    );
    value
        .advance_with(
            3.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(4.0)),
        )
        .unwrap();
    assert!(quads(&value).is_empty());
    assert!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .is_none(),
        "new Point misses this input's Time, so GenD has not advanced"
    );
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(8.0)),
        )
        .unwrap();
    assert!(quads(&value).is_empty());
    assert_eq!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .unwrap()
            .clock
            .local_age,
        1.0
    );
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(10.0)),
        )
        .unwrap();
    assert_eq!(quads(&value)[0].position, [10.0, 0.0, 0.0]);
    assert!(value.update_to_with(
        5.0 / 30.0,
        VfxFrameInputs::default().targets(&point_targets(12.0))
    ));
    assert!(
        quads(&value).is_empty(),
        "seek rebuilds delayed child with current input"
    );
    assert!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .is_none()
    );
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(14.0)),
        )
        .unwrap();
    assert!(quads(&value).is_empty());
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(16.0)),
        )
        .unwrap();
    assert_eq!(quads(&value)[0].position, [16.0, 0.0, 0.0]);
}

#[test]
fn shared_timeline_finite_clock_keeps_live_emitter_tails_and_parent_queries() {
    let mut file = shared_timeline_fixture(2);
    file.timelines[0].items[0].end_time = 1;
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(2.0))
            .unwrap(),
    );
    step(&mut value, 0.0);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(8.0)),
        )
        .unwrap();
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    let timeline = parent.child.unwrap();
    assert!(timeline.retired());
    assert_eq!(timeline.clock.local_age, 1.0);
    assert_eq!(timeline.registered_children(), 1);
    assert!(!parent.point.as_ref().unwrap().instance.lifecycle.retired());
    assert_eq!(quads(&value)[0].position, [8.0, 0.0, 0.0]);
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(10.0)),
        )
        .unwrap();
    assert_eq!(quads(&value)[0].position, [10.0, 0.0, 0.0]);
    assert_eq!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .unwrap()
            .clock
            .local_age,
        1.0
    );
    step(&mut value, 31.0);
    assert!(quads(&value).is_empty());
    // A just-dead particle remains linked until Time; then its empty
    // retired emitter is removed by its parent's following Time pass.
    assert_eq!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .unwrap()
            .registered_children(),
        1
    );
    step(&mut value, 0.0);
    step(&mut value, 0.0);
    assert_eq!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .unwrap()
            .registered_children(),
        0
    );
    step(&mut value, 0.0);
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    assert!(parent.child.is_none());
    assert!(parent.point.as_ref().unwrap().instance.lifecycle.retired());
}

#[test]
fn shared_timeline_disabled_items_extend_life_without_emitter_slots() {
    let mut file = shared_timeline_fixture(2);
    file.timelines[0].items[0].enabled = false;
    file.timelines[0].items[0].end_time = 10;
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(2.0))
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    assert!(value.state.as_ref().unwrap().roots.is_empty());
    value
        .advance_with(
            10.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(8.0)),
        )
        .unwrap();
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    assert_eq!(parent.child.unwrap().clock.nominal_life, 10.0);
    assert!(!parent.child.unwrap().retired(), "life equality is live");
    assert_eq!(parent.base.position, [8.0, 0.0, 0.0]);
    step(&mut value, 1.0);
    assert!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .unwrap()
            .retired()
    );
    step(&mut value, 0.0);
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    assert!(parent.child.is_none());
    assert!(parent.point.as_ref().unwrap().instance.lifecycle.retired());
    assert!(quads(&value).is_empty());
}

fn target_object_source(position: f32) -> super::super::VfxBinderTargetObjectSnapshot {
    super::super::VfxBinderTargetObjectSnapshot {
        object: Some(super::super::VfxBinderObjectSnapshot {
            position: [position, 0.0, 0.0],
            ..super::super::VfxBinderObjectSnapshot::IDENTITY
        }),
        targets: vec![VfxBinderTargetSnapshot {
            id: 4,
            matrix: VfxBinderMatrix {
                position: [position, 0.0, 0.0],
                ..VfxBinderMatrix::IDENTITY
            },
        }],
        vfx_scale: 1.0,
    }
}

fn point_target_file(delay: i32) -> AvfxFile {
    let mut file = shared_timeline_fixture(2);
    file.schedulers = vec![AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 0,
        }],
        ..Default::default()
    }];
    file.binders[0].life = 30;
    file.timelines[0].binder_index = 0;
    file.timelines[0].items[0].binder_index = -1;
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .bind_point_type = 1;
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .generate_delay = delay;
    file
}

fn point_target_playback(
    file: &AvfxFile,
    sources: &[super::super::VfxBinderTargetObjectSnapshot],
) -> VfxPlayback {
    let value = VfxPlayback::new(
        VfxRuntime::new(file)
            .with_binder_target_snapshot(&[VfxBinderTargetSnapshot {
                id: 4,
                matrix: VfxBinderMatrix {
                    position: [100.0, 0.0, 0.0],
                    ..VfxBinderMatrix::IDENTITY
                },
            }])
            .unwrap()
            .with_binder_target_objects(sources)
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    value
}

fn point_item_file(delay: i32) -> AvfxFile {
    let mut file = point_target_file(delay);
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].binder_index = 0;
    file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 1.0)]));
    file
}

fn linear_item_file(start: i32, goal: i32, delay: i32) -> AvfxFile {
    let mut file = dynamic_linear_fixture(2);
    file.binders[0].life = 30;
    file.schedulers = vec![AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 0,
        }],
        ..Default::default()
    }];
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .bind_point_type = start;
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .generate_delay = delay;
    file.binders[0]
        .properties_goal
        .as_mut()
        .unwrap()
        .bind_point_type = goal;
    file.binders[0]
        .properties_goal
        .as_mut()
        .unwrap()
        .generate_delay = 91;
    file.emitters[0].position = Default::default();
    file.particles[0].position = Default::default();
    file
}

fn linear_target_source(x: f32) -> super::super::VfxBinderTargetObjectSnapshot {
    let mut source = target_object_source(x);
    let mut goal = source.targets[0];
    goal.id = 7;
    goal.matrix.position[0] += 3.0;
    source.targets.push(goal);
    source
}

fn linear_target_playback(
    file: &AvfxFile,
    sources: &[super::super::VfxBinderTargetObjectSnapshot],
) -> VfxPlayback {
    let value = VfxPlayback::new(
        VfxRuntime::new(file)
            .with_binder_target_snapshot(&linear_target_source(100.0).targets)
            .unwrap()
            .with_binder_target_objects(sources)
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    value
}

fn linear_scheduler_file(start: i32, goal: i32, delay: i32) -> AvfxFile {
    let mut file = linear_item_file(start, goal, delay);
    file.timelines[0].binder_index = 0;
    file.timelines[0].items[0].binder_index = -1;
    file
}

fn spline_factory_file(owner: u64, start: i32, goal: i32, delay: i32, mask: u64) -> AvfxFile {
    let mut file = if owner == 0 {
        linear_item_file(start, goal, delay)
    } else {
        linear_scheduler_file(start, goal, delay)
    };
    let binder = &mut file.binders[0];
    binder.binder_type = 2;
    binder.life = -1;
    binder.transform_scale = 0;
    binder.following_target_orientation = false;
    binder.vfx_scale_bias = 0.0;
    binder.properties_1 = Some(AvfxBinderProperties {
        ring_enabled: mask & 1 != 0,
        ring_position: [0.125, -0.25, 0.3],
        ring_radius: 2.0,
        ring_progress_time: 1,
        ..Default::default()
    });
    binder.properties_2 = Some(AvfxBinderProperties {
        ring_enabled: mask & 2 != 0,
        ring_position: [-0.375, 0.5, 0.7],
        ring_radius: 1.25,
        ring_progress_time: 3,
        ..Default::default()
    });
    file
}

fn spline_playback(
    file: &AvfxFile,
    sources: &[super::super::VfxBinderTargetObjectSnapshot],
) -> VfxPlayback {
    VfxPlayback::new(
        VfxRuntime::new(file)
            .with_binder_target_snapshot(&linear_target_source(100.0).targets)
            .unwrap()
            .with_binder_target_objects(sources)
            .unwrap()
            .with_client_binder_random_state(
                super::super::VfxClientRandomState::from_words([
                    123456792, 362436069, 521288629, 88675123,
                ]),
                super::super::VfxClientTrigMode::Sse2,
            ),
    )
}

fn spline_curve_factory_file(
    owner: u64,
    scenario: u32,
    start: i32,
    goal: i32,
    delay: i32,
) -> AvfxFile {
    let mut file = spline_factory_file(owner, start, goal, delay, (scenario & 3) as u64);
    let mut binder = super::super::binder_curves::tests::binder(scenario, start, goal, delay);
    binder.bind_point_id = 4;
    for (point, id) in [
        (&mut binder.properties_start, 4),
        (&mut binder.properties_goal, 7),
    ] {
        let point = point.as_mut().unwrap();
        point.bind_target_point_type = 3;
        point.bind_point_id = id;
    }
    file.binders[0] = binder;
    file.timelines[0].items[0].end_time = 30;
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items.clear();
    file
}

fn spline_curve_runtime(
    file: &AvfxFile,
    sources: &[super::super::VfxBinderTargetObjectSnapshot],
    empty_mode: u32,
) -> VfxRuntime {
    VfxRuntime::new(file)
        .with_binder_target_snapshot(&linear_target_source(100.0).targets)
        .unwrap()
        .with_binder_target_objects(sources)
        .unwrap()
        .with_client_binder_random_state(
            super::super::VfxClientRandomState::from_words([1, 2, 3, 4]),
            super::super::VfxClientTrigMode::Sse2,
        )
        .with_client_binder_curve_defaults(super::super::VfxClientBinderCurveDefaults {
            empty_scalar_random_type: empty_mode,
            vector_random_fallback: [0.75; 3],
        })
}

#[test]
fn spline_client_curves_share_lazy_cache_and_reset_independent_runtime_clones() {
    let file = spline_curve_factory_file(0, 17, 0, 1, 0);
    let runtime = spline_curve_runtime(
        &file,
        &[linear_target_source(0.0), linear_target_source(10.0)],
        4,
    );
    let mut value = VfxPlayback::new(runtime.clone());
    let mut independent = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    let seed = value.client_binder_random_state().unwrap();
    assert_eq!(
        value
            .runtime
            .client_binder_curves
            .as_ref()
            .unwrap()
            .dispatch_code(0),
        0
    );
    step(&mut value, 0.0);
    let mut expected = seed;
    // Two owners, four control draws each; only the first lazy empty COF
    // random descriptor evaluates Always. Later owners share cached Main.
    for _ in 0..9 {
        expected.next_u16();
    }
    assert_eq!(value.client_binder_random_state(), Some(expected));
    assert_eq!(
        value
            .runtime
            .client_binder_curves
            .as_ref()
            .unwrap()
            .dispatch_code(0),
        1
    );
    assert_eq!(independent.client_binder_random_state(), Some(seed));
    assert_eq!(
        independent
            .runtime
            .client_binder_curves
            .as_ref()
            .unwrap()
            .dispatch_code(0),
        0
    );
    step(&mut independent, 0.0);
    assert_eq!(independent.client_binder_random_state(), Some(expected));
    step(&mut value, 0.0);
    assert_eq!(value.client_binder_random_state(), Some(expected));
    value.reset();
    step(&mut value, 0.0);
    assert_eq!(value.client_binder_random_state(), Some(expected));
}

#[test]
fn spline_client_first_construction_precedes_delayed_initialization_and_queries() {
    let file = spline_curve_factory_file(1, 16, 0, 1, 2);
    let mut runtime = spline_curve_runtime(
        &file,
        &[linear_target_source(0.0), linear_target_source(10.0)],
        0,
    );
    runtime.binder_targets = Some(Vec::new());
    let seed = runtime.client_binder_random_state().unwrap();
    let mut value = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    let mut expected = seed;
    // Both constructors draw seven First bytes even when querying fails
    // or positive delay bypasses initialization. No control draws yet.
    for _ in 0..14 {
        expected.next_u16();
    }
    assert_eq!(value.client_binder_random_state(), Some(expected));
    let before = value.state.as_ref().unwrap().timeline_parents[1]
        .spline
        .as_ref()
        .unwrap()
        .curves
        .unwrap()
        .first_percentages();
    step(&mut value, 0.0);
    assert_eq!(value.client_binder_random_state(), Some(expected));
    value.runtime.binder_targets = Some(linear_target_source(100.0).targets);
    step(&mut value, 2.0);
    for _ in 0..4 {
        expected.next_u16();
    }
    assert_eq!(value.client_binder_random_state(), Some(expected));
    let after = value.state.as_ref().unwrap().timeline_parents[1]
        .spline
        .as_ref()
        .unwrap();
    assert!(after.instance.initialized);
    assert_eq!(after.curves.unwrap().first_percentages(), before);
}

#[test]
fn spline_client_document_rest_preserves_compiled_cache_and_reset_replays_lazy_draw() {
    let mut file = spline_curve_factory_file(1, 17, 0, 0, 0);
    file.timelines[0].clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::Reset),
        raw_ints: Some([0; 4]),
        raw_floats: Some([0.0, -1.0, -1.0, -1.0]),
        ..Default::default()
    });
    let mut rest = file.timelines[0].items[0];
    rest.emitter_index = -1;
    rest.binder_index = -1;
    rest.clip_index = 0;
    rest.start_time = 1;
    file.timelines[0].items.push(rest);
    let mut value = VfxPlayback::new(spline_curve_runtime(&file, &[], 4));
    assert_eq!(value.fallback_reason(), None);
    let first = value.client_binder_random_state().unwrap();
    step(&mut value, 1.0);
    assert!(value.state.as_ref().unwrap().document_reset_pending);
    step(&mut value, 0.0);
    assert_eq!(value.document_generation(), Some(1));
    let mut expected = first;
    for _ in 0..4 {
        expected.next_u16();
    }
    assert_eq!(value.client_binder_random_state(), Some(expected));
    assert_eq!(
        value
            .runtime
            .client_binder_curves
            .as_ref()
            .unwrap()
            .dispatch_code(0),
        1
    );
    value.reset();
    assert_eq!(value.client_binder_random_state(), Some(first));
}

#[test]
fn spline_authored_connected_axes_copy_fallback_and_consume_overwritten_draws() {
    let mut file = spline_curve_factory_file(1, 16, 0, 0, 0);
    let position = &mut file.binders[0].properties_start.as_mut().unwrap().position;
    position.x = None;
    position.axis_connect = 17;
    position.axis_connect_random = 1;
    let mut amplitude = position.y.clone().unwrap();
    amplitude.random_type = 4;
    amplitude.keys[0].z = 1.0;
    position.random_y = Some(amplitude.clone());
    position.random_z = Some(amplitude);
    let runtime = spline_curve_runtime(&file, &[], 0);
    let mut expected = runtime.client_binder_random_state().unwrap();
    // Five First draws, four controls, and two Always axes read twice.
    for _ in 0..13 {
        expected.next_u16();
    }
    let mut value = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(value.client_binder_random_state(), Some(expected));
    let common = value.state.as_ref().unwrap().timeline_parents[0]
        .spline
        .as_ref()
        .unwrap()
        .instance
        .state
        .common;
    assert_eq!(common.start_property_world, [100.75, 0.75, 0.75]);
    step(&mut value, 0.0);
    for _ in 0..4 {
        expected.next_u16();
    }
    assert_eq!(value.client_binder_random_state(), Some(expected));
}

#[test]
fn spline_authored_single_zero_always_axes_skip_all_vector_evaluation_draws() {
    let mut file = spline_curve_factory_file(1, 16, 0, 0, 0);
    let position = &mut file.binders[0].properties_start.as_mut().unwrap().position;
    let mut zero = position.x.clone().unwrap();
    zero.random_type = 4;
    zero.keys[0].z = -0.0;
    position.random_x = Some(zero.clone());
    position.random_y = Some(zero.clone());
    position.random_z = Some(zero);
    let runtime = spline_curve_runtime(&file, &[], 0);
    let mut expected = runtime.client_binder_random_state().unwrap();
    // Goal's three empty descriptors and COF First, then four controls.
    // Authored zero-valued Always axes remain constructed without draws.
    for _ in 0..8 {
        expected.next_u16();
    }
    let mut value = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(value.client_binder_random_state(), Some(expected));
    for delta in [0.0, 0.5, 0.0] {
        step(&mut value, delta);
    }
    assert_eq!(value.client_binder_random_state(), Some(expected));
}

#[test]
fn spline_connected_animation_keeps_original_key_clocks_and_first_state() {
    let mut file = spline_curve_factory_file(1, 16, 0, 0, 0);
    let animated = |slot: usize| {
        let weights = [0.0, 0.1, 1.0, 9.0, -0.33333334];
        let values = [-0.375, -0.25, -0.125, 0.0, 0.125, 0.25, 0.5];
        AvfxCurve {
            pre_behavior: ((16 + slot * 2) % 3) as u32,
            post_behavior: ((16 + slot) % 3) as u32,
            keys: [0, 1, 3, 8]
                .into_iter()
                .enumerate()
                .map(|(i, time)| AvfxCurveKey {
                    time,
                    interpolation: ((16 + slot * 2 + i) % 3) as u16,
                    x: weights[(16 + i) % 5],
                    y: weights[(slot * 2 + i) % 5],
                    z: values[slot] + [0.0, 0.125, -0.1875, 0.0625][i],
                })
                .collect(),
            ..Default::default()
        }
    };
    let binder = &mut file.binders[0];
    for (endpoint, p) in [
        binder.properties_start.as_mut().unwrap(),
        binder.properties_goal.as_mut().unwrap(),
    ]
    .into_iter()
    .enumerate()
    {
        p.position.x = Some(animated(endpoint * 3));
        p.position.y = Some(animated(endpoint * 3 + 1));
        p.position.z = Some(animated(endpoint * 3 + 2));
        p.position.axis_connect = [22, 25][endpoint];
        p.position.axis_connect_random = [40, 37][endpoint];
    }
    binder.data.as_mut().unwrap().carry_over_factor = Some(animated(6));
    let runtime = spline_curve_runtime(&file, &[], 0).with_client_binder_random_state(
        super::super::VfxClientRandomState::from_words([123456789, 362436069, 521288645, 88675123]),
        super::super::VfxClientTrigMode::Sse2,
    );
    let mut value = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    // Golden values from original scalar/XYZ compilation plus actual
    // Spline factory/Time/Prepare (family0, scenario16, successful caster).
    let assert_original = |value: &VfxPlayback, position: u32| {
        let root = value.state.as_ref().unwrap().timeline_parents[0]
            .spline
            .as_ref()
            .unwrap();
        assert_eq!(
            root.instance.state.common.matrix.position.map(f32::to_bits),
            [position, 0, 0]
        );
        assert_eq!(
            root.curves.unwrap().first_percentages(),
            [-45, -82, 58, 2, -98, 52, 6]
        );
        assert_eq!(
            value.client_binder_random_state().unwrap().words(),
            [717459292, 338965211, 395568793, 1299240355]
        );
    };
    assert_original(&value, 1120600064);
    for (delta, position) in [
        (0.5, 1120600064),
        (0.0, 1120600064),
        (2.0, 1120559522),
        (0.0, 1120559522),
        (12.0, 1120595149),
    ] {
        step(&mut value, delta);
        assert_original(&value, position);
    }
}

#[test]
#[ignore = "CPU: original Spline factories and own phases with real First/COF/XYZ readers"]
fn compare_original_spline_random_curves_with_owned_playback() {
    compare_spline_authored_curves_with_owned_playback(false);
}

#[test]
#[ignore = "CPU: original animated scalar/XYZ compilation with connected Spline factories and phases"]
fn compare_original_spline_animated_curves_with_owned_playback() {
    compare_spline_authored_curves_with_owned_playback(true);
}

fn snapshot_spline_curve_state(
    runtime: &VfxRuntime,
    objects: &[SplineRootState],
) -> serde_json::Value {
    use serde_json::json;
    let matrix = |m: VfxBinderMatrix| {
        m.basis
            .into_iter()
            .flatten()
            .chain(m.position)
            .map(f32::to_bits)
            .collect::<Vec<_>>()
    };
    let children = objects.iter().map(|object| {
        let instance = &object.instance;
        let c = instance.lifecycle.clock;
        let s = &instance.state;
        json!({"targets":object.target_indices,"lifeEnabled":instance.lifecycle.life_limit_enabled,"initialized":instance.initialized,
            "clocks":([c.local_age,c.total_age,instance.lifecycle.scaled_delta,c.previous_age,c.nominal_life].map(f32::to_bits)),"life":[c.nominal_life.to_bits()],"delay":[c.delay.to_bits()],
            "main":matrix(s.common.matrix),"auxiliary":matrix(s.common.auxiliary_matrix),"scale":s.common.scale.map(f32::to_bits),
            "offsets":s.controls().into_iter().flat_map(|p|p.offset.map(f32::to_bits)).collect::<Vec<_>>(),"parameters":s.controls().map(|p|p.parameter.to_bits()),
            "knots":s.path().knots().iter().map(|p|json!({"parameter":p.parameter.to_bits(),"position":p.position.map(f32::to_bits)})).collect::<Vec<_>>()})
    }).collect::<Vec<_>>();
    json!({"factory":{"children":children,"randomState":runtime.client_binder_random_state().unwrap().words()},
        "factorDispatch":runtime.client_binder_curves.as_ref().unwrap().dispatch_code(0),
        "coefficients":objects.iter().map(|o|o.curves.unwrap().first_percentages()).collect::<Vec<_>>()})
}
fn compare_spline_authored_curves_with_owned_playback(animated: bool) {
    use super::super::binder_curves::tests::{canonicalize, scoped_expected};
    use serde_json::{Value, json};
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let prefix = if animated {
        "spline-animated-curves"
    } else {
        "spline-compiled-curves"
    };
    let original: Value = serde_json::from_slice(
        &std::fs::read(folder.join(format!("{prefix}-client-probe.json"))).unwrap(),
    )
    .unwrap();
    let cases = original["cases"].as_array().unwrap();
    let families = if animated { 6 } else { 1 };
    assert_eq!(cases.len(), 6912 * families);
    let mut boundaries = 0;
    let mut object_count = 0;
    let mut scheduler_tree_boundaries = 0;
    for (ordinal, case) in cases.iter().enumerate() {
        let owner = case["ownerKind"].as_u64().unwrap();
        let mut file = spline_curve_factory_file(
            owner,
            case["scenario"].as_u64().unwrap() as u32,
            case["startMode"].as_i64().unwrap() as i32,
            case["goalMode"].as_i64().unwrap() as i32,
            case["generateDelay"].as_i64().unwrap() as i32,
        );
        if animated {
            file.binders[0] = super::super::binder_curves::tests::authored_binder(case);
        }
        let count = case["targetCount"].as_u64().unwrap() as usize;
        let initial = case["initialSuccessMask"].as_u64().unwrap();
        let source = |x: f32, success: u64| {
            let mut s = linear_target_source(x);
            s.targets
                .retain(|t| (t.id == 4 && success & 1 != 0) || (t.id == 7 && success & 2 != 0));
            s
        };
        let mode = if case["trigMode"] == 0 {
            super::super::VfxClientTrigMode::Sse2
        } else {
            super::super::VfxClientTrigMode::AvxFma
        };
        let mut runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&source(100.0, initial).targets)
            .unwrap()
            .with_binder_target_objects(
                &(0..count)
                    .map(|i| source(i as f32 * 10.0, initial))
                    .collect::<Vec<_>>(),
            )
            .unwrap()
            .with_client_binder_random_state(
                super::super::VfxClientRandomState::from_words(std::array::from_fn(|i| {
                    case["seed"][i].as_u64().unwrap() as u32
                })),
                mode,
            )
            .with_client_binder_curve_defaults(super::super::VfxClientBinderCurveDefaults {
                empty_scalar_random_type: case["emptyRandomType"].as_u64().unwrap() as u32,
                vector_random_fallback: [f32::from_bits(case["fallback"].as_u64().unwrap() as u32);
                    3],
            });
        let mut scheduler_playback = (owner == 1).then(|| VfxPlayback::new(runtime.clone()));
        if let Some(value) = &scheduler_playback {
            assert_eq!(value.fallback_reason(), None, "Scheduler case {ordinal}");
        }
        let mut objects = Vec::new();
        if owner == 1 {
            let (mut roots, mut parents, mut loops, mut events) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            stage_timeline(
                &runtime,
                &file.timelines[0],
                0,
                0.0,
                Some(0),
                true,
                false,
                (0, -1),
                false,
                true,
                &mut roots,
                &mut parents,
                &mut loops,
                &mut events,
            )
            .unwrap();
            objects.extend(
                construct_scheduler_definition(&runtime, &parents[0], 0.0)
                    .unwrap()
                    .into_iter()
                    .map(|p| p.spline.unwrap()),
            );
        } else {
            let mut staged = StagedPlayback::new(&runtime, &Default::default()).unwrap();
            let template = staged.timeline_parents[0].templates[0].clone();
            staged
                .instances
                .control_roots(&file, |preparation| {
                    for plan in item_factory_births(&runtime, 0) {
                        let mut root = template.clone();
                        root.linear_birth = plan.linear;
                        root.point_birth = None;
                        root.life = 30.0;
                        let index =
                            preparation.add_binder_root(root.index, root.life, root.seed)?;
                        root.construct_binder(&runtime, 0, 0.0, 0.0, index, preparation)?;
                        objects.push(root.spline_binder.unwrap());
                    }
                    Ok(())
                })
                .unwrap();
        }
        object_count += objects.len();
        let compare = |v: Value, objects: &[_], runtime: &VfxRuntime, boundary: usize| {
            let mut expected = scoped_expected(v);
            expected["factory"]
                .as_object_mut()
                .unwrap()
                .remove("queryTargets");
            let mut actual = snapshot_spline_curve_state(runtime, objects);
            canonicalize(&mut expected);
            canonicalize(&mut actual);
            assert_eq!(actual, expected, "owned case {ordinal} boundary {boundary}");
        };
        compare(case["afterFactory"].clone(), &objects, &runtime, 0);
        boundaries += 1;
        if let Some(value) = &scheduler_playback {
            let owned = value
                .state
                .as_ref()
                .unwrap()
                .timeline_parents
                .iter()
                .filter_map(|p| p.spline.clone())
                .collect::<Vec<_>>();
            compare(case["afterFactory"].clone(), &owned, &value.runtime, 0);
            scheduler_tree_boundaries += 1;
        }
        for (tick, input) in case["inputs"].as_array().unwrap().iter().enumerate() {
            if tick >= 2 {
                runtime.binder_targets = Some(source(100.0, 3).targets);
                runtime.binder_target_objects =
                    Some((0..count).map(|i| source(i as f32 * 10.0, 3)).collect());
            }
            let delta = f32::from_bits(input["delta"].as_u64().unwrap() as u32);
            for object in &mut objects {
                object.instance.advance_time(delta);
            }
            for object in &mut objects {
                let children = object.instance.lifecycle.registered_children();
                object
                    .prepare_child(
                        &runtime,
                        &mut linear_base(
                            object.instance.state.common,
                            &runtime.file.binders[object.binder_index],
                        ),
                        tick + 1,
                        children,
                        |_, _| Ok(()),
                    )
                    .unwrap();
            }
            compare(input["afterPrepare"].clone(), &objects, &runtime, tick + 1);
            boundaries += 1;
            if let Some(value) = &mut scheduler_playback {
                if tick >= 2 {
                    value.runtime.binder_targets = runtime.binder_targets.clone();
                    value.runtime.binder_target_objects = runtime.binder_target_objects.clone();
                }
                value
                    .state
                    .as_mut()
                    .unwrap()
                    .advance(&value.runtime, delta)
                    .unwrap();
                let owned = value
                    .state
                    .as_ref()
                    .unwrap()
                    .timeline_parents
                    .iter()
                    .filter_map(|p| p.spline.clone())
                    .collect::<Vec<_>>();
                compare(
                    input["afterPrepare"].clone(),
                    &owned,
                    &value.runtime,
                    tick + 1,
                );
                scheduler_tree_boundaries += 1;
            }
        }
    }
    assert_eq!(boundaries, 41472 * families);
    assert_eq!(object_count, 6336 * families);
    assert_eq!(scheduler_tree_boundaries, 20736 * families);
    let connection_pairs = if animated {
        let pairs = cases
            .iter()
            .flat_map(|c| c["connections"].as_array().unwrap())
            .map(|pair| {
                (
                    pair[0].as_u64().unwrap() & 15,
                    pair[1].as_u64().unwrap() & 15,
                )
            })
            .collect::<HashSet<_>>();
        assert_eq!(pairs.len(), 100);
        pairs.len()
    } else {
        1
    };
    std::fs::write(folder.join(format!("{prefix}-playback-comparison.json")),serde_json::to_vec_pretty(&json!({
        "cases":cases.len(),"boundaries":boundaries,"constructedObjects":object_count,"schedulerTreeBoundaries":scheduler_tree_boundaries,"differences":0,
        "animatedConnectedRawCurves":animated,
        "rawCurveInputsParsed":animated,
        "mainRandomConnectionPairs":connection_pairs,
        "schedulerTreeCases":3456*families,
        "scope":"Original raw scalar/XYZ block compilers followed by actual production Scheduler/Item constructors and owned Spline curve state, runtime-shared COF cache and RNG, followed by owned SplineRootState own Time/Prepare. Original factories plus five own phase inputs compared: ordered targets, initialization/life gates, clocks, matrix/scale, controls/knots, seven First bytes, dispatch cache and RNG words. The Scheduler half additionally runs complete production tree advance with active empty Emitter resources under the Timeline; only parent numerics and shared curve/RNG state compared. Native child resources/phases inert; independent owned Item follow-up child attachment callback controlled. Animation/connection coverage is indicated separately; constant probe does not prove animated readers. Does not prove native child phases/REST, complete Item tree advance, registry flags/pool, query counters, live compiled defaults, every RNG consumer or GPU. Finite/Inf/signed zeros bitwise, NaN classification."
    })).unwrap()).unwrap();
}

#[test]
fn spline_scheduler_cartesian_instances_drive_actual_child_geometry() {
    let file = spline_factory_file(1, 1, 1, 0, 3);
    let mut value = spline_playback(
        &file,
        &[
            linear_target_source(0.0),
            linear_target_source(10.0),
            linear_target_source(20.0),
        ],
    );
    assert_eq!(value.fallback_reason(), None);
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    let identities = state
        .timeline_parents
        .iter()
        .map(|p| p.spline.as_ref().unwrap().target_indices)
        .collect::<Vec<_>>();
    assert_eq!(identities, [[0, 1], [0, 2], [1, 0], [1, 2], [2, 0], [2, 1]]);
    let visible = quads(&value);
    assert_eq!(visible.len(), 6);
    for (parent, quad) in state.timeline_parents.iter().zip(visible) {
        let instance = &parent.spline.as_ref().unwrap().instance;
        assert_eq!(instance.lifecycle.registered_children(), 1);
        for axis in 0..3 {
            near(
                quad.position[axis],
                instance.state.common.matrix.position[axis],
            );
        }
    }
}

#[test]
fn spline_item_delayed_birth_consumes_shared_random_only_once() {
    let mut file = spline_factory_file(0, 0, 1, 2, 3);
    file.binders[0].life = 30;
    let mut value = spline_playback(
        &file,
        &[linear_target_source(0.0), linear_target_source(10.0)],
    );
    assert_eq!(value.fallback_reason(), None);
    step(&mut value, 0.0);
    let first_random = value.client_binder_random_state().unwrap();
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 2);
    assert_eq!(quads(&value).len(), 1);
    step(&mut value, 0.0);
    assert_eq!(value.client_binder_random_state(), Some(first_random));
    step(&mut value, 2.5);
    assert_eq!(quads(&value).len(), 2);
    let root = &value.state.as_ref().unwrap().roots[1];
    let instance = &root.spline_binder.as_ref().unwrap().instance;
    assert!(instance.initialized);
    assert_eq!(instance.lifecycle.clock.local_age, 0.5);
    assert_eq!(instance.lifecycle.registered_children(), 1);
    let after_birth = value.client_binder_random_state();
    assert_ne!(after_birth, Some(first_random));
    value
        .advance_with(
            2.5 / 30.0,
            VfxFrameInputs::default()
                .target_objects(&[linear_target_source(5.0), linear_target_source(15.0)]),
        )
        .unwrap();
    assert_eq!(value.client_binder_random_state(), after_birth);
    assert_eq!(
        value.state.as_ref().unwrap().roots[1]
            .spline_binder
            .as_ref()
            .unwrap()
            .instance
            .state
            .common
            .targets[1]
            .position[0],
        18.0
    );
}

#[test]
fn spline_failed_initializer_keeps_no_child_after_target_recovery() {
    let mut file = spline_factory_file(1, 0, 0, 0, 3);
    file.binders[0].life = 30;
    let seed =
        super::super::VfxClientRandomState::from_words([123456792, 362436069, 521288629, 88675123]);
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&[])
            .unwrap()
            .with_client_binder_random_state(seed, super::super::VfxClientTrigMode::Sse2),
    );
    step(&mut value, 0.0);
    assert_eq!(value.client_binder_random_state(), Some(seed));
    assert!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .is_none()
    );
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().targets(&linear_target_source(100.0).targets),
        )
        .unwrap();
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    assert!(parent.spline.as_ref().unwrap().instance.initialized);
    assert!(parent.child.is_none());
    assert_eq!(value.client_binder_random_state(), Some(seed));
    assert!(quads(&value).is_empty());
}

#[test]
fn spline_infinite_empty_delayed_item_retires_without_initializing() {
    let file = spline_factory_file(0, 0, 1, 2, 0);
    let mut value = spline_playback(
        &file,
        &[linear_target_source(0.0), linear_target_source(10.0)],
    );
    step(&mut value, 0.0);
    let first = value.client_binder_random_state();
    let root = &value.state.as_ref().unwrap().roots[1];
    let instance = &root.spline_binder.as_ref().unwrap().instance;
    assert!(instance.lifecycle.retired());
    assert!(!instance.initialized);
    assert_eq!(instance.lifecycle.clock.delay, 2.0);
    step(&mut value, 3.0);
    assert_eq!(value.client_binder_random_state(), first);
    assert_eq!(quads(&value).len(), 1);
}

#[test]
fn spline_reset_replays_snapshot_and_runtime_clones_are_independent() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<VfxRuntime>();
    let file = spline_factory_file(0, 0, 1, 0, 0);
    let mut value = spline_playback(
        &file,
        &[linear_target_source(0.0), linear_target_source(10.0)],
    );
    let mut clone = VfxPlayback::new(value.runtime.clone());
    step(&mut value, 0.0);
    let first = value.client_binder_random_state().unwrap();
    assert_eq!(
        first.words(),
        [495446302, 2377263435, 2579005291, 717252425]
    );
    step(&mut clone, 0.0);
    assert_eq!(clone.client_binder_random_state(), Some(first));
    value.reset();
    step(&mut value, 0.0);
    assert_eq!(value.client_binder_random_state(), Some(first));
    let mut legacy = ClientXorShift128::seeded(9);
    let mut expected = first;
    assert_eq!(legacy.next_for_runtime(&value.runtime), expected.next_u16());
    assert_eq!(value.client_binder_random_state(), Some(expected));
    assert_eq!(clone.client_binder_random_state(), Some(first));
}

#[test]
fn spline_document_rest_keeps_stream_while_explicit_reset_restores_it() {
    let mut file = spline_factory_file(1, 0, 0, 0, 0);
    file.timelines[0].clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::Reset),
        raw_ints: Some([0; 4]),
        raw_floats: Some([0.0, -1.0, -1.0, -1.0]),
        ..Default::default()
    });
    let mut rest = file.timelines[0].items[0];
    rest.emitter_index = -1;
    rest.binder_index = -1;
    rest.clip_index = 0;
    rest.start_time = 1;
    file.timelines[0].items.push(rest);
    let mut value = spline_playback(&file, &[]);
    let after_constructor = value.client_binder_random_state().unwrap();
    step(&mut value, 1.0);
    assert!(value.state.as_ref().unwrap().document_reset_pending);
    assert_eq!(value.client_binder_random_state(), Some(after_constructor));
    step(&mut value, 0.0);
    assert_eq!(value.document_generation(), Some(1));
    let mut expected = after_constructor;
    for _ in 0..4 {
        expected.next_u16();
    }
    assert_eq!(value.client_binder_random_state(), Some(expected));
    value.reset();
    assert_eq!(value.document_generation(), Some(0));
    assert_eq!(value.client_binder_random_state(), Some(after_constructor));
}

#[test]
fn spline_requires_explicit_snapshot_and_empty_target_factory_does_not_draw() {
    let file = spline_factory_file(1, 0, 0, 0, 0);
    let missing = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&linear_target_source(100.0).targets)
            .unwrap(),
    );
    assert!(missing.fallback_reason().is_some());
    let file = spline_factory_file(1, 1, 1, 0, 3);
    let mut value = spline_playback(&file, &[]);
    let seed = value.client_binder_random_state();
    step(&mut value, 0.0);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(value.client_binder_random_state(), seed);
    assert!(quads(&value).is_empty());
}

#[test]
fn spline_target_factory_pending_life_gate_and_fade_reach_delayed_timeline() {
    let mut file = spline_factory_file(1, 0, 1, 2, 3);
    file.binders[0].life = 0;
    let mut value = spline_playback(
        &file,
        &[linear_target_source(10.0), linear_target_source(20.0)],
    );
    step(&mut value, 0.0);
    assert!(value.configure_scheduler_fade(0, 4, 1, false).unwrap());
    step(&mut value, 0.5);
    step(&mut value, 1.5);
    let state = value.state.as_ref().unwrap();
    let parent = &state.timeline_parents[1];
    let spline = parent.spline.as_ref().unwrap().instance.lifecycle;
    let child = parent.child.unwrap();
    assert!(!spline.retired());
    assert_eq!(spline.raw_flags() & 0x1ff, 0);
    assert!(spline.life_limit_enabled);
    assert_eq!(spline.numeric.fade.age, 2.0);
    assert_eq!(child.numeric.fade.duration, 4.0);
    assert_eq!(child.numeric.fade.age, 0.5);
    assert_eq!(child.clock.local_age, 0.0);
    step(&mut value, 1.0);
    assert!(
        value.state.as_ref().unwrap().timeline_parents[1]
            .spline
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .retired()
    );
}

#[test]
fn spline_target_factory_loop_preserves_parent_identity_and_old_tail() {
    let mut file = spline_factory_file(1, 1, 1, 0, 3);
    file.binders[0].life = 30;
    file.timelines[0].loop_start = 0;
    file.timelines[0].loop_end = 3;
    let mut value = spline_playback(
        &file,
        &[linear_target_source(10.0), linear_target_source(20.0)],
    );
    step(&mut value, 0.0);
    let first_id = value.state.as_ref().unwrap().instances.root_id(0);
    value
        .advance_with(
            3.0 / 30.0,
            VfxFrameInputs::default().target_objects(&[
                linear_target_source(11.0),
                linear_target_source(22.0),
                linear_target_source(33.0),
            ]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(
        state.timeline_parents.len(),
        2,
        "outer factory does not repeat on Timeline loop"
    );
    assert_eq!(state.roots.len(), 4);
    assert_eq!(state.instances.root_id(0), first_id);
    assert_eq!(quads(&value).len(), 4);
}

#[test]
fn spline_target_factory_rest_replaces_only_oldest_ready_parent() {
    let mut file = spline_factory_file(1, 1, 1, 0, 3);
    file.binders[0].life = 30;
    let mut rest = file.timelines[0].items[0];
    rest.emitter_index = -1;
    rest.clip_index = 0;
    file.timelines.push(AvfxTimeline {
        binder_index: -1,
        items: vec![rest],
        clips: vec![AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::Reset),
            raw_ints: Some([0, 1, 0, 0]),
            raw_floats: Some([-1.0, 0.0, 0.0, 0.0]),
            ..Default::default()
        }],
        ..Default::default()
    });
    file.schedulers[0].triggers = vec![AvfxSchedulerItem {
        enabled: true,
        start_time: 0,
        timeline_index: 1,
    }];
    let mut value = spline_playback(
        &file,
        &[linear_target_source(10.0), linear_target_source(20.0)],
    );
    step(&mut value, 0.0);
    let ids = [
        value.state.as_ref().unwrap().instances.root_id(0),
        value.state.as_ref().unwrap().instances.root_id(1),
    ];
    assert!(value.trigger_document(0, 1).unwrap());
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().target_objects(&[
                linear_target_source(11.0),
                linear_target_source(22.0),
                linear_target_source(33.0),
            ]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    let live = state
        .timeline_parents
        .iter()
        .filter(|p| p.spline.is_some())
        .collect::<Vec<_>>();
    assert_eq!(live.len(), 7);
    assert_eq!(
        live.iter()
            .min_by_key(|p| p.prepare_order)
            .unwrap()
            .spline
            .as_ref()
            .unwrap()
            .target_indices,
        [1, 0]
    );
    let new_ids = (0..state.roots.len())
        .filter_map(|i| state.instances.root_id(i))
        .collect::<Vec<_>>();
    assert!(!new_ids.contains(&ids[0].unwrap()));
    assert!(new_ids.contains(&ids[1].unwrap()));
    assert_eq!(quads(&value).len(), 7);
}

#[test]
fn spline_target_factory_scheduler_unlock_reaches_pending_and_future_children() {
    for kind in [2] {
        let mut file = spline_factory_file(1, 0, 1, 2, 3);
        file.binders[0].life = 30;
        file.binders[0].binder_type = kind;
        file.timelines[0].loop_start = 0;
        file.timelines[0].loop_end = 3;
        file.emitters[0].loop_start = 0;
        file.emitters[0].loop_end = 3;
        file.particles[0].loop_start = 0;
        file.particles[0].loop_end = 3;
        let mut unlock = ullp_fixture(true).timelines.remove(0);
        unlock.items[0].start_time = 0;
        file.timelines.push(unlock);
        file.schedulers[0].triggers = vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 1,
        }];
        let mut value = spline_playback(
            &file,
            &[linear_target_source(10.0), linear_target_source(20.0)],
        );
        step(&mut value, 0.0);
        assert!(
            value.state.as_ref().unwrap().timeline_parents[1]
                .child
                .is_none()
        );
        assert!(value.trigger_document(0, 1).unwrap());
        step(&mut value, 0.0);
        let state = value.state.as_ref().unwrap();
        assert!(state.scheduler_unlocked.contains(&0));
        for parent in state.timeline_parents.iter().filter(|p| p.spline.is_some()) {
            assert!(parent.parent_disables_loop);
            assert_eq!(
                parent.binder_lifecycle().unwrap().raw_flags() & 0x80c00000,
                0x00800000
            );
        }
        step(&mut value, 2.0);
        let state = value.state.as_ref().unwrap();
        for parent in state.timeline_parents.iter().filter(|p| p.spline.is_some()) {
            assert_eq!(parent.child.unwrap().raw_flags() & 0x80c00000, 0x00800000);
        }
        for index in 0..state.roots.len() {
            assert!(
                state
                    .instances
                    .common_tree_states(index)
                    .iter()
                    .all(|n| n.flags & 0x80c00000 == 0x00800000)
            );
        }
        step(&mut value, 3.0);
        let state = value.state.as_ref().unwrap();
        assert_eq!(
            state.roots.len(),
            2,
            "unlocked inner Timelines must not create loop generations"
        );
        assert!(
            state
                .timeline_parents
                .iter()
                .filter_map(|p| p.child)
                .all(|t| t.loop_generation() == 0)
        );
    }
}

#[test]
fn spline_target_factory_end_retires_pending_owner_and_rejects_due_items() {
    for kind in [2] {
        let mut file = spline_factory_file(1, 1, 1, 2, 3);
        file.binders[0].life = 30;
        file.binders[0].binder_type = kind;
        file.timelines[0].clips.push(AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::End),
            ..Default::default()
        });
        file.timelines[0].clip_count = 1;
        let mut end = file.timelines[0].items[0];
        end.emitter_index = -1;
        end.clip_index = 0;
        file.timelines[0].items.insert(0, end);
        let mut value = spline_playback(
            &file,
            &[linear_target_source(10.0), linear_target_source(20.0)],
        );
        step(&mut value, 0.0);
        let state = value.state.as_ref().unwrap();
        assert!(state.document_ended);
        assert!(state.scheduler_ordinary[0].retired());
        assert!(state.roots.is_empty());
        assert!(quads(&value).is_empty());
        assert!(
            state
                .timeline_parents
                .iter()
                .all(|p| p.binder_lifecycle().unwrap().retired())
        );
        assert!(state.timeline_parents[0].child.is_none());
        assert_eq!(
            state.timeline_parents[1].child.unwrap().consumed_mask(),
            u32::MAX
        );
        for delta in [2.0, 0.0, 0.0] {
            step(&mut value, delta);
            assert!(quads(&value).is_empty());
        }
        assert_eq!(
            scheduler_registered_children(&value.state.as_ref().unwrap().timeline_parents, 0),
            0
        );
    }
}

#[test]
#[ignore = "CPU: requires original spline-target-factory observations"]
fn compare_original_spline_factories_with_owned_playback_construction() {
    use serde_json::{Value, json};
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(folder.join("spline-target-factory-client-probe.json")).unwrap(),
    )
    .unwrap();
    let (mut compared, mut excluded, mut objects) = (0usize, 0usize, 0usize);
    let matrix_bits = |m: VfxBinderMatrix| {
        m.basis
            .into_iter()
            .flatten()
            .chain(m.position)
            .map(f32::to_bits)
            .collect::<Vec<_>>()
    };
    let snapshot = |p: &SplineRootState, inner: Option<Value>| {
        let lifecycle = p.instance.lifecycle;
        let clock = lifecycle.clock;
        let state = &p.instance.state;
        json!({"targets":p.target_indices,"flags":lifecycle.raw_flags(),"lifeEnabled":lifecycle.life_limit_enabled,"initialized":p.instance.initialized,
            "clocks": ([clock.local_age,clock.total_age,lifecycle.scaled_delta,clock.previous_age,clock.nominal_life].map(f32::to_bits)),
            "life":[clock.nominal_life.to_bits()],"delay":[clock.delay.to_bits()],
            "main":matrix_bits(state.common.matrix),"auxiliary":matrix_bits(state.common.auxiliary_matrix),"scale":state.common.scale.map(f32::to_bits),
            "offsets":state.controls().iter().flat_map(|p|p.offset.map(f32::to_bits)).collect::<Vec<_>>(),"parameters":(*state.controls()).map(|p|p.parameter.to_bits()),
            "knots":state.path().knots().iter().map(|p|json!({"parameter":p.parameter.to_bits(),"position":p.position.map(f32::to_bits)})).collect::<Vec<_>>(),"inner":inner})
    };
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        let owner = case["ownerKind"].as_u64().unwrap();
        let start = case["startMode"].as_u64().unwrap() as i32;
        let goal = case["goalMode"].as_u64().unwrap() as i32;
        let count = case["targetCount"].as_i64().unwrap().max(0) as usize;
        let expected_children = case["afterFactory"]["children"].as_array().unwrap();
        let requested = match (start & 3, goal & 3) {
            (0, 0) => 1,
            (0, 1) | (1, 0) => count,
            (1, 1) => count * count.saturating_sub(1),
            _ => 0,
        };
        if case["retired"] == false
            && (expected_children.len() != requested
                || (case["querySuccessMask"] == 3
                    && expected_children
                        .iter()
                        .any(|p| p["initialized"] == true && p["inner"].is_null())))
        {
            excluded += 1;
            continue;
        }
        let mut file = spline_factory_file(
            owner,
            start,
            goal,
            case["generateDelay"].as_i64().unwrap() as i32,
            case["mask"].as_u64().unwrap(),
        );
        file.timelines[0].items[0].end_time = 30;
        file.emitters[0].particle_items.clear();
        file.emitters[0].emitter_items.clear();
        let success = case["querySuccessMask"].as_u64().unwrap();
        let source = |x| {
            let mut source = linear_target_source(x);
            source
                .targets
                .retain(|t| (t.id == 4 && success & 1 != 0) || (t.id == 7 && success & 2 != 0));
            source
        };
        let mode = if case["trigMode"] == 0 {
            super::super::VfxClientTrigMode::Sse2
        } else {
            super::super::VfxClientTrigMode::AvxFma
        };
        let runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&source(100.0).targets)
            .unwrap()
            .with_binder_target_objects(
                &(0..count)
                    .map(|i| source(i as f32 * 10.0))
                    .collect::<Vec<_>>(),
            )
            .unwrap()
            .with_client_binder_random_state(
                super::super::VfxClientRandomState::from_words(std::array::from_fn(|i| {
                    case["seed"][i].as_u64().unwrap() as u32
                })),
                mode,
            );
        let age = f32::from_bits(case["inputAge"].as_u64().unwrap() as u32);
        let mut children = Vec::new();
        if owner == 1 {
            let (mut roots, mut parents, mut loops, mut events) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            stage_timeline(
                &runtime,
                &file.timelines[0],
                0,
                0.0,
                Some(0),
                true,
                false,
                (0, -1),
                false,
                true,
                &mut roots,
                &mut parents,
                &mut loops,
                &mut events,
            )
            .unwrap();
            let created = construct_scheduler_definition(&runtime, &parents[0], age).unwrap();
            objects += created.len();
            if case["retired"] == false {
                let core = super::super::scheduler_ordinary::SchedulerOrdinaryState::new(
                    &file.schedulers[0],
                );
                for (index, parent) in created.into_iter().enumerate() {
                    install_scheduler_definition(parent, index, &core, &roots, &mut parents, None);
                    let parent = &parents[index];
                    let inner=parent.child.map(|child|json!({"flags":child.raw_flags(),"clocks": ([child.clock.local_age,child.clock.total_age,0.0,child.clock.previous_age,child.clock.nominal_life].map(f32::to_bits)),"life":[child.clock.nominal_life.to_bits()]}));
                    children.push(snapshot(parent.spline.as_ref().unwrap(), inner));
                }
            }
        } else {
            let mut staged = StagedPlayback::new(&runtime, &Default::default()).unwrap();
            let template = staged.timeline_parents[0].templates[0].clone();
            let mut born = Vec::new();
            staged
                .instances
                .control_roots(&file, |preparation| {
                    for plan in item_factory_births(&runtime, 0) {
                        let mut root = template.clone();
                        root.linear_birth = plan.linear;
                        root.point_birth = None;
                        root.life = 30.0;
                        let index =
                            preparation.add_binder_root(root.index, root.life, root.seed)?;
                        root.construct_binder(&runtime, 0, age, 0.0, index, preparation)?;
                        objects += 1;
                        if case["retired"] == true {
                            preparation.destroy_root(index)?;
                        } else {
                            born.push((index, root));
                        }
                    }
                    Ok(())
                })
                .unwrap();
            for (index, root) in born {
                let common = staged.instances.common_tree_states(index);
                let inner=common.first().map(|c|json!({"flags":c.flags,"age":c.age.to_bits(),"total":c.total.to_bits(),"delta":c.delta.to_bits()}));
                children.push(snapshot(root.spline_binder.as_ref().unwrap(), inner));
            }
        }
        let mut expected = case["afterFactory"].clone();
        for field in [
            "countGetters",
            "allocatorFunctionCalls",
            "tlsGetterCalls",
            "queryTargets",
        ] {
            expected.as_object_mut().unwrap().remove(field);
        }
        for p in expected["children"].as_array_mut().unwrap() {
            if let Some(inner) = p["inner"].as_object_mut() {
                inner.remove("main");
                if owner == 0 {
                    let clock = inner.remove("clocks").unwrap();
                    inner.remove("life");
                    inner.insert("age".into(), clock[0].clone());
                    inner.insert("total".into(), clock[1].clone());
                    inner.insert("delta".into(), clock[2].clone());
                }
            }
        }
        let occupancy = children.len() + children.iter().filter(|p| !p["inner"].is_null()).count();
        let actual = json!({"parentFlags":if case["retired"]==true {0x40001u32}else{0x3f000001u32|((children.len() as u32)<<9)},"freeCount":8-occupancy,"children":children,"randomState":runtime.client_binder_random_state().unwrap().words()});
        assert_eq!(actual, expected, "owned Spline factory case {ordinal}");
        compared += 1;
    }
    std::fs::write(folder.join("spline-playback-factory-rust-comparison.json"),serde_json::to_vec_pretty(&json!({"cases":compared,"capacityCasesExcluded":excluded,"constructedSplineObjects":objects,"differences":0,"productionOwnedFactoryBoundariesCompared":true,"scope":"Actual production Scheduler/Item Spline constructors, persistent instances, registry attachment, numerical caches and shared explicit random snapshot versus original factories. All parent clocks/flags/matrices/controls/knots; Scheduler child clocks/life/flags and Item child age/total/delta/flags compared. Original artificial capacity8 exhaustion excluded here and covered by previous numerical/oracle comparison. Query/getter counters and original child stored matrix omitted; Item previous/life not exposed by trace. No complete child resources/phases, shared ordering of every client RNG consumer, live host, GPU or client pixels."})).unwrap()).unwrap();
}

#[test]
fn spline_empty_timeline_death_retires_parent_before_next_time_reclaim() {
    let mut file = spline_factory_file(1, 0, 0, 0, 3);
    file.timelines[0].items.clear();
    let mut value = spline_playback(&file, &[]);
    let after_constructor = value.client_binder_random_state();
    step(&mut value, 0.0);
    step(&mut value, 0.5);
    step(&mut value, 2.0);
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    let child = parent.child.unwrap();
    // Original joint probe: child clamps local age to 1, keeps total 2.5,
    // and remains registered until the following Common Time walk.
    assert!(child.retired());
    assert_eq!((child.clock.local_age, child.clock.total_age), (1.0, 2.5));
    assert!(!parent.binder_lifecycle().unwrap().retired());
    assert_eq!(parent.binder_lifecycle().unwrap().registered_children(), 1);
    step(&mut value, 0.0);
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    assert!(parent.child.is_none());
    assert!(parent.binder_lifecycle().unwrap().retired());
    assert_eq!(parent.binder_lifecycle().unwrap().clock.local_age, 2.5);
    step(&mut value, 3.0);
    assert!(value.state.as_ref().unwrap().timeline_parents.is_empty());
    assert_eq!(value.client_binder_random_state(), after_constructor);
}

#[test]
fn spline_empty_looping_timeline_keeps_parent_and_initial_random_snapshot() {
    let mut file = spline_factory_file(1, 0, 0, 0, 3);
    file.timelines[0].items.clear();
    file.timelines[0].loop_end = 3;
    let mut value = spline_playback(&file, &[]);
    let after_constructor = value.client_binder_random_state();
    for delta in [0.0, 0.5, 2.0, 0.0, 3.0, 2.0, 0.0] {
        step(&mut value, delta);
    }
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    let child = parent.child.unwrap();
    assert!(!parent.binder_lifecycle().unwrap().retired());
    assert_eq!(parent.binder_lifecycle().unwrap().clock.local_age, 7.5);
    // Original Timeline loop-reset callback preserves accumulated time.
    assert_eq!((child.clock.local_age, child.clock.total_age), (1.5, 7.5));
    assert_eq!(child.loop_generation(), 2);
    assert_eq!(parent.binder_lifecycle().unwrap().registered_children(), 1);
    assert_eq!(value.client_binder_random_state(), after_constructor);
}

#[test]
#[ignore = "CPU: requires probe-spline-child-lifecycle.py real child Timeline phases"]
fn compare_original_spline_real_child_lifecycle_with_owned_playback() {
    compare_spline_real_child_with_owned_playback(false, false);
}

#[test]
#[ignore = "CPU: original animated/First/Spline with real child Timeline phases"]
fn compare_original_spline_animated_child_lifecycle_with_owned_playback() {
    compare_spline_real_child_with_owned_playback(true, false);
}

#[test]
fn spline_animated_real_child_retirement_and_negative_delay_loop_match_native_golden() {
    compare_spline_real_child_with_owned_playback(true, true);
}

fn compare_spline_real_child_with_owned_playback(connected: bool, golden: bool) {
    use serde_json::{Value, json};
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let prefix = if connected {
        "spline-animated-child"
    } else {
        "spline-child-lifecycle"
    };
    let original: Value = if golden {
        serde_json::from_str(include_str!("fixtures/spline_animated_child_golden.json")).unwrap()
    } else {
        serde_json::from_slice(
            &std::fs::read(folder.join(format!("{prefix}-client-probe.json"))).unwrap(),
        )
        .unwrap()
    };
    assert_eq!(
        original["cases"].as_array().unwrap().len(),
        if golden { 2 } else { 6912 }
    );
    fn clock(
        flags: u32,
        life_enabled: bool,
        c: super::super::VfxBinderBirthClock,
        delta: f32,
    ) -> Value {
        json!({"flags":flags,"lifeEnabled":life_enabled,"clocks":([c.local_age,c.total_age,delta,c.previous_age,c.nominal_life].map(f32::to_bits)),"life":[c.nominal_life.to_bits()]})
    }
    fn snapshot(value: &VfxPlayback, connected: bool) -> Value {
        let mut occupancy = 0;
        let parents = value.state.as_ref().unwrap().timeline_parents.iter().filter(|p| p.spline.is_some() && !p.retired_empty_before_time).map(|p| {
            occupancy += 1 + usize::from(p.child.is_some());
            let s = p.spline.as_ref().unwrap();
            let life = s.instance.lifecycle;
            let matrix = s.instance.state.common.matrix;
            let child = p.child.map(|c| json!({"clock":clock(c.raw_flags(),c.life_limit_enabled(),c.clock,c.scaled_delta),"consumed":c.consumed_mask(),"active":c.dispatch_active()}));
            json!({"targets":s.target_indices,"clock":clock(life.raw_flags(),life.life_limit_enabled,life.clock,life.scaled_delta),"initialized":s.instance.initialized,"delay":[life.clock.delay.to_bits()],"main":matrix.basis.into_iter().flatten().chain(matrix.position).map(f32::to_bits).collect::<Vec<_>>(),"child":child})
        }).collect::<Vec<_>>();
        let mut result = json!({"freeCount":8-occupancy,"parents":parents,"randomState":value.client_binder_random_state().unwrap().words()});
        if connected {
            let objects = value
                .state
                .as_ref()
                .unwrap()
                .timeline_parents
                .iter()
                .filter(|p| !p.retired_empty_before_time)
                .filter_map(|p| p.spline.clone())
                .collect::<Vec<_>>();
            result["curveState"] = snapshot_spline_curve_state(&value.runtime, &objects);
        }
        result
    }
    use super::super::binder_curves::tests::{canonicalize, scoped_expected};
    let scoped = |mut v: Value| {
        if connected {
            let mut curves = scoped_expected(v["curveState"].take());
            curves["factory"]
                .as_object_mut()
                .unwrap()
                .remove("queryTargets");
            v["curveState"] = curves;
        }
        v
    };
    let mut boundaries = 0;
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        let mut file = spline_factory_file(
            1,
            case["startMode"].as_i64().unwrap() as i32,
            case["goalMode"].as_i64().unwrap() as i32,
            case["generateDelay"].as_i64().unwrap() as i32,
            3,
        );
        if connected {
            file.binders[0] = super::super::binder_curves::tests::authored_binder(case);
            file.binders[0].properties_1.as_mut().unwrap().ring_enabled = true;
            file.binders[0].properties_2.as_mut().unwrap().ring_enabled = true;
        }
        file.binders[0].life = case["binderLife"].as_i64().unwrap() as i32;
        let mut disabled = file.timelines[0].items[0];
        disabled.enabled = false;
        disabled.start_time = 0;
        disabled.end_time = 8;
        file.timelines[0].items.clear();
        match case["timelineKind"].as_i64().unwrap() {
            0 => {}
            1 => file.timelines[0].items.push(disabled),
            2 => file.timelines[0].loop_end = 3,
            _ => unreachable!(),
        }
        let source = |x: f32, success: u64| {
            let mut s = linear_target_source(x);
            s.targets
                .retain(|t| (t.id == 4 && success & 1 != 0) || (t.id == 7 && success & 2 != 0));
            s
        };
        let count = case["targetCount"].as_u64().unwrap() as usize;
        let initial = case["initialSuccessMask"].as_u64().unwrap();
        let mode = if case["trigMode"] == 0 {
            super::super::VfxClientTrigMode::Sse2
        } else {
            super::super::VfxClientTrigMode::AvxFma
        };
        let mut runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&source(100.0, initial).targets)
            .unwrap()
            .with_binder_target_objects(
                &(0..count)
                    .map(|i| source(i as f32 * 10.0, initial))
                    .collect::<Vec<_>>(),
            )
            .unwrap()
            .with_client_binder_random_state(
                super::super::VfxClientRandomState::from_words(std::array::from_fn(|i| {
                    case["seed"][i].as_u64().unwrap() as u32
                })),
                mode,
            );
        if connected {
            runtime = runtime.with_client_binder_curve_defaults(
                super::super::VfxClientBinderCurveDefaults {
                    empty_scalar_random_type: case["emptyRandomType"].as_u64().unwrap() as u32,
                    vector_random_fallback: [f32::from_bits(
                        case["fallback"].as_u64().unwrap() as u32
                    ); 3],
                },
            );
        }
        let mut value = VfxPlayback::new(runtime);
        assert_eq!(value.fallback_reason(), None, "case {ordinal}");
        let mut expected = scoped(case["afterFactory"].clone());
        let mut actual = snapshot(&value, connected);
        canonicalize(&mut actual);
        canonicalize(&mut expected);
        assert_eq!(actual, expected, "case {ordinal} factory");
        boundaries += 1;
        for (tick, input) in case["inputs"].as_array().unwrap().iter().enumerate() {
            if tick >= 2 {
                value.runtime.binder_targets = Some(source(100.0, 3).targets);
                value.runtime.binder_target_objects =
                    Some((0..count).map(|i| source(i as f32 * 10.0, 3)).collect());
            }
            if case["endAt"] == tick as i64 {
                for p in &mut value.state.as_mut().unwrap().timeline_parents {
                    p.ended = true;
                    if let Some(life) = p.binder_lifecycle_mut() {
                        life.retire();
                    }
                    if let Some(child) = &mut p.child {
                        child.retire();
                    }
                }
            }
            let delta = f32::from_bits(input["delta"].as_u64().unwrap() as u32);
            value
                .state
                .as_mut()
                .unwrap()
                .advance(&value.runtime, delta)
                .unwrap();
            let mut actual = snapshot(&value, connected);
            let mut expected = scoped(input["afterPrepare"].clone());
            canonicalize(&mut actual);
            canonicalize(&mut expected);
            assert_eq!(actual, expected, "case {ordinal} input {tick}");
            boundaries += 1;
        }
    }
    if !golden {
        std::fs::write(folder.join(format!("{prefix}-rust-comparison.json")),serde_json::to_vec_pretty(&json!({"cases":6912,"boundaries":boundaries,"differences":0,"rawAnimatedCurvesAndFirst":connected,"scope":"Actual production Spline owned Scheduler-child lifecycle and real native Timeline Time/Prepare/loop/retirement and pool deletion. Factory plus seven full input boundaries compared, including numerical parent matrix and explicit shared RNG, and remaining pool occupancy. Empty/disabled Timeline definitions, queries, parent phase routing and TLS/CRT inputs controlled. Rust normal Numeric runs but native Numeric/REST, Emitter resources, full Document, global RNG, live host/GPU/client pixels are not proved. Raw animated curves and First are compared only when indicated by the mode field; the historical probe uses controlled constant curves and zero First. Finite/Inf bitwise; NaN classification."})).unwrap()).unwrap();
    }
}

#[test]
fn linear_target_factory_single_and_cartesian_branches_keep_delays_and_direction() {
    for kind in [1, 4] {
        for (start, goal, indices, delays, positions) in [
            (4, 4, vec![[-1, -1]], vec![0.0], vec![101.5]),
            (
                4,
                5,
                vec![[-1, 0], [-1, 1]],
                vec![0.0, 2.0],
                vec![56.5, 61.5],
            ),
            (
                5,
                4,
                vec![[0, -1], [1, -1]],
                vec![0.0, 2.0],
                vec![56.5, 61.5],
            ),
            (5, 5, vec![[0, 1], [1, 0]], vec![2.0, 0.0], vec![16.5, 16.5]),
        ] {
            let mut file = linear_scheduler_file(start, goal, 2);
            file.binders[0].binder_type = kind;
            let mut value = linear_target_playback(
                &file,
                &[linear_target_source(10.0), linear_target_source(20.0)],
            );
            let state = value.state.as_ref().unwrap();
            assert_eq!(
                state
                    .timeline_parents
                    .iter()
                    .map(|p| p.linear.as_ref().unwrap().target_indices)
                    .collect::<Vec<_>>(),
                indices
            );
            assert_eq!(
                state
                    .timeline_parents
                    .iter()
                    .map(|p| p.linear.as_ref().unwrap().instance.lifecycle.clock.delay)
                    .collect::<Vec<_>>(),
                delays
            );
            assert_eq!(state.scheduler_ordinary[0].flags & 0x1ff, 0);
            assert_eq!(
                state.scheduler_ordinary[0].flags >> 9 & 0x1ff,
                indices.len() as u32
            );
            step(&mut value, 0.0);
            assert_eq!(quads(&value).len(), 1);
            step(&mut value, 2.0);
            let state = value.state.as_ref().unwrap();
            assert_eq!(quads(&value).len(), indices.len());
            for (parent, expected) in state.timeline_parents.iter().zip(positions) {
                near(parent.base.position[0], expected);
            }
            for root in &state.roots {
                let parent = &state.timeline_parents[root.timeline_parent.unwrap().0];
                assert_eq!(root.direction, parent.direction);
                assert_ne!(root.direction, [0.0; 3]);
            }
        }
    }
}

#[test]
fn linear_target_factory_empty_lists_consume_without_point_caster_fallback() {
    for (start, goal, sources) in [
        (0, 1, vec![]),
        (1, 0, vec![]),
        (1, 1, vec![]),
        (1, 1, vec![linear_target_source(10.0)]),
    ] {
        let file = linear_scheduler_file(start, goal, 2);
        let mut value = linear_target_playback(&file, &sources);
        step(&mut value, 0.0);
        let state = value.state.as_ref().unwrap();
        assert!(state.timeline_parents.is_empty());
        assert_eq!(state.scheduler_ordinary[0].consumed, u32::MAX);
        assert_eq!(state.scheduler_ordinary[0].flags & 0x3ffff, 0);
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default()
                    .target_objects(&[linear_target_source(20.0), linear_target_source(30.0)]),
            )
            .unwrap();
        assert!(value.state.as_ref().unwrap().timeline_parents.is_empty());
        assert!(quads(&value).is_empty());
    }
}

#[test]
fn linear_target_factory_due_input_uses_current_count_and_preserves_overshoot() {
    let mut file = linear_scheduler_file(0, 1, 65533);
    file.schedulers[0].items[0].start_time = 3;
    let mut value = linear_target_playback(&file, &[]);
    step(&mut value, 0.0);
    value
        .advance_with(
            4.5 / 30.0,
            VfxFrameInputs::default()
                .target_objects(&[linear_target_source(10.0), linear_target_source(20.0)]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 2);
    for (index, parent) in state.timeline_parents.iter().enumerate() {
        let linear = &parent.linear.as_ref().unwrap().instance;
        assert_eq!(linear.lifecycle.clock.delay, -3.0 * index as f32);
        assert_eq!(linear.lifecycle.clock.total_age, 1.5);
        assert_eq!(parent.child.unwrap().clock.total_age, 1.5);
    }
    assert_eq!(quads(&value).len(), 2);
    assert_eq!(state.scheduler_ordinary[0].consumed, u32::MAX);
}

#[test]
fn linear_target_factory_missing_ordinals_keep_cache_and_do_not_retry_timeline_birth() {
    let file = linear_scheduler_file(1, 1, 2);
    let mut value = linear_target_playback(
        &file,
        &[
            linear_target_source(10.0),
            linear_target_source(20.0),
            linear_target_source(30.0),
        ],
    );
    step(&mut value, 0.0);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default()
                .target_objects(&[linear_target_source(11.0), linear_target_source(22.0)]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(
        state.timeline_parents[4]
            .linear
            .as_ref()
            .unwrap()
            .instance
            .state
            .targets
            .map(|t| t.position[0]),
        [30.0, 14.0]
    );
    assert!(state.timeline_parents[5].child.is_none());
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().target_objects(&[linear_target_source(12.0)]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(
        state.timeline_parents[0]
            .linear
            .as_ref()
            .unwrap()
            .instance
            .state
            .targets
            .map(|t| t.position[0]),
        [12.0, 25.0]
    );
    for index in [1, 3, 5] {
        assert!(state.timeline_parents[index].child.is_none());
    }
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().target_objects(&[
                linear_target_source(13.0),
                linear_target_source(23.0),
                linear_target_source(33.0),
            ]),
        )
        .unwrap();
    for index in [1, 3, 5] {
        assert!(
            value.state.as_ref().unwrap().timeline_parents[index]
                .child
                .is_none()
        );
    }
    assert_eq!(value.state.as_ref().unwrap().timeline_parents.len(), 6);
}

#[test]
fn linear_target_factory_pending_life_gate_and_fade_reach_delayed_timeline() {
    let mut file = linear_scheduler_file(0, 1, 2);
    file.binders[0].life = 0;
    let mut value = linear_target_playback(
        &file,
        &[linear_target_source(10.0), linear_target_source(20.0)],
    );
    step(&mut value, 0.0);
    assert!(value.configure_scheduler_fade(0, 4, 1, false).unwrap());
    step(&mut value, 0.5);
    step(&mut value, 1.5);
    let state = value.state.as_ref().unwrap();
    let parent = &state.timeline_parents[1];
    let linear = parent.linear.as_ref().unwrap().instance.lifecycle;
    let child = parent.child.unwrap();
    assert!(!linear.retired());
    assert_eq!(linear.raw_flags() & 0x1ff, 0);
    assert!(linear.life_limit_enabled);
    assert_eq!(linear.numeric.fade.age, 2.0);
    assert_eq!(child.numeric.fade.duration, 4.0);
    assert_eq!(child.numeric.fade.age, 0.5);
    assert_eq!(child.clock.local_age, 0.0);
    step(&mut value, 1.0);
    assert!(
        value.state.as_ref().unwrap().timeline_parents[1]
            .linear
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .retired()
    );
}

#[test]
fn linear_target_factory_loop_preserves_parent_identity_and_old_tail() {
    let mut file = linear_scheduler_file(1, 1, 0);
    file.timelines[0].loop_start = 0;
    file.timelines[0].loop_end = 3;
    let mut value = linear_target_playback(
        &file,
        &[linear_target_source(10.0), linear_target_source(20.0)],
    );
    step(&mut value, 0.0);
    let first_id = value.state.as_ref().unwrap().instances.root_id(0);
    value
        .advance_with(
            3.0 / 30.0,
            VfxFrameInputs::default().target_objects(&[
                linear_target_source(11.0),
                linear_target_source(22.0),
                linear_target_source(33.0),
            ]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(
        state.timeline_parents.len(),
        2,
        "outer factory does not repeat on Timeline loop"
    );
    assert_eq!(state.roots.len(), 4);
    assert_eq!(state.instances.root_id(0), first_id);
    assert_eq!(quads(&value).len(), 4);
}

#[test]
fn linear_target_factory_rest_replaces_only_oldest_ready_parent() {
    let mut file = linear_scheduler_file(1, 1, 0);
    let mut rest = file.timelines[0].items[0];
    rest.emitter_index = -1;
    rest.clip_index = 0;
    file.timelines.push(AvfxTimeline {
        binder_index: -1,
        items: vec![rest],
        clips: vec![AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::Reset),
            raw_ints: Some([0, 1, 0, 0]),
            raw_floats: Some([-1.0, 0.0, 0.0, 0.0]),
            ..Default::default()
        }],
        ..Default::default()
    });
    file.schedulers[0].triggers = vec![AvfxSchedulerItem {
        enabled: true,
        start_time: 0,
        timeline_index: 1,
    }];
    let mut value = linear_target_playback(
        &file,
        &[linear_target_source(10.0), linear_target_source(20.0)],
    );
    step(&mut value, 0.0);
    let ids = [
        value.state.as_ref().unwrap().instances.root_id(0),
        value.state.as_ref().unwrap().instances.root_id(1),
    ];
    assert!(value.trigger_document(0, 1).unwrap());
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().target_objects(&[
                linear_target_source(11.0),
                linear_target_source(22.0),
                linear_target_source(33.0),
            ]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    let live = state
        .timeline_parents
        .iter()
        .filter(|p| p.linear.is_some())
        .collect::<Vec<_>>();
    assert_eq!(live.len(), 7);
    assert_eq!(
        live.iter()
            .min_by_key(|p| p.prepare_order)
            .unwrap()
            .linear
            .as_ref()
            .unwrap()
            .target_indices,
        [1, 0]
    );
    let new_ids = (0..state.roots.len())
        .filter_map(|i| state.instances.root_id(i))
        .collect::<Vec<_>>();
    assert!(!new_ids.contains(&ids[0].unwrap()));
    assert!(new_ids.contains(&ids[1].unwrap()));
    assert_eq!(quads(&value).len(), 7);
}

#[test]
fn linear_target_factory_unused_modes_skip_curves_and_missing_sources() {
    for start in 0..8 {
        for goal in 0..8 {
            if start & 3 < 2 && goal & 3 < 2 {
                continue;
            }
            let mut file = linear_scheduler_file(start, goal, 2);
            file.binders[0].data = None;
            file.binders[0]
                .properties_start
                .as_mut()
                .unwrap()
                .bind_target_point_type = 99;
            let mut value = VfxPlayback::new(
                VfxRuntime::new(&file)
                    .with_binder_target_snapshot(&[])
                    .unwrap(),
            );
            assert_eq!(value.fallback_reason(), None);
            step(&mut value, 0.0);
            let state = value.state.as_ref().unwrap();
            assert!(state.timeline_parents.is_empty());
            assert_eq!(state.scheduler_ordinary[0].flags & 0x3ffff, 0);
            assert_eq!(state.scheduler_ordinary[0].consumed, u32::MAX);
        }
    }
}

#[test]
fn linear_target_factory_target_modes_require_actual_scheduler() {
    let mut file = linear_scheduler_file(0, 1, 0);
    file.schedulers.clear();
    let value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_objects(&[])
            .unwrap(),
    );
    assert_eq!(
        value.fallback_reason(),
        Some("staged playback: target-list Timeline requires Scheduler factory")
    );
}

#[test]
fn linear_target_factory_scheduler_unlock_reaches_pending_and_future_children() {
    for kind in [1, 4] {
        let mut file = linear_scheduler_file(0, 1, 2);
        file.binders[0].binder_type = kind;
        file.timelines[0].loop_start = 0;
        file.timelines[0].loop_end = 3;
        file.emitters[0].loop_start = 0;
        file.emitters[0].loop_end = 3;
        file.particles[0].loop_start = 0;
        file.particles[0].loop_end = 3;
        let mut unlock = ullp_fixture(true).timelines.remove(0);
        unlock.items[0].start_time = 0;
        file.timelines.push(unlock);
        file.schedulers[0].triggers = vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 1,
        }];
        let mut value = linear_target_playback(
            &file,
            &[linear_target_source(10.0), linear_target_source(20.0)],
        );
        step(&mut value, 0.0);
        assert!(
            value.state.as_ref().unwrap().timeline_parents[1]
                .child
                .is_none()
        );
        assert!(value.trigger_document(0, 1).unwrap());
        step(&mut value, 0.0);
        let state = value.state.as_ref().unwrap();
        assert!(state.scheduler_unlocked.contains(&0));
        for parent in state.timeline_parents.iter().filter(|p| p.linear.is_some()) {
            assert!(parent.parent_disables_loop);
            assert_eq!(
                parent.binder_lifecycle().unwrap().raw_flags() & 0x80c00000,
                0x00800000
            );
        }
        step(&mut value, 2.0);
        let state = value.state.as_ref().unwrap();
        for parent in state.timeline_parents.iter().filter(|p| p.linear.is_some()) {
            assert_eq!(parent.child.unwrap().raw_flags() & 0x80c00000, 0x00800000);
        }
        for index in 0..state.roots.len() {
            assert!(
                state
                    .instances
                    .common_tree_states(index)
                    .iter()
                    .all(|n| n.flags & 0x80c00000 == 0x00800000)
            );
        }
        step(&mut value, 3.0);
        let state = value.state.as_ref().unwrap();
        assert_eq!(
            state.roots.len(),
            2,
            "unlocked inner Timelines must not create loop generations"
        );
        assert!(
            state
                .timeline_parents
                .iter()
                .filter_map(|p| p.child)
                .all(|t| t.loop_generation() == 0)
        );
    }
}

#[test]
fn linear_target_factory_end_retires_pending_owner_and_rejects_due_items() {
    for kind in [1, 4] {
        let mut file = linear_scheduler_file(1, 1, 2);
        file.binders[0].binder_type = kind;
        file.timelines[0].clips.push(AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::End),
            ..Default::default()
        });
        file.timelines[0].clip_count = 1;
        let mut end = file.timelines[0].items[0];
        end.emitter_index = -1;
        end.clip_index = 0;
        file.timelines[0].items.insert(0, end);
        let mut value = linear_target_playback(
            &file,
            &[linear_target_source(10.0), linear_target_source(20.0)],
        );
        step(&mut value, 0.0);
        let state = value.state.as_ref().unwrap();
        assert!(state.document_ended);
        assert!(state.scheduler_ordinary[0].retired());
        assert!(state.roots.is_empty());
        assert!(quads(&value).is_empty());
        assert!(
            state
                .timeline_parents
                .iter()
                .all(|p| p.binder_lifecycle().unwrap().retired())
        );
        assert!(state.timeline_parents[0].child.is_none());
        assert_eq!(
            state.timeline_parents[1].child.unwrap().consumed_mask(),
            u32::MAX
        );
        for delta in [2.0, 0.0, 0.0] {
            step(&mut value, delta);
            assert!(quads(&value).is_empty());
        }
        assert_eq!(
            scheduler_registered_children(&value.state.as_ref().unwrap().timeline_parents, 0),
            0
        );
    }
}

fn linear_self_replacement_playback(variant: usize) -> VfxPlayback {
    let mut file = rest_self_fixture();
    file.binders = linear_scheduler_file(0, 0, 0).binders;
    file.timelines[0].binder_index = if variant == 4 { -1 } else { 0 };
    file.timelines[1].binder_index = 1;
    file.binders.push(file.binders[0].clone());
    if variant == 9 {
        file.binders[0] = point_target_file(0).binders.remove(0);
        file.binders[0]
            .properties_start
            .as_mut()
            .unwrap()
            .bind_point_type = 0;
    }
    let mut value = linear_target_playback(
        &file,
        &[linear_target_source(0.0), linear_target_source(10.0)],
    );
    // The original source owns REST + Effector; its replacement owns only
    // Effector zero. Change the mapping after constructing the old owner.
    value.runtime.file.schedulers[0].items[0].timeline_index = 1;
    if variant == 3 {
        value.runtime.file.binders[1].binder_type = 4;
    }
    if variant == 6 {
        value.runtime.file.binders[1] = point_target_file(0).binders.remove(0);
        value.runtime.file.binders[1]
            .properties_start
            .as_mut()
            .unwrap()
            .bind_point_type = 0;
    }
    if variant == 9 {
        value.runtime.file.binders[1] = linear_scheduler_file(0, 0, 0).binders.remove(0);
    }
    if [1, 7, 8].contains(&variant) {
        let binder = &mut value.runtime.file.binders[1];
        binder.properties_start.as_mut().unwrap().bind_point_type = 1;
        binder.properties_goal.as_mut().unwrap().bind_point_type = 1;
        if variant == 1 {
            binder.properties_start.as_mut().unwrap().generate_delay = 5;
        }
        if variant == 8 {
            value.runtime.binder_target_objects = Some(Vec::new());
        }
    }
    if variant == 2 {
        value.runtime.binder_targets = Some(Vec::new());
    }
    if variant == 5 {
        value.runtime.file.timelines[1].binder_index = -1;
    }
    value
}

#[test]
fn linear_target_factory_self_replacement_preserves_live_cursor_and_new_sibling_order() {
    for variant in [0, 3, 6, 7, 9] {
        let mut value = linear_self_replacement_playback(variant);
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 2.5)
            .unwrap();
        let state = value.state.as_ref().unwrap();
        let count = if variant == 7 { 2 } else { 1 };
        assert_eq!(state.timeline_parents.len(), count, "variant {variant}");
        assert_eq!(
            state.timeline_parents[0].child.unwrap().consumed_mask(),
            u32::MAX & !1
        );
        assert_eq!(
            state.timeline_parents[0].child.unwrap().clock.local_age,
            0.0
        );
        assert_eq!(quads(&value).len(), count - 1);
        if variant == 7 {
            assert_eq!(
                state.timeline_parents[1].child.unwrap().consumed_mask(),
                u32::MAX
            );
            assert_eq!(
                state.timeline_parents[0]
                    .linear
                    .as_ref()
                    .unwrap()
                    .target_indices,
                [0, 1]
            );
            assert_eq!(
                state.timeline_parents[1]
                    .linear
                    .as_ref()
                    .unwrap()
                    .target_indices,
                [1, 0]
            );
        }
        assert_eq!(state.timeline_parents[0].point.is_some(), variant == 6);
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 0.0)
            .unwrap();
        assert_eq!(quads(&value).len(), count);
        assert!(
            value
                .state
                .as_ref()
                .unwrap()
                .timeline_parents
                .iter()
                .all(|p| p.child.unwrap().consumed_mask() == u32::MAX)
        );
    }
}

#[test]
fn linear_target_factory_self_replacement_rejects_freed_storage_before_deletion() {
    for variant in [1, 2, 4, 5, 8] {
        let mut value = linear_self_replacement_playback(variant);
        let state = value.state.as_mut().unwrap();
        let old = state.timeline_parents[0].child.unwrap();
        assert_eq!(
            state.advance(&value.runtime, 0.0).unwrap_err(),
            "staged playback: REST self-replacement leaves freed Timeline storage",
            "variant {variant}"
        );
        assert_eq!(state.timeline_parents.len(), 1);
        assert_eq!(state.timeline_parents[0].child.unwrap().clock, old.clock);
        assert_eq!(state.timeline_parents[0].linear.is_some(), variant != 4);
        assert!(!state.document_reset_pending);
    }
}

#[test]
fn linear_target_factory_repeated_self_replacement_bounds_owned_storage() {
    for kind in [1, 4] {
        let mut file = rest_self_fixture();
        file.binders = linear_scheduler_file(0, 0, 0).binders;
        file.binders[0].binder_type = kind;
        file.timelines[0].binder_index = 0;
        let mut value = linear_target_playback(&file, &[]);
        let mut previous = None;
        for _ in 0..64 {
            value
                .state
                .as_mut()
                .unwrap()
                .advance(&value.runtime, 2.5)
                .unwrap();
            let state = value.state.as_ref().unwrap();
            assert_eq!(state.timeline_parents.len(), 1);
            assert_eq!(state.roots.len(), 1);
            assert_eq!(
                state.timeline_parents[0].child.unwrap().clock.local_age,
                0.0
            );
            assert_eq!(state.instances.curve_ages(0).local, 2.5);
            assert_eq!(state.instances.common_tree_states(0).len(), 2);
            let id = state.instances.root_id(0).unwrap();
            assert!(previous.is_none_or(|old| id > old));
            previous = Some(id);
            assert_eq!(quads(&value).len(), 1);
        }
    }
}

#[test]
#[ignore = "CPU: requires probe-linear-target-factory.py isolated original self-replacement observations"]
fn compare_original_linear_target_self_replacement_with_owned_playback() {
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let outcomes: Value = serde_json::from_slice(
        &std::fs::read(output.join("linear-target-factory-self-outcomes.json")).unwrap(),
    )
    .unwrap();
    for outcome in outcomes.as_array().unwrap() {
        let variant = outcome["variant"].as_u64().unwrap() as usize;
        let mut value = linear_self_replacement_playback(variant);
        if outcome["returnCode"] == 139 {
            assert_eq!(
                value
                    .state
                    .as_mut()
                    .unwrap()
                    .advance(&value.runtime, 0.0)
                    .unwrap_err(),
                "staged playback: REST self-replacement leaves freed Timeline storage"
            );
            assert_eq!(value.state.as_ref().unwrap().timeline_parents.len(), 1);
            continue;
        }
        let original: Value = serde_json::from_slice(
            &std::fs::read(output.join(outcome["observationsFile"].as_str().unwrap())).unwrap(),
        )
        .unwrap();
        let mut expected_quads = 0;
        for (delta, stage, events) in [
            (2.5, "final", "events"),
            (0.0, "afterNextPrepare", "nextEvents"),
        ] {
            value
                .state
                .as_mut()
                .unwrap()
                .advance(&value.runtime, delta)
                .unwrap();
            let state = value.state.as_ref().unwrap();
            let children = original[stage]["children"].as_array().unwrap();
            assert_eq!(
                state.timeline_parents.len(),
                children.len(),
                "variant {variant} {stage}"
            );
            for (parent, native) in state.timeline_parents.iter().zip(children) {
                let timeline = parent.child.unwrap();
                assert_eq!(
                    timeline.clock.local_age.to_bits(),
                    native["inner"]["age"].as_u64().unwrap() as u32
                );
                assert_eq!(
                    timeline.consumed_mask(),
                    native["inner"]["consumed"].as_u64().unwrap() as u32
                );
                assert_eq!(
                    parent.binder_lifecycle().unwrap().clock.local_age.to_bits(),
                    native["clock"]["age"].as_u64().unwrap() as u32
                );
                if let Some(linear) = &parent.linear {
                    assert_eq!(json!(linear.target_indices), native["targets"]);
                }
            }
            expected_quads += original[events]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["kind"] == "effector")
                .count();
            assert_eq!(
                quads(&value).len(),
                expected_quads,
                "variant {variant} {stage}"
            );
        }
    }
    std::fs::write(output.join("linear-target-factory-self-rust-comparison.json"), serde_json::to_vec_pretty(&json!({
        "safeCases": 5, "prepareBoundaries": 10, "guardedNativeFreedStorageCases": 5, "differences": 0,
        "scope": "Controlled original Scheduler Prepare / Linear or Point inner Timeline REST self-replacement. Five safe variants compare ordered owner count, Linear target identities, owner/inner local ages, inner consumed masks and first/next Prepare dispatch counts; production Emitter/particle output counts match native inert Effector visits. Five isolated native SIGSEGV variants require production diagnostic before deletion. Original physical pool slots, full flags/nominal life, resource classes, complete Time/Numeric/host/shared RNG/GPU not compared."
    })).unwrap()).unwrap();
}

#[test]
#[ignore = "CPU: requires probe-linear-target-factory.py original Scheduler Linear observations"]
fn compare_original_linear_target_factory_with_owned_construction() {
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("linear-target-factory-client-probe.json")).unwrap(),
    )
    .unwrap();
    let (mut compared, mut excluded, mut objects) = (0, 0, 0);
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        let start = case["startMode"].as_i64().unwrap() as i32;
        let goal = case["goalMode"].as_i64().unwrap() as i32;
        let count = case["targetCount"].as_i64().unwrap().max(0) as usize;
        let expected_children = case["afterFactory"]["children"].as_array().unwrap();
        let requested = match (start & 3, goal & 3) {
            (0, 0) => 1,
            (0, 1) | (1, 0) => count,
            (1, 1) => count * count.saturating_sub(1),
            _ => 0,
        };
        if case["retired"] == false
            && (expected_children.len() != requested
                || (case["querySuccessMask"] == 3
                    && expected_children
                        .iter()
                        .any(|n| n["initialized"] == true && n["inner"].is_null())))
        {
            excluded += 1;
            continue;
        }
        let mut file =
            linear_scheduler_file(start, goal, case["generateDelay"].as_i64().unwrap() as i32);
        file.binders[0].binder_type = case["binderType"].as_u64().unwrap() as u32;
        file.binders[0].life = -1;
        file.timelines[0].items[0].end_time = 30;
        let mut source = linear_target_source(0.0);
        let success = case["querySuccessMask"].as_u64().unwrap();
        source
            .targets
            .retain(|t| (t.id == 4 && success & 1 != 0) || (t.id == 7 && success & 2 != 0));
        let runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&source.targets)
            .unwrap()
            .with_binder_target_objects(&vec![source; count])
            .unwrap();
        let (mut roots, mut parents, mut loops, mut events) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        stage_timeline(
            &runtime,
            &file.timelines[0],
            0,
            0.0,
            Some(0),
            true,
            false,
            (0, -1),
            false,
            true,
            &mut roots,
            &mut parents,
            &mut loops,
            &mut events,
        )
        .unwrap();
        let mut core =
            super::super::scheduler_ordinary::SchedulerOrdinaryState::new(&file.schedulers[0]);
        if case["retired"] == true {
            core.retire();
        }
        let created = construct_scheduler_definition(
            &runtime,
            &parents[0],
            f32::from_bits(case["inputAge"].as_u64().unwrap() as u32),
        )
        .unwrap();
        let mut children = Vec::new();
        if !core.retired() {
            for (index, parent) in created.into_iter().enumerate() {
                install_scheduler_definition(parent, index, &core, &roots, &mut parents, None);
                let parent = &parents[index];
                let linear = parent.linear.as_ref().unwrap();
                let clock = linear.instance.lifecycle.clock;
                let inner = parent.child.map(|n| json!({"age":n.clock.local_age.to_bits(),"total":n.clock.total_age.to_bits(),"previous":n.clock.previous_age.to_bits(),"life":n.clock.nominal_life.to_bits(),"flags":n.raw_flags(),"ordinary":parent.scheduler_identity.0,"consumed":n.consumed_mask()}));
                children.push(json!({"targets":linear.target_indices,"clock":{"age":clock.local_age.to_bits(),"total":clock.total_age.to_bits(),"previous":clock.previous_age.to_bits(),"delay":clock.delay.to_bits(),"flags":linear.instance.lifecycle.raw_flags(),"lifeEnabled":linear.instance.lifecycle.life_limit_enabled},"initialized":linear.instance.initialized,"inner":inner}));
            }
        }
        core.set_registered_children(children.len());
        let occupancy = children.len() + children.iter().filter(|n| !n["inner"].is_null()).count();
        let actual = json!({"parentFlags":core.flags,"children":children,"freeCount":8-occupancy});
        let mut expected = case["afterFactory"].clone();
        for field in ["countGetters", "queryTargets"] {
            expected.as_object_mut().unwrap().remove(field);
        }
        assert_eq!(actual, expected, "case {ordinal}");
        compared += 1;
        objects += occupancy;
    }
    std::fs::write(output.join("linear-target-factory-rust-comparison.json"), serde_json::to_vec_pretty(&json!({"cases":compared,"nativeCapacityCasesExcluded":excluded,"semanticObjects":objects,"differences":0,"productionOwnedConstructionCompared":true,"fullStagedPhasesCompared":false,"scope":"Production Scheduler Linear/LinearAdjust target expansion, selected source Linear/Timeline construction and attach inheritance versus original factory boundary. Ordered endpoint identities, complete Linear clocks/flags/pending/gates/delay/initialized, child Timeline clocks/life/flags/ordinary identity/consumed mask and logical occupancy compared. Native artificial capacity8 exhaustion excluded; independent oracle covers all61440. Controlled Document/parent/count/query/matrix update/coefficients/injection. Query/getter count and matrices/numeric/direction omitted. No complete phases/resources/RNG/live host/GPU."})).unwrap()).unwrap();
}

#[test]
fn linear_item_factory_caster_and_one_list_use_independent_endpoint_sources() {
    for kind in [1, 4] {
        for (start, goal, targets, delays, positions) in [
            (0, 0, vec![[-1, -1]], vec![0.0], vec![101.5]),
            (
                0,
                1,
                vec![[-1, 0], [-1, 1]],
                vec![0.0, 2.0],
                vec![56.5, 61.5],
            ),
            (
                1,
                0,
                vec![[0, -1], [1, -1]],
                vec![0.0, 2.0],
                vec![56.5, 61.5],
            ),
        ] {
            let mut file = linear_item_file(start + 4, goal + 4, 2);
            file.binders[0].binder_type = kind;
            let mut value = linear_target_playback(
                &file,
                &[linear_target_source(10.0), linear_target_source(20.0)],
            );
            step(&mut value, 0.0);
            let state = value.state.as_ref().unwrap();
            assert_eq!(
                state
                    .roots
                    .iter()
                    .map(|r| r.linear_binder.as_ref().unwrap().target_indices)
                    .collect::<Vec<_>>(),
                targets
            );
            assert_eq!(
                state
                    .roots
                    .iter()
                    .map(|r| r
                        .linear_binder
                        .as_ref()
                        .unwrap()
                        .instance
                        .lifecycle
                        .clock
                        .delay)
                    .collect::<Vec<_>>(),
                delays
            );
            assert_eq!(quads(&value).len(), 1);
            step(&mut value, 2.0);
            for (root, expected) in value.state.as_ref().unwrap().roots.iter().zip(positions) {
                near(root.base.position[0], expected);
            }
            assert_eq!(quads(&value).len(), targets.len());
        }
    }
}

#[test]
fn linear_item_factory_cartesian_order_skips_diagonal_and_uses_goal_delay() {
    let file = linear_item_file(1, 1, 2);
    let mut value = linear_target_playback(
        &file,
        &[
            linear_target_source(10.0),
            linear_target_source(20.0),
            linear_target_source(30.0),
        ],
    );
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(
        state
            .roots
            .iter()
            .map(|r| r.linear_binder.as_ref().unwrap().target_indices)
            .collect::<Vec<_>>(),
        [[0, 1], [0, 2], [1, 0], [1, 2], [2, 0], [2, 1]]
    );
    assert_eq!(
        state
            .roots
            .iter()
            .map(|r| r
                .linear_binder
                .as_ref()
                .unwrap()
                .instance
                .lifecycle
                .clock
                .delay)
            .collect::<Vec<_>>(),
        [2.0, 4.0, 0.0, 4.0, 0.0, 2.0]
    );
    assert_eq!(quads(&value).len(), 2);
    step(&mut value, 4.0);
    assert_eq!(quads(&value).len(), 6);
    assert_eq!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .unwrap()
            .registered_children(),
        6
    );
}

#[test]
fn linear_item_factory_empty_or_single_pair_list_consumes_without_retry() {
    for (start, goal, sources) in [
        (0, 1, vec![]),
        (1, 0, vec![]),
        (1, 1, vec![]),
        (1, 1, vec![linear_target_source(10.0)]),
    ] {
        let file = linear_item_file(start, goal, 0);
        let mut value = linear_target_playback(&file, &sources);
        step(&mut value, 0.0);
        let state = value.state.as_ref().unwrap();
        assert!(state.roots.is_empty());
        assert_eq!(
            state.timeline_parents[0].child.unwrap().consumed_mask(),
            u32::MAX
        );
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default()
                    .target_objects(&[linear_target_source(20.0), linear_target_source(30.0)]),
            )
            .unwrap();
        assert!(value.state.as_ref().unwrap().roots.is_empty());
        assert!(quads(&value).is_empty());
    }
}

#[test]
fn linear_item_factory_retains_ordinals_caches_and_failed_birth_gate() {
    let file = linear_item_file(1, 1, 2);
    let mut value = linear_target_playback(
        &file,
        &[
            linear_target_source(10.0),
            linear_target_source(20.0),
            linear_target_source(30.0),
        ],
    );
    step(&mut value, 0.0);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default()
                .target_objects(&[linear_target_source(11.0), linear_target_source(22.0)]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    let missing_start = &state.roots[4]
        .linear_binder
        .as_ref()
        .unwrap()
        .instance
        .state;
    assert_eq!(missing_start.targets.map(|t| t.position[0]), [30.0, 14.0]);
    assert_eq!(
        state.roots[0]
            .linear_binder
            .as_ref()
            .unwrap()
            .instance
            .state
            .targets
            .map(|t| t.position[0]),
        [11.0, 25.0]
    );
    assert_eq!(
        state.instances.root_id(5),
        None,
        "missing start at delayed birth"
    );
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().target_objects(&[linear_target_source(12.0)]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(
        state.roots[0]
            .linear_binder
            .as_ref()
            .unwrap()
            .instance
            .state
            .targets
            .map(|t| t.position[0]),
        [12.0, 25.0]
    );
    assert_eq!(
        state.instances.root_id(1),
        None,
        "missing goal at delayed birth"
    );
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().target_objects(&[
                linear_target_source(13.0),
                linear_target_source(23.0),
                linear_target_source(33.0),
            ]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    for i in [1, 3, 5] {
        assert!(
            state.roots[i]
                .linear_binder
                .as_ref()
                .unwrap()
                .instance
                .initialized
        );
        assert_eq!(state.instances.root_id(i), None, "no delayed birth retry");
    }
    assert_eq!(state.roots.len(), 6);
}

#[test]
fn linear_item_factory_endpoint_listener_caches_are_independent() {
    let mut file = linear_item_file(1, 1, 0);
    file.binders[0].vfx_scale_enabled = true;
    let mut a = linear_target_source(10.0);
    let mut b = linear_target_source(20.0);
    a.vfx_scale = 2.0;
    b.vfx_scale = 5.0;
    let mut value = linear_target_playback(&file, &[a.clone(), b.clone()]);
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(
        state.roots[0]
            .linear_binder
            .as_ref()
            .unwrap()
            .instance
            .state
            .endpoint_vfx_scales,
        [2.0, 5.0]
    );
    assert_eq!(
        state.roots[1]
            .linear_binder
            .as_ref()
            .unwrap()
            .instance
            .state
            .endpoint_vfx_scales,
        [5.0, 2.0]
    );
    a.vfx_scale = 9.0;
    b.vfx_scale = 8.0;
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().target_objects(&[a, b]),
        )
        .unwrap();
    assert_eq!(
        value.state.as_ref().unwrap().roots[0]
            .linear_binder
            .as_ref()
            .unwrap()
            .instance
            .state
            .endpoint_vfx_scales,
        [2.0, 5.0]
    );
}

#[test]
fn linear_item_factory_due_input_reads_current_list_and_signed_delay() {
    let mut file = linear_item_file(0, 1, 65533);
    file.timelines[0].items[0].start_time = 2;
    let mut value = linear_target_playback(&file, &[]);
    step(&mut value, 0.0);
    assert!(value.state.as_ref().unwrap().roots.is_empty());
    value
        .advance_with(
            4.5 / 30.0,
            VfxFrameInputs::default()
                .target_objects(&[linear_target_source(10.0), linear_target_source(20.0)]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 2);
    assert_eq!(
        state.roots[1]
            .linear_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .clock
            .delay,
        -3.0
    );
    assert_eq!(
        state.roots[1]
            .linear_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .clock
            .total_age,
        2.5
    );
    assert_eq!(quads(&value).len(), 2);
}

#[test]
fn linear_item_factory_pending_birth_defers_life_check_and_consumes_gate_on_failure() {
    for query_success in [false, true] {
        let mut file = linear_item_file(0, 1, 5);
        file.binders[0].life = 0;
        let mut source = linear_target_source(20.0);
        if !query_success {
            source.targets.retain(|t| t.id != 7);
        }
        let mut value = linear_target_playback(&file, &[linear_target_source(10.0), source]);
        step(&mut value, 0.0);
        let waiting = &value.state.as_ref().unwrap().roots[1]
            .linear_binder
            .as_ref()
            .unwrap()
            .instance;
        assert_eq!(waiting.lifecycle.raw_flags() & 0x1ff, 1);
        assert!(!waiting.lifecycle.life_limit_enabled);
        step(&mut value, 5.0);
        let root = value
            .state
            .as_ref()
            .unwrap()
            .roots
            .iter()
            .find(|r| r.linear_binder.as_ref().unwrap().target_indices == [-1, 1])
            .unwrap();
        let born = &root.linear_binder.as_ref().unwrap().instance;
        assert!(born.initialized);
        assert!(!born.lifecycle.retired());
        assert!(born.lifecycle.life_limit_enabled);
        assert_eq!(born.lifecycle.raw_flags() & 0x1ff, 0);
        assert_eq!(
            born.lifecycle.clock.local_age.to_bits(),
            (-0.0f32).to_bits()
        );
        assert_eq!(
            born.lifecycle.registered_children(),
            u16::from(query_success)
        );
        step(&mut value, 1.0);
        assert!(
            value
                .state
                .as_ref()
                .unwrap()
                .roots
                .iter()
                .filter_map(|r| r.linear_binder.as_ref())
                .all(|r| r.instance.lifecycle.retired())
        );
    }
}

#[test]
fn linear_item_factory_unused_endpoint_modes_do_not_query_or_construct() {
    for start in 0..8 {
        for goal in 0..8 {
            if start & 3 < 2 && goal & 3 < 2 {
                continue;
            }
            let mut file = linear_item_file(start, goal, 2);
            file.binders[0].data = None;
            file.binders[0]
                .properties_start
                .as_mut()
                .unwrap()
                .bind_target_point_type = 99;
            file.binders[0]
                .properties_goal
                .as_mut()
                .unwrap()
                .bind_target_point_type = 99;
            let mut value = VfxPlayback::new(
                VfxRuntime::new(&file)
                    .with_binder_target_snapshot(&[])
                    .unwrap(),
            );
            assert_eq!(value.fallback_reason(), None);
            step(&mut value, 4.0);
            assert!(value.state.as_ref().unwrap().roots.is_empty());
            assert!(quads(&value).is_empty());
        }
    }
}

#[test]
fn linear_item_factory_standalone_and_outer_point_use_actual_timeline_factory() {
    let mut file = linear_item_file(1, 1, 0);
    file.schedulers.clear();
    let sources = [linear_target_source(10.0), linear_target_source(20.0)];
    let mut value = linear_target_playback(&file, &sources);
    step(&mut value, 0.0);
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 2);
    assert_eq!(value.state.as_ref().unwrap().timeline_parents.len(), 1);
    let outer = point_target_file(0).binders[0].clone();
    file.binders.push(outer);
    file.timelines[0].binder_index = 1;
    file.schedulers = linear_item_file(1, 1, 0).schedulers;
    let mut value = linear_target_playback(&file, &sources);
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 2);
    assert_eq!(state.roots.len(), 4);
    assert_eq!(quads(&value).len(), 4);
}

#[test]
fn linear_item_factory_loop_retains_old_objects_and_uses_new_pairs() {
    let mut file = linear_item_file(1, 1, 0);
    file.timelines[0].loop_start = 0;
    file.timelines[0].loop_end = 3;
    let mut value = linear_target_playback(
        &file,
        &[linear_target_source(10.0), linear_target_source(20.0)],
    );
    step(&mut value, 0.0);
    let first_id = value.state.as_ref().unwrap().instances.root_id(0);
    value
        .advance_with(
            3.0 / 30.0,
            VfxFrameInputs::default().target_objects(&[
                linear_target_source(11.0),
                linear_target_source(22.0),
                linear_target_source(33.0),
            ]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 8);
    assert_eq!(state.instances.root_id(0), first_id);
    assert_eq!(
        state.roots[7]
            .linear_binder
            .as_ref()
            .unwrap()
            .target_indices,
        [2, 1]
    );
    assert_eq!(quads(&value).len(), 8);
}

#[test]
fn linear_item_factory_retired_timeline_rejects_all_due_pairs() {
    let mut file = linear_item_file(1, 1, 0);
    file.timelines[0]
        .clips
        .push(crate::parser::AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::End),
            ..Default::default()
        });
    file.timelines[0].clip_count = 1;
    let mut end = file.timelines[0].items[0];
    end.binder_index = -1;
    end.emitter_index = -1;
    end.clip_index = 0;
    file.timelines[0].items.insert(0, end);
    let mut value = linear_target_playback(
        &file,
        &[linear_target_source(10.0), linear_target_source(20.0)],
    );
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert!(state.document_ended);
    assert!(state.roots.is_empty());
    assert!(quads(&value).is_empty());
    assert_eq!(
        state.timeline_parents[0]
            .child
            .unwrap()
            .registered_children(),
        1
    );
    assert_eq!(
        state.timeline_parents[0].child.unwrap().consumed_mask(),
        u32::MAX
    );
}

#[test]
#[ignore = "CPU: requires probe-linear-item-factory.py original Item Linear factory observations"]
fn compare_original_linear_item_factory_with_owned_construction() {
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("linear-item-factory-client-probe.json")).unwrap(),
    )
    .unwrap();
    let (mut compared, mut excluded, mut objects) = (0, 0, 0);
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        let start = case["startMode"].as_i64().unwrap() as i32;
        let goal = case["goalMode"].as_i64().unwrap() as i32;
        let count = case["targetCount"].as_i64().unwrap().max(0) as usize;
        let expected_children = case["afterFactory"]["children"].as_array().unwrap();
        let requested = match (start & 3, goal & 3) {
            (0, 0) => 1,
            (0, 1) | (1, 0) => count,
            (1, 1) => count * count.saturating_sub(1),
            _ => 0,
        };
        if case["retired"] == false
            && (expected_children.len() != requested
                || (case["querySuccessMask"] == 3
                    && expected_children
                        .iter()
                        .any(|n| n["initialized"] == true && n["inner"].is_null())))
        {
            excluded += 1;
            continue;
        }
        let mut file =
            linear_item_file(start, goal, case["generateDelay"].as_i64().unwrap() as i32);
        file.binders[0].binder_type = case["binderType"].as_u64().unwrap() as u32;
        file.binders[0].life = -1;
        file.timelines[0].items[0].end_time = 30;
        file.emitters[0].particle_items.clear();
        file.emitters[0].emitter_items.clear();
        let mut source = linear_target_source(0.0);
        let success = case["querySuccessMask"].as_u64().unwrap();
        source
            .targets
            .retain(|t| (t.id == 4 && success & 1 != 0) || (t.id == 7 && success & 2 != 0));
        let runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&source.targets)
            .unwrap()
            .with_binder_target_objects(&vec![source; count])
            .unwrap();
        let mut state = StagedPlayback::new(&runtime, &Default::default()).unwrap();
        let template = state.timeline_parents[0].templates[0].clone();
        let age = f32::from_bits(case["inputAge"].as_u64().unwrap() as u32);
        let mut roots = Vec::new();
        state
            .instances
            .control_roots(&file, |preparation| {
                for plan in item_factory_births(&runtime, 0) {
                    let mut root = template.clone();
                    root.point_birth = plan.point;
                    root.linear_birth = plan.linear;
                    root.life = 30.0;
                    let index = preparation.add_binder_root(root.index, root.life, root.seed)?;
                    root.construct_binder(&runtime, 0, age, 0.0, index, preparation)?;
                    if case["retired"] == true {
                        preparation.destroy_root(index)?;
                    } else {
                        roots.push((index, root));
                    }
                }
                Ok(())
            })
            .unwrap();
        let mut children = Vec::new();
        for (index, root) in roots {
            let linear = root.linear_binder.as_ref().unwrap();
            let clock = linear.instance.lifecycle.clock;
            let common = state.instances.common_tree_states(index);
            let inner = common
                .first()
                .map(|n| json!({"age":n.age.to_bits(),"total":n.total.to_bits(),"flags":n.flags}));
            children.push(json!({"targets":linear.target_indices,"clock":{"age":clock.local_age.to_bits(),"total":clock.total_age.to_bits(),"previous":clock.previous_age.to_bits(),"delay":clock.delay.to_bits(),"flags":linear.instance.lifecycle.raw_flags(),"lifeEnabled":linear.instance.lifecycle.life_limit_enabled},"initialized":linear.instance.initialized,"inner":inner}));
        }
        let occupancy = children.len() + children.iter().filter(|n| !n["inner"].is_null()).count();
        let flags = if case["retired"] == true {
            0x40001u32
        } else {
            0x3f000001u32
        };
        let actual = json!({"parentFlags":flags|(children.len() as u32)<<9,"children":children,"freeCount":8-occupancy});
        let mut expected = case["afterFactory"].clone();
        for field in ["countGetters", "queryTargets", "emitterCalls"] {
            expected.as_object_mut().unwrap().remove(field);
        }
        for child in expected["children"].as_array_mut().unwrap() {
            if let Some(inner) = child["inner"].as_object_mut() {
                for field in ["previous", "life"] {
                    inner.remove(field);
                }
            }
        }
        assert_eq!(actual, expected, "case {ordinal}");
        compared += 1;
        objects += occupancy;
    }
    std::fs::write(output.join("linear-item-factory-rust-comparison.json"), serde_json::to_vec_pretty(&json!({"cases":compared,"nativeCapacityCasesExcluded":excluded,"semanticObjects":objects,"differences":0,"productionOwnedConstructionCompared":true,"fullStagedPhasesCompared":false,"scope":"Production Item Linear/LinearAdjust expansion, selected endpoint Root/Linear constructor and actual trace Emitter construction/free versus original factory boundary. Ordered endpoint identities, complete Linear clocks/flags/gates/delay/initialized and child age/total/flags plus logical occupancy compared. Native artificial capacity8 exhaustion excluded; independent oracle covers all61440. Parent fixture/mode0, queries/matrix/curves and Emitter resources controlled. Native getter/query counts, matrices/numeric/direction and child previous/life omitted. No complete Time/Prepare/Numeric/resources/live host/shared RNG/GPU."})).unwrap()).unwrap();
}

#[test]
fn point_item_factory_empty_list_consumes_item_without_caster_fallback_or_retry() {
    let file = point_item_file(2);
    let mut value = point_target_playback(&file, &[]);
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert!(state.roots.is_empty());
    assert_eq!(
        state.timeline_parents[0].child.unwrap().consumed_mask(),
        u32::MAX
    );
    assert_eq!(
        state.timeline_parents[0]
            .child
            .unwrap()
            .registered_children(),
        0
    );
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().target_objects(&[target_object_source(10.0)]),
        )
        .unwrap();
    assert!(value.state.as_ref().unwrap().roots.is_empty());
    assert!(quads(&value).is_empty());
}

#[test]
fn point_item_factory_independent_delays_current_sources_and_missing_ordinal() {
    let file = point_item_file(2);
    let mut value = point_target_playback(
        &file,
        &[
            target_object_source(10.0),
            target_object_source(20.0),
            target_object_source(30.0),
        ],
    );
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 3);
    assert_eq!(
        state.timeline_parents[0]
            .child
            .unwrap()
            .registered_children(),
        3
    );
    for (i, root) in state.roots.iter().enumerate() {
        let point = root.point_binder.as_ref().unwrap();
        assert_eq!(point.target_index, i as i32);
        assert_eq!(point.instance.lifecycle.clock.delay, (i * 2) as f32);
    }
    assert_eq!(
        quads(&value)
            .iter()
            .map(|q| q.position[0])
            .collect::<Vec<_>>(),
        [10.0]
    );
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default()
                .target_objects(&[target_object_source(11.0), target_object_source(22.0)]),
        )
        .unwrap();
    assert_eq!(
        quads(&value)
            .iter()
            .map(|q| q.position[0])
            .collect::<Vec<_>>(),
        [11.0, 22.0]
    );
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().target_objects(&[target_object_source(12.0)]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 3);
    assert!(
        state.roots[2]
            .point_binder
            .as_ref()
            .unwrap()
            .instance
            .initialized
    );
    assert_eq!(state.instances.root_id(2), None);
    assert_eq!(
        state.roots[1]
            .point_binder
            .as_ref()
            .unwrap()
            .instance
            .state
            .matrix
            .position[0],
        22.0
    );
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().target_objects(&[
                target_object_source(13.0),
                target_object_source(23.0),
                target_object_source(33.0),
            ]),
        )
        .unwrap();
    assert_eq!(value.state.as_ref().unwrap().instances.root_id(2), None);
    assert_eq!(
        quads(&value)
            .iter()
            .map(|q| q.position[0])
            .collect::<Vec<_>>(),
        [13.0, 23.0]
    );
}

#[test]
fn point_item_factory_due_input_reads_current_count_and_signed_delay() {
    let mut file = point_item_file(-3);
    file.timelines[0].items[0].start_time = 3;
    let mut value = point_target_playback(&file, &[target_object_source(10.0)]);
    step(&mut value, 0.0);
    assert!(value.state.as_ref().unwrap().roots.is_empty());
    value
        .advance_with(
            5.0 / 30.0,
            VfxFrameInputs::default()
                .target_objects(&[target_object_source(20.0), target_object_source(30.0)]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 2);
    for (i, root) in state.roots.iter().enumerate() {
        let point = root.point_binder.as_ref().unwrap();
        assert_eq!(point.instance.lifecycle.clock.local_age, 2.0);
        assert_eq!(point.instance.lifecycle.clock.delay, -3.0 * i as f32);
        assert_eq!(state.instances.curve_ages(i).local, 2.0);
        assert_eq!(state.instances.particles(i).next().unwrap().age, 0.0);
    }
    assert_eq!(
        quads(&value)
            .iter()
            .map(|q| q.position[0])
            .collect::<Vec<_>>(),
        [20.0, 30.0]
    );
}

#[test]
fn point_item_factory_unused_modes_skip_curves_objects_and_children() {
    for mode in [2, 3, 6, 7] {
        let mut file = point_item_file(2);
        file.binders[0]
            .properties_start
            .as_mut()
            .unwrap()
            .bind_point_type = mode;
        file.binders[0].data = None;
        let mut value = point_target_playback(&file, &[target_object_source(10.0)]);
        step(&mut value, 0.0);
        let state = value.state.as_ref().unwrap();
        assert!(state.roots.is_empty());
        assert_eq!(
            state.timeline_parents[0].child.unwrap().consumed_mask(),
            u32::MAX
        );
    }
}

#[test]
fn point_item_factory_standalone_timeline_uses_actual_item_parent() {
    let mut file = point_item_file(0);
    file.schedulers.clear();
    let mut value = point_target_playback(
        &file,
        &[target_object_source(10.0), target_object_source(20.0)],
    );
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 1);
    assert_eq!(state.timeline_parents[0].scheduler_index, None);
    assert_eq!(state.roots.len(), 2);
    assert_eq!(
        quads(&value)
            .iter()
            .map(|q| q.position[0])
            .collect::<Vec<_>>(),
        [10.0, 20.0]
    );
}

#[test]
fn point_item_factory_outer_point_expands_item_targets_per_timeline() {
    let mut file = point_target_file(0);
    let mut inner = file.binders[0].clone();
    inner.data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 1.0)]));
    file.binders.push(inner);
    file.timelines[0].items[0].binder_index = 1;
    let mut value = point_target_playback(
        &file,
        &[target_object_source(10.0), target_object_source(20.0)],
    );
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 2);
    assert_eq!(state.roots.len(), 4);
    assert_eq!(
        state.timeline_parents[0]
            .child
            .unwrap()
            .registered_children(),
        2
    );
    assert_eq!(
        state.timeline_parents[1]
            .child
            .unwrap()
            .registered_children(),
        2
    );
    assert_eq!(
        quads(&value)
            .iter()
            .map(|q| q.position[0])
            .collect::<Vec<_>>(),
        [10.0, 20.0, 10.0, 20.0]
    );
}

#[test]
fn point_item_factory_loop_uses_new_count_and_preserves_previous_objects() {
    let mut file = point_item_file(0);
    file.timelines[0].loop_start = 0;
    file.timelines[0].loop_end = 3;
    let mut value = point_target_playback(&file, &[target_object_source(10.0)]);
    step(&mut value, 0.0);
    let original_id = value.state.as_ref().unwrap().instances.root_id(0);
    value
        .advance_with(
            3.0 / 30.0,
            VfxFrameInputs::default()
                .target_objects(&[target_object_source(20.0), target_object_source(30.0)]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 3);
    assert_eq!(state.instances.root_id(0), original_id);
    assert_ne!(state.instances.root_id(1), original_id);
    assert_eq!(
        state
            .roots
            .iter()
            .map(|r| r.point_binder.as_ref().unwrap().target_index)
            .collect::<Vec<_>>(),
        [0, 0, 1]
    );
}

#[test]
#[ignore = "CPU: requires probe-point-item-factory.py original Item Point factory observations"]
fn compare_original_point_item_factory_with_owned_construction() {
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("point-item-factory-client-probe.json")).unwrap(),
    )
    .unwrap();
    let mut compared = 0;
    let mut excluded = 0;
    let mut objects = 0;
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        let mode = case["binding"].as_i64().unwrap() as i32;
        let count = case["targetCount"].as_i64().unwrap() as i32;
        let delay = case["generateDelay"].as_i64().unwrap() as i32;
        let expected_children = case["afterFactory"]["children"].as_array().unwrap();
        let requested = match mode & 3 {
            0 => 1,
            1 => count.max(0) as usize,
            _ => 0,
        };
        if case["retired"] == false
            && (expected_children.len() != requested
                || (case["querySuccess"] == true
                    && expected_children
                        .iter()
                        .any(|n| n["initialized"] == true && n["inner"].is_null())))
        {
            excluded += 1;
            continue;
        }
        let mut file = point_item_file(delay);
        file.binders[0].life = -1;
        file.binders[0]
            .properties_start
            .as_mut()
            .unwrap()
            .bind_point_type = mode;
        file.timelines[0].items[0].end_time = 30;
        file.emitters[0].particle_items.clear();
        file.emitters[0].emitter_items.clear();
        let mut source = target_object_source(0.0);
        if case["querySuccess"] == false {
            source.targets.clear();
        }
        let runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&source.targets)
            .unwrap()
            .with_binder_target_objects(&vec![source; count.max(0) as usize])
            .unwrap();
        let mut state = StagedPlayback::new(&runtime, &Default::default()).unwrap();
        let template = state.timeline_parents[0].templates[0].clone();
        let age = f32::from_bits(case["inputAge"].as_u64().unwrap() as u32);
        let mut roots = Vec::new();
        state
            .instances
            .control_roots(&file, |preparation| {
                for plan in item_factory_point_births(&runtime, 0) {
                    let mut root = template.clone();
                    root.point_birth = plan;
                    root.life = 30.0;
                    let index = preparation.add_binder_root(root.index, root.life, root.seed)?;
                    root.construct_binder(&runtime, 0, age, 0.0, index, preparation)?;
                    if case["retired"] == true {
                        preparation.destroy_root(index)?;
                    } else {
                        roots.push((index, root));
                    }
                }
                Ok(())
            })
            .unwrap();
        let mut children = Vec::new();
        for (index, root) in roots {
            let point = root.point_binder.as_ref().unwrap();
            let clock = point.instance.lifecycle.clock;
            let common = state.instances.common_tree_states(index);
            let inner = common
                .first()
                .map(|n| json!({"age":n.age.to_bits(),"total":n.total.to_bits(),"flags":n.flags}));
            children.push(json!({"target":point.target_index,"clock":{"age":clock.local_age.to_bits(),"total":clock.total_age.to_bits(),"previous":clock.previous_age.to_bits(),"delay":clock.delay.to_bits(),"flags":point.instance.lifecycle.raw_flags(),"lifeEnabled":point.instance.lifecycle.life_limit_enabled},"initialized":point.instance.initialized,"inner":inner}));
        }
        let occupancy = children.len() + children.iter().filter(|n| !n["inner"].is_null()).count();
        let flags = if case["retired"] == true {
            0x40001u32
        } else {
            0x3f000001u32
        };
        let actual = json!({"parentFlags":flags|(children.len() as u32)<<9,"children":children,"freeCount":8-occupancy});
        let mut expected = case["afterFactory"].clone();
        for field in ["countGetters", "queryTargets", "emitterCalls"] {
            expected.as_object_mut().unwrap().remove(field);
        }
        for child in expected["children"].as_array_mut().unwrap() {
            if let Some(inner) = child["inner"].as_object_mut() {
                for field in ["previous", "life", "loopStart", "loopEnd"] {
                    inner.remove(field);
                }
            }
        }
        assert_eq!(actual, expected, "case {ordinal}");
        compared += 1;
        objects += occupancy;
    }
    std::fs::write(output.join("point-item-factory-rust-comparison.json"),serde_json::to_vec_pretty(&json!({"cases":compared,"nativeCapacityCasesExcluded":excluded,"semanticObjects":objects,"differences":0,"productionOwnedConstructionCompared":true,"fullStagedPhasesCompared":false,"scope":"Production Item Point expansion, selected target Root/Point constructor and actual trace Emitter construction/free versus original factory boundary. Ordered target identities, complete Point clocks/flags/gates/delay/initialized and child age/total/flags plus logical occupancy compared. Native artificial capacity8 exhaustion excluded; independent oracle covers all2560. Parent fixture/mode0 and query/matrix/curve/Emitter resources controlled. Native getter/query counts and child previous/life/loop clocks omitted. No complete Time/Prepare/Numeric/resources/live host/RNG/GPU."})).unwrap()).unwrap();
}

#[test]
fn point_item_factory_retired_timeline_rejects_all_due_objects() {
    let mut file = point_item_file(0);
    file.timelines[0]
        .clips
        .push(crate::parser::AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::End),
            ..Default::default()
        });
    file.timelines[0].clip_count = 1;
    let mut end = file.timelines[0].items[0];
    end.binder_index = -1;
    end.emitter_index = -1;
    end.clip_index = 0;
    file.timelines[0].items.insert(0, end);
    let mut value = point_target_playback(
        &file,
        &[target_object_source(10.0), target_object_source(20.0)],
    );
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert!(state.document_ended);
    assert!(state.roots.is_empty());
    assert!(quads(&value).is_empty());
    let parent = &state.timeline_parents[0];
    assert!(parent.child.unwrap().retired());
    assert_eq!(
        parent.child.unwrap().registered_children(),
        1,
        "only the END Clip stays linked"
    );
    assert_eq!(parent.child.unwrap().consumed_mask(), u32::MAX);
}

#[test]
fn point_target_factory_independent_delays_positions_and_same_input_preparation() {
    let file = point_target_file(2);
    let sources = [
        target_object_source(10.0),
        target_object_source(20.0),
        target_object_source(30.0),
    ];
    let mut value = point_target_playback(&file, &sources);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 3);
    assert_eq!(state.scheduler_ordinary[0].flags & 511, 0);
    assert_eq!(state.scheduler_ordinary[0].flags >> 9 & 511, 3);
    assert_eq!(state.scheduler_ordinary[0].consumed, u32::MAX);
    assert_eq!(
        state
            .timeline_parents
            .iter()
            .filter(|p| p.child.is_some())
            .count(),
        1
    );
    assert_eq!(
        state
            .timeline_parents
            .iter()
            .map(|p| p.point.as_ref().unwrap().instance.lifecycle.clock.delay)
            .collect::<Vec<_>>(),
        vec![0.0, 2.0, 4.0]
    );
    value.advance(0.0).unwrap();
    assert_eq!(quads(&value).len(), 1);
    assert_eq!(quads(&value)[0].position[0], 10.0);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().target_objects(&sources),
        )
        .unwrap();
    assert_eq!(quads(&value).len(), 2);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().target_objects(&sources),
        )
        .unwrap();
    assert_eq!(
        quads(&value)
            .iter()
            .map(|p| p.position[0])
            .collect::<Vec<_>>(),
        vec![10.0, 20.0, 30.0]
    );
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 3);
    let ids = (0..3)
        .map(|i| state.instances.root_id(i).unwrap())
        .collect::<HashSet<_>>();
    assert_eq!(ids.len(), 3);
    for (index, p) in state.timeline_parents.iter().enumerate() {
        assert_eq!(p.scheduler_identity, (0, -1));
        assert_eq!(p.point.as_ref().unwrap().target_index, index as i32);
        assert_eq!(p.child.unwrap().consumed_mask(), u32::MAX);
        assert_eq!(p.children.len(), 1);
    }
}

#[test]
fn point_target_factory_empty_list_uses_caster_and_full_generate_delay() {
    let file = point_target_file(2);
    let mut value = point_target_playback(&file, &[]);
    let p = &value.state.as_ref().unwrap().timeline_parents[0];
    assert_eq!(p.point.as_ref().unwrap().target_index, -1);
    assert_eq!(
        p.point.as_ref().unwrap().instance.lifecycle.clock.delay,
        2.0
    );
    assert!(p.child.is_none());
    value.advance(0.0).unwrap();
    assert!(quads(&value).is_empty());
    value
        .advance_with(2.0 / 30.0, VfxFrameInputs::default().target_objects(&[]))
        .unwrap();
    assert_eq!(quads(&value).len(), 1);
    assert_eq!(quads(&value)[0].position[0], 100.0);
}

#[test]
fn point_target_list_updates_keep_ordinals_caches_and_do_not_spawn_new_objects() {
    let file = point_target_file(0);
    let mut value = point_target_playback(
        &file,
        &[target_object_source(10.0), target_object_source(20.0)],
    );
    value.advance(0.0).unwrap();
    let moved = [target_object_source(30.0)];
    value
        .advance_with(0.0, VfxFrameInputs::default().target_objects(&moved))
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 2);
    assert_eq!(state.timeline_parents[0].base.position[0], 30.0);
    assert_eq!(
        state.timeline_parents[1].base.position[0], 20.0,
        "missing index keeps old cache, never caster fallback"
    );
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().target_objects(&[
                target_object_source(40.0),
                target_object_source(50.0),
                target_object_source(60.0),
            ]),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 2);
    assert_eq!(state.timeline_parents[0].base.position[0], 40.0);
    assert_eq!(state.timeline_parents[1].base.position[0], 50.0);
    assert_eq!(state.roots.len(), 2);
    assert_eq!(value.fallback_reason(), None);
}

#[test]
fn frame_inputs_commit_target_list_and_owner_pose_together() {
    let file = point_target_file(0);
    let original = [target_object_source(10.0)];
    let mut playback = point_target_playback(&file, &original);
    let initial = playback.runtime.binder_targets.clone();
    let targets = [VfxBinderTargetSnapshot {
        id: 4,
        matrix: VfxBinderMatrix::IDENTITY,
    }];
    let moved = [target_object_source(20.0)];
    let inputs = VfxFrameInputs::default()
        .targets(&targets)
        .target_objects(&moved);
    let mut invalid = preview_camera_view_fixture();
    invalid.camera.position[0] = f32::NAN;
    assert!(!playback.update_to_with(0.25, inputs.view(invalid).scene()));
    assert!(playback.last_update_error().is_some());
    assert_eq!(playback.runtime.binder_targets, initial);
    assert_eq!(
        playback.runtime.binder_target_objects.as_deref(),
        Some(&original[..])
    );
    assert_eq!(playback.seconds, 0.0);

    let inputs = VfxFrameInputs::default()
        .targets(&targets)
        .target_objects(&moved);
    assert!(playback.update_to_with(0.25, inputs));
    assert_eq!(playback.last_update_error(), None);
    assert_eq!(
        playback.runtime.binder_targets.as_deref(),
        Some(&targets[..])
    );
    assert_eq!(
        playback.runtime.binder_target_objects.as_deref(),
        Some(&moved[..])
    );
    assert_eq!(playback.seconds, 0.25);
}

#[test]
fn point_target_inputs_validate_before_clock_provider_or_tree_mutation() {
    let file = point_target_file(0);
    let sources = [target_object_source(10.0)];
    let mut value = point_target_playback(&file, &sources);
    let before = value.runtime.binder_target_objects.clone();
    let mut invalid = sources.to_vec();
    let duplicate = invalid[0].targets[0];
    invalid[0].targets.push(duplicate);
    assert!(
        value
            .advance_with(1.0, VfxFrameInputs::default().target_objects(&invalid))
            .is_err()
    );
    assert_eq!(value.runtime.binder_target_objects, before);
    assert_eq!(value.seconds, 0.0);
    assert_eq!(value.state.as_ref().unwrap().elapsed_frames, 0.0);
    assert!(
        value
            .advance_with(-1.0, VfxFrameInputs::default().target_objects(&sources))
            .is_err()
    );
    assert_eq!(value.runtime.binder_target_objects, before);
    let mut other = value.runtime.clone();
    other.binder_target_objects = None;
    assert!(VfxPlayback::new(other).fallback_reason().is_some());
}

#[test]
fn point_target_due_factory_reads_current_list_and_consumes_mapping_once() {
    let mut file = point_target_file(2);
    file.schedulers[0].items[0].start_time = 3;
    let mut value = point_target_playback(&file, &[target_object_source(10.0)]);
    value.advance(0.0).unwrap();
    assert_eq!(
        value.state.as_ref().unwrap().scheduler_ordinary[0].flags & 511,
        1
    );
    let sources = [
        target_object_source(20.0),
        target_object_source(30.0),
        target_object_source(40.0),
    ];
    value
        .advance_with(
            3.0 / 30.0,
            VfxFrameInputs::default().target_objects(&sources),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 3);
    assert_eq!(state.scheduler_ordinary[0].flags & 511, 0);
    assert_eq!(state.scheduler_ordinary[0].consumed, u32::MAX);
    assert_eq!(quads(&value).len(), 1);
    assert_eq!(quads(&value)[0].position[0], 20.0);
    assert_eq!(
        state.timeline_parents[0].child.unwrap().clock.local_age,
        0.0
    );
    assert_eq!(
        state.timeline_parents[1]
            .point
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .clock
            .local_age,
        0.0
    );
}

#[test]
fn point_target_rest_deletes_only_oldest_ready_point_and_appends_current_list() {
    let mut file = point_target_file(0);
    let target = file.timelines[0].items[0];
    let mut rest = target;
    rest.emitter_index = -1;
    rest.clip_index = 0;
    file.timelines.push(AvfxTimeline {
        binder_index: -1,
        items: vec![rest],
        clips: vec![AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::Reset),
            raw_ints: Some([0, 1, 0, 0]),
            raw_floats: Some([-1.0, 0.0, 0.0, 0.0]),
            ..Default::default()
        }],
        ..Default::default()
    });
    file.schedulers[0].triggers = vec![crate::parser::AvfxSchedulerItem {
        enabled: true,
        start_time: 0,
        timeline_index: 1,
    }];
    let mut value = point_target_playback(
        &file,
        &[
            target_object_source(10.0),
            target_object_source(20.0),
            target_object_source(30.0),
        ],
    );
    value.advance(0.0).unwrap();
    assert_eq!(quads(&value).len(), 3);
    let old = (0..3)
        .map(|i| value.state.as_ref().unwrap().instances.root_id(i).unwrap())
        .collect::<Vec<_>>();
    value.trigger_document(0, 1).unwrap();
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().target_objects(&[target_object_source(70.0)]),
        )
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    let state = value.state.as_ref().unwrap();
    let ordinary = state
        .timeline_parents
        .iter()
        .filter(|p| p.scheduler_identity == (0, -1))
        .collect::<Vec<_>>();
    assert_eq!(ordinary.len(), 3);
    let mut points = ordinary
        .iter()
        .map(|p| (p.prepare_order, p.point.as_ref().unwrap().target_index))
        .collect::<Vec<_>>();
    points.sort();
    assert_eq!(
        points.iter().map(|p| p.1).collect::<Vec<_>>(),
        vec![1, 2, 0]
    );
    assert_eq!(state.roots.len(), 3);
    let ids = (0..3)
        .map(|i| state.instances.root_id(i).unwrap())
        .collect::<HashSet<_>>();
    assert!(!ids.contains(&old[0]));
    assert!(ids.contains(&old[1]));
    assert!(ids.contains(&old[2]));
    assert_eq!(state.scheduler_ordinary[0].flags >> 9 & 511, 4);
    assert!(!state.document_ended);
    assert!(!state.document_reset_pending);
}

#[test]
fn point_target_factory_query_failure_is_per_object_and_never_retries_birth() {
    let file = point_target_file(0);
    let mut missing = target_object_source(20.0);
    missing.targets.clear();
    let mut value = point_target_playback(
        &file,
        &[
            target_object_source(10.0),
            missing,
            target_object_source(30.0),
        ],
    );
    value.advance(0.0).unwrap();
    assert_eq!(quads(&value).len(), 2);
    let state = value.state.as_ref().unwrap();
    let missing = state
        .timeline_parents
        .iter()
        .find(|p| p.point.as_ref().unwrap().target_index == 1)
        .unwrap();
    assert!(missing.child.is_none());
    assert!(missing.point.as_ref().unwrap().instance.initialized);
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().target_objects(&[
                target_object_source(40.0),
                target_object_source(50.0),
                target_object_source(60.0),
            ]),
        )
        .unwrap();
    assert_eq!(quads(&value).len(), 2);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 3);
    assert!(
        state
            .timeline_parents
            .iter()
            .find(|p| p.point.as_ref().unwrap().target_index == 1)
            .unwrap()
            .child
            .is_none()
    );
}

#[test]
fn point_target_object_and_listener_are_independent_of_caster_and_element_ids() {
    let mut file = point_target_file(0);
    let binder = &mut file.binders[0];
    binder
        .properties_start
        .as_mut()
        .unwrap()
        .bind_target_point_type = 0;
    binder.vfx_scale_enabled = true;
    binder.vfx_scale_bias = 1.0;
    let mut source = target_object_source(20.0);
    source.vfx_scale = 2.0;
    source.targets[0].matrix.position[0] = 900.0;
    let mut runtime = VfxRuntime::new(&file)
        .with_binder_object_snapshot(super::super::VfxBinderObjectSnapshot {
            position: [100.0, 0.0, 0.0],
            ..super::super::VfxBinderObjectSnapshot::IDENTITY
        })
        .unwrap()
        .with_binder_target_objects(&[source])
        .unwrap();
    runtime.vfx_scale = 7.0;
    let mut value = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    value.advance(0.0).unwrap();
    let p = &value.state.as_ref().unwrap().timeline_parents[0];
    assert_eq!(p.base.position[0], 20.0);
    assert_eq!(p.point.as_ref().unwrap().instance.state.vfx_scale, 2.0);
    for scale in p.point.as_ref().unwrap().instance.state.scale {
        near(scale, 2.0);
    }
    assert_eq!(quads(&value)[0].position[0], 20.0);
}

#[test]
fn point_target_absolute_time_keeps_equal_reads_and_seeks_with_new_list() {
    let file = point_target_file(0);
    let mut value = point_target_playback(&file, &[target_object_source(10.0)]);
    assert!(value.update_to_with(
        0.0,
        VfxFrameInputs::default().target_objects(&[target_object_source(10.0)])
    ));
    let initial = quads(&value);
    assert!(
        value.update_to_with(
            0.0,
            VfxFrameInputs::default()
                .target_objects(&[target_object_source(20.0), target_object_source(30.0)])
        )
    );
    assert_eq!(quads(&value), initial);
    assert_eq!(
        value.runtime.binder_target_objects.as_ref().unwrap().len(),
        1
    );
    assert!(value.update_to_with(
        2.0 / 30.0,
        VfxFrameInputs::default().target_objects(&[target_object_source(20.0)])
    ));
    assert!(
        value.update_to_with(
            0.0,
            VfxFrameInputs::default()
                .target_objects(&[target_object_source(30.0), target_object_source(40.0)])
        )
    );
    let mut fresh = point_target_playback(
        &file,
        &[target_object_source(30.0), target_object_source(40.0)],
    );
    fresh.advance(0.0).unwrap();
    assert_eq!(quads(&value), quads(&fresh));
    assert_eq!(value.state.as_ref().unwrap().timeline_parents.len(), 2);
}

#[test]
fn point_target_no_scheduler_preview_does_not_silently_use_caster() {
    let mut file = point_target_file(0);
    file.schedulers.clear();
    let value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(100.0))
            .unwrap()
            .with_binder_target_objects(&[target_object_source(10.0), target_object_source(20.0)])
            .unwrap(),
    );
    assert_eq!(
        value.fallback_reason(),
        Some("staged playback: target-list Timeline requires Scheduler factory")
    );
}

#[test]
fn point_target_factory_unused_binding_modes_do_not_allocate_or_query() {
    for binding in [2, 3, 6, 7] {
        let mut file = point_target_file(0);
        file.binders[0]
            .properties_start
            .as_mut()
            .unwrap()
            .bind_point_type = binding;
        // The native branch never reads curves or listener/target providers.
        file.binders[0].data = None;
        let mut value = point_target_playback(&file, &[target_object_source(10.0)]);
        value.advance(0.0).unwrap();
        let state = value.state.as_ref().unwrap();
        assert!(state.timeline_parents.is_empty());
        assert!(state.roots.is_empty());
        assert_eq!(state.scheduler_ordinary[0].flags & 511, 0);
        assert_eq!(state.scheduler_ordinary[0].flags >> 9 & 511, 0);
        assert_eq!(state.scheduler_ordinary[0].consumed, u32::MAX);
    }
}

#[test]
#[ignore = "CPU: requires probe-point-target-factory.py original pool observations"]
fn compare_original_point_target_factory_with_owned_construction() {
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("point-target-factory-client-probe.json")).unwrap(),
    )
    .unwrap();
    let mut compared = 0;
    let mut objects = 0;
    let mut excluded = 0;
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        let binding = case["binding"].as_i64().unwrap() as i32;
        let count = case["targetCount"].as_i64().unwrap() as i32;
        let delay = case["generateDelay"].as_i64().unwrap() as i32;
        let expected = case["afterFactory"]["children"].as_array().unwrap();
        let requested = if binding == 0 || binding == 1 && count <= 0 {
            1
        } else if binding == 1 {
            count as usize
        } else {
            0
        };
        if case["retired"] == false
            && (expected.len() != requested
                || (case["querySuccess"] == true
                    && expected
                        .iter()
                        .any(|n| n["initialized"] == true && n["inner"].is_null())))
        {
            excluded += 1;
            continue; // Native capacity8 exhaustion is not imposed on Rust.
        }
        let item = AvfxTimelineItem {
            enabled: true,
            end_time: 30,
            binder_index: -1,
            emitter_index: -1,
            effector_index: 0,
            clip_index: -1,
            start_time: 0,
            platform: 0,
        };
        let binder = AvfxBinder {
            binder_type: 0,
            bind_point_id: 4,
            life: -1,
            properties_start: Some(crate::parser::AvfxBinderProperties {
                bind_point_type: binding,
                bind_target_point_type: 3,
                bind_point_id: 4,
                generate_delay: delay,
                ..Default::default()
            }),
            data: Some(crate::parser::AvfxBinderData {
                spring_strength: Some(curve(&[(0, 1.0)])),
                ..Default::default()
            }),
            ..Default::default()
        };
        let file = AvfxFile {
            binders: vec![binder],
            timelines: vec![AvfxTimeline {
                binder_index: 0,
                items: vec![item],
                ..Default::default()
            }],
            schedulers: vec![AvfxScheduler {
                items: vec![AvfxSchedulerItem {
                    enabled: true,
                    start_time: 0,
                    timeline_index: 0,
                }],
                ..Default::default()
            }],
            effectors: vec![AvfxEffector {
                affect_game: true,
                affect_other_vfx: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut source = target_object_source(0.0);
        if case["querySuccess"] == false {
            source.targets.clear();
        }
        let runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&source.targets)
            .unwrap()
            .with_binder_target_objects(&vec![source; count.max(0) as usize])
            .unwrap();
        let mut roots = Vec::new();
        let mut parents = Vec::new();
        let mut loops = Vec::new();
        let mut events = Vec::new();
        stage_timeline(
            &runtime,
            &file.timelines[0],
            0,
            0.0,
            Some(0),
            true,
            false,
            (0, -1),
            false,
            true,
            &mut roots,
            &mut parents,
            &mut loops,
            &mut events,
        )
        .unwrap();
        let mut core =
            super::super::scheduler_ordinary::SchedulerOrdinaryState::new(&file.schedulers[0]);
        if case["retired"] == true {
            core.retire();
        }
        let created = construct_scheduler_definition(
            &runtime,
            &parents[0],
            f32::from_bits(case["inputAge"].as_u64().unwrap() as u32),
        )
        .unwrap();
        let mut children = Vec::new();
        if !core.retired() {
            for (index, parent) in created.into_iter().enumerate() {
                install_scheduler_definition(parent, index, &core, &roots, &mut parents, None);
                let p = &parents[index];
                let point = p.point.as_ref().unwrap();
                let clock = point.instance.lifecycle.clock;
                let inner=p.child.map(|n|json!({"age":n.clock.local_age.to_bits(),"total":n.clock.total_age.to_bits(),"previous":n.clock.previous_age.to_bits(),"flags":n.raw_flags(),"ordinary":p.scheduler_identity.0,"consumed":n.consumed_mask()}));
                children.push(json!({"target":point.target_index,"clock":{"age":clock.local_age.to_bits(),"total":clock.total_age.to_bits(),"previous":clock.previous_age.to_bits(),"delay":clock.delay.to_bits(),"flags":point.instance.lifecycle.raw_flags(),"lifeEnabled":point.instance.lifecycle.life_limit_enabled},"initialized":point.instance.initialized,"inner":inner}));
            }
        }
        core.set_registered_children(children.len());
        let occupancy = children.len() + children.iter().filter(|n| !n["inner"].is_null()).count();
        let actual =
            json!({"schedulerFlags":core.flags,"children":children,"freeCount":8-occupancy});
        let mut expected = case["afterFactory"].clone();
        expected.as_object_mut().unwrap().remove("countGetters");
        expected.as_object_mut().unwrap().remove("queryTargets");
        assert_eq!(actual, expected, "case {ordinal}");
        compared += 1;
        objects += occupancy;
    }
    std::fs::write(output.join("point-target-factory-rust-comparison.json"),serde_json::to_vec_pretty(&json!({"cases":compared,"nativeCapacityCasesExcluded":excluded,"semanticObjects":objects,"differences":0,
        "productionOwnedConstructionCompared":true,"fullStagedPhasesCompared":false,
        "scope":"Actual target expansion, selected source Point/Timeline construction and attach inheritance. Raw final ordered object identities/clocks/flags/pending gates/initialized/masks and logical occupancy. Native artificial capacity8 exhaustion excluded; independent oracle covers it. Controlled initial definitions/age/query success/list count/mode0. Query call count/matrix update omitted because native update is a controlled hook. No complete phases/resources/RNG/host/GPU."})).unwrap()).unwrap();
}

#[test]
fn shared_timeline_point_updates_once_and_owns_one_timeline_for_multiple_items() {
    let mut file = shared_timeline_fixture(2);
    file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 0.5)]));
    let item = file.timelines[0].items[0];
    file.timelines[0].items.push(item);
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(8.0))
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    assert!(
        quads(&value).is_empty(),
        "Timeline constructor does not dispatch Items"
    );
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 1);
    assert_eq!(
        state.timeline_parents[0]
            .point
            .as_ref()
            .unwrap()
            .instance
            .state
            .matrix
            .position,
        [4.0, 0.0, 0.0]
    );
    step(&mut value, 0.0);
    assert_eq!(quads(&value).len(), 2);
    for packet in quads(&value) {
        assert_eq!(packet.position, [6.0, 0.0, 0.0]);
    }
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    assert_eq!(
        parent
            .point
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .registered_children(),
        1
    );
    assert_eq!(parent.child.unwrap().registered_children(), 2);
    step(&mut value, 1.0);
    for packet in quads(&value) {
        assert_eq!(packet.position, [7.0, 0.0, 0.0]);
    }
    assert_eq!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .unwrap()
            .clock
            .local_age,
        1.0
    );
}

#[test]
fn shared_timeline_point_delay_resets_only_child_clock_and_item_birth_keeps_overshoot() {
    let mut file = shared_timeline_fixture(3);
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .generate_delay = 2;
    file.timelines[0].items[0].start_time = 3;
    file.emitters[0].position.x = Some(curve(&[(0, 0.0), (10, 10.0)]));
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(0.0))
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    value
        .advance_with(
            3.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(4.0)),
        )
        .unwrap();
    assert!(quads(&value).is_empty());
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    assert_eq!(
        parent
            .point
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .clock
            .local_age,
        1.0
    );
    assert_eq!(parent.child.unwrap().clock.local_age, 1.0);
    value
        .advance_with(
            4.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(8.0)),
        )
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    let state = value.state.as_ref().unwrap();
    let particle = state.instances.particles(0).next().unwrap();
    assert_eq!(particle.emitter_curve_age, 2.0);
    assert_eq!(particle.age, 0.0, "new child has no backfilled Time");
    assert_eq!(quads(&value)[0].position, [10.0, 0.0, 0.0]);
}

#[test]
fn shared_timeline_non_event_keeps_mixed_scheduler_prepare_order() {
    let mut file = shared_timeline_fixture(2);
    file.timelines[0].binder_index = -1;
    file.emitters[0].create_interval = curve(&[(0, 1.0)]);
    let mut bound = file.timelines[0].clone();
    bound.binder_index = 0;
    file.timelines.push(bound);
    file.schedulers = [0, 1, 0]
        .map(|index| AvfxScheduler {
            items: vec![AvfxSchedulerItem {
                enabled: true,
                start_time: 0,
                timeline_index: index,
            }],
            ..Default::default()
        })
        .to_vec();
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(10.0))
            .unwrap(),
    );
    step(&mut value, 1.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 3);
    let latest = |scheduler| {
        let root = state
            .roots
            .iter()
            .position(|root| root.scheduler_index == Some(scheduler))
            .unwrap();
        state.instances.particles(root).last().unwrap().id
    };
    let first = latest(0);
    let second = latest(1);
    let third = latest(2);
    assert!(
        first < second && second < third,
        "Prepare particle IDs must follow Scheduler order: {first}, {second}, {third}"
    );
}

#[test]
fn shared_timeline_failed_outer_birth_does_not_create_after_target_recovers() {
    let file = shared_timeline_fixture(2);
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&[])
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(8.0)),
        )
        .unwrap();
    assert!(quads(&value).is_empty());
    assert!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .is_none()
    );
    assert!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .point
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .retired()
    );
}

#[test]
fn shared_timeline_outlives_retired_outer_point_and_preserves_bare_item_birth_history() {
    for mode in [2, 3] {
        let mut file = shared_timeline_fixture(mode);
        file.binders[0].life = 1;
        let mut late = file.timelines[0].items[0];
        late.start_time = 3;
        file.timelines[0].items.push(late);
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_binder_target_snapshot(&point_targets(2.0))
                .unwrap(),
        );
        step(&mut value, 0.0);
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&point_targets(4.0)),
            )
            .unwrap();
        assert_eq!(
            quads(&value)[0].position,
            if mode == 3 {
                [2.0, 0.0, 0.0]
            } else {
                [4.0, 0.0, 0.0]
            }
        );
        value
            .advance_with(
                3.0 / 30.0,
                VfxFrameInputs::default().targets(&point_targets(8.0)),
            )
            .unwrap();
        assert_eq!(value.fallback_reason(), None);
        let state = value.state.as_ref().unwrap();
        assert!(
            state.timeline_parents[0]
                .point
                .as_ref()
                .unwrap()
                .instance
                .lifecycle
                .retired()
        );
        assert_eq!(
            state.timeline_parents[0].child.unwrap().clock.local_age,
            4.0
        );
        assert_eq!(quads(&value).len(), 2);
        assert_eq!(
            quads(&value)[0].position,
            if mode == 3 {
                [2.0, 0.0, 0.0]
            } else {
                [4.0, 0.0, 0.0]
            }
        );
        assert_eq!(quads(&value)[1].position, [4.0, 0.0, 0.0]);
    }
}

#[test]
fn shared_timeline_inner_point_keeps_constructor_cache_before_same_input_prepare() {
    for mode in [2, 3] {
        let mut file = shared_timeline_fixture(mode);
        let mut inner = file.binders[0].clone();
        inner.bind_point_id = 7;
        inner.properties_start.as_mut().unwrap().bind_point_id = 7;
        inner.data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 0.5)]));
        file.binders.push(inner);
        file.timelines[0].items[0].binder_index = 1;
        let mut targets = point_targets(100.0);
        targets.push(VfxBinderTargetSnapshot {
            id: 7,
            matrix: VfxBinderMatrix {
                position: [8.0, 0.0, 0.0],
                ..VfxBinderMatrix::IDENTITY
            },
        });
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_binder_target_snapshot(&targets)
                .unwrap(),
        );
        assert_eq!(value.fallback_reason(), None);
        step(&mut value, 0.0);
        assert_eq!(
            quads(&value)[0].position,
            if mode == 3 {
                [4.0, 0.0, 0.0]
            } else {
                [6.0, 0.0, 0.0]
            }
        );
        step(&mut value, 1.0);
        assert_eq!(
            quads(&value)[0].position,
            if mode == 3 {
                [4.0, 0.0, 0.0]
            } else {
                [7.0, 0.0, 0.0]
            }
        );
    }
}

#[test]
fn preview_camera_change_at_paused_time_prepares_once_without_rebirthing() {
    use super::super::VfxBinderCameraSnapshot;
    let initial = VfxBinderCameraSnapshot {
        basis: super::super::VFX_IDENTITY_BASIS,
        parallel_direction: [0.0, 0.0, 1.0],
        position: [0.0, 0.0, 5.0],
    };
    let moved = VfxBinderCameraSnapshot {
        basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        ..initial
    };
    for point in [false, true] {
        for coord in 0..=3 {
            let mut file = if point {
                dynamic_point_fixture(coord)
            } else {
                dynamic_linear_fixture(coord)
            };
            file.binders[0].rotation_type = 1;
            let targets = dynamic_linear_targets(false);
            let mut playback = VfxPlayback::new(
                VfxRuntime::new(&file)
                    .with_binder_target_snapshot(&targets)
                    .unwrap()
                    .with_binder_camera_snapshot(initial)
                    .unwrap(),
            );
            assert!(
                playback.update_to_with(
                    0.125,
                    VfxFrameInputs::default()
                        .sources(Some(&targets), None)
                        .camera(initial)
                        .preview()
                )
            );
            let before = quads(&playback);
            let clock = playback.clock.remainder;
            assert!(
                playback.update_to_with(
                    0.125,
                    VfxFrameInputs::default()
                        .sources(Some(&targets), None)
                        .camera(moved)
                        .preview()
                )
            );
            assert_eq!(playback.seconds, f64::from(0.125f32));
            assert_eq!(playback.clock.remainder, clock);
            assert_eq!(
                playback.state.as_ref().unwrap().roots[0].base.linear,
                moved.basis
            );
            let after = quads(&playback);
            assert_eq!(after.len(), before.len());
            if coord == 3 {
                assert_eq!(after, before, "Initial retains camera at birth");
            }
            if coord == 2 {
                assert_ne!(
                    after[0].position, before[0].position,
                    "All follows paused camera"
                );
            }
            assert!(
                playback.update_to_with(
                    0.125,
                    VfxFrameInputs::default()
                        .sources(Some(&dynamic_linear_targets(true)), None)
                        .camera(moved)
                        .preview()
                )
            );
            assert_eq!(
                quads(&playback),
                after,
                "unchanged camera and timestamp is a read"
            );
            let mut invalid = moved;
            invalid.position[1] = f32::NAN;
            assert!(
                !playback.update_to_with(
                    0.25,
                    VfxFrameInputs::default()
                        .sources(Some(&targets), None)
                        .camera(invalid)
                        .preview()
                )
            );
            assert_eq!(quads(&playback), after);
            assert_eq!(playback.runtime.binder_camera, Some(moved));
            assert!(
                playback.update_to_with(
                    0.0,
                    VfxFrameInputs::default()
                        .sources(Some(&targets), None)
                        .camera(initial)
                        .preview()
                )
            );
            let fresh = VfxPlayback::new(
                VfxRuntime::new(&file)
                    .with_binder_target_snapshot(&targets)
                    .unwrap()
                    .with_binder_camera_snapshot(initial)
                    .unwrap(),
            );
            assert_eq!(quads(&playback), quads(&fresh));
        }
    }
}

#[test]
fn binder_camera_snapshot_updates_keep_birth_history_and_seek_with_new_inputs() {
    use super::super::VfxBinderCameraSnapshot;
    let initial = VfxBinderCameraSnapshot {
        basis: super::super::VFX_IDENTITY_BASIS,
        parallel_direction: [0.0, 0.0, 1.0],
        position: [0.0, 0.0, 5.0],
    };
    let moved = VfxBinderCameraSnapshot {
        basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        ..initial
    };
    for point in [false, true] {
        for coord in 0..=3 {
            let mut file = if point {
                dynamic_point_fixture(coord)
            } else {
                dynamic_linear_fixture(coord)
            };
            file.binders[0].rotation_type = 1;
            let targets = dynamic_linear_targets(false);
            let make = |camera| {
                VfxPlayback::new(
                    VfxRuntime::new(&file)
                        .with_binder_target_snapshot(&targets)
                        .unwrap()
                        .with_binder_camera_snapshot(camera)
                        .unwrap(),
                )
            };
            let mut value = make(initial);
            assert_eq!(value.fallback_reason(), None);
            let before = quads(&value);
            assert!(value.update_to_with(
                0.125,
                VfxFrameInputs::default().targets(&targets).camera(moved)
            ));
            assert_eq!(value.fallback_reason(), None);
            let after = quads(&value);
            assert_eq!(after.len(), 1);
            assert_eq!(
                value.state.as_ref().unwrap().roots[0].base.linear,
                moved.basis
            );
            if coord == 3 {
                assert_eq!(after[0].position, before[0].position);
                assert_eq!(after[0].parent_basis, before[0].parent_basis);
            }
            if coord == 2 {
                assert_ne!(after[0].position, before[0].position);
            }
            assert!(value.update_to_with(
                0.125,
                VfxFrameInputs::default().targets(&targets).camera(initial)
            ));
            assert_eq!(quads(&value), after); // Same timestamp must not rebuild births.
            let mut invalid = initial;
            invalid.parallel_direction[0] = f32::NAN;
            assert!(!value.update_to_with(
                0.25,
                VfxFrameInputs::default().targets(&targets).camera(invalid)
            ));
            assert_eq!(quads(&value), after);
            assert!(value.update_to_with(
                0.0,
                VfxFrameInputs::default().targets(&targets).camera(moved)
            ));
            assert_eq!(quads(&value), quads(&make(moved)));
            // A position-only camera must leave this authored mode in fallback.
            let missing = VfxPlayback::new(
                VfxRuntime::new(&file)
                    .with_binder_target_snapshot(&targets)
                    .unwrap()
                    .with_camera_position(initial.position)
                    .unwrap(),
            );
            assert!(missing.fallback_reason().is_some());
        }
    }
}

#[test]
fn point_factory_zero_direction_keeps_local_offsets_under_rotated_targets_and_delay() {
    for delay in [0, 1] {
        for coord in 0..=3 {
            let mut file = dynamic_point_fixture(coord);
            file.binders[0].life = 10;
            file.binders[0]
                .properties_start
                .as_mut()
                .unwrap()
                .generate_delay = delay;
            file.emitters[0].position = Default::default();
            file.emitters[0].particle_items[0].local_direction = 1;
            file.particles[0].position = AvfxCurve3Axis {
                y: Some(curve(&[(0, 1.0)])),
                ..Default::default()
            };
            let points = [crate::VfxBindPoint {
                id: 4,
                rotate: [std::f32::consts::FRAC_PI_2, 0.0, 0.0],
                ..Default::default()
            }];
            let targets = [VfxBinderTargetSnapshot {
                id: 4,
                matrix: VfxBinderMatrix {
                    basis: [[2.0, 0.0, 0.0], [0.0, 0.0, 3.0], [0.0, -4.0, 0.0]],
                    position: [1.0, 2.0, 3.0],
                },
            }];
            let mut value = VfxPlayback::new(
                VfxRuntime::with_bind_points(&file, &points)
                    .with_binder_target_snapshot(&targets)
                    .unwrap(),
            );
            assert_eq!(value.fallback_reason(), None);
            if delay != 0 {
                value
                    .advance_with(2.0 / 30.0, VfxFrameInputs::default().targets(&targets))
                    .unwrap();
            }
            assert_eq!(value.state.as_ref().unwrap().roots[0].direction, [0.0; 3]);
            let output = quads(&value);
            assert_eq!(output.len(), 1);
            let expected = if coord < 2 {
                [1.0, 5.0, 3.0]
            } else {
                [1.0, 2.0, 6.0]
            };
            for (a, b) in output[0].position.into_iter().zip(expected) {
                near(a, b);
            }
            assert_eq!(output[0].movement_direction, [0.0; 3]);
            if delay == 0 {
                let mut continuous = Vec::new();
                value.runtime.sample(0.0, &mut continuous);
                assert_eq!(continuous.len(), 1);
                for (a, b) in continuous[0].position.into_iter().zip(expected) {
                    near(a, b);
                }
                assert_eq!(continuous[0].movement_direction, [0.0; 3]);
            }
        }
    }
}

#[test]
fn static_point_zero_direction_keeps_local_offsets_in_continuous_and_staged_playback() {
    for coord in 0..=3 {
        let mut file = dynamic_point_fixture(coord);
        file.binders[0].following_target_orientation = false;
        file.emitters[0].position = Default::default();
        file.emitters[0].particle_items[0].local_direction = 1;
        file.particles[0].position = AvfxCurve3Axis {
            y: Some(curve(&[(0, 1.0)])),
            ..Default::default()
        };
        let points = [crate::VfxBindPoint {
            id: 4,
            translate: [1.0, 2.0, 3.0],
            rotate: [std::f32::consts::FRAC_PI_2, 0.0, 0.0],
            ..Default::default()
        }];
        let runtime = VfxRuntime::with_bind_points(&file, &points);
        let playback = VfxPlayback::new(runtime.clone());
        assert_eq!(playback.fallback_reason(), None);
        let mut continuous = Vec::new();
        runtime.sample(0.0, &mut continuous);
        for output in [continuous, quads(&playback)] {
            assert_eq!(output.len(), 1);
            assert_eq!(output[0].position, [1.0, 3.0, 3.0]);
            assert_eq!(output[0].movement_direction, [0.0; 3]);
        }
    }
}

#[test]
fn pose_timestamp_adapter_preserves_reads_and_seeks_with_new_birth_source() {
    for point in [false, true] {
        for coord in 0..=3 {
            let mut file = if point {
                dynamic_point_fixture(coord)
            } else {
                dynamic_linear_fixture(coord)
            };
            if point {
                file.binders[0]
                    .properties_start
                    .as_mut()
                    .unwrap()
                    .position
                    .x = Some(curve(&[(0, 1.0)]));
                file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 0.5)]));
            }
            let mut value = dynamic_linear_playback(&file);
            let mut reference = dynamic_linear_playback(&file);
            assert!(value.update_to_with(
                0.125,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true))
            ));
            reference
                .advance_with(
                    0.125,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                )
                .unwrap();
            assert_eq!(quads(&value), quads(&reference));
            assert!(value.update_to_with(
                0.125,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(false))
            ));
            assert_eq!(
                quads(&value),
                quads(&reference),
                "equal time must remain a read"
            );
            // New birth must use the seek pose, rather than the previous
            // provider or the original rest provider cached at creation.
            assert!(value.update_to_with(
                0.0625,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(false))
            ));
            let mut sought = dynamic_linear_playback(&file);
            sought
                .advance_with(
                    0.0625,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(false)),
                )
                .unwrap();
            assert_eq!(quads(&value), quads(&sought));
            assert!(value.update_to_with(
                0.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true))
            ));
            let mut fresh = VfxPlayback::new(
                VfxRuntime::new(&file)
                    .with_binder_target_snapshot(&dynamic_linear_targets(true))
                    .unwrap(),
            );
            // Rewinding to zero performs one new input; the independent
            // reference must run the same Prepare, rather than comparing
            // the constructor cache against an updated Binder instance.
            fresh.advance(0.0).unwrap();
            assert_eq!(
                quads(&value),
                quads(&fresh),
                "seek to zero installs new initial source"
            );
        }
    }
}

#[test]
fn pose_timestamp_adapter_rejects_bad_inputs_atomically_and_keeps_fallback_explicit() {
    let file = dynamic_point_fixture(2);
    let mut value = dynamic_linear_playback(&file);
    assert!(value.update_to_with(
        0.125,
        VfxFrameInputs::default().targets(&dynamic_linear_targets(true))
    ));
    let before = quads(&value);
    let source = value.runtime.binder_targets.clone();
    let mut bad = dynamic_linear_targets(false);
    bad[0].matrix.position[0] = f32::NAN;
    for (time, targets) in [
        (0.25, bad),
        (-1.0, dynamic_linear_targets(false)),
        (f32::NAN, dynamic_linear_targets(false)),
        (f32::MAX, dynamic_linear_targets(false)),
        (0.25, vec![source.as_ref().unwrap()[0]; 2]),
    ] {
        assert!(!value.update_to_with(time, VfxFrameInputs::default().targets(&targets)));
        assert_eq!(value.seconds, 0.125);
        assert_eq!(value.runtime.binder_targets, source);
        assert_eq!(quads(&value), before);
    }
    let mut unsupported = file;
    // The selected camera-facing mode has no camera snapshot in this fixture.
    unsupported.binders[0].rotation_type = 1;
    let mut fallback = VfxPlayback::new(
        VfxRuntime::new(&unsupported)
            .with_binder_target_snapshot(&dynamic_linear_targets(false))
            .unwrap(),
    );
    let reason = fallback.fallback_reason().unwrap().to_string();
    assert!(fallback.update_to_with(
        0.125,
        VfxFrameInputs::default().targets(&dynamic_linear_targets(true))
    ));
    assert_eq!(fallback.fallback_reason(), Some(reason.as_str()));
    assert_eq!(
        fallback.runtime.binder_targets,
        Some(dynamic_linear_targets(true))
    );
}

fn binder_factory_fixture(point: bool, binder_life: i32, delay: i32, child_life: i32) -> AvfxFile {
    let mut file = if point {
        dynamic_point_fixture(0)
    } else {
        dynamic_linear_fixture(0)
    };
    file.binders[0].life = binder_life;
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .generate_delay = delay;
    file.timelines[0].items[0].end_time = child_life;
    file.emitters[0].position = Default::default();
    file.particles[0].position = Default::default();
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life.enabled = true;
    file.particles[0].life.value = 4.0;
    file
}

// Point waits inside its Binder; regular Linear instead starts from a
// delayed Timeline Item. Both pass the same overshoot to the child factory.
fn delayed_binder_birth_fixture(
    point: bool,
    binder_life: i32,
    delay: i32,
    child_life: i32,
) -> AvfxFile {
    let mut file = binder_factory_fixture(point, binder_life, delay, child_life);
    if !point {
        file.timelines[0].items[0].start_time = delay;
        file.timelines[0].items[0].end_time += delay;
    }
    file
}

fn camera_factory_file(timeline_owner: bool) -> AvfxFile {
    let mut file = fixture();
    file.global.ags_enabled = true;
    file.emitters[0].position = Default::default();
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life.enabled = true;
    file.particles[0].life.value = 100.0;
    file.binders = vec![AvfxBinder {
        binder_type: 3,
        life: -1,
        rotation_type: 0,
        properties_start: Some(AvfxBinderProperties {
            coord_update_frame: -1,
            generate_delay: 32767,
            bind_point_type: 1,
            ..Default::default()
        }),
        data: Some(AvfxBinderData {
            distance: Some(curve(&[(0, 2.0)])),
            ..Default::default()
        }),
        ..Default::default()
    }];
    if timeline_owner {
        file.timelines[0].binder_index = 0;
        file.schedulers.push(AvfxScheduler {
            items: vec![AvfxSchedulerItem {
                enabled: true,
                start_time: 0,
                timeline_index: 0,
            }],
            ..Default::default()
        });
    } else {
        file.timelines[0].items[0].binder_index = 0;
    }
    file
}

fn camera_factory_input() -> super::super::VfxCameraBinderSnapshot {
    use super::super::{
        VfxBinderCameraSnapshot, VfxCameraBinderSample, VfxCameraBinderScaleNode,
        VfxCameraBinderSnapshot, VfxCameraBinderTimelineSnapshot,
    };
    VfxCameraBinderSnapshot {
        inverse_view: VfxBinderMatrix {
            position: [1.0, 2.0, 3.0],
            ..VfxBinderMatrix::IDENTITY
        },
        camera: VfxBinderCameraSnapshot {
            basis: VfxBinderMatrix::IDENTITY.basis,
            position: [1.0, 2.0, 3.0],
            parallel_direction: [0.0, 0.0, 1.0],
        },
        root_flag_f4: true,
        screen_height: 1280,
        ify_scale: None,
        document_rotation: VfxBinderMatrix::IDENTITY,
        root_position: [4.0, 5.0, 6.0],
        timeline: Some(VfxCameraBinderTimelineSnapshot {
            rotation: VfxBinderMatrix::IDENTITY,
            storage_scale: [0.5, 2.0, -1.25],
            local: VfxCameraBinderScaleNode {
                inherits_scale: false,
                is_timeline: false,
                scale: [1.0; 3],
                timeline_scale: [1.0; 3],
            },
            ancestors: vec![],
        }),
        samples: vec![VfxCameraBinderSample {
            binder_index: 0,
            query_succeeded: false,
            query_scale: None,
            query_vfx_scale: None,
            query_depth_scale: None,
            distance: None,
        }],
    }
}

fn camera_factory_playback(
    file: &AvfxFile,
    input: super::super::VfxCameraBinderSnapshot,
) -> VfxPlayback {
    let value = VfxPlayback::new(
        VfxRuntime::new(file)
            .with_document_scale([2.0, 3.0, 4.0])
            .unwrap()
            .with_camera_binder_snapshot(input)
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    value
}

fn preview_camera_view_fixture() -> super::super::VfxCameraViewSnapshot {
    let input = camera_factory_input();
    super::super::VfxCameraViewSnapshot {
        inverse_view: input.inverse_view,
        camera: input.camera,
        screen_height: 1280,
    }
}

#[test]
fn preview_camera_view_both_owners_use_inverse_and_paused_viewport_without_rebirth() {
    for timeline in [false, true] {
        let mut file = camera_factory_file(timeline);
        file.global.ags_enabled = false;
        file.binders[0].adjust_to_screen_enabled = true;
        file.emitters[0].particle_items[0].parent_influence_coord = 2;
        let mut view = preview_camera_view_fixture();
        view.inverse_view.basis[2] = [0.5, -0.25, 2.0];
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_preview_camera_view(view)
                .unwrap(),
        );
        assert_eq!(value.fallback_reason(), None);
        assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
        let output = quads(&value);
        assert_eq!(output.len(), 1);
        assert_eq!(output[0].position, [2.0, 1.5, 7.0]);
        let born = value.state.as_ref().unwrap().instances.root_id(0);
        let updates = value.state.as_ref().unwrap().instances.input_update();
        view.screen_height = 5120;
        assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
        let state = value.state.as_ref().unwrap();
        let camera = if timeline {
            state.timeline_parents[0].camera.as_ref().unwrap()
        } else {
            state.roots[0].camera_binder.as_ref().unwrap()
        };
        assert_eq!(camera.instance.state.scale, [2.0, 2.0, 1.0]);
        assert_eq!(camera.instance.state.primary.position, [2.0, 1.5, 7.0]);
        assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), born);
        assert_eq!(
            value.state.as_ref().unwrap().instances.input_update(),
            updates + 1
        );
        assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
        assert_eq!(
            value.state.as_ref().unwrap().instances.input_update(),
            updates + 1
        );
        // Inverse-only change is independent of the unchanged RoTp snapshot.
        view.inverse_view.position[0] += 5.0;
        assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
        assert_eq!(quads(&value)[0].position, [7.0, 1.5, 7.0]);
        assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), born);
    }
}

#[test]
fn preview_camera_view_invalid_sources_or_time_leave_targets_and_history_untouched() {
    let mut file = camera_factory_file(false);
    file.global.ags_enabled = false;
    let view = preview_camera_view_fixture();
    let targets = dynamic_linear_targets(true);
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&targets)
            .unwrap()
            .with_preview_camera_view(view)
            .unwrap(),
    );
    assert!(
        value.update_to_with(
            0.125,
            VfxFrameInputs::default()
                .sources(Some(&targets), None)
                .view(view)
                .scene()
        )
    );
    let before = quads(&value);
    let inputs = value.state.as_ref().unwrap().instances.input_update();
    for (time, inverse_bad, camera_bad) in [
        (f32::NAN, false, false),
        (f32::INFINITY, false, false),
        (-1.0, false, false),
        (0.25, true, false),
        (0.25, false, true),
    ] {
        let mut invalid = view;
        if inverse_bad {
            invalid.inverse_view.basis[2][1] = f32::NAN;
        }
        if camera_bad {
            invalid.camera.position[1] = f32::INFINITY;
        }
        assert!(
            !value.update_to_with(
                time,
                VfxFrameInputs::default()
                    .sources(Some(&dynamic_linear_targets(false)), None)
                    .view(invalid)
                    .scene()
            )
        );
        assert_eq!(
            value.runtime.binder_targets.as_deref(),
            Some(targets.as_slice())
        );
        assert_eq!(
            value.runtime.camera_binder.as_ref().unwrap().inverse_view,
            view.inverse_view
        );
        assert_eq!(
            value.state.as_ref().unwrap().instances.input_update(),
            inputs
        );
        assert_eq!(quads(&value), before);
    }
}

#[test]
fn preview_camera_view_seek_uses_new_birth_and_partial_initial_camera_cannot_upgrade() {
    let mut file = camera_factory_file(false);
    file.global.ags_enabled = false;
    file.emitters[0].particle_items[0].parent_influence_coord = 3;
    let mut view = preview_camera_view_fixture();
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_preview_camera_view(view)
            .unwrap(),
    );
    assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
    let initial = quads(&value);
    view.inverse_view.position[0] = 20.0;
    assert!(value.update_to_with(0.125, VfxFrameInputs::default().view(view).scene()));
    assert_eq!(
        quads(&value)[0].position,
        initial[0].position,
        "Initial retains birth view"
    );
    assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
    let mut fresh = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_preview_camera_view(view)
            .unwrap(),
    );
    assert!(fresh.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
    assert_eq!(quads(&value), quads(&fresh));
    assert_ne!(quads(&value)[0].position, initial[0].position);
    let mut incomplete = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_camera_snapshot(view.camera)
            .unwrap(),
    );
    assert!(incomplete.fallback_reason().is_some());
    assert!(!incomplete.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
    assert!(incomplete.runtime.camera_binder.is_none());
}

#[test]
fn preview_camera_view_ags_on_retains_missing_query_and_timeline_diagnostics() {
    let view = preview_camera_view_fixture();
    for timeline in [false, true] {
        let file = camera_factory_file(timeline);
        let runtime = VfxRuntime::new(&file)
            .with_preview_camera_view(view)
            .unwrap();
        assert!(runtime.camera_binder.as_ref().unwrap().root_flag_f4);
        let mut value = VfxPlayback::new(runtime);
        assert!(value.fallback_reason().is_some());
        // Fallback is allowed to keep receiving the actual camera; no fake
        // caster query failure or Timeline constructor source is invented.
        assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
        assert!(value.fallback_reason().is_some());
        assert!(
            value
                .runtime
                .camera_binder
                .as_ref()
                .unwrap()
                .samples
                .is_empty()
        );
    }
    let mut file = camera_factory_file(false);
    file.binders[0].properties_start = None;
    file.global.revised_position = [4.0, 5.0, 6.0];
    let runtime = VfxRuntime::new(&file)
        .with_preview_camera_view(view)
        .unwrap();
    assert_eq!(
        runtime.camera_binder.as_ref().unwrap().root_position,
        [4.0, 5.0, 6.0]
    );
    assert_eq!(
        VfxPlayback::new(runtime).fallback_reason(),
        None,
        "Item without query needs no unknown Timeline source"
    );
    file.global.revised_position[0] = f32::NAN;
    assert!(
        VfxRuntime::new(&file)
            .with_preview_camera_view(view)
            .is_err()
    );
}

#[test]
fn preview_camera_caster_element_id_aliases_pose_failure_and_paused_query_cache() {
    let view = preview_camera_view_fixture();
    for timeline in [false, true] {
        let mut file = camera_factory_file(timeline);
        let binder = &mut file.binders[0];
        binder.transform_scale = 255;
        binder.vfx_scale_bias = 1.0;
        binder.vfx_scale_enabled = true;
        binder.vfx_scale_depth_offset = true;
        binder.transform_scale_depth_offset = true;
        let point = binder.properties_start.as_mut().unwrap();
        point.bind_target_point_type = 259;
        point.bind_point_id = 260;
        point.bct = 4;
        point.binder_name = "null".into();
        let targets = [VfxBinderTargetSnapshot {
            id: 4,
            matrix: VfxBinderMatrix::scale_matrix([2.0, 3.0, 1.0]),
        }];
        let runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&targets)
            .unwrap()
            .with_vfx_scale(2.0)
            .unwrap()
            .with_preview_camera_host_rotation([0.0; 3])
            .unwrap()
            .with_preview_camera_view(view)
            .unwrap();
        let mut value = VfxPlayback::new(runtime);
        assert_eq!(value.fallback_reason(), None);
        assert!(
            value.update_to_with(
                0.0,
                VfxFrameInputs::default()
                    .sources(Some(&targets), None)
                    .view(view)
                    .scene()
            )
        );
        let camera = |value: &VfxPlayback| {
            let state = value.state.as_ref().unwrap();
            if timeline {
                state.timeline_parents[0]
                    .camera
                    .as_ref()
                    .unwrap()
                    .instance
                    .state
            } else {
                state.roots[0]
                    .camera_binder
                    .as_ref()
                    .unwrap()
                    .instance
                    .state
            }
        };
        assert_eq!(camera(&value).scale, [4.0, 6.0, 2.0]);
        assert_eq!(camera(&value).query_vfx_scale, 2.0);
        assert!((camera(&value).transform_depth_scale - 3.5_f32.sqrt()).abs() < 1e-6);
        let birth_aux = camera(&value).auxiliary;
        let root_id = value.state.as_ref().unwrap().instances.root_id(0);
        let inputs = value.state.as_ref().unwrap().instances.input_update();
        let moved = [VfxBinderTargetSnapshot {
            id: 4,
            matrix: VfxBinderMatrix::scale_matrix([4.0, 6.0, 2.0]),
        }];
        assert!(
            value.update_to_with(
                0.0,
                VfxFrameInputs::default()
                    .sources(Some(&moved), None)
                    .view(view)
                    .scene()
            )
        );
        assert_eq!(camera(&value).scale, [8.0, 12.0, 4.0]);
        assert_eq!(camera(&value).auxiliary, birth_aux);
        assert_eq!(
            value.state.as_ref().unwrap().instances.input_update(),
            inputs + 1
        );
        assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), root_id);
        assert!(
            value.update_to_with(
                0.0,
                VfxFrameInputs::default()
                    .sources(Some(&moved), None)
                    .view(view)
                    .scene()
            )
        );
        assert_eq!(
            value.state.as_ref().unwrap().instances.input_update(),
            inputs + 1
        );
        assert!(
            value.update_to_with(
                0.0,
                VfxFrameInputs::default()
                    .sources(Some(&[]), None)
                    .view(view)
                    .scene()
            )
        );
        assert_eq!(camera(&value).scale, [8.0, 12.0, 4.0]);
        assert_eq!(camera(&value).transform_depth_scale, 1.0);
        assert_eq!(camera(&value).query_vfx_scale, 2.0);
        assert_eq!(
            quads(&value).len(),
            1,
            "query failure must not remove Camera's child"
        );
    }
}

#[test]
fn preview_camera_caster_deadline_keeps_scale_and_depth_after_expiry() {
    let view = preview_camera_view_fixture();
    let mut file = camera_factory_file(true);
    file.binders[0].transform_scale = 255;
    file.binders[0].vfx_scale_bias = 1.0;
    let point = file.binders[0].properties_start.as_mut().unwrap();
    point.bind_target_point_type = 3;
    point.bind_point_id = 4;
    point.coord_update_frame = 2;
    let targets = [VfxBinderTargetSnapshot {
        id: 4,
        matrix: VfxBinderMatrix::scale_matrix([2.0, 3.0, 4.0]),
    }];
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&targets)
            .unwrap()
            .with_preview_camera_host_rotation([0.0; 3])
            .unwrap()
            .with_preview_camera_view(view)
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
    assert!(value.update_to_with(0.125, VfxFrameInputs::default().view(view).scene()));
    let state = value.state.as_ref().unwrap();
    assert!(
        state.timeline_parents[0]
            .camera
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .clock
            .local_age
            > 2.0
    );
    let before = state.timeline_parents[0]
        .camera
        .as_ref()
        .unwrap()
        .instance
        .state;
    let changed = [VfxBinderTargetSnapshot {
        id: 4,
        matrix: VfxBinderMatrix::scale_matrix([20.0, 30.0, 40.0]),
    }];
    assert!(
        value.update_to_with(
            0.125,
            VfxFrameInputs::default()
                .sources(Some(&changed), None)
                .view(view)
                .scene()
        )
    );
    let after = value.state.as_ref().unwrap().timeline_parents[0]
        .camera
        .as_ref()
        .unwrap()
        .instance
        .state;
    assert_eq!(
        after, before,
        "expiry bypasses query even during zero-delta Prepare"
    );
    assert_eq!(
        value.runtime.binder_targets.as_deref(),
        Some(changed.as_slice())
    );
}

#[test]
fn preview_camera_caster_unknown_point_sources_remain_diagnostic() {
    let view = preview_camera_view_fixture();
    for (kind, name, bct, ring) in [
        (1, "", 0, false),
        (2, "", 0, false),
        (3, "custom_bone", 0, false),
        (3, "", 1, false),
        (3, "", 0, true),
    ] {
        let mut file = camera_factory_file(true);
        let point = file.binders[0].properties_start.as_mut().unwrap();
        point.bind_target_point_type = kind;
        point.binder_name = name.into();
        point.bct = bct;
        point.ring_enabled = ring;
        let runtime = VfxRuntime::new(&file)
            .with_binder_target_snapshot(&[])
            .unwrap()
            .with_binder_object_snapshot(super::super::VfxBinderObjectSnapshot::IDENTITY)
            .unwrap()
            .with_preview_camera_host_rotation([0.0; 3])
            .unwrap()
            .with_preview_camera_view(view)
            .unwrap();
        assert!(VfxPlayback::new(runtime).fallback_reason().is_some());
    }
}

#[test]
fn preview_camera_caster_object_query_reaches_both_owned_factories() {
    let view = preview_camera_view_fixture();
    for timeline in [false, true] {
        let mut file = camera_factory_file(timeline);
        let binder = &mut file.binders[0];
        binder.transform_scale = 255;
        binder.vfx_scale_bias = 0.5;
        binder.document_scale_enabled = true;
        let point = binder.properties_start.as_mut().unwrap();
        point.bind_point_type = 1;
        point.bind_target_point_type = 0;
        let runtime = VfxRuntime::new(&file)
            .with_binder_object_snapshot(super::super::VfxBinderObjectSnapshot {
                position: [100.0, 200.0, 300.0],
                scale: [2.0, 3.0, 4.0],
                ..super::super::VfxBinderObjectSnapshot::IDENTITY
            })
            .unwrap()
            .with_document_scale([1.5, 0.5, 2.0])
            .unwrap()
            .with_preview_camera_host_rotation([0.0; 3])
            .unwrap()
            .with_preview_camera_view(view)
            .unwrap();
        assert!(runtime.camera_binder.as_ref().unwrap().samples.is_empty());
        let mut value = VfxPlayback::new(runtime);
        assert_eq!(
            value.fallback_reason(),
            None,
            "Camera always queries caster, including BPT=Target"
        );
        assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
        let state = value.state.as_ref().unwrap();
        let camera = if timeline {
            state.timeline_parents[0].camera.as_ref().unwrap()
        } else {
            state.roots[0].camera_binder.as_ref().unwrap()
        };
        assert_eq!(camera.instance.state.scale, [3.375, 0.5, 10.0]);
        assert_eq!(camera.instance.state.query_vfx_scale, 1.0);
        assert_eq!(camera.instance.state.transform_depth_scale, 1.0);
        assert_eq!(camera.instance.state.primary.position, [1.0, 2.0, 5.0]);
        assert_eq!(quads(&value).len(), 1);
    }
}

#[test]
fn preview_camera_host_source_uses_fresh_storage_and_keeps_birth_rotation() {
    let angles = [0.0, 0.0, std::f32::consts::FRAC_PI_2];
    let host_rotation = VfxBinderMatrix::root_revision(angles, [1.0; 3], [0.0; 3]);
    for timeline in [false, true] {
        let mut file = camera_factory_file(timeline);
        file.binders[0].properties_start = None;
        file.binders[0].adjust_to_screen_enabled = true;
        file.global.revised_rotation = [0.25, -0.5, 0.75];
        file.global.revised_position = [4.0, 5.0, 6.0];
        let mut view = preview_camera_view_fixture();
        // The owner's rotation is independent of this nonorthogonal view.
        view.inverse_view.basis[0] = [2.0, 0.25, 0.0];
        let runtime = VfxRuntime::new(&file)
            .with_document_scale([2.0, 3.0, 4.0])
            .unwrap()
            .with_preview_camera_host_rotation(angles)
            .unwrap()
            .with_preview_camera_view(view)
            .unwrap();
        let snapshot = runtime.camera_binder.as_ref().unwrap();
        let storage = snapshot.timeline.as_ref().unwrap();
        assert_eq!(storage.storage_scale, [1.0; 3]);
        assert!(!storage.local.inherits_scale);
        assert!(!storage.local.is_timeline);
        assert!(storage.ancestors.is_empty());
        assert_eq!(storage.rotation, host_rotation);
        assert_ne!(storage.rotation, snapshot.document_rotation);
        assert!(snapshot.samples.is_empty());
        let expected = if timeline {
            host_rotation
        } else {
            snapshot
                .document_rotation
                .transform_matrix(VfxBinderMatrix::scale_matrix([2.0, 3.0, 4.0]))
        };
        let mut value = VfxPlayback::new(runtime);
        assert_eq!(value.fallback_reason(), None);
        assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
        assert_eq!(quads(&value).len(), 1);
        let camera = if timeline {
            value.state.as_ref().unwrap().timeline_parents[0]
                .camera
                .as_ref()
                .unwrap()
        } else {
            value.state.as_ref().unwrap().roots[0]
                .camera_binder
                .as_ref()
                .unwrap()
        };
        let birth_auxiliary = camera.instance.state.auxiliary;
        assert_eq!(birth_auxiliary.basis, expected.basis);
        assert_eq!(birth_auxiliary.position, [4.0, 5.0, 6.0]);
        let root_id = value.state.as_ref().unwrap().instances.root_id(0);
        view.screen_height = 5120;
        view.inverse_view.position[0] += 5.0;
        assert!(value.update_to_with(0.0, VfxFrameInputs::default().view(view).scene()));
        let camera = if timeline {
            value.state.as_ref().unwrap().timeline_parents[0]
                .camera
                .as_ref()
                .unwrap()
        } else {
            value.state.as_ref().unwrap().roots[0]
                .camera_binder
                .as_ref()
                .unwrap()
        };
        assert_eq!(camera.instance.state.auxiliary, birth_auxiliary);
        assert_eq!(camera.instance.lifecycle.clock.local_age, 0.0);
        assert_eq!(
            camera.instance.state.primary.position[0],
            view.inverse_view.position[0]
        );
        assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), root_id);
        assert!(
            value
                .runtime
                .camera_binder
                .as_ref()
                .unwrap()
                .samples
                .is_empty()
        );
    }
}

#[test]
fn preview_camera_host_source_does_not_invent_caster_queries() {
    let view = preview_camera_view_fixture();
    for timeline in [false, true] {
        let file = camera_factory_file(timeline);
        let runtime = VfxRuntime::new(&file)
            .with_preview_camera_host_rotation([0.0; 3])
            .unwrap()
            .with_preview_camera_view(view)
            .unwrap();
        assert!(runtime.camera_binder.as_ref().unwrap().timeline.is_some());
        assert!(runtime.camera_binder.as_ref().unwrap().samples.is_empty());
        assert!(VfxPlayback::new(runtime).fallback_reason().is_some());
    }
    let mut file = camera_factory_file(true);
    file.binders[0].properties_start = None;
    let runtime = VfxRuntime::new(&file)
        .with_preview_camera_view(view)
        .unwrap();
    assert!(runtime.camera_binder.as_ref().unwrap().timeline.is_none());
    assert!(VfxPlayback::new(runtime).fallback_reason().is_some());
}

#[test]
fn preview_camera_host_source_rejects_nonfinite_and_late_partial_configuration() {
    let file = camera_factory_file(true);
    for axis in 0..3 {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut angles = [0.0; 3];
            angles[axis] = bad;
            assert!(
                VfxRuntime::new(&file)
                    .with_preview_camera_host_rotation(angles)
                    .is_err()
            );
        }
    }
    let runtime = VfxRuntime::new(&file)
        .with_preview_camera_view(preview_camera_view_fixture())
        .unwrap();
    assert!(
        runtime
            .clone()
            .with_preview_camera_host_rotation([0.0; 3])
            .is_err()
    );
    assert!(runtime.camera_binder.as_ref().unwrap().timeline.is_none());
    assert!(runtime.preview_camera_host_rotation.is_none());
    let runtime = VfxRuntime::new(&file)
        .with_camera_binder_snapshot(camera_factory_input())
        .unwrap();
    assert!(runtime.with_preview_camera_host_rotation([0.0; 3]).is_err());
}

#[test]
fn camera_snapshot_rejects_compiled_root_flag_mismatch() {
    let mut file = camera_factory_file(false);
    let mut input = camera_factory_input();
    input.root_flag_f4 = false;
    assert!(
        VfxRuntime::new(&file)
            .with_camera_binder_snapshot(input.clone())
            .is_err()
    );
    file.global.ags_enabled = false;
    assert!(
        VfxRuntime::new(&file)
            .with_camera_binder_snapshot(input)
            .is_ok()
    );
}

#[test]
fn camera_factory_both_owners_create_one_child_without_target_success_or_delay() {
    for timeline in [false, true] {
        for count in [0, 1, 3] {
            let file = camera_factory_file(timeline);
            let runtime = VfxRuntime::new(&file)
                .with_document_scale([2.0, 3.0, 4.0])
                .unwrap()
                .with_camera_binder_snapshot(camera_factory_input())
                .unwrap()
                .with_binder_target_objects(&vec![linear_target_source(100.0); count])
                .unwrap();
            let mut value = VfxPlayback::new(runtime);
            assert_eq!(value.fallback_reason(), None);
            step(&mut value, 0.0);
            let state = value.state.as_ref().unwrap();
            assert_eq!(state.roots.len(), 1);
            assert_eq!(quads(&value).len(), 1);
            // PICd=0 consumes auxiliary translation at Emitter and particle birth.
            assert_eq!(quads(&value)[0].position, [9.0, 12.0, 17.0]);
            let camera = if timeline {
                state.timeline_parents[0].camera.as_ref().unwrap()
            } else {
                state.roots[0].camera_binder.as_ref().unwrap()
            };
            assert_eq!(camera.instance.lifecycle.clock.delay, 0.0);
            assert_eq!(camera.instance.lifecycle.registered_children(), 1);
            assert_eq!(
                camera.instance.state.scale,
                if timeline { [1.0; 3] } else { [2.0, 3.0, 4.0] }
            );
            assert_eq!(camera.instance.state.auxiliary.position, [4.0, 5.0, 6.0]);
            assert_eq!(
                camera.instance.state.auxiliary.basis,
                if timeline {
                    [[0.5, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, -1.25]]
                } else {
                    [[2.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 4.0]]
                }
            );
        }
    }
}

#[test]
fn camera_factory_partial_failed_query_updates_cache_without_recreating_child() {
    for timeline in [false, true] {
        let mut file = camera_factory_file(timeline);
        file.binders[0].vfx_scale_depth_offset = true;
        file.binders[0].transform_scale_depth_offset = true;
        let mut input = camera_factory_input();
        input.samples[0].query_scale = Some([2.0, 0.5, -1.0]);
        input.samples[0].query_vfx_scale = Some(0.25);
        input.samples[0].query_depth_scale = Some(2.0);
        let mut value = camera_factory_playback(&file, input.clone());
        step(&mut value, 0.0);
        let id = value.state.as_ref().unwrap().instances.root_id(0);
        let birth_aux = value.state.as_ref().unwrap().roots[0].base.auxiliary_matrix;
        input.samples[0].query_scale = None;
        input.samples[0].query_vfx_scale = Some(0.5);
        input.samples[0].query_depth_scale = None;
        input.inverse_view.position = [10.0, 20.0, 30.0];
        input.samples[0].distance = Some(-1.0);
        value
            .advance_with(0.0, VfxFrameInputs::default().camera_binder(input))
            .unwrap();
        assert_eq!(value.fallback_reason(), None);
        let state = value.state.as_ref().unwrap();
        let root = &state.roots[0];
        assert_eq!(state.instances.root_id(0), id);
        assert_eq!(root.base.position, [10.0, 20.0, 29.0]);
        assert_eq!(root.base.scale, [2.0, 0.5, -1.0]);
        assert_eq!(root.base.depth_offset_multiplier, 1.0);
        assert_eq!(root.base.auxiliary_matrix, birth_aux);
        assert_eq!(quads(&value).len(), 1);
    }
}

#[test]
fn camera_factory_same_timestamp_updates_once_and_seek_rebuilds_auxiliary() {
    let file = camera_factory_file(false);
    let mut input = camera_factory_input();
    let mut value = camera_factory_playback(&file, input.clone());
    assert!(
        value.update_to_with(
            0.0,
            VfxFrameInputs::default()
                .camera_binder(input.clone())
                .preview()
        )
    );
    let first = value.state.as_ref().unwrap().instances.input_update();
    let old_aux = value.state.as_ref().unwrap().roots[0].base.auxiliary_matrix;
    assert!(
        value.update_to_with(
            0.0,
            VfxFrameInputs::default()
                .camera_binder(input.clone())
                .preview()
        )
    );
    assert_eq!(
        value.state.as_ref().unwrap().instances.input_update(),
        first
    );
    input.inverse_view.position = [8.0, 9.0, 10.0];
    input.root_position = [11.0, 12.0, 13.0];
    assert!(
        value.update_to_with(
            0.0,
            VfxFrameInputs::default()
                .camera_binder(input.clone())
                .preview()
        )
    );
    assert_eq!(
        value.state.as_ref().unwrap().instances.input_update(),
        first + 1
    );
    assert_eq!(
        value.state.as_ref().unwrap().roots[0].base.position,
        [8.0, 9.0, 12.0]
    );
    assert_eq!(
        value.state.as_ref().unwrap().roots[0].base.auxiliary_matrix,
        old_aux
    );
    assert!(
        value.update_to_with(
            3.0 / 30.0,
            VfxFrameInputs::default()
                .camera_binder(input.clone())
                .preview()
        )
    );
    assert!(value.update_to_with(
        0.0,
        VfxFrameInputs::default().camera_binder(input).preview()
    ));
    assert_eq!(quads(&value)[0].position, [30.0, 33.0, 38.0]);
    assert_eq!(
        value.state.as_ref().unwrap().roots[0]
            .base
            .auxiliary_matrix
            .position,
        [11.0, 12.0, 13.0]
    );
}

#[test]
fn camera_factory_delayed_item_uses_current_sources_and_keeps_overshoot() {
    let mut file = camera_factory_file(false);
    file.timelines[0].items[0].start_time = 3;
    let mut input = camera_factory_input();
    let mut value = camera_factory_playback(&file, input.clone());
    assert!(quads(&value).is_empty());
    input.inverse_view.position = [7.0, 8.0, 9.0];
    input.root_position = [20.0, 30.0, 40.0];
    value
        .advance_with(5.0 / 30.0, VfxFrameInputs::default().camera_binder(input))
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    let state = value.state.as_ref().unwrap();
    let root = &state.roots[0];
    let camera = root.camera_binder.as_ref().unwrap();
    near(camera.instance.lifecycle.clock.local_age, 2.0);
    near(state.instances.curve_ages(0).local, 2.0);
    near(state.instances.particles(0).next().unwrap().age, 0.0);
    assert_eq!(root.base.auxiliary_matrix.position, [20.0, 30.0, 40.0]);
    assert_eq!(quads(&value)[0].position, [47.0, 68.0, 91.0]);
}

#[test]
fn camera_factory_invalid_input_is_atomic_and_incomplete_camera_updates_rejected() {
    let file = camera_factory_file(true);
    let input = camera_factory_input();
    let mut value = camera_factory_playback(&file, input.clone());
    step(&mut value, 0.0);
    let before = quads(&value);
    let updates = value.state.as_ref().unwrap().instances.input_update();
    for variant in 0..6 {
        let mut invalid = input.clone();
        let mut delta = 1.0 / 30.0;
        match variant {
            0 => invalid.inverse_view.position[0] = f32::NAN,
            1 => invalid.samples.clear(),
            2 => invalid.timeline = None,
            3 => invalid.samples.push(invalid.samples[0].clone()),
            4 => invalid.samples[0].binder_index = 99,
            _ => delta = -1.0,
        }
        assert!(
            value
                .advance_with(delta, VfxFrameInputs::default().camera_binder(invalid))
                .is_err()
        );
        assert_eq!(value.runtime.camera_binder.as_ref(), Some(&input));
        assert_eq!(
            value.state.as_ref().unwrap().instances.input_update(),
            updates
        );
        assert_eq!(value.seconds, 0.0);
        assert_eq!(quads(&value), before);
    }
    let mut orientation = input.camera;
    orientation.position[0] = 99.0;
    assert!(!value.update_to_with(0.0, VfxFrameInputs::default().camera(orientation).preview()));
    assert_eq!(value.runtime.camera_binder.as_ref(), Some(&input));
}

#[test]
fn point_ignores_camera_scale_flags_and_rotation_modes_outside_the_three_camera_cases() {
    let matrix = VfxBinderMatrix {
        basis: [[1., 2., 3.], [4., 5., 6.], [7., 8., 9.]],
        position: [10., 11., 12.],
    };
    let target = VfxBinderMatrix {
        basis: [[2., 0., 1.], [0., -1., 0.], [3., 0., 2.]],
        position: [-3., -2., 7.],
    };
    let auxiliary = VfxBinderMatrix {
        basis: [[2., 0., 0.], [0., 3., 0.], [0., 0., 4.]],
        position: [-1., -2., 3.],
    };
    let expected = VfxBinderMatrix {
        basis: [[1.375, 1.25, 2.25], [2.5, 2.75, 3.75], [5.5, 5., 6.375]],
        position: [5.125, 6.125, 10.125],
    };
    for flags in [0, 8, 16, 32, 56] {
        for mode in [0, 4, 127, 128, 255] {
            let mut file = point_item_file(0);
            let binder = &mut file.binders[0];
            binder.rotation_type = mode;
            binder.document_scale_enabled = flags & 8 != 0;
            binder.adjust_to_screen_enabled = flags & 16 != 0;
            binder.ify = flags & 32 != 0;
            let mut state = VfxPointBinderState::new(matrix);
            state.target = target;
            state.auxiliary_matrix = auxiliary;
            let frame = VfxPointBinderFrame {
                age: 1.,
                query_deadline: 0.,
                camera: None,
                camera_position: [0.; 3],
                document_scale: [2., 3., 4.],
                self_target: true,
                root_revision: None,
            };
            state.update_frame(
                binder,
                frame,
                || unreachable!(),
                |_| unreachable!(),
                0.375,
                [0.; 3],
            );
            assert_eq!(state.matrix, expected);
            assert_eq!(state.auxiliary_matrix, auxiliary);
            let mut playback = point_target_playback(&file, &[target_object_source(0.)]);
            step(&mut playback, 0.);
            assert_eq!(playback.fallback_reason(), None);
        }
    }
}

#[test]
fn linear_without_factor_reads_start_random_twice_like_the_native_update() {
    use super::super::{VfxClientBinderCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let seed = [123456789, 362436069, 521288629, 88675123];
    for kind in [1, 4] {
        let mut file = linear_item_file(0, 0, 0);
        let binder = &mut file.binders[0];
        binder.binder_type = kind;
        binder.transform_scale = 0;
        // The original update capture starts with identity target bases.
        binder.following_target_orientation = false;
        binder.data.as_mut().unwrap().carry_over_factor = None;
        let start = binder.properties_start.as_mut().unwrap();
        start.bind_target_point_type = 0;
        start.position.random_x = Some(AvfxCurve {
            random_type: 4,
            ..curve(&[(0, 1.5)])
        });
        binder
            .properties_goal
            .as_mut()
            .unwrap()
            .bind_target_point_type = 0;
        let rt = VfxRuntime::new(&file)
            .with_client_binder_random_state(
                VfxClientRandomState::from_words(seed),
                VfxClientTrigMode::Sse2,
            )
            .with_client_binder_curve_defaults(VfxClientBinderCurveDefaults {
                empty_scalar_random_type: 0,
                vector_random_fallback: [0.; 3],
            })
            .with_binder_object_snapshot(super::super::VfxBinderObjectSnapshot::IDENTITY)
            .unwrap();
        let (birth, curves) = rt
            .linear_binder_construction_for_targets(
                &file.binders[0],
                Some(0),
                0.,
                super::super::point_factory::LinearTargetBirth {
                    target_indices: [-1, -1],
                    delay: 0.,
                },
            )
            .unwrap();
        let mut state = birth.state;
        let actual = |state: &super::super::VfxLinearBinderState| {
            [
                state.matrix.position[0].to_bits(),
                state.start_property_world[0].to_bits(),
            ]
        };
        assert_eq!(actual(&state), [0x3df324f3, 0x3db610b6]);
        for (age, expected) in [
            (2., [0x3f820282, 0x3f181e18]),
            (2., [0x3e957c95, 0x3fb29c73]),
        ] {
            state.update_resolved(
                &file.binders[0],
                rt.evaluate_dual_binder_curves(0, curves, age, age),
            );
            assert_eq!(actual(&state), expected);
        }
        assert_eq!(
            rt.client_binder_curves.as_ref().unwrap().dispatch_code(0),
            4
        );
        assert_eq!(
            rt.client_binder_random
                .as_ref()
                .unwrap()
                .0
                .with_mut(|rng| rng.words()),
            [137866584, 395339113, 1301295572, 1728310821]
        );
    }
}

#[test]
#[ignore = "requires XIV_GAME_DIR Win32 retail data"]
fn retail_camera_random_distance_preserves_rng_across_unused_connection_modes() {
    use super::super::{VfxClientBinderCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    for (dat, offset, main, amplitude, mode) in [
        ("ffxiv/020000.win32.dat1", 1241290496, -80., 5., 0),
        ("ex3/020301.win32.dat0", 135751680, -15., 10., 2),
    ] {
        let file = crate::retail_tests::file(dat, offset);
        let data = file.binders[0].data.as_ref().unwrap();
        assert_eq!(data.distance.as_ref().unwrap().keys[0].z, main);
        let random = data.distance_random.as_ref().unwrap();
        assert_eq!((random.keys[0].z, random.random_type), (amplitude, mode));
        let sample = |file: &AvfxFile| {
            let rt = VfxRuntime::new(file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_binder_curve_defaults(VfxClientBinderCurveDefaults {
                    empty_scalar_random_type: 0,
                    vector_random_fallback: [0.; 3],
                })
                .with_binder_object_snapshot(super::super::VfxBinderObjectSnapshot::IDENTITY)
                .unwrap()
                .with_preview_camera_view(preview_camera_view_fixture())
                .unwrap();
            let (_, first) = rt.camera_binder_construction(0, 0., false).unwrap();
            let values = [0., 1., 8., 16., 16.]
                .map(|age| rt.camera_binder_distance(0, age, age, first).unwrap());
            let words = rt
                .client_binder_random
                .as_ref()
                .unwrap()
                .0
                .with_mut(|rng| rng.words());
            (values, words)
        };
        let (retail, _) = sample(&file);
        assert!(retail.iter().all(|value| (value - main).abs() <= amplitude));
        // No retail Camera stores ACT/ACTR above nine. Hold XYZ First and the
        // authored Dst fixed while exercising an animated Always amplitude.
        let mut file = file;
        let b = &mut file.binders[0];
        b.properties_start = Some(Default::default());
        b.data.as_mut().unwrap().distance_random = Some(AvfxCurve {
            random_type: 4,
            ..curve(&[(0, amplitude), (16, amplitude * 2.)])
        });
        let expected = sample(&file);
        assert_ne!(expected.0[3], expected.0[4]);
        for connection in 10..=15 {
            let position = &mut file.binders[0].properties_start.as_mut().unwrap().position;
            position.axis_connect = connection;
            position.axis_connect_random = 25 - connection;
            assert_eq!(sample(&file), expected);
        }
    }
}

#[test]
#[ignore = "requires XIV_GAME_DIR Win32 retail data"]
fn retail_linear_endpoints_follow_external_objects_until_the_authored_deadline() {
    use super::super::{VfxClientBinderCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    for (offset, slot, kind, element, follows) in [
        (130043136, 0, 1, 16, true),
        (2749971840, 4, 1, 30, true),
        (2377054464, 0, 4, 29, false),
        (264099328, 0, 1, 5, true),
        (2916727552, 0, 4, 30, true),
    ] {
        let retail = crate::retail_tests::file("ffxiv/080000.win32.dat0", offset);
        let mut file = linear_item_file(0, 1, 0);
        file.binders[0] = retail.binders[slot].clone();
        assert_eq!(file.binders[0].binder_type, kind);
        let source = |x| {
            let mut target = target_object_source(x);
            target.targets[0].id = element;
            target
        };
        let caster = source(2.);
        let rt = VfxRuntime::new(&file)
            .with_client_binder_random_state(
                VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                VfxClientTrigMode::Sse2,
            )
            .with_client_binder_curve_defaults(VfxClientBinderCurveDefaults {
                empty_scalar_random_type: 0,
                vector_random_fallback: [0.; 3],
            })
            .with_binder_object_snapshot(caster.object.unwrap())
            .unwrap()
            .with_binder_target_snapshot(&caster.targets)
            .unwrap()
            .with_binder_target_objects(&[source(4.)])
            .unwrap()
            .with_preview_camera_view(preview_camera_view_fixture())
            .unwrap();
        let mut playback = VfxPlayback::new(rt);
        assert_eq!(playback.fallback_reason(), None);
        step(&mut playback, 0.);
        for x in [4., 8., 13., 19.] {
            playback
                .advance_with(
                    1. / 30.,
                    VfxFrameInputs::default().target_objects(&[source(x)]),
                )
                .unwrap();
            let root = &playback.state.as_ref().unwrap().roots[0];
            let state = root.linear_binder.as_ref().unwrap().instance.state;
            assert_eq!(state.targets[0].position[0], 2.);
            assert_eq!(state.targets[1].position[0], if follows { x } else { 4. });
            if offset == 2916727552 {
                // The retail COF is exactly one with zero property offsets.
                assert_eq!(root.base.position, [x, 0., 0.]);
            }
            assert!(root.base.position.iter().all(|v| v.is_finite()));
            assert!(!quads(&playback).is_empty());
        }
    }
}

#[test]
fn camera_factories_retain_distance_first_and_share_the_original_scalar_dispatch() {
    use super::super::{VfxClientBinderCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let seed = [123456789, 362436069, 521288629, 88675123];
    let after_first = [362436069, 521288629, 88675123, 3701687786];
    for timeline in [false, true] {
        for (mode, expected, final_words, dispatch) in [
            (None, [0; 4], after_first, 4),
            (Some(0), [0x3fe9999a; 4], after_first, 3),
            (
                Some(4),
                [0x403a37da, 0x40289649, 0x403b9fdc, 0x40204200],
                [3701687786, 458299110, 2500872618, 3633119408],
                3,
            ),
        ] {
            let mut file = camera_factory_file(timeline);
            file.global.ags_enabled = false;
            let b = &mut file.binders[0];
            b.properties_start = None;
            let data = b.data.as_mut().unwrap();
            data.distance = mode.map(|_| curve(&[(0, 2.5)]));
            data.distance_random = mode.map(|m| AvfxCurve {
                random_type: m,
                ..curve(&[(0, 1.5)])
            });
            let view = super::super::VfxCameraViewSnapshot {
                inverse_view: VfxBinderMatrix::IDENTITY,
                ..preview_camera_view_fixture()
            };
            let rt = VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words(seed),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_binder_curve_defaults(VfxClientBinderCurveDefaults {
                    empty_scalar_random_type: 0,
                    vector_random_fallback: [0.; 3],
                })
                .with_preview_camera_view(view)
                .unwrap();
            // Admission may be repeated without changing the stream or compiling the reader.
            assert!(rt.supports_camera_binder(0, timeline));
            let cache = rt.client_binder_curves.as_ref().unwrap();
            assert_eq!(cache.dispatch_code(0), 0);
            let (birth, first) = rt.camera_binder_construction(0, 0., timeline).unwrap();
            let mut values = vec![birth.state.primary.position[2].to_bits()];
            for t in [1., 1., 30.] {
                values.push(rt.camera_binder_distance(0, t, t, first).unwrap().to_bits());
            }
            assert_eq!(values, expected);
            assert_eq!(cache.dispatch_code(0), dispatch);
            assert_eq!(
                rt.client_binder_random
                    .as_ref()
                    .unwrap()
                    .0
                    .with_mut(|rng| rng.words()),
                final_words
            );
        }
    }
    // Common initializes the three XYZ bytes of each existing endpoint before Dst.
    let file = camera_factory_file(false);
    let rt = VfxRuntime::new(&file)
        .with_client_binder_random_state(
            VfxClientRandomState::from_words(seed),
            VfxClientTrigMode::Sse2,
        )
        .with_client_binder_curve_defaults(VfxClientBinderCurveDefaults {
            empty_scalar_random_type: 0,
            vector_random_fallback: [0.; 3],
        })
        .with_camera_binder_snapshot(camera_factory_input())
        .unwrap();
    rt.camera_binder_construction(0, 0., false).unwrap();
    assert_eq!(
        rt.client_binder_random
            .as_ref()
            .unwrap()
            .0
            .with_mut(|rng| rng.words()),
        [3701687786, 458299110, 2500872618, 3633119408]
    );
}

#[test]
fn camera_factory_curve_distance_and_low_byte_rotation_reach_particle_output() {
    for rotation in [1, 257] {
        let mut file = camera_factory_file(false);
        file.global.ags_enabled = false;
        file.binders[0].rotation_type = rotation;
        file.binders[0].data.as_mut().unwrap().distance = Some(curve(&[(0, 0.0), (4, 4.0)]));
        file.emitters[0].create_interval = curve(&[(0, 1.0)]);
        let mut input = camera_factory_input();
        input.root_flag_f4 = false;
        input.samples.clear();
        input.timeline = None;
        input.camera.basis = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let mut value = camera_factory_playback(&file, input.clone());
        step(&mut value, 0.0);
        step(&mut value, 2.0);
        let root = &value.state.as_ref().unwrap().roots[0];
        assert_eq!(root.base.position, [1.0, 2.0, 5.0]);
        assert_eq!(root.base.linear, input.camera.basis);
        assert!(
            quads(&value)
                .iter()
                .any(|quad| quad.position == [1.0, 2.0, 5.0])
        );
    }
}

#[test]
fn camera_factory_loop_keeps_outer_owner_and_retired_particle_tails() {
    let mut file = camera_factory_file(true);
    file.timelines[0].loop_start = 0;
    file.timelines[0].loop_end = 3;
    file.timelines[0].items[0].end_time = 1;
    let mut input = camera_factory_input();
    let mut value = camera_factory_playback(&file, input.clone());
    step(&mut value, 0.0);
    let aux = value.state.as_ref().unwrap().timeline_parents[0]
        .base
        .auxiliary_matrix;
    input.inverse_view.position = [10.0, 20.0, 30.0];
    input.root_position = [100.0; 3];
    value
        .advance_with(3.0 / 30.0, VfxFrameInputs::default().camera_binder(input))
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 1);
    assert_eq!(state.timeline_parents[0].base.auxiliary_matrix, aux);
    assert_eq!(state.roots.len(), 2);
    assert_eq!(quads(&value).len(), 2);
    assert!(
        quads(&value)
            .iter()
            .any(|quad| quad.position == [18.0, 30.0, 44.0])
    );
}

#[test]
#[ignore = "requires pinned original Camera factory/constructor CPU probe"]
fn compare_original_camera_playback_factory_births() {
    compare_camera_factory_probe("camera-binder-construction", false);
}

#[test]
#[ignore = "requires pinned original Camera factory CPU probe without Common storage overrides"]
fn compare_original_camera_playback_fresh_storage_factories() {
    compare_camera_factory_probe("camera-storage-source", true);
}

fn compare_camera_factory_probe(prefix: &str, fresh_storage: bool) {
    use super::super::{
        VfxCameraBinderSample, VfxCameraBinderScaleNode, VfxCameraBinderTimelineSnapshot,
    };
    use serde_json::{Value, json};
    fn float(value: &Value) -> f32 {
        f32::from_bits(value.as_u64().unwrap() as u32)
    }
    fn vector(value: &Value) -> [f32; 3] {
        std::array::from_fn(|axis| float(&value[axis]))
    }
    fn matrix(value: &Value) -> VfxBinderMatrix {
        VfxBinderMatrix {
            basis: std::array::from_fn(|column| {
                std::array::from_fn(|row| float(&value[column * 3 + row]))
            }),
            position: std::array::from_fn(|row| float(&value[9 + row])),
        }
    }
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join(format!("{prefix}-client-probe.json"))).unwrap(),
    )
    .unwrap();
    let cases = original["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 7200);
    let mut components = 0;
    let mut owners = [0; 2];
    for (index, case) in cases.iter().enumerate() {
        let timeline = case["ownerKind"] == 1;
        let mut file = camera_factory_file(timeline);
        file.global.ags_enabled = case["rootF4"].as_bool().unwrap();
        let flags = case["flags"].as_u64().unwrap();
        let binder = &mut file.binders[0];
        binder.life = case["life"].as_i64().unwrap() as i32;
        binder.rotation_type = case["rotation"].as_i64().unwrap() as i32;
        binder.document_scale_enabled = flags & 1 != 0;
        binder.adjust_to_screen_enabled = flags & 2 != 0;
        binder.ify = flags & 4 != 0;
        binder.properties_start.as_mut().unwrap().coord_update_frame =
            case["deadline"].as_i64().unwrap() as i32;
        binder.properties_start.as_mut().unwrap().generate_delay =
            if case["chain"] == 0 { -32768 } else { 32767 };
        binder.properties_start.as_mut().unwrap().bind_point_type =
            case["chain"].as_i64().unwrap() as i32 % 4;
        let inputs = &case["inputs"];
        let chain: Vec<_> = case["scaleChain"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| VfxCameraBinderScaleNode {
                inherits_scale: node["inherit"].as_bool().unwrap(),
                is_timeline: node["kind"] == 3,
                scale: vector(&node["scale"]),
                timeline_scale: vector(&node["timelineScale"]),
            })
            .collect();
        let mut snapshot = camera_factory_input();
        snapshot.root_flag_f4 = case["rootF4"].as_bool().unwrap();
        snapshot.screen_height = case["screenHeight"].as_u64().unwrap() as u32;
        snapshot.ify_scale = Some(float(&case["ifyScale"]));
        snapshot.inverse_view = matrix(&inputs["inverseView"]);
        snapshot.document_rotation = matrix(&inputs["rotationMatrix"]);
        snapshot.root_position = vector(&inputs["rootPosition"]);
        snapshot.camera.basis = std::array::from_fn(|column| {
            std::array::from_fn(|row| float(&inputs["cameraBasis"][column * 3 + row]))
        });
        snapshot.camera.position = vector(&inputs["cameraPosition"]);
        snapshot.camera.parallel_direction = vector(&inputs["parallelDirection"]);
        snapshot.timeline = Some(if fresh_storage {
            let defaults =
                VfxCameraBinderTimelineSnapshot::for_new_object(snapshot.document_rotation);
            assert_eq!(
                chain,
                vec![defaults.local],
                "case {index}: native fresh storage"
            );
            assert_eq!(
                vector(&case["scaleChain"][0]["scale"]),
                defaults.storage_scale
            );
            assert_eq!(case["scaleChain"][0]["kind"], 0);
            defaults
        } else {
            VfxCameraBinderTimelineSnapshot {
                rotation: snapshot.document_rotation,
                storage_scale: chain[0].scale,
                local: chain[0],
                ancestors: chain[1..].to_vec(),
            }
        });
        let writes = case["queryMode"].as_u64().unwrap() >= 2;
        snapshot.samples = vec![VfxCameraBinderSample {
            binder_index: 0,
            query_succeeded: case["queryMode"] == 3,
            query_scale: writes.then_some([2.0, 0.25, -1.0]),
            query_vfx_scale: writes.then_some(0.25),
            query_depth_scale: writes.then_some(2.0),
            distance: Some(float(&case["distance"])),
        }];
        let runtime = VfxRuntime::new(&file)
            .with_document_scale(vector(&inputs["documentScale"]))
            .unwrap()
            .with_camera_binder_snapshot(snapshot)
            .unwrap()
            .with_binder_target_objects(&vec![
                linear_target_source(100.0);
                if case["chain"] == 0 { 0 } else { 12 }
            ])
            .unwrap();
        let age = float(&case["inputAge"]);
        let (camera, base) = if timeline {
            let pending = TimelineRootState::new_pending(
                &runtime,
                &file.timelines[0],
                Some(0),
                Some(0),
                0.0,
                0,
                false,
            )
            .unwrap();
            let mut births = construct_scheduler_definition(&runtime, &pending, age).unwrap();
            assert_eq!(
                births.len(),
                1,
                "case {index}: Camera must not expand targets"
            );
            let parent = births.pop().unwrap();
            assert!(parent.child.is_some());
            (parent.camera.unwrap(), parent.base)
        } else {
            let mut state = StagedPlayback::new(&runtime, &Default::default()).unwrap();
            let mut root = state.timeline_parents[0].templates[0].clone();
            let plans = item_factory_births(&runtime, 0);
            assert_eq!(
                plans.len(),
                1,
                "case {index}: Camera must not expand targets"
            );
            state
                .instances
                .control_roots(&file, |preparation| {
                    let root_index = preparation.add_binder_root(root.index, -1.0, root.seed)?;
                    root.construct_binder(&runtime, 0, age, age, root_index, preparation)?;
                    assert_eq!(preparation.registered_children(root_index), 1);
                    Ok(())
                })
                .unwrap();
            (root.camera_binder.unwrap(), root.base)
        };
        let native = &case["afterFactory"];
        let state = camera.instance.state;
        let clock = camera.instance.lifecycle.clock;
        for (component, (actual, expected)) in state
            .primary
            .basis
            .into_iter()
            .flatten()
            .chain(state.primary.position)
            .chain(state.auxiliary.basis.into_iter().flatten())
            .chain(state.auxiliary.position)
            .chain(state.scale)
            .chain([
                state.query_vfx_scale,
                state.transform_depth_scale,
                clock.local_age,
                clock.total_age,
                clock.previous_age,
                clock.delay,
                clock.nominal_life,
            ])
            .zip(
                native["primary"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .chain(native["auxiliary"].as_array().unwrap())
                    .chain(native["scale"].as_array().unwrap())
                    .chain([
                        &native["vfx"],
                        &native["depth"],
                        &native["age"],
                        &native["total"],
                        &native["previous"],
                        &native["delay"],
                        &native["life"],
                    ]),
            )
            .enumerate()
        {
            assert_eq!(
                actual.to_bits(),
                expected.as_u64().unwrap() as u32,
                "case {index} component {component}"
            );
            components += 1;
        }
        assert_eq!(
            camera.instance.lifecycle.raw_flags(),
            native["flags"].as_u64().unwrap() as u32
        );
        assert_eq!(
            camera.instance.lifecycle.life_limit_enabled,
            native["lifeEnabled"].as_bool().unwrap()
        );
        assert_eq!(
            camera.instance.lifecycle.registered_children(),
            native["children"].as_u64().unwrap() as u16
        );
        assert_eq!(base.position, state.primary.position);
        assert_eq!(base.linear, state.primary.basis);
        assert_eq!(base.auxiliary_matrix, state.auxiliary);
        assert_eq!(base.scale, state.scale);
        owners[usize::from(timeline)] += 1;
    }
    let report = if fresh_storage {
        "camera-storage-source-rust-comparison.json"
    } else {
        "camera-playback-factory-rust-comparison.json"
    };
    std::fs::write(output.join(report),serde_json::to_vec_pretty(&json!({
        "cases":cases.len(),"emitterOwnerFactories":owners[0],"timelineOwnerFactories":owners[1],
        "finiteComponentsCompared":components,"differences":0,"productionFactoriesCompared":true,
        "fullOwnedOriginalTraceCompared":false,
        "nativeCommonStorageUntouched":fresh_storage,
        "scope":"Original Camera Item/Scheduler birth snapshots vs actual production Root::construct_binder and construct_scheduler_definition. Production creates one Emitter or Timeline child with resolved Camera sources despite query failure, target counts and GenD. Both matrices, scale/query caches, own clocks/flags/life gate/registered child count and getter bases compared. Original child phases, resource allocation/pool addresses, live source producers/shared RNG/CRT trig and GPU are not compared."
    })).unwrap()).unwrap();
}

#[test]
fn camera_factory_end_retires_both_owners_and_collects_complete_tree() {
    let mut file = trigger_fixture(AvfxTimelineClipType::End, [0; 4], 3);
    file.binders = camera_factory_file(false).binders;
    file.global.ags_enabled = true;
    file.timelines[1].binder_index = 0;
    file.timelines[1].items[0].binder_index = 0;
    file.schedulers[0].items.insert(
        0,
        AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 1,
        },
    );
    let mut value = camera_factory_playback(&file, camera_factory_input());
    step(&mut value, 0.0);
    assert_eq!(quads(&value).len(), 1);
    step(&mut value, 3.0);
    let state = value.state.as_ref().unwrap();
    assert!(
        state.timeline_parents[0]
            .camera
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .retired()
    );
    assert!(
        state.roots[0]
            .camera_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .retired()
    );
    assert!(quads(&value).is_empty());
    for _ in 0..5 {
        step(&mut value, 0.0);
    }
    let state = value.state.as_ref().unwrap();
    assert!(state.roots.is_empty());
    assert!(state.timeline_parents.is_empty());
}

#[test]
fn camera_factory_scheduler_unlock_reaches_both_owners_and_children() {
    let mut file = ullp_fixture(true);
    file.binders = camera_factory_file(false).binders;
    file.global.ags_enabled = true;
    file.timelines[1].binder_index = 0;
    file.timelines[1].items[0].binder_index = 0;
    let mut value = camera_factory_playback(&file, camera_factory_input());
    for delta in [0.0, 2.0, 2.0] {
        step(&mut value, delta);
    }
    let state = value.state.as_ref().unwrap();
    let parent = state
        .timeline_parents
        .iter()
        .find(|p| p.camera.is_some())
        .unwrap();
    for life in [
        parent.camera.as_ref().unwrap().instance.lifecycle,
        state.roots[0]
            .camera_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle,
    ] {
        assert_eq!(life.raw_flags() & 0x80c00000, 0x00800000);
    }
    assert_eq!(parent.child.unwrap().loop_generation(), 0);
    assert_eq!(state.roots.len(), 1);
    assert!(
        state
            .instances
            .common_tree_states(0)
            .iter()
            .all(|n| n.flags & 0x80c00000 == 0x00800000)
    );
}

#[test]
fn camera_factory_scheduler_fade_refreshes_both_owners_and_particle_alpha() {
    let mut file = camera_factory_file(true);
    file.timelines[0].items[0].binder_index = 0;
    file.timelines[0].items[0].end_time = 100;
    let mut value = camera_factory_playback(&file, camera_factory_input());
    step(&mut value, 0.0);
    assert_eq!(quads(&value)[0].color[3], 1.0);
    assert!(value.configure_scheduler_fade(0, 4, 2, true).unwrap());
    step(&mut value, 0.0);
    assert_eq!(quads(&value)[0].color[3], 1.0);
    step(&mut value, 2.0);
    let state = value.state.as_ref().unwrap();
    near(
        state.timeline_parents[0]
            .camera
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .numeric
            .alpha,
        0.5,
    );
    near(
        state.roots[0]
            .camera_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .numeric
            .alpha,
        0.5,
    );
    near(quads(&value)[0].color[3], 0.5);
}

#[test]
fn camera_factory_rest_self_rebuilds_current_constructor_sources_without_retention_growth() {
    let mut file = rest_self_fixture();
    file.binders = camera_factory_file(false).binders;
    file.global.ags_enabled = true;
    file.timelines[0].binder_index = 0;
    file.timelines[0].items[1].binder_index = 0;
    let mut input = camera_factory_input();
    let mut value = camera_factory_playback(&file, input.clone());
    let mut previous_id = None;
    for turn in 0..8 {
        input.root_position = [turn as f32 + 10.0, 20.0, 30.0];
        value
            .advance_with(
                2.5 / 30.0,
                VfxFrameInputs::default().camera_binder(input.clone()),
            )
            .unwrap();
        assert_eq!(value.fallback_reason(), None);
        let state = value.state.as_ref().unwrap();
        assert_eq!(state.timeline_parents.len(), 1);
        assert_eq!(state.roots.len(), 1);
        let parent = &state.timeline_parents[0];
        assert_eq!(
            parent
                .camera
                .as_ref()
                .unwrap()
                .instance
                .state
                .auxiliary
                .position,
            input.root_position
        );
        assert_eq!(
            state.roots[0]
                .camera_binder
                .as_ref()
                .unwrap()
                .instance
                .state
                .auxiliary
                .position,
            input.root_position
        );
        let id = state.instances.root_id(0).unwrap();
        assert!(previous_id.is_none_or(|old| id > old));
        previous_id = Some(id);
        assert_eq!(quads(&value).len(), 1);
    }
}

#[test]
fn camera_factory_deadline_gates_query_but_keeps_distance_and_scaling_updates() {
    let mut file = camera_factory_file(false);
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .coord_update_frame = 1;
    file.binders[0].document_scale_enabled = true;
    file.binders[0].adjust_to_screen_enabled = true;
    file.binders[0].ify = true;
    let mut input = camera_factory_input();
    input.screen_height = 5120;
    input.ify_scale = Some(0.5);
    input.samples[0].query_succeeded = true;
    input.samples[0].query_scale = Some([2.0, 0.5, -1.0]);
    let mut value = camera_factory_playback(&file, input.clone());
    step(&mut value, 0.0);
    assert_eq!(
        value.state.as_ref().unwrap().roots[0].base.scale,
        [8.0, 4.5, -8.0]
    );
    input.samples[0].query_scale = Some([100.0; 3]);
    input.samples[0].distance = Some(4.0);
    value
        .advance_with(2.0 / 30.0, VfxFrameInputs::default().camera_binder(input))
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    let root = &value.state.as_ref().unwrap().roots[0];
    assert_eq!(root.base.scale, [16.0, 13.5, -16.0]);
    assert_eq!(root.base.position, [1.0, 2.0, 7.0]);
}

#[test]
fn camera_factory_life_retirement_freezes_self_preserves_tail_and_reaps_later() {
    for timeline in [false, true] {
        let mut file = camera_factory_file(timeline);
        file.binders[0].life = 1;
        file.timelines[0].items[0].end_time = 5;
        file.particles[0].life.value = 4.0;
        let mut input = camera_factory_input();
        let mut value = camera_factory_playback(&file, input.clone());
        step(&mut value, 0.0);
        input.inverse_view.position = [100.0; 3];
        value
            .advance_with(2.0 / 30.0, VfxFrameInputs::default().camera_binder(input))
            .unwrap();
        assert_eq!(value.fallback_reason(), None);
        let state = value.state.as_ref().unwrap();
        let camera = if timeline {
            state.timeline_parents[0].camera.as_ref().unwrap()
        } else {
            state.roots[0].camera_binder.as_ref().unwrap()
        };
        assert!(camera.instance.lifecycle.retired());
        assert_eq!(camera.instance.lifecycle.clock.local_age, 1.0);
        assert_eq!(camera.instance.lifecycle.clock.total_age, 2.0);
        assert_eq!(camera.instance.state.primary.position, [1.0, 2.0, 5.0]);
        assert_eq!(quads(&value).len(), 1);
        step(&mut value, 10.0);
        assert!(quads(&value).is_empty());
        for _ in 0..4 {
            step(&mut value, 0.0);
        }
        let state = value.state.as_ref().unwrap();
        assert!(state.roots.is_empty());
        assert!(state.timeline_parents.is_empty());
    }
}

fn binder_lifecycle(root: &Root) -> super::super::VfxBinderLifecycle {
    if let Some(point) = &root.point_binder {
        point.instance.lifecycle
    } else {
        root.linear_binder.as_ref().unwrap().instance.lifecycle
    }
}

#[test]
fn delayed_camera_binder_uses_birth_snapshot_and_freezes_after_retirement() {
    use super::super::VfxBinderCameraSnapshot;
    let initial = VfxBinderCameraSnapshot {
        basis: super::super::VFX_IDENTITY_BASIS,
        parallel_direction: [0.0, 0.0, 1.0],
        position: [0.0, 0.0, 5.0],
    };
    let moved = VfxBinderCameraSnapshot {
        basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        ..initial
    };
    for point in [false, true] {
        let mut file = delayed_binder_birth_fixture(point, 2, 1, 5);
        file.binders[0].rotation_type = 1;
        file.particles[0].life.value = 6.0;
        let targets = dynamic_linear_targets(false);
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_binder_target_snapshot(&targets)
                .unwrap()
                .with_binder_camera_snapshot(initial)
                .unwrap(),
        );
        assert_eq!(value.fallback_reason(), None);
        assert!(quads(&value).is_empty());
        assert!(value.update_to_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&targets).camera(moved)
        ));
        assert_eq!(
            value.state.as_ref().unwrap().roots[0].base.linear,
            moved.basis
        );
        assert_eq!(quads(&value).len(), 1);
        assert!(value.update_to_with(
            4.0 / 30.0,
            VfxFrameInputs::default().targets(&targets).camera(initial)
        ));
        assert!(binder_lifecycle(&value.state.as_ref().unwrap().roots[0]).retired());
        assert_eq!(
            value.state.as_ref().unwrap().roots[0].base.linear,
            moved.basis
        );
        assert_eq!(quads(&value).len(), 1);
    }
}

#[test]
fn binder_factory_delayed_birth_keeps_overshoot_without_backfilled_time() {
    for point in [false, true] {
        let mut file = delayed_binder_birth_fixture(point, 20, 3, 6);
        if point {
            file.binders[0]
                .properties_start
                .as_mut()
                .unwrap()
                .position
                .x = Some(curve(&[(0, 0.0), (4, 4.0)]));
        }
        let mut value = dynamic_linear_playback(&file);
        assert!(quads(&value).is_empty());
        assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), None);
        value
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&[]))
            .unwrap();
        assert!(quads(&value).is_empty());
        value
            .advance_with(
                4.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        let state = value.state.as_ref().unwrap();
        let clock = binder_lifecycle(&state.roots[0]);
        near(clock.clock.local_age, 2.0);
        near(clock.clock.total_age, 2.0);
        assert_eq!(clock.registered_children(), 1);
        near(state.instances.curve_ages(0).local, 2.0);
        let particle = state.instances.particles(0).next().unwrap();
        near(particle.age, 0.0);
        near(particle.input_delta, 0.0);
        near(particle.parent_curve_age, 2.0);
        let actual = quads(&value);
        assert_eq!(actual.len(), 1);
        near(actual[0].position[0], if point { 4.0 } else { 5.0 });
        near(actual[0].position[1], if point { 1.0 } else { -1.0 });
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        let state = value.state.as_ref().unwrap();
        near(state.instances.curve_ages(0).local, 2.0);
        near(binder_lifecycle(&state.roots[0]).clock.local_age, 3.0);
        near(state.instances.particles(0).next().unwrap().age, 1.0);
    }
}

#[test]
fn binder_factory_zero_crossing_initializes_at_zero_and_signed_delay_aliases() {
    for point in [true] {
        for delay in [0, 65535, 65536, 32768, 3] {
            let file = binder_factory_fixture(point, 20, delay, 6);
            let mut value = dynamic_linear_playback(&file);
            let delayed = delay == 3;
            assert_eq!(quads(&value).is_empty(), delayed);
            if delayed {
                value
                    .advance_with(
                        3.0 / 30.0,
                        VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                    )
                    .unwrap();
                near(
                    binder_lifecycle(&value.state.as_ref().unwrap().roots[0])
                        .clock
                        .local_age,
                    0.0,
                );
                near(
                    value.state.as_ref().unwrap().instances.curve_ages(0).local,
                    0.0,
                );
                near(
                    value
                        .state
                        .as_ref()
                        .unwrap()
                        .instances
                        .particles(0)
                        .next()
                        .unwrap()
                        .age,
                    0.0,
                );
                assert_eq!(quads(&value).len(), 1);
            }
        }
    }
}

#[test]
fn binder_factory_finite_parent_freezes_matrix_but_child_and_particle_tails_advance() {
    for point in [false, true] {
        let file = binder_factory_fixture(point, 1, 0, 2);
        let mut value = dynamic_linear_playback(&file);
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        let state = value.state.as_ref().unwrap();
        assert!(!binder_lifecycle(&state.roots[0]).retired());
        let frozen = state.roots[0].base;
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(false)),
            )
            .unwrap();
        let state = value.state.as_ref().unwrap();
        assert!(binder_lifecycle(&state.roots[0]).retired());
        assert_eq!(state.roots[0].base, frozen);
        near(state.instances.curve_ages(0).local, 1.0);
        near(state.instances.particles(0).next().unwrap().age, 2.0);
        value
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&[]))
            .unwrap();
        near(
            value
                .state
                .as_ref()
                .unwrap()
                .instances
                .particles(0)
                .next()
                .unwrap()
                .age,
            3.0,
        );
        assert_eq!(quads(&value).len(), 1);
        // Particle retirement at >4, removal next Time, then the empty
        // emitter is removed from the Binder at the following Time pass.
        for _ in 0..3 {
            value
                .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&[]))
                .unwrap();
        }
        assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
        assert!(quads(&value).is_empty());
        value
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&[]))
            .unwrap();
        // Common's owner removes a retired empty Binder at the next Time.
        assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
        assert!(binder_lifecycle(&value.state.as_ref().unwrap().roots[0]).retired());
        assert_eq!(
            binder_lifecycle(&value.state.as_ref().unwrap().roots[0]).registered_children(),
            0
        );
        value
            .advance_with(
                0.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        assert!(value.state.as_ref().unwrap().roots.is_empty());
    }
}

#[test]
fn point_factory_pending_birth_precedes_short_parent_life_check() {
    let file = binder_factory_fixture(true, 1, 3, 10);
    let mut value = dynamic_linear_playback(&file);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 1);
    let point = binder_lifecycle(&state.roots[0]);
    assert!(!point.retired());
    assert!(!point.life_limit_enabled);
    assert_eq!(point.raw_flags() & 511, 1);
    assert_eq!(state.instances.root_id(0), None);
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    let point = binder_lifecycle(&state.roots[0]);
    assert!(!point.retired());
    assert!(point.life_limit_enabled);
    assert_eq!(point.raw_flags() & 511, 0);
    let born = state.instances.root_id(0).unwrap();
    assert_eq!(quads(&value).len(), 1);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(false)),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert!(binder_lifecycle(&state.roots[0]).retired());
    assert_eq!(state.instances.root_id(0), Some(born));
    assert_eq!(binder_lifecycle(&state.roots[0]).registered_children(), 1);
}

#[test]
fn binder_factory_failed_delayed_first_query_never_retries_the_factory() {
    for point in [false, true] {
        let file = delayed_binder_birth_fixture(point, 5, 1, 10);
        let mut value = dynamic_linear_playback(&file);
        value
            .advance_with(2.0 / 30.0, VfxFrameInputs::default().targets(&[]))
            .unwrap();
        let state = value.state.as_ref().unwrap();
        assert_eq!(state.instances.root_id(0), None);
        assert!(!binder_lifecycle(&state.roots[0]).retired());
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        let state = value.state.as_ref().unwrap();
        assert_eq!(state.instances.root_id(0), None);
        near(
            state.roots[0].base.position[0],
            if point { 4.0 } else { 5.0 },
        );
        assert!(quads(&value).is_empty());
    }
}

#[test]
fn binder_factory_infinite_empty_parent_retires_while_still_waiting() {
    for point in [true] {
        let file = binder_factory_fixture(point, -1, 3, 10);
        let mut value = dynamic_linear_playback(&file);
        value
            .advance_with(
                0.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        // Common's owner removes a retired empty Binder at the next Time.
        assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
        assert!(binder_lifecycle(&value.state.as_ref().unwrap().roots[0]).retired());
        assert_eq!(
            binder_lifecycle(&value.state.as_ref().unwrap().roots[0]).registered_children(),
            0
        );
        value
            .advance_with(
                0.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        assert!(value.state.as_ref().unwrap().roots.is_empty());
        value
            .advance_with(
                4.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        assert!(quads(&value).is_empty());
    }
}

#[test]
fn binder_factory_birth_beyond_child_life_is_not_clamped_during_construction() {
    for point in [false, true] {
        let file = delayed_binder_birth_fixture(point, 50, 1, 2);
        let mut value = dynamic_linear_playback(&file);
        value
            .advance_with(
                10.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        let state = value.state.as_ref().unwrap();
        near(state.instances.curve_ages(0).local, 9.0);
        let birth = state.instances.particles(0).next().unwrap();
        near(birth.age, 0.0);
        near(birth.parent_curve_age, 9.0);
        near(birth.emitter_path[0].clock.life, 2.0);
        near(birth.emitter_path[0].clock.rate, 1.0);
        assert_eq!(quads(&value).len(), 1);
        value
            .advance_with(
                0.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(false)),
            )
            .unwrap();
        assert_eq!(quads(&value).len(), 1);
        near(
            value
                .state
                .as_ref()
                .unwrap()
                .instances
                .particles(0)
                .next()
                .unwrap()
                .age,
            0.0,
        );
    }
}

#[test]
fn point_factory_multiple_delayed_roots_start_before_short_parent_retires() {
    let mut file = binder_factory_fixture(true, 1, 3, 10);
    let mut second = file.binders[0].clone();
    second.life = 20;
    file.binders.push(second);
    let mut item = file.timelines[0].items[0];
    item.binder_index = 1;
    file.timelines[0].items.push(item);
    let mut value = dynamic_linear_playback(&file);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 2);
    assert!(
        state
            .roots
            .iter()
            .all(|r| !binder_lifecycle(r).retired() && !binder_lifecycle(r).life_limit_enabled)
    );
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 2);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 2);
    for index in 0..2 {
        assert!(state.instances.root_id(index).is_some());
        assert_eq!(
            binder_lifecycle(&state.roots[index]).registered_children(),
            1
        );
        near(state.instances.curve_ages(index).local, 1.0);
    }
    assert_eq!(quads(&value).len(), 2);
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(false)),
        )
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 2);
    assert!(binder_lifecycle(&state.roots[0]).retired());
    assert!(!binder_lifecycle(&state.roots[1]).retired());
    assert!(
        state
            .roots
            .iter()
            .all(|r| binder_lifecycle(r).registered_children() == 1)
    );
}

#[test]
fn binder_factory_delayed_root_revision_is_installed_at_actual_birth() {
    for point in [false, true] {
        let mut file = delayed_binder_birth_fixture(point, 20, 1, 10);
        file.global.ags_enabled = true;
        file.global.revised_position = [1.0, -2.0, 0.5];
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_document_scale([2.0, 3.0, 4.0])
                .unwrap()
                .with_binder_target_snapshot(&dynamic_linear_targets(false))
                .unwrap(),
        );
        assert_eq!(value.fallback_reason(), None);
        assert!(quads(&value).is_empty());
        value
            .advance_with(
                2.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        let aux = value.state.as_ref().unwrap().roots[0].base.auxiliary_matrix;
        assert_eq!(
            aux.basis,
            [[2.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 4.0]]
        );
        assert_eq!(aux.position, [1.0, -2.0, 0.5]);
        assert_eq!(quads(&value)[0].parent_basis, aux.basis);
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(false)),
            )
            .unwrap();
        assert_eq!(
            value.state.as_ref().unwrap().roots[0].base.auxiliary_matrix,
            aux
        );
    }
}

#[test]
fn dynamic_point_actual_matrix_outputs_keep_all_birth_and_current_modes() {
    for mode in 0..=3 {
        let file = dynamic_point_fixture(mode);
        assert!(
            VfxPlayback::new(VfxRuntime::new(&file))
                .fallback_reason()
                .is_some()
        );
        let mut value = dynamic_linear_playback(&file);
        near(quads(&value)[0].position[0], 0.75);
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        let actual = quads(&value);
        assert_eq!(actual.len(), 1);
        let expected = match mode {
            0 | 1 => [1.0, 0.0, 0.0],
            2 => [4.0, 0.125, 0.0],
            3 => [0.75, 0.0, 0.0],
            _ => unreachable!(),
        };
        for axis in 0..3 {
            near(actual[0].position[axis], expected[axis]);
        }
        let expected_basis = match mode {
            0 | 1 => [[3.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            2 => [[0.0, 3.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            3 => [[2.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            _ => unreachable!(),
        };
        for col in 0..3 {
            for row in 0..3 {
                near(actual[0].parent_basis[col][row], expected_basis[col][row]);
            }
        }
        assert_eq!(value.fallback_reason(), None);
        assert_eq!(actual, quads(&value));
    }
}

#[test]
fn dynamic_point_fractional_spring_initializes_once_and_retains_full_shear() {
    let mut file = dynamic_point_fixture(2);
    file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 0.5)]));
    let mut targets = dynamic_linear_targets(false);
    targets[0].matrix.position[0] = 2.0;
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&targets)
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    near(value.state.as_ref().unwrap().roots[0].base.position[0], 1.0);
    near(quads(&value)[0].position[0], 1.75);
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    let actual = quads(&value);
    near(actual[0].position[0], 3.0625);
    near(actual[0].position[1], 0.0625);
    let root = &value.state.as_ref().unwrap().roots[0];
    near(root.base.linear[0][0], 0.5);
    near(root.base.linear[0][1], 0.5);
    near(root.base.linear[1][0], -0.5);
    near(root.base.linear[1][1], 0.5);
    near(root.base.auxiliary_matrix.basis[0][0], 3.0);
    assert_eq!(
        root.point_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .clock
            .local_age,
        1.0
    );
}

#[test]
fn dynamic_point_animated_spring_and_offset_use_committed_input_age() {
    let mut file = dynamic_point_fixture(2);
    file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 1.0), (2, 0.5)]));
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = Some(curve(&[(0, 0.25)]));
    let mut value = dynamic_linear_playback(&file);
    near(
        value.state.as_ref().unwrap().roots[0].base.position[0],
        0.25,
    );
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    near(
        value.state.as_ref().unwrap().roots[0].base.position[1],
        -0.75,
    );
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    // age 1: SpS=.75, old y=-.75 -> target -1 gives -.9375;
    // then the rotated +.25 property X is added for the next history.
    near(
        value.state.as_ref().unwrap().roots[0].base.position[1],
        -0.6875,
    );
    near(quads(&value)[0].position[1], 0.4375);
}

#[test]
fn dynamic_point_deadline_is_inclusive_and_late_failure_keeps_offset_updates() {
    let mut file = dynamic_point_fixture(2);
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .coord_update_frame = 1;
    let mut value = dynamic_linear_playback(&file);
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    let before = quads(&value);
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(false)),
        )
        .unwrap();
    assert_eq!(before, quads(&value));
    // Negative signed-word aliases keep querying. A missing provider keeps
    // the last target, but Pos is still applied to the evolving matrix.
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .coord_update_frame = 65535;
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = Some(curve(&[(0, 0.25)]));
    file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 0.5)]));
    let mut value = dynamic_linear_playback(&file);
    near(
        value.state.as_ref().unwrap().roots[0].base.position[0],
        0.25,
    );
    value
        .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&[]))
        .unwrap();
    near(
        value.state.as_ref().unwrap().roots[0].base.position[0],
        0.375,
    );
    assert_eq!(value.fallback_reason(), None);
}

#[test]
fn dynamic_point_failed_birth_ignores_static_points_and_never_respawns() {
    let file = dynamic_point_fixture(2);
    let points = [crate::parser::VfxBindPoint {
        id: 4,
        parent_bone: None,
        translate: [10.0; 3],
        rotate: [0.0; 3],
    }];
    let mut value = VfxPlayback::new(
        VfxRuntime::with_bind_points(&file, &points)
            .with_binder_target_snapshot(&[])
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
    assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), None);
    assert!(quads(&value).is_empty());
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    assert!(quads(&value).is_empty());
}

#[test]
fn dynamic_point_root_revision_preserves_auxiliary_but_updates_independent_scale() {
    let mut file = dynamic_point_fixture(2);
    file.global.ags_enabled = true;
    let mut value = dynamic_linear_playback(&file);
    near(quads(&value)[0].position[0], 0.375);
    let auxiliary = value.state.as_ref().unwrap().roots[0].base.auxiliary_matrix;
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    assert_eq!(
        value.state.as_ref().unwrap().roots[0].base.auxiliary_matrix,
        auxiliary
    );
    near(value.state.as_ref().unwrap().roots[0].base.scale[0], 3.0);
    near(quads(&value)[0].position[0], 4.0);
    near(quads(&value)[0].position[1], -0.625);
}

#[test]
fn dynamic_point_delayed_nested_tail_retains_birth_after_parent_ends() {
    let mut file = dynamic_point_fixture(3);
    file.timelines[0].items[0].end_time = 1;
    file.particles[0].life.enabled = true;
    file.particles[0].life.value = 10.0;
    let mut child = file.emitters[0].clone();
    child.life.enabled = true;
    child.life.value = 20.0;
    child.particle_items[0].create_time = 1;
    child.particle_items[0].generate_delay = 3;
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items = vec![AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        parameter_link: -1,
        create_probability: 100,
        create_count: 1,
        parent_influence_coord: 3,
        ..Default::default()
    }];
    file.emitters.push(child);
    let mut value = dynamic_linear_playback(&file);
    assert!(quads(&value).is_empty());
    for _ in 0..4 {
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
    }
    let actual = quads(&value);
    assert_eq!(actual.len(), 1);
    // Start target 0 + initial scale 2 * (.125+.125+.25).
    near(actual[0].position[0], 1.0);
    near(actual[0].position[1], 0.0);
    near(actual[0].parent_basis[0][0], 2.0);
    assert_eq!(
        value.state.as_ref().unwrap().roots[0].history[0].input_update,
        0
    );
    for _ in 0..30 {
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
    }
    assert_eq!(value.fallback_reason(), None);
    assert!(value.state.as_ref().unwrap().roots.is_empty());
    assert!(quads(&value).is_empty());
}

#[test]
fn dynamic_point_stable_target_history_stays_bounded_over_long_playback() {
    let mut file = dynamic_point_fixture(3);
    file.emitters[0].create_interval = curve(&[(0, 1_000_000.0)]);
    let mut value = dynamic_linear_playback(&file);
    let before = quads(&value);
    let targets = dynamic_linear_targets(false);
    for _ in 0..20_000 {
        value
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&targets))
            .unwrap();
    }
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(value.state.as_ref().unwrap().roots[0].history.len(), 1);
    assert_eq!(before, quads(&value));
}

#[test]
fn dynamic_point_independent_depth_resets_on_failure_and_recovers() {
    let mut file = dynamic_point_fixture(2);
    file.particles[0].depth_offset = 2.0;
    file.binders[0].vfx_scale_enabled = true;
    file.binders[0].vfx_scale_depth_offset = true;
    file.binders[0].transform_scale_depth_offset = true;
    let targets = |scale| {
        [VfxBinderTargetSnapshot {
            id: 4,
            matrix: VfxBinderMatrix {
                basis: [[scale, 0.0, 0.0], [0.0, scale, 0.0], [0.0, 0.0, scale]],
                position: [0.0; 3],
            },
        }]
    };
    let runtime = VfxRuntime::new(&file)
        .with_vfx_scale(3.0)
        .unwrap()
        .with_document_scale([0.5; 3])
        .unwrap()
        .with_camera_position([0.0, 0.0, 10.0])
        .unwrap()
        .with_binder_target_snapshot(&targets(2.0))
        .unwrap();
    let mut value = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    near(quads(&value)[0].depth_offset, 12.0);
    value
        .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&[]))
        .unwrap();
    near(quads(&value)[0].depth_offset, 6.0);
    near(value.state.as_ref().unwrap().roots[0].base.scale[0], 3.0);
    value
        .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&targets(4.0)))
        .unwrap();
    near(quads(&value)[0].depth_offset, 24.0);
    near(value.state.as_ref().unwrap().roots[0].base.scale[0], 6.0);
}

#[test]
fn scheduled_binders_query_at_birth_and_keep_timeline_overshoot() {
    for binder_type in [0, 1, 4] {
        for mode in 0..=3 {
            let mut file = if binder_type == 0 {
                dynamic_point_fixture(mode)
            } else {
                dynamic_linear_fixture(mode)
            };
            file.binders[0].binder_type = binder_type;
            file.binders[0].life = 20;
            file.binders[0]
                .properties_start
                .as_mut()
                .unwrap()
                .position
                .x = Some(curve(&[(0, 0.0), (2, 2.0)]));
            if binder_type != 0 {
                file.binders[0].data.as_mut().unwrap().carry_over_factor =
                    Some(curve(&[(0, 0.25), (2, 0.75)]));
            }
            file.timelines[0].items[0].start_time = 2;
            file.timelines[0].items[0].end_time = 12;
            file.emitters[0].position = Default::default();
            file.particles[0].position = Default::default();
            let mut value = dynamic_linear_playback(&file);
            assert!(quads(&value).is_empty());
            assert!(
                value.state.as_ref().unwrap().roots[0]
                    .pending_binder
                    .is_some()
            );
            value
                .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&[]))
                .unwrap();
            assert!(quads(&value).is_empty());
            let root = &value.state.as_ref().unwrap().roots[0];
            assert!(root.point_binder.is_none() && root.linear_binder.is_none());
            value
                .advance_with(
                    2.0 / 30.0,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                )
                .unwrap();
            let root = &value.state.as_ref().unwrap().roots[0];
            near(binder_lifecycle(root).clock.local_age, 1.0);
            let expected = if binder_type == 0 {
                [4.0, 0.0, 0.0]
            } else {
                [5.0, -0.5, 0.0]
            };
            let first = quads(&value);
            assert_eq!(first.len(), 1);
            for a in 0..3 {
                near(first[0].position[a], expected[a]);
            }
            let id = value.state.as_ref().unwrap().instances.root_id(0);
            assert_eq!(first, quads(&value));
            value
                .advance_with(
                    1.0 / 30.0,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(false)),
                )
                .unwrap();
            assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), id);
            let expected = if mode == 2 { [2.0, 0.0, 0.0] } else { expected };
            for a in 0..3 {
                near(quads(&value)[0].position[a], expected[a]);
            }
            near(
                binder_lifecycle(&value.state.as_ref().unwrap().roots[0])
                    .clock
                    .local_age,
                2.0,
            );
        }
    }
}

#[test]
fn scheduled_binder_generation_delay_starts_when_item_factory_runs() {
    for binder_type in [0] {
        let mut file = binder_factory_fixture(binder_type == 0, 20, 2, 10);
        file.binders[0].binder_type = binder_type;
        file.timelines[0].items[0].start_time = 2;
        file.timelines[0].items[0].end_time = 12;
        let mut value = dynamic_linear_playback(&file);
        value
            .advance_with(5.0 / 30.0, VfxFrameInputs::default().targets(&[]))
            .unwrap();
        assert!(quads(&value).is_empty());
        let life = binder_lifecycle(&value.state.as_ref().unwrap().roots[0]);
        near(life.clock.local_age, 3.0);
        near(life.clock.delay, 2.0);
        value
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&[]))
            .unwrap();
        assert!(quads(&value).is_empty());
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        assert_eq!(quads(&value).len(), 1);
        near(
            binder_lifecycle(&value.state.as_ref().unwrap().roots[0])
                .clock
                .local_age,
            0.0,
        );
        let expected = if binder_type == 0 {
            [4.0, -1.0, 0.0]
        } else {
            [5.0, -1.0, 0.0]
        };
        for a in 0..3 {
            near(quads(&value)[0].position[a], expected[a]);
        }
    }
}

#[test]
fn regular_linear_item_ignores_generation_delay_and_keeps_scheduled_age() {
    for binder_type in [1, 4] {
        for delay in [0, 2, 65535, 65536, 32768] {
            for start in [0, 2] {
                let mut file = binder_factory_fixture(false, 20, delay, 10);
                file.binders[0].binder_type = binder_type;
                file.timelines[0].items[0].start_time = start;
                file.timelines[0].items[0].end_time += start;
                let mut value = dynamic_linear_playback(&file);
                assert_eq!(quads(&value).is_empty(), start != 0);
                if start != 0 {
                    value
                        .advance_with(
                            5.0 / 30.0,
                            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                        )
                        .unwrap();
                }
                assert_eq!(quads(&value).len(), 1);
                let state = value.state.as_ref().unwrap();
                let clock = binder_lifecycle(&state.roots[0]).clock;
                near(clock.delay, 0.0);
                near(clock.local_age, if start == 0 { 0.0 } else { 3.0 });
                near(state.instances.curve_ages(0).local, clock.local_age);
                near(state.instances.particles(0).next().unwrap().age, 0.0);
            }
        }
    }
}

#[test]
fn scheduled_binder_failed_birth_does_not_recreate_and_seek_uses_new_pose() {
    for point in [false, true] {
        let mut file = if point {
            dynamic_point_fixture(2)
        } else {
            dynamic_linear_fixture(2)
        };
        file.binders[0].life = 20;
        file.timelines[0].items[0].start_time = 2;
        file.emitters[0].position = Default::default();
        file.particles[0].position = Default::default();
        let mut value = dynamic_linear_playback(&file);
        value
            .advance_with(2.0 / 30.0, VfxFrameInputs::default().targets(&[]))
            .unwrap();
        assert!(quads(&value).is_empty());
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        assert!(quads(&value).is_empty());
        assert!(value.update_to_with(
            0.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true))
        ));
        assert!(quads(&value).is_empty());
        assert!(value.update_to_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true))
        ));
        assert_eq!(quads(&value).len(), 1);
        let expected = if point { 4.0 } else { 5.0 };
        near(quads(&value)[0].position[0], expected);
    }
}

#[test]
fn point_start_global_flag_preserves_birth_and_dynamic_history() {
    for delay in [0, 1] {
        for mode in 0..=3 {
            let mut file = dynamic_point_fixture(mode);
            // Negative-life Binder with no child retires during Prepare,
            // even while its generation delay is pending (native rule).
            file.binders[0].life = 20;
            file.binders[0]
                .properties_start
                .as_mut()
                .unwrap()
                .generate_delay = delay;
            let mut flagged = file.clone();
            flagged.binders[0].start_to_global_direction = true;
            let mut reference = dynamic_linear_playback(&file);
            let mut actual = dynamic_linear_playback(&flagged);
            for seconds in [0.0, 2.0 / 30.0, 1.0 / 30.0] {
                for playback in [&mut reference, &mut actual] {
                    playback
                        .advance_with(
                            seconds,
                            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                        )
                        .unwrap();
                }
                assert_eq!(quads(&actual), quads(&reference));
                assert_eq!(
                    actual.state.as_ref().unwrap().roots.len(),
                    1,
                    "delay={delay} mode={mode} delta={seconds}"
                );
                let actual_root = &actual.state.as_ref().unwrap().roots[0];
                let reference_root = &reference.state.as_ref().unwrap().roots[0];
                assert_eq!(actual_root.direction, [0.0; 3]);
                assert_eq!(actual_root.base.position, reference_root.base.position);
                assert_eq!(
                    actual_root.point_binder.as_ref().unwrap().instance,
                    reference_root.point_binder.as_ref().unwrap().instance
                );
                assert_eq!(actual.fallback_reason(), None);
            }
        }
    }
}

#[test]
fn linear_curves_use_persistent_age_and_local_endpoint_offsets() {
    for binder_type in [1, 4] {
        for mode in 0..=3 {
            let mut file = dynamic_linear_fixture(mode);
            let binder = &mut file.binders[0];
            binder.binder_type = binder_type;
            binder.data.as_mut().unwrap().carry_over_factor = Some(curve(&[(0, 0.25), (2, 0.75)]));
            binder.properties_start.as_mut().unwrap().position.x =
                Some(curve(&[(0, 0.0), (2, 2.0)]));
            binder.properties_goal.as_mut().unwrap().position.y =
                Some(curve(&[(0, 0.0), (2, 2.0)]));
            let mut value = dynamic_linear_playback(&file);
            let birth_id = value.state.as_ref().unwrap().instances.root_id(0);
            near(value.state.as_ref().unwrap().roots[0].base.position[0], 0.5);
            value
                .advance_with(
                    1.0 / 30.0,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                )
                .unwrap();
            let root = &value.state.as_ref().unwrap().roots[0];
            // COF=.5, local Pos=(.5,.5,0), rotated by the normalized
            // endpoint basis. Applying Pos in world space gives (5.5,-.5).
            near(root.base.position[0], 4.5);
            near(root.base.position[1], -0.5);
            assert_eq!(root.direction, [2.0, 0.0, 0.0]);
            assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), birth_id);
            let expected = match mode {
                0 | 1 => [1.5, 0.0, 0.0],
                2 => [4.5, 0.625, 0.0],
                _ => [1.25, 0.0, 0.0],
            };
            let before_read = quads(&value);
            assert_eq!(before_read.len(), 1);
            for axis in 0..3 {
                near(before_read[0].position[axis], expected[axis]);
            }
            assert_eq!(
                before_read,
                quads(&value),
                "draws cannot advance curve clocks"
            );
            value
                .advance_with(
                    0.0,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                )
                .unwrap();
            assert_eq!(before_read, quads(&value));
        }
    }
}

#[test]
fn linear_curves_start_at_delayed_birth_and_keep_animating_after_query_cutoff() {
    for binder_type in [1, 4] {
        let mut file = delayed_binder_birth_fixture(false, 20, 3, 6);
        let binder = &mut file.binders[0];
        binder.binder_type = binder_type;
        binder.data.as_mut().unwrap().carry_over_factor = Some(curve(&[(0, 0.25), (2, 0.75)]));
        binder.properties_start.as_mut().unwrap().position.x = Some(curve(&[(0, 0.0), (2, 2.0)]));
        binder.properties_goal.as_mut().unwrap().position.y = Some(curve(&[(0, 0.0), (2, 2.0)]));
        binder.properties_start.as_mut().unwrap().coord_update_frame = 0;
        binder.properties_goal.as_mut().unwrap().coord_update_frame = 0;
        let mut value = dynamic_linear_playback(&file);
        assert!(quads(&value).is_empty());
        value
            .advance_with(
                4.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        let root = &value.state.as_ref().unwrap().roots[0];
        near(binder_lifecycle(root).clock.local_age, 1.0);
        near(root.base.position[0], 4.5);
        near(root.base.position[1], -0.5);
        // Initialization's mandatory queries bypass CoUF=0. Later
        // queries skip, but COF/Pos still advance on cached endpoints.
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(false)),
            )
            .unwrap();
        let root = &value.state.as_ref().unwrap().roots[0];
        near(binder_lifecycle(root).clock.local_age, 2.0);
        near(root.base.position[0], 4.0);
        near(root.base.position[1], -0.5);
        assert_eq!(root.direction, [2.0, 0.0, 0.0]);
    }
}

#[test]
fn linear_adjust_flattens_goal_height_before_birth_and_dynamic_updates() {
    let targets = |moved: bool| {
        [4, 7]
            .into_iter()
            .enumerate()
            .map(|(endpoint, id)| VfxBinderTargetSnapshot {
                id,
                matrix: VfxBinderMatrix {
                    basis: super::super::VFX_IDENTITY_BASIS,
                    position: if moved {
                        [
                            1.0 + endpoint as f32 * 4.0,
                            if endpoint == 0 { 3.0 } else { -9.0 },
                            0.0,
                        ]
                    } else {
                        [endpoint as f32 * 2.0, endpoint as f32 * 8.0, 0.0]
                    },
                },
            })
            .collect::<Vec<_>>()
    };
    for global_direction in [false, true] {
        for mode in 0..=3 {
            let mut file = dynamic_linear_fixture(mode);
            file.binders[0].binder_type = 4;
            file.binders[0].start_to_global_direction = global_direction;
            let mut playback = VfxPlayback::new(
                VfxRuntime::new(&file)
                    .with_binder_target_snapshot(&targets(false))
                    .unwrap(),
            );
            assert_eq!(playback.fallback_reason(), None);
            let birth_id = playback.state.as_ref().unwrap().instances.root_id(0);
            let root = &playback.state.as_ref().unwrap().roots[0];
            assert_eq!(root.base.position, [1.0, 0.0, 0.0]);
            assert_eq!(root.direction, [2.0, 0.0, 0.0]);
            playback
                .advance_with(
                    1.0 / 30.0,
                    VfxFrameInputs::default().targets(&targets(true)),
                )
                .unwrap();
            let root = &playback.state.as_ref().unwrap().roots[0];
            assert_eq!(root.base.position, [3.0, 3.0, 0.0]);
            assert_eq!(
                root.direction,
                [2.0, 0.0, 0.0],
                "factory direction stays at birth"
            );
            assert_eq!(
                playback.state.as_ref().unwrap().instances.root_id(0),
                birth_id
            );
            let expected = if global_direction {
                match mode {
                    0 | 1 => [1.25, 0.0, -0.125],
                    2 => [3.0, 3.0, -0.375],
                    _ => [1.0, 0.0, -0.375],
                }
            } else if mode == 2 {
                [3.375, 3.0, 0.0]
            } else {
                [1.375, 0.0, 0.0]
            };
            let packets = quads(&playback);
            assert_eq!(packets.len(), 1);
            for axis in 0..3 {
                near(packets[0].position[axis], expected[axis]);
            }
            let mut missing_goal = targets(true);
            missing_goal.truncate(1);
            missing_goal[0].matrix.position[1] = 4.0;
            playback
                .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&missing_goal))
                .unwrap();
            let root = &playback.state.as_ref().unwrap().roots[0];
            assert_eq!(root.base.position, [3.0, 4.0, 0.0]);
            assert_eq!(
                root.linear_binder.as_ref().unwrap().instance.state.targets[1].position,
                [5.0, 4.0, 0.0]
            );
        }
    }
}

#[test]
fn linear_adjust_vertical_endpoints_preserve_start_basis_and_static_preview_height() {
    let mut file = dynamic_linear_fixture(2);
    file.binders[0].binder_type = 4;
    file.binders[0].start_to_global_direction = true;
    let targets: Vec<_> = [4, 7]
        .into_iter()
        .enumerate()
        .map(|(endpoint, id)| VfxBinderTargetSnapshot {
            id,
            matrix: VfxBinderMatrix {
                basis: super::super::VFX_IDENTITY_BASIS,
                position: [1.0, 2.0 + endpoint as f32 * 7.0, 3.0],
            },
        })
        .collect();
    let playback = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&targets)
            .unwrap(),
    );
    assert_eq!(playback.fallback_reason(), None);
    let root = &playback.state.as_ref().unwrap().roots[0];
    assert_eq!(root.base.position, [1.0, 2.0, 3.0]);
    for (actual, expected) in root
        .base
        .linear
        .into_iter()
        .flatten()
        .zip(super::super::VFX_IDENTITY_BASIS.into_iter().flatten())
    {
        near(actual, expected);
    }
    for (actual, expected) in root.direction.into_iter().zip([0.0, 0.0, 1.0]) {
        near(actual, expected);
    }
    for missing in [targets[..1].to_vec(), Vec::new()] {
        let mut failed = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_binder_target_snapshot(&missing)
                .unwrap(),
        );
        assert_eq!(failed.fallback_reason(), None);
        assert!(quads(&failed).is_empty());
        failed
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&targets))
            .unwrap();
        assert!(
            quads(&failed).is_empty(),
            "late recovery cannot create a missing birth child"
        );
    }
    file.binders[0].start_to_global_direction = false;
    file.binders[0].following_target_orientation = false;
    let points: Vec<_> = targets
        .iter()
        .map(|target| VfxBindPoint {
            id: target.id,
            parent_bone: None,
            translate: target.matrix.position,
            rotate: [0.0; 3],
        })
        .collect();
    let runtime = VfxRuntime::with_bind_points(&file, &points);
    let mut continuous = Vec::new();
    runtime.sample(0.0, &mut continuous);
    let staged = VfxPlayback::new(runtime);
    assert_eq!(staged.fallback_reason(), None);
    for packets in [continuous, quads(&staged)] {
        assert_eq!(packets.len(), 1);
        near(packets[0].position[1], 2.0);
    }
}

#[test]
fn dynamic_linear_targets_reach_actual_birth_current_and_auxiliary_outputs() {
    for mode in 0..=3 {
        let file = dynamic_linear_fixture(mode);
        assert!(
            VfxPlayback::new(VfxRuntime::new(&file))
                .fallback_reason()
                .is_some(),
            "default guard stays strict"
        );
        let mut value = dynamic_linear_playback(&file);
        near(quads(&value)[0].position[0], 1.75);
        value
            .advance_with(
                1.0 / 30.0,
                VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
            )
            .unwrap();
        assert_eq!(value.fallback_reason(), None);
        let actual = quads(&value);
        assert_eq!(actual.len(), 1);
        let expected = match mode {
            0 | 1 => [2.0, 0.0, 0.0],
            2 => [5.0, 0.125, 0.0],
            3 => [1.75, 0.0, 0.0],
            _ => unreachable!(),
        };
        for axis in 0..3 {
            near(actual[0].position[axis], expected[axis]);
        }
        let basis = match mode {
            0 | 1 => [[3.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            2 => [[0.0, 3.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            3 => [[2.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            _ => unreachable!(),
        };
        for column in 0..3 {
            for row in 0..3 {
                near(actual[0].parent_basis[column][row], basis[column][row]);
            }
        }
        let root = &value.state.as_ref().unwrap().roots[0];
        assert_eq!(
            root.direction,
            [2.0, 0.0, 0.0],
            "birth injection direction does not follow later endpoints"
        );
        assert_eq!(
            root.linear_binder
                .as_ref()
                .unwrap()
                .instance
                .lifecycle
                .clock
                .local_age,
            1.0
        );
        assert_eq!(actual, quads(&value));
    }
}

#[test]
fn dynamic_linear_zero_delta_history_keeps_initial_and_new_birth_generations() {
    let mut file = dynamic_linear_fixture(3);
    file.emitters[0].create_interval = curve(&[(0, 2.0)]);
    let mut value = dynamic_linear_playback(&file);
    let born = quads(&value);
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    assert_eq!(born, quads(&value));
    let root = &value.state.as_ref().unwrap().roots[0];
    assert_eq!(root.history.len(), 2);
    assert_eq!(root.history[0].frame, root.history[1].frame);
    assert_ne!(root.history[0].input_update, root.history[1].input_update);
    value
        .advance_with(
            2.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    let actual = quads(&value);
    assert_eq!(actual.len(), 2);
    near(actual[0].position[0], 1.75);
    near(actual[0].position[1], 0.0);
    near(actual[1].position[0], 5.0);
    near(actual[1].position[1], 0.125);
}

#[test]
fn dynamic_linear_late_missing_endpoint_reuses_cache_without_recreating_children() {
    let file = dynamic_linear_fixture(2);
    let mut value = dynamic_linear_playback(&file);
    let original_id = value.state.as_ref().unwrap().instances.root_id(0);
    let moved = dynamic_linear_targets(true);
    value
        .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&moved[..1]))
        .unwrap();
    assert_eq!(
        value.state.as_ref().unwrap().instances.root_id(0),
        original_id
    );
    let root = &value.state.as_ref().unwrap().roots[0];
    near(root.base.position[0], 3.0);
    near(root.base.position[1], -0.5);
    assert_eq!(
        root.linear_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .registered_children(),
        1
    );
    value
        .advance_with(0.0, VfxFrameInputs::default().targets(&moved))
        .unwrap();
    near(quads(&value)[0].position[0], 5.0);
    near(quads(&value)[0].position[1], 0.125);
    assert_eq!(
        value.state.as_ref().unwrap().instances.root_id(0),
        original_id
    );
}

#[test]
fn dynamic_linear_failed_birth_never_falls_back_to_static_points_or_spawns_on_recovery() {
    let file = dynamic_linear_fixture(2);
    let points = [VfxBindPoint {
        parent_bone: None,
        id: 4,
        translate: [10.0; 3],
        rotate: [0.0; 3],
    }];
    let runtime = VfxRuntime::with_bind_points(&file, &points)
        .with_binder_target_snapshot(&[])
        .unwrap();
    let mut value = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    assert!(quads(&value).is_empty());
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    assert!(quads(&value).is_empty());
    // Common's owner removes a retired empty Binder at the next Time.
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
    assert!(binder_lifecycle(&value.state.as_ref().unwrap().roots[0]).retired());
    assert_eq!(
        binder_lifecycle(&value.state.as_ref().unwrap().roots[0]).registered_children(),
        0
    );
    value
        .advance_with(
            0.0,
            VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
        )
        .unwrap();
    assert!(value.state.as_ref().unwrap().roots.is_empty());
}

#[test]
fn dynamic_linear_snapshot_and_time_validation_are_atomic() {
    let file = dynamic_linear_fixture(2);
    let mut value = dynamic_linear_playback(&file);
    let before = quads(&value);
    let generation = value.state.as_ref().unwrap().instances.input_update();
    let targets = value.runtime.binder_targets.clone();
    let mut invalid = dynamic_linear_targets(true);
    invalid[0].matrix.basis[0][0] = f32::NAN;
    assert!(
        value
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&invalid))
            .is_err()
    );
    let mut duplicate = dynamic_linear_targets(true);
    duplicate[1].id = duplicate[0].id;
    assert!(
        value
            .advance_with(0.0, VfxFrameInputs::default().targets(&duplicate))
            .is_err()
    );
    for seconds in [-1.0, f32::NAN, f32::MAX] {
        assert!(
            value
                .advance_with(
                    seconds,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(true))
                )
                .is_err()
        );
    }
    assert_eq!(value.runtime.binder_targets, targets);
    assert_eq!(
        value.state.as_ref().unwrap().instances.input_update(),
        generation
    );
    assert_eq!(value.seconds, 0.0);
    assert_eq!(before, quads(&value));
    let mut static_value = VfxPlayback::new(VfxRuntime::new(&document_history_fixture(2)));
    assert!(
        static_value
            .advance_with(0.0, VfxFrameInputs::default().targets(&[]))
            .is_err()
    );
}

#[test]
fn dynamic_linear_scale_and_depth_getters_reach_actual_particle_packets() {
    let mut file = dynamic_linear_fixture(2);
    file.particles[0].depth_offset = 2.0;
    file.binders[0].vfx_scale_enabled = true;
    file.binders[0].vfx_scale_depth_offset = true;
    file.binders[0].transform_scale_depth_offset = true;
    file.binders[0].transform_scale_interpolation = true;
    let targets = |scale: f32| {
        [4, 7]
            .into_iter()
            .map(|id| VfxBinderTargetSnapshot {
                id,
                matrix: VfxBinderMatrix {
                    basis: [[scale, 0.0, 0.0], [0.0, scale, 0.0], [0.0, 0.0, scale]],
                    position: [0.0; 3],
                },
            })
            .collect::<Vec<_>>()
    };
    let runtime = VfxRuntime::new(&file)
        .with_vfx_scale(3.0)
        .unwrap()
        .with_document_scale([0.5; 3])
        .unwrap()
        .with_camera_position([0.0, 0.0, 10.0])
        .unwrap()
        .with_binder_target_snapshot(&targets(2.0))
        .unwrap();
    let mut value = VfxPlayback::new(runtime);
    assert_eq!(value.fallback_reason(), None);
    near(quads(&value)[0].depth_offset, 12.0);
    value
        .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&targets(4.0)))
        .unwrap();
    near(quads(&value)[0].depth_offset, 24.0);
    let root = &value.state.as_ref().unwrap().roots[0];
    near(root.base.scale[0], 6.0);
    near(root.base.auxiliary_matrix.basis[0][0], 6.0);
    let missing_camera = VfxRuntime::new(&file)
        .with_binder_target_snapshot(&targets(2.0))
        .unwrap();
    assert_eq!(
        VfxPlayback::new(missing_camera).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
}

#[test]
fn dynamic_linear_delayed_nested_birth_keeps_finished_parent_source() {
    for finished in [false, true] {
        let mut file = dynamic_linear_fixture(3);
        file.particles[0].life.enabled = true;
        file.particles[0].life.value = 10.0;
        let mut child = file.emitters[0].clone();
        child.life.enabled = true;
        child.life.value = 20.0;
        child.particle_items[0].create_time = 1;
        child.particle_items[0].generate_delay = 3;
        file.emitters[0].particle_items.clear();
        file.emitters[0].emitter_items = vec![AvfxEmitterItem {
            enabled: true,
            target_index: 1,
            parameter_link: -1,
            create_probability: 100,
            create_count: 1,
            parent_influence_coord: 3,
            ..Default::default()
        }];
        file.emitters.push(child);
        if finished {
            file.timelines[0].items[0].end_time = 1;
        }
        let mut value = dynamic_linear_playback(&file);
        assert!(quads(&value).is_empty());
        let root_id = value.state.as_ref().unwrap().instances.root_id(0);
        for _ in 0..4 {
            value
                .advance_with(
                    1.0 / 30.0,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                )
                .unwrap();
        }
        assert_eq!(value.fallback_reason(), None);
        let actual = quads(&value);
        assert_eq!(actual.len(), 1, "finished={finished}");
        // Whole initial parent chain: endpoint midpoint 1 plus
        // diag(2,1,1) * (root .125 + child .125 + particle .25).
        near(actual[0].position[0], 2.0);
        near(actual[0].position[1], 0.0);
        near(actual[0].parent_basis[0][0], 2.0);
        assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), root_id);
        assert_eq!(
            value.state.as_ref().unwrap().roots[0].history[0].input_update,
            0
        );
        // Keep the retired ancestor until its last delayed child tail dies.
        for _ in 0..30 {
            value
                .advance_with(
                    1.0 / 30.0,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                )
                .unwrap();
        }
        if finished {
            assert!(value.state.as_ref().unwrap().roots.is_empty());
            assert!(quads(&value).is_empty());
        }
    }
}

#[test]
fn dynamic_linear_unchanged_targets_compact_history_without_budget_fallback() {
    let mut file = dynamic_linear_fixture(3);
    file.emitters[0].create_interval = curve(&[(0, 1_000_000.0)]);
    let mut value = dynamic_linear_playback(&file);
    let before = quads(&value);
    let targets = dynamic_linear_targets(false);
    for _ in 0..20_000 {
        value
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().targets(&targets))
            .unwrap();
    }
    assert_eq!(value.fallback_reason(), None);
    let root = &value.state.as_ref().unwrap().roots[0];
    assert_eq!(root.history.len(), 1);
    near(
        root.linear_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .clock
            .local_age,
        20_000.0,
    );
    assert_eq!(before, quads(&value));
}

#[test]
fn document_history_preserves_birth_and_current_matrix_getters() {
    let [initial, moved] = document_history_hosts();
    for mode in 0..=3 {
        let file = document_history_fixture(mode);
        let runtime = VfxRuntime::new(&file)
            .with_document_matrix(initial)
            .unwrap();
        let mut value = VfxPlayback::new(runtime);
        assert_eq!(value.fallback_reason(), None);
        near(quads(&value)[0].position[0], 0.85);
        value
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().document_matrix(moved))
            .unwrap();
        assert_eq!(value.fallback_reason(), None);
        let actual = quads(&value);
        assert_eq!(actual.len(), 1);
        let expected = match mode {
            0 | 1 => [0.35, 1.2, 0.0],
            2 => [0.7, 1.2, 0.0],
            3 => [0.85, 0.2, 0.0],
            _ => unreachable!(),
        };
        for axis in 0..3 {
            near(actual[0].position[axis], expected[axis]);
        }
        assert_eq!(
            actual[0].parent_basis,
            if mode == 3 {
                initial.basis
            } else {
                moved.basis
            }
        );
        assert_eq!(actual, quads(&value));
        value.advance(0.0).unwrap();
        assert_eq!(actual, quads(&value));
    }
}

#[test]
fn document_history_distinguishes_zero_delta_cache_generations() {
    let [initial, moved] = document_history_hosts();
    let file = document_history_fixture(3);
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_document_matrix(initial)
            .unwrap(),
    );
    let born = quads(&value);
    value
        .advance_with(0.0, VfxFrameInputs::default().document_matrix(moved))
        .unwrap();
    assert_eq!(born, quads(&value));
    let root = &value.state.as_ref().unwrap().roots[0];
    assert_eq!(root.history.len(), 2);
    assert_eq!(root.history[0].frame, root.history[1].frame);
    assert_ne!(root.history[0].input_update, root.history[1].input_update);
    near(root.base.scale[0], 4.0);
    assert_eq!(root.base.auxiliary_matrix.basis, moved.basis);
}

#[test]
fn document_history_keeps_delayed_nested_birth_and_finished_ancestor_cache() {
    let [initial, moved] = document_history_hosts();
    for finished in [false, true] {
        let mut file = document_history_fixture(3);
        let mut child = file.emitters[0].clone();
        child.life.enabled = true;
        child.life.value = 20.0;
        child.particle_items[0].create_time = 1;
        child.particle_items[0].generate_delay = 3;
        file.emitters[0].particle_items.clear();
        file.emitters[0].emitter_items = vec![AvfxEmitterItem {
            enabled: true,
            target_index: 1,
            parameter_link: -1,
            create_probability: 100,
            create_count: 1,
            parent_influence_coord: 3,
            ..Default::default()
        }];
        file.emitters.push(child);
        if finished {
            file.timelines[0].items[0].end_time = 1;
        }
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_document_matrix(initial)
                .unwrap(),
        );
        assert_eq!(value.fallback_reason(), None);
        assert!(quads(&value).is_empty());
        value
            .advance_with(1.0 / 30.0, VfxFrameInputs::default().document_matrix(moved))
            .unwrap();
        assert_eq!(value.fallback_reason(), None);
        assert_eq!(
            value.state.as_ref().unwrap().roots[0].history[0].input_update,
            0
        );
        for _ in 0..3 {
            value.advance(1.0 / 30.0).unwrap();
        }
        let actual = quads(&value);
        assert_eq!(actual.len(), 1, "finished={finished}");
        // Initial parent snapshots: .1 + 2*(.125 + .125 + .25).
        near(actual[0].position[0], 1.1);
        near(actual[0].position[1], 0.2);
        assert_eq!(actual[0].parent_basis, initial.basis);
    }
}

#[test]
fn document_history_loop_restart_uses_current_cache_without_moving_previous_tails() {
    let [initial, moved] = document_history_hosts();
    let mut file = document_history_fixture(3);
    file.timelines[0].loop_end = 2;
    file.timelines[0].items[0].end_time = 2;
    file.particles[0].life.enabled = true;
    file.particles[0].life.value = 20.0;
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_document_matrix(initial)
            .unwrap(),
    );
    value
        .advance_with(3.0 / 30.0, VfxFrameInputs::default().document_matrix(moved))
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    let actual = quads(&value);
    assert_eq!(actual.len(), 2);
    near(actual[0].position[0], 0.85);
    near(actual[0].position[1], 0.2);
    near(actual[1].position[0], 0.7);
    near(actual[1].position[1], 1.2);
    assert_eq!(actual[0].parent_basis, initial.basis);
    assert_eq!(actual[1].parent_basis, moved.basis);
    near(value.state.as_ref().unwrap().roots[1].start, 2.0);
    value
        .advance_with(0.0, VfxFrameInputs::default().document_matrix(initial))
        .unwrap();
    assert_eq!(actual, quads(&value));
}

#[test]
fn document_history_compacts_unchanged_caches_over_long_playback() {
    let [initial, _] = document_history_hosts();
    let mut file = document_history_fixture(3);
    file.emitters[0].create_interval = curve(&[(0, 1_000_000.0)]);
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_document_matrix(initial)
            .unwrap(),
    );
    let before = quads(&value);
    for _ in 0..20_000 {
        value.advance(1.0 / 30.0).unwrap();
    }
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(value.state.as_ref().unwrap().roots[0].history.len(), 1);
    assert_eq!(before, quads(&value));
}

#[test]
fn document_history_rejects_invalid_updates_without_changing_source_or_playback() {
    let [initial, mut invalid] = document_history_hosts();
    let file = document_history_fixture(2);
    let mut value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_document_matrix(initial)
            .unwrap(),
    );
    let before = quads(&value);
    invalid.basis[0][1] = f32::NAN;
    assert!(
        value
            .advance_with(0.0, VfxFrameInputs::default().document_matrix(invalid))
            .is_err()
    );
    assert!(
        value
            .advance_with(
                -1.0,
                VfxFrameInputs::default().document_matrix(VfxBinderMatrix::IDENTITY)
            )
            .is_err()
    );
    assert!(
        value
            .advance_with(
                f32::MAX,
                VfxFrameInputs::default().document_matrix(VfxBinderMatrix::IDENTITY)
            )
            .is_err()
    );
    assert_eq!(
        value.runtime.document_transform.auxiliary_matrix.basis,
        initial.basis
    );
    assert_eq!(value.state.as_ref().unwrap().instances.input_update(), 0);
    assert_eq!(before, quads(&value));
    let mut unsupported = file.clone();
    unsupported.emitters[0].emitter_type = None;
    let mut unsupported = VfxPlayback::new(VfxRuntime::new(&unsupported));
    assert!(unsupported.fallback_reason().is_some());
    assert!(
        unsupported
            .advance_with(0.0, VfxFrameInputs::default().document_matrix(initial))
            .is_err()
    );
    let mut bound = dynamic_point_offset_fixture(false, false);
    bound.binders[1]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = None;
    let mut bound = VfxPlayback::new(VfxRuntime::new(&bound));
    assert!(
        bound
            .advance_with(0.0, VfxFrameInputs::default().document_matrix(initial))
            .is_err()
    );
}

#[test]
fn point_auxiliary_reaches_root_and_particle_once_in_both_playback_paths() {
    for ags in [false, true] {
        for coord in 0..=3 {
            let mut file = fixture();
            file.global.ags_enabled = ags;
            file.global.revised_position = if ags { [0.125, -0.125, 0.25] } else { [0.0; 3] };
            file.timelines[0].items[0].binder_index = 0;
            file.binders.push(AvfxBinder {
                bind_point_id: 3,
                life: -1,
                ..Default::default()
            });
            file.emitters[0].position.x = Some(curve(&[(0, 0.125)]));
            file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
            file.emitters[0].particle_items[0].parent_influence_coord = coord;
            file.particles[0].position.x = Some(curve(&[(0, 0.25)]));
            file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
            let points = [VfxBindPoint {
                id: 3,
                parent_bone: None,
                translate: [-0.25, 0.0, 0.0],
                rotate: [0.0; 3],
            }];
            let runtime = VfxRuntime::with_bind_points(&file, &points)
                .with_document_scale([-2.0, 0.5, 1.0])
                .unwrap();
            let mut staged = VfxPlayback::new(runtime.clone());
            assert!(
                staged.fallback_reason().is_none(),
                "{:?}",
                staged.fallback_reason()
            );
            step(&mut staged, 1.0);
            let staged_quads = quads(&staged);
            let mut continuous = Vec::new();
            runtime.sample(1.0 / 30.0, &mut continuous);
            for values in [&staged_quads, &continuous] {
                assert_eq!(values.len(), 1, "PICd={coord}");
                // Root: -0.25 + (-2 * 0.125) = -0.5.
                // Child: -0.5 + (-2 * 0.25) = -1, using its
                // auxiliary getter for 0/1 and parent matrix for 2/3.
                // Zero-Euler bAGS also caches root revision translation.
                // PICd 0/1 consumes it locally as well; 2/3 inherits it once.
                let revisions = if ags {
                    if coord < 2 { 2.0 } else { 1.0 }
                } else {
                    0.0
                };
                near(values[0].position[0], -1.0 + revisions * 0.125);
                near(values[0].position[1], revisions * -0.125);
                near(values[0].position[2], revisions * 0.25);
                assert_eq!(
                    values[0].parent_basis,
                    [[-2.0, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 1.0]]
                );
            }
        }
    }
}

#[test]
fn point_spring_updates_retain_initialized_root_revision_auxiliary() {
    let mut file = fixture();
    file.global.ags_enabled = true;
    file.global.revised_rotation = [0.0, 0.0, std::f32::consts::FRAC_PI_2];
    file.global.revised_scale = [-2.0, 0.5, 1.0];
    file.binders.push(AvfxBinder {
        bind_point_id: 3,
        life: -1,
        data: Some(AvfxBinderData {
            spring_strength: Some(curve(&[(0, 1.0)])),
            ..Default::default()
        }),
        ..Default::default()
    });
    let points = [VfxBindPoint {
        id: 3,
        parent_bone: None,
        translate: [0.25, 0.0, 0.0],
        rotate: [0.0; 3],
    }];
    let runtime = VfxRuntime::with_bind_points(&file, &points);
    let mut base = runtime.bind_base(0);
    let initialized_auxiliary = base.auxiliary_matrix;
    let matrix = VfxBinderMatrix {
        basis: base.linear,
        position: base.position,
    };
    let mut state = PointSpringState {
        binder_index: 0,
        transform: VfxPointBinderState {
            matrix,
            auxiliary_matrix: initialized_auxiliary,
            target: matrix,
            scale: base.scale,
            vfx_scale: 1.0,
            transform_depth_scale: 1.0,
        },
        offset: [0.125, 0.0, 0.0],
        age: 0.0,
    };
    for _ in 0..2 {
        state.advance(&runtime, &mut base, 1.0).unwrap();
        assert_eq!(base.auxiliary_matrix, initialized_auxiliary);
        near(base.position[0], 0.375);
        near(base.auxiliary_matrix.basis[0][1], -2.0);
        near(base.auxiliary_matrix.basis[1][0], 0.5);
    }
}

#[test]
fn unbound_document_consumes_host_after_revision_in_both_playback_paths() {
    for ags in [false, true] {
        for coord in 0..=3 {
            let mut file = fixture();
            file.global.ags_enabled = ags;
            file.global.revised_rotation = [0.0, 0.0, std::f32::consts::FRAC_PI_2];
            file.global.revised_scale = [-2.0, 0.5, 1.0];
            file.global.revised_position = [0.125, -0.125, 0.0];
            file.emitters[0].position.x = Some(curve(&[(0, 0.125)]));
            file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
            file.emitters[0].particle_items[0].parent_influence_coord = coord;
            file.particles[0].position.x = Some(curve(&[(0, 0.25)]));
            file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
            let host = VfxBinderMatrix {
                basis: [[0.0, 2.0, 0.0], [-3.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
                position: [0.5, -0.25, 0.0],
            };
            let runtime = VfxRuntime::new(&file).with_document_matrix(host).unwrap();
            let document = runtime.bind_base(-1);
            assert_eq!(document.linear, crate::VFX_IDENTITY_BASIS);
            assert_eq!(document.auxiliary_matrix.position, [0.0; 3]);
            for (a, e) in document.scale.into_iter().zip([6.0, 1.0, 1.0]) {
                near(a, e);
            }
            let mut staged = VfxPlayback::new(runtime.clone());
            step(&mut staged, 1.0);
            let staged_values = quads(&staged);
            let mut continuous = Vec::new();
            runtime.sample(1.0 / 30.0, &mut continuous);
            // Literal H * R_native(-RvR) * S: world root Pos .875,
            // auxiliary X 6 / Y -1. No auxiliary translation remains.
            // Both emitter .125X and particle .25X see the composed basis.
            for values in [&staged_values, &continuous] {
                assert_eq!(values.len(), 1, "PICd={coord}, bAGS={ags}");
                for (a, e) in values[0].position.into_iter().zip([3.125, 0.0, 0.0]) {
                    near(a, e);
                }
                let expected = [[6.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]];
                for (a, e) in values[0]
                    .parent_basis
                    .iter()
                    .flatten()
                    .zip(expected.iter().flatten())
                {
                    near(*a, *e);
                }
            }
        }
    }
}

#[test]
fn point_root_revision_rotation_reaches_both_playback_paths() {
    for angle_sign in [-1.0, 1.0] {
        for coord in 0..=3 {
            let mut file = fixture();
            file.global.ags_enabled = true;
            file.global.revised_rotation = [0.0, 0.0, angle_sign * std::f32::consts::FRAC_PI_2];
            file.global.revised_position = [0.125, -0.125, 0.25];
            file.timelines[0].items[0].binder_index = 0;
            file.binders.push(AvfxBinder {
                bind_point_id: 3,
                life: -1,
                ..Default::default()
            });
            file.emitters[0].position.x = Some(curve(&[(0, 0.125)]));
            file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
            file.emitters[0].particle_items[0].parent_influence_coord = coord;
            file.particles[0].position.x = Some(curve(&[(0, 0.25)]));
            file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
            let points = [VfxBindPoint {
                id: 3,
                parent_bone: None,
                translate: [-0.25, 0.0, 0.0],
                rotate: [0.0; 3],
            }];
            let runtime = VfxRuntime::with_bind_points(&file, &points)
                .with_document_scale([-2.0, 0.5, 1.0])
                .unwrap();
            let mut staged = VfxPlayback::new(runtime.clone());
            step(&mut staged, 1.0);
            let staged_values = quads(&staged);
            let mut continuous = Vec::new();
            runtime.sample(1.0 / 30.0, &mut continuous);
            // Native root rotation sends +X to -Y for positive Z.
            // With mirrored X scale, A sends +X to +2Y; it is consumed
            // by the root and independently by PICd 0/1, or via the
            // parent main matrix for PICd 2/3. Revision Pos follows the
            // same native getter selection and must not be rotated.
            let revisions = if coord < 2 { 2.0 } else { 1.0 };
            let expected_basis = [
                [0.0, 2.0 * angle_sign, 0.0],
                [0.5 * angle_sign, 0.0, 0.0],
                [0.0, 0.0, 1.0],
            ];
            for values in [&staged_values, &continuous] {
                assert_eq!(values.len(), 1, "PICd={coord}, sign={angle_sign}");
                near(values[0].position[0], -0.25 + revisions * 0.125);
                near(values[0].position[1], angle_sign * 0.75 - revisions * 0.125);
                near(values[0].position[2], revisions * 0.25);
                for (actual, expected) in values[0]
                    .parent_basis
                    .iter()
                    .flatten()
                    .zip(expected_basis.iter().flatten())
                {
                    near(*actual, *expected);
                }
            }
        }
    }
}

#[test]
fn auxiliary_factory_gate_uses_raw_picd_before_ground_mode_remapping() {
    for raw in 0..=10 {
        let item = AvfxEmitterItem {
            parent_influence_coord: raw,
            ..Default::default()
        };
        let motion = InjectionMotion::new(
            &item,
            EmitterBase::root([0.0; 3]),
            [0.0; 3],
            InjectionDirection::Inherited([0.0; 3]),
            [0.0; 3],
            [0.; 3],
        );
        // Client factories 3ce6b5 and 3cf08f clear +39 only
        // for authored 2/3/8; raw 4/5/9 still enable +0x30.
        assert_eq!(
            motion.has_auxiliary_coordinates(),
            ![2, 3, 8].contains(&raw),
            "PICd={raw}"
        );
        if [4, 5, 9].contains(&raw) {
            let rotated_parent = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
            let auxiliary = [[-2.0, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 1.0]];
            assert_eq!(
                motion.drawing_parent_with_auxiliary(rotated_parent, auxiliary),
                [[0.0, -2.0, 0.0], [-0.5, 0.0, 0.0], [0.0, 0.0, 1.0]]
            );
        }
    }
}

#[test]
fn nested_point_auxiliary_uses_parent_links_in_both_playback_paths() {
    for coord in 0..=3 {
        let mut file = fixture();
        file.timelines[0].items[0].binder_index = 0;
        file.binders.push(AvfxBinder {
            bind_point_id: 3,
            life: -1,
            ..Default::default()
        });
        file.emitters[0].position.x = Some(curve(&[(0, 0.125)]));
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        let mut child = file.emitters[0].clone();
        child.particle_items[0].parent_influence_coord = 0;
        file.emitters[0].particle_items.clear();
        file.emitters[0].emitter_items.push(AvfxEmitterItem {
            enabled: true,
            target_index: 1,
            parameter_link: -1,
            create_probability: 100,
            create_count: 1,
            parent_influence_coord: coord,
            ..Default::default()
        });
        file.emitters.push(child);
        file.particles[0].position.x = Some(curve(&[(0, 0.25)]));
        file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
        let points = [VfxBindPoint {
            id: 3,
            parent_bone: None,
            translate: [-0.25, 0.0, 0.0],
            rotate: [0.0; 3],
        }];
        let runtime = VfxRuntime::with_bind_points(&file, &points)
            .with_document_scale([-2.0, 0.5, 1.0])
            .unwrap();
        let mut staged = VfxPlayback::new(runtime.clone());
        assert!(
            staged.fallback_reason().is_none(),
            "{:?}",
            staged.fallback_reason()
        );
        step(&mut staged, 1.0);
        let staged_values = quads(&staged);
        assert_eq!(staged_values.len(), 1);
        near(staged_values[0].position[0], -1.25);
        assert_eq!(
            staged_values[0].parent_basis,
            [[-2.0, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 1.0]]
        );
        let mut values = Vec::new();
        runtime.sample(1.0 / 30.0, &mut values);
        assert_eq!(values.len(), 1, "PICd={coord}");
        near(values[0].position[0], -1.25);
        assert_eq!(
            values[0].parent_basis,
            [[-2.0, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 1.0]]
        );
    }
}

fn nested_auxiliary_fixture(
    child_coord: i32,
    grand_coord: i32,
    particle_coord: i32,
    animated: bool,
) -> AvfxFile {
    let mut file = fixture();
    file.timelines[0].items[0].binder_index = 0;
    file.binders.push(AvfxBinder {
        bind_point_id: 3,
        life: -1,
        ..Default::default()
    });
    let mut emitter = file.emitters[0].clone();
    emitter.create_interval = curve(&[(0, 1000.0)]);
    emitter.position = AvfxCurve3Axis {
        x: Some(if animated {
            curve(&[(0, 0.125), (10, 1.125)])
        } else {
            curve(&[(0, 0.125)])
        }),
        y: Some(curve(&[(0, 0.25)])),
        z: Some(curve(&[(0, 0.5)])),
        ..Default::default()
    };
    emitter.scale = AvfxCurve3Axis {
        x: Some(curve(&[(0, 2.0)])),
        y: Some(curve(&[(0, 3.0)])),
        z: Some(curve(&[(0, 1.0)])),
        ..Default::default()
    };
    emitter.particle_items[0].parent_influence_coord = particle_coord;
    file.emitters = vec![emitter.clone(), emitter.clone(), emitter];
    for (index, coord) in [(0, child_coord), (1, grand_coord)] {
        file.emitters[index].particle_items.clear();
        file.emitters[index].emitter_items = vec![AvfxEmitterItem {
            enabled: true,
            target_index: index as i32 + 1,
            parameter_link: -1,
            create_probability: 100,
            create_count: 1,
            parent_influence_coord: coord,
            ..Default::default()
        }];
    }
    file.particles[0].position = AvfxCurve3Axis {
        x: Some(curve(&[(0, 0.25)])),
        ..Default::default()
    };
    file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
    file
}

#[test]
fn nested_auxiliary_three_levels_preserve_picd_and_revision_translation() {
    for ags in [false, true] {
        for child in 0..=3 {
            for grand in 0..=3 {
                for particle in 0..=3 {
                    let mut file = nested_auxiliary_fixture(child, grand, particle, false);
                    file.global.ags_enabled = ags;
                    file.global.revised_position =
                        if ags { [0.125, -0.125, 0.25] } else { [0.0; 3] };
                    let points = [VfxBindPoint {
                        id: 3,
                        parent_bone: None,
                        translate: [-0.25, 0.0, 0.0],
                        rotate: [0.0; 3],
                    }];
                    let runtime = VfxRuntime::with_bind_points(&file, &points)
                        .with_document_scale([-2.0, 0.5, 1.0])
                        .unwrap();
                    let value = VfxPlayback::new(runtime.clone());
                    assert!(
                        value.fallback_reason().is_none(),
                        "{:?}",
                        value.fallback_reason()
                    );
                    let staged = quads(&value);
                    let mut continuous = Vec::new();
                    runtime.sample(0.0, &mut continuous);
                    // Independent diagonal-affine reference. Each 0/1 child reads
                    // Binder auxiliary directly; 2/3 inherits its parent's full basis.
                    let q = [-2.0, 0.5, 1.0];
                    let local = [0.125, 0.25, 0.5];
                    let scale = [2.0, 3.0, 1.0];
                    let revision = file.global.revised_position;
                    let mut position: [f32; 3] = std::array::from_fn(|a| {
                        points[0].translate[a] + revision[a] + q[a] * local[a]
                    });
                    let mut basis: [f32; 3] = std::array::from_fn(|a| q[a] * scale[a]);
                    for coord in [child, grand] {
                        let selected = if coord < 2 { q } else { basis };
                        for a in 0..3 {
                            position[a] +=
                                selected[a] * local[a] + if coord < 2 { revision[a] } else { 0.0 };
                            basis[a] = selected[a] * scale[a];
                        }
                    }
                    let selected = if particle < 2 { q } else { basis };
                    position[0] += selected[0] * 0.25;
                    if particle < 2 {
                        for a in 0..3 {
                            position[a] += revision[a];
                        }
                    }
                    for values in [&staged, &continuous] {
                        assert_eq!(values.len(), 1);
                        for a in 0..3 {
                            near(values[0].position[a], position[a]);
                            for row in 0..3 {
                                near(
                                    values[0].parent_basis[a][row],
                                    if a == row { selected[a] } else { 0.0 },
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn nested_auxiliary_birth_and_current_ancestors_diverge_after_motion() {
    for child in 0..=3 {
        for grand in 0..=3 {
            let file = nested_auxiliary_fixture(child, grand, 2, true);
            let points = [VfxBindPoint {
                id: 3,
                parent_bone: None,
                translate: [-0.25, 0.0, 0.0],
                rotate: [0.0; 3],
            }];
            let runtime = VfxRuntime::with_bind_points(&file, &points)
                .with_document_scale([-2.0, 0.5, 1.0])
                .unwrap();
            let mut value = VfxPlayback::new(runtime.clone());
            assert!(value.fallback_reason().is_none());
            step(&mut value, 2.0);
            step(&mut value, 2.0);
            // Native properties cache the old age (2) on the second input.
            let child_birth = if child < 2 { -0.75 } else { -1.0 };
            let child_basis = if child < 2 { -4.0 } else { -8.0 };
            let child_now = match child {
                0 | 1 => -0.5 - 2.0 * 0.325,
                2 => -0.9 - 4.0 * 0.325,
                _ => -0.5 - 4.0 * 0.325,
            };
            let grand_now = match grand {
                0 | 1 => child_birth - 2.0 * 0.325,
                2 => child_now + child_basis * 0.325,
                _ => child_birth + child_basis * 0.325,
            };
            let grand_basis = if grand < 2 { -4.0 } else { child_basis * 2.0 };
            let expected = grand_now + grand_basis * 0.25;
            let staged = quads(&value);
            let mut continuous = Vec::new();
            runtime.sample(2.0 / 30.0, &mut continuous);
            for values in [&staged, &continuous] {
                assert_eq!(values.len(), 1);
                near(values[0].position[0], expected);
                near(values[0].parent_basis[0][0], grand_basis);
            }
        }
    }
}

#[test]
fn nested_emitter_injected_motion_consumes_rated_snapshot_time_once() {
    for (start, null_update, expected) in [(0, false, 4.0), (3, false, 4.0), (3, true, 16.0)] {
        let mut file = fixture();
        let mut child = file.emitters[0].clone();
        child.position = AvfxCurve3Axis::default();
        child.create_interval = curve(&[(0, 1000.0)]);
        child.life = AvfxLife {
            enabled: true,
            value: 10.0,
            ..Default::default()
        };
        child.particle_items[0].parent_influence_coord = 2;
        file.emitters[0].position = AvfxCurve3Axis::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.emitters[0].particle_items.clear();
        file.emitters[0].emitter_type = Some(EmitterType::Cone);
        file.emitters[0].data = Some(AvfxEmitterData::Cone(ConeEmitterData {
            inner_size: curve(&[(0, 0.0)]),
            outer_size: curve(&[(0, 0.0)]),
            injection_angle: curve(&[(0, 0.0)]),
            injection_speed: curve(&[(0, 2.0)]),
            ..Default::default()
        }));
        file.emitters[0].emitter_items.push(AvfxEmitterItem {
            enabled: true,
            target_index: 1,
            parameter_link: -1,
            create_count: 1,
            create_probability: 100,
            override_life: true,
            override_life_value: 5,
            start_frame: start,
            start_frame_null_update: null_update,
            parent_influence_coord: 0,
            ..Default::default()
        });
        file.emitters.push(child);
        file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
        let mut value = playback(&file);
        step(&mut value, 1.0);
        step(&mut value, 1.0);
        let values = quads(&value);
        assert_eq!(values.len(), 1);
        // Life 10 / override 5 yields rate 2. The second callback's
        // cached nominal age is 2, so speed 2 travels 4, not 8.
        near(values[0].position[2], expected);
    }
}

#[test]
fn nested_picd_optional_components_are_separate_from_parent_main_matrix() {
    for coord in [0, 1] {
        let mut file = nested_auxiliary_fixture(coord, 0, 2, false);
        file.emitters.truncate(2);
        file.emitters[1].emitter_items.clear();
        file.emitters[1].particle_items = vec![AvfxEmitterItem {
            enabled: true,
            target_index: 0,
            parameter_link: -1,
            create_probability: 100,
            create_count: 1,
            parent_influence_coord: 2,
            ..Default::default()
        }];
        file.emitters[0].rotation.z = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
        file.emitters[0].emitter_items[0].influence_coord_scale = true;
        file.emitters[0].emitter_items[0].influence_coord_rot = true;
        file.emitters[1].scale = AvfxCurve3Axis {
            x: Some(curve(&[(0, 0.5)])),
            y: Some(curve(&[(0, 2.0)])),
            z: Some(curve(&[(0, 1.0)])),
            ..Default::default()
        };
        let points = [VfxBindPoint {
            id: 3,
            parent_bone: None,
            translate: [0.0; 3],
            rotate: [0.0; 3],
        }];
        let runtime = VfxRuntime::with_bind_points(&file, &points)
            .with_document_scale([-2.0, 0.5, 1.0])
            .unwrap();
        let value = VfxPlayback::new(runtime.clone());
        assert!(value.fallback_reason().is_none());
        let staged = quads(&value);
        let mut continuous = Vec::new();
        runtime.sample(0.0, &mut continuous);
        // PICd 1: Euler=90 degrees, local scale=(0.5,2)*(2,3)
        // then A*R*S. PICd 0 ignores both optional parent getters.
        let expected = if coord == 1 {
            [[0.0, 0.5, 0.0], [12.0, 0.0, 0.0], [0.0, 0.0, 1.0]]
        } else {
            [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        };
        for values in [&staged, &continuous] {
            assert_eq!(values.len(), 1);
            for (a, b) in values[0]
                .parent_basis
                .into_iter()
                .flatten()
                .zip(expected.into_iter().flatten())
            {
                near(a, b);
            }
        }
    }
}

#[test]
fn child_injection_angle_is_available_to_constructor_birth_snapshots() {
    let mut file = fixture();
    let mut child = file.emitters[0].clone();
    child.position = AvfxCurve3Axis::default();
    child.create_interval = curve(&[(0, 1000.0)]);
    child.particle_items[0].parent_influence_coord = 3;
    file.emitters[0].position = AvfxCurve3Axis::default();
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items.push(AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        parameter_link: -1,
        create_count: 2,
        create_time: 1,
        create_probability: 100,
        parent_influence_coord: 3,
        by_injection_angle: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
        ..Default::default()
    });
    file.emitters.push(child);
    file.particles[0].position.x = Some(curve(&[(0, 1.0)]));
    file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
    let runtime = VfxRuntime::new(&file);
    let value = VfxPlayback::new(runtime.clone());
    assert!(value.fallback_reason().is_none());
    let staged = quads(&value);
    let mut continuous = Vec::new();
    runtime.sample(0.0, &mut continuous);
    for values in [&staged, &continuous] {
        assert_eq!(values.len(), 2);
        for expected in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            assert!(
                values
                    .iter()
                    .any(|q| (0..3).all(|a| (q.position[a] - expected[a]).abs() < 1e-5)),
                "{:?}",
                values.iter().map(|q| q.position).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn scheduled_direct_root_constructs_at_overshoot_without_allocating_early() {
    let mut file = fixture();
    file.timelines[0].items[0].start_time = 2;
    file.timelines[0].items[0].end_time = 12;
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].particle_items[0].create_time = 1;
    file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
    let mut second = file.timelines[0].items[0].clone();
    second.start_time = 0;
    file.timelines[0].items.push(second);
    let mut value = playback(&file);
    assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), None);
    assert_eq!(quads(&value).len(), 1);
    let immediate_id = value.state.as_ref().unwrap().instances.root_id(1).unwrap();
    step(&mut value, 1.0);
    assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), None);
    step(&mut value, 2.0);
    let state = value.state.as_ref().unwrap();
    assert!(state.instances.root_id(0).unwrap() > immediate_id);
    near(state.instances.curve_ages(0).local, 1.0);
    let particle = state.instances.particles(0).next().unwrap();
    near(particle.age, 0.0);
    near(particle.input_delta, 0.0);
    near(particle.parent_curve_age, 1.0);
    let output = quads(&value);
    assert!(output.iter().any(|q| (q.position[0] - 1.0).abs() < 1e-5));
    assert_eq!(output, quads(&value));
    step(&mut value, 0.0);
    near(
        value.state.as_ref().unwrap().instances.curve_ages(0).local,
        1.0,
    );
}

#[test]
fn scheduled_direct_root_keeps_accumulated_f32_timeline_age_bits() {
    for start in [1, 2, 3, 10] {
        let mut file = fixture();
        file.timelines[0].items[0].start_time = start;
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        let mut value = playback(&file);
        for _ in 0..200 {
            step(&mut value, 0.1);
            let state = value.state.as_ref().unwrap();
            if state.elapsed_frames < start as f32 {
                assert_eq!(state.instances.root_id(0), None);
            } else {
                assert_eq!(
                    state.instances.curve_ages(0).local.to_bits(),
                    (state.elapsed_frames - start as f32).to_bits(),
                    "Timeline overshoot at StTm={start}",
                );
                break;
            }
        }
        assert!(value.state.as_ref().unwrap().instances.root_id(0).is_some());
    }
}

#[test]
fn scheduled_direct_birth_beyond_life_keeps_constructor_age_and_particle_tail() {
    let mut file = fixture();
    file.timelines[0].items[0].start_time = 2;
    file.timelines[0].items[0].end_time = 3;
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].particle_items[0].create_time = 1;
    file.particles[0].life.enabled = true;
    file.particles[0].life.value = 6.0;
    file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
    let mut value = playback(&file);
    step(&mut value, 7.0);
    near(
        value.state.as_ref().unwrap().instances.curve_ages(0).local,
        5.0,
    );
    near(quads(&value)[0].position[0], 5.0);
    let particle = value
        .state
        .as_ref()
        .unwrap()
        .instances
        .particles(0)
        .next()
        .unwrap();
    near(particle.age, 0.0);
    near(particle.emitter_path[0].clock.life, 1.0);
    step(&mut value, 0.0);
    assert_eq!(quads(&value).len(), 1);
    near(quads(&value)[0].position[0], 5.0);
    step(&mut value, 2.0);
    near(
        value
            .state
            .as_ref()
            .unwrap()
            .instances
            .particles(0)
            .next()
            .unwrap()
            .age,
        2.0,
    );
}

#[test]
fn staged_timeline_offset_delays_root_and_uses_relative_end_time() {
    let mut file = fixture();
    file.timelines[0].items[0].start_time = 3;
    file.timelines[0].items[0].end_time = 8;
    let mut value = playback(&file);
    assert!(quads(&value).is_empty());
    step(&mut value, 2.0);
    assert!(quads(&value).is_empty());
    step(&mut value, 2.0);
    assert_eq!(quads(&value).len(), 1);
    let state = value.state.as_ref().unwrap();
    near(state.instances.curve_ages(0).local, 1.0);
    step(&mut value, 2.0);
    near(
        value.state.as_ref().unwrap().instances.curve_ages(0).local,
        1.0,
    );
    step(&mut value, 2.0);
    near(
        value.state.as_ref().unwrap().instances.curve_ages(0).local,
        3.0,
    );
}

#[test]
fn staged_timeline_rejection_identifies_unmodeled_timing() {
    let mut file = fixture();
    file.timelines[0].items[0].start_time = -1;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline negative Item start")
    );

    file.timelines[0].items[0].start_time = 0;
    file.schedulers.push(AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: -1,
            timeline_index: 0,
        }],
        ..Default::default()
    });
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline negative Scheduler start")
    );

    file.schedulers.clear();
    file.timelines[0].loop_start = -1;
    file.timelines[0].loop_end = 10;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline negative loop start")
    );

    file.timelines[0].loop_start = 0;
    file.timelines[0].binder_index = 0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline loop Binder")
    );
}

#[test]
fn static_point_timeline_binder_keeps_bound_loop_tails() {
    let mut file = fixture();
    file.timelines[0].loop_end = 10;
    file.timelines[0].binder_index = 0;
    file.timelines[0].items[0].end_time = 15;
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.emitters[0].position.x = Some(curve(&[(0, 1.0)]));
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 40.0,
        ..Default::default()
    };
    file.binders.push(AvfxBinder {
        bind_point_id: 4,
        life: -1,
        transform_scale: 255,
        properties_start: Some(AvfxBinderProperties {
            bind_target_point_type: 3,
            bind_point_id: 4,
            coord_update_frame: -1,
            ..Default::default()
        }),
        data: Some(AvfxBinderData {
            spring_strength: Some(curve(&[(0, 1.0)])),
            ..Default::default()
        }),
        ..Default::default()
    });
    let points = [VfxBindPoint {
        parent_bone: None,
        id: 4,
        translate: [10.0, 2.0, 3.0],
        rotate: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
    }];
    let runtime = VfxRuntime::with_bind_points(&file, &points);
    let mut value = VfxPlayback::new(runtime.clone());
    assert_eq!(value.fallback_reason(), None);
    for (delta, count) in [(0.0, 1), (10.0, 2), (10.0, 3)] {
        if delta > 0.0 {
            step(&mut value, delta);
        }
        let staged = quads(&value);
        assert_eq!(staged.len(), count);
        for quad in &staged {
            near(quad.position[0], 11.0);
            near(quad.position[1], 2.0);
            near(quad.position[2], 3.0);
        }
        let mut continuous = Vec::new();
        runtime.sample(
            value.state.as_ref().unwrap().elapsed_frames / 30.0,
            &mut continuous,
        );
        assert_eq!(continuous.len(), count);
        assert!(
            continuous
                .iter()
                .all(|quad| quad.position == [11.0, 2.0, 3.0])
        );
    }

    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = Some(curve(&[(0, 2.0)]));
    let offset_runtime = VfxRuntime::with_bind_points(&file, &points);
    let mut offset_playback = VfxPlayback::new(offset_runtime.clone());
    assert_eq!(offset_playback.fallback_reason(), None);
    for (delta, count) in [(0.0, 1), (10.0, 2), (10.0, 3)] {
        if delta > 0.0 {
            step(&mut offset_playback, delta);
        }
        let staged = quads(&offset_playback);
        assert_eq!(staged.len(), count);
        assert!(staged.iter().all(|quad| quad.position == [13.0, 2.0, 3.0]));
        let mut continuous = Vec::new();
        offset_runtime.sample(
            offset_playback.state.as_ref().unwrap().elapsed_frames / 30.0,
            &mut continuous,
        );
        assert_eq!(continuous.len(), count);
        assert!(
            continuous
                .iter()
                .all(|quad| quad.position == [13.0, 2.0, 3.0])
        );
    }

    // Point ignores Linear's bStG. With bFTO it rotates both the
    // property offset (2 along X) and the emitter offset (1 along X).
    let mut following = file.clone();
    following.binders[0].following_target_orientation = true;
    following.binders[0].start_to_global_direction = true;
    let mut value = VfxPlayback::new(VfxRuntime::with_bind_points(&following, &points));
    for _ in 0..2 {
        assert_eq!(value.fallback_reason(), None);
        for frame in [0., 10., 20.] {
            value.update_to(frame / 30.);
            let drawn = quads(&value);
            assert_eq!(drawn.len(), (frame as usize / 10) + 1);
            for quad in drawn {
                near(quad.position[0], 10.);
                near(quad.position[1], 5.);
                near(quad.position[2], 3.);
            }
        }
        value.reset();
    }

    file.timelines[0].items[0].binder_index = 0;
    let doubled = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
    assert_eq!(doubled.fallback_reason(), None);
    assert_eq!(quads(&doubled)[0].position, [13.0, 2.0, 3.0]);
    file.timelines[0].items[0].binder_index = -1;
    file.timelines[0].binder_index = 256;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        None
    );
    file.timelines[0].binder_index = 0;
    file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 0.5)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: Timeline loop Binder")
    );
    file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 1.0)]));
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = Some(curve(&[(0, 0.0), (10, 1.0)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: Timeline loop Binder")
    );
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = None;
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .binder_name = "j_kao".into();
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: Timeline loop Binder")
    );
}

#[test]
fn nonloop_timeline_binder_is_inherited_by_unbound_items() {
    let mut file = fixture();
    file.global.revised_position = [-7.0, 0.0, 0.0];
    file.timelines[0].binder_index = 0;
    file.binders.push(AvfxBinder {
        bind_point_id: 4,
        life: -1,
        ..Default::default()
    });
    let points = [VfxBindPoint {
        parent_bone: None,
        id: 4,
        translate: [10.0, 2.0, 3.0],
        rotate: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
    }];

    for timeline_binder in [0, 256] {
        file.timelines[0].binder_index = timeline_binder;
        for item_binder in [-1, -2, 255, 254] {
            file.timelines[0].items[0].binder_index = item_binder;
            let runtime = VfxRuntime::with_bind_points(&file, &points);
            let mut continuous = Vec::new();
            runtime.sample(0.0, &mut continuous);
            assert_eq!(continuous.len(), 1);
            assert_eq!(continuous[0].position, [10.0, 2.0, 3.0]);

            let value = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
            assert_eq!(value.fallback_reason(), None);
            assert_eq!(quads(&value)[0].position, [10.0, 2.0, 3.0]);
            let root = &value.state.as_ref().unwrap().roots[0];
            assert_eq!(root.base.position, [10.0, 2.0, 3.0]);
            let transformed = root.base.transform_point([1.0, 0.0, 0.0]);
            near(transformed[0], 11.0);
            near(transformed[1], 2.0);
            assert_eq!(root.direction, [0.0; 3]);
        }
    }

    file.timelines[0].binder_index = 255;
    file.timelines[0].items[0].binder_index = 255;
    assert_eq!(quads(&playback(&file))[0].position, [-7.0, 0.0, 0.0]);
}

#[test]
fn static_double_point_binder_uses_inner_target_without_compounding_outer() {
    let mut file = fixture();
    file.timelines[0].binder_index = 0;
    file.timelines[0].items[0].binder_index = 1;
    file.emitters[0].position.x = Some(curve(&[(0, 1.0)]));
    let point_binder = |id, offset| AvfxBinder {
        bind_point_id: id,
        life: -1,
        transform_scale: 255,
        properties_start: Some(AvfxBinderProperties {
            bind_target_point_type: 3,
            bind_point_id: id,
            coord_update_frame: -1,
            position: AvfxCurve3Axis {
                x: Some(curve(&[(0, offset)])),
                ..Default::default()
            },
            ..Default::default()
        }),
        data: Some(AvfxBinderData {
            spring_strength: Some(curve(&[(0, 1.0)])),
            ..Default::default()
        }),
        ..Default::default()
    };
    file.binders = vec![point_binder(4, 3.0), point_binder(7, 2.0)];
    let points = [
        VfxBindPoint {
            parent_bone: None,
            id: 4,
            translate: [50.0, 0.0, 0.0],
            rotate: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
        },
        VfxBindPoint {
            parent_bone: None,
            id: 7,
            translate: [1.0, 10.0, 0.0],
            rotate: [0.0, 0.0, -std::f32::consts::FRAC_PI_2],
        },
    ];
    let runtime = VfxRuntime::with_bind_points(&file, &points);
    let mut playback = VfxPlayback::new(runtime.clone());
    assert_eq!(playback.fallback_reason(), None);
    for seconds in [0.0, 1.0 / super::super::AVFX_FPS] {
        if seconds > 0.0 {
            playback.advance(seconds).unwrap();
        }
        for quad in quads(&playback) {
            near(quad.position[0], 4.0);
            near(quad.position[1], 10.0);
        }
        let mut continuous = Vec::new();
        runtime.sample(seconds, &mut continuous);
        assert!(!continuous.is_empty());
        for quad in continuous {
            near(quad.position[0], 4.0);
            near(quad.position[1], 10.0);
        }
    }

    for (outer_scale, inner_scale) in [(1, 255), (255, 1), (1, 1), (257, 257)] {
        file.binders[0].transform_scale = outer_scale;
        file.binders[1].transform_scale = inner_scale;
        let playback = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
        assert_eq!(
            playback.fallback_reason(),
            None,
            "bTSc={outer_scale}/{inner_scale}"
        );
        let position = quads(&playback)[0].position;
        near(position[0], 4.0);
        near(position[1], 10.0);
        near(position[2], 0.0);
    }
    file.binders[0].transform_scale = 256;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: unsupported Timeline Binder")
    );
    file.binders[0].transform_scale = 255;
    file.binders[1].transform_scale = 0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: Timeline and Item Binder combination")
    );
    file.binders[1].transform_scale = 255;

    file.binders[1].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 1.0), (6, 0.5)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: Timeline and Item Binder combination")
    );

    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = None;
    file.binders[1] = file.binders[0].clone();
    file.binders[1].data.as_mut().unwrap().spring_strength = Some(curve(&[(2, 1.0), (6, 0.1)]));
    let mut baseline = file.clone();
    baseline.binders[1].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 1.0)]));
    let mut spring = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
    let mut static_target = VfxPlayback::new(VfxRuntime::with_bind_points(&baseline, &points));
    assert_eq!(spring.fallback_reason(), None);
    for delta in [0.0, 1.0, 1.0, 3.0, 0.0, 6.0] {
        if delta > 0.0 {
            step(&mut spring, delta);
            step(&mut static_target, delta);
        }
        assert_eq!(quads(&spring), quads(&static_target));
    }

    file.binders[1]
        .properties_start
        .as_mut()
        .unwrap()
        .bind_point_id = 7;
    file.binders[1].bind_point_id = 7;
    let mut other_target_baseline = baseline.clone();
    other_target_baseline.binders[1]
        .properties_start
        .as_mut()
        .unwrap()
        .bind_point_id = 7;
    other_target_baseline.binders[1].bind_point_id = 7;
    let mut spring = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
    let mut static_target = VfxPlayback::new(VfxRuntime::with_bind_points(
        &other_target_baseline,
        &points,
    ));
    assert_eq!(spring.fallback_reason(), None);
    assert_eq!(
        spring.state.as_ref().unwrap().roots[0].base.position,
        [1.0, 10.0, 0.0]
    );
    for delta in [0.0, 1.0, 1.0, 3.0, 0.0, 6.0] {
        if delta > 0.0 {
            step(&mut spring, delta);
            step(&mut static_target, delta);
        }
        assert_eq!(quads(&spring), quads(&static_target));
    }

    file.binders[1]
        .properties_start
        .as_mut()
        .unwrap()
        .bind_point_id = 4;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: Timeline and Item Binder combination")
    );
    file.binders[1] = baseline.binders[0].clone();
    file.binders[1].data.as_mut().unwrap().spring_strength = Some(curve(&[(2, 1.0), (6, 0.1)]));
    file.binders[1]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = Some(curve(&[(0, -0.01)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: unsupported dynamic Point parent history")
    );
    file.binders[1]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = None;
    file.binders[1]
        .data
        .as_mut()
        .unwrap()
        .spring_strength
        .as_mut()
        .unwrap()
        .keys[0]
        .z = 0.5;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: Timeline and Item Binder combination")
    );
}

fn dynamic_point_offset_fixture(powder: bool, bind_parent: bool) -> AvfxFile {
    let mut file = fixture();
    file.timelines[0].binder_index = 0;
    file.timelines[0].items[0].binder_index = 1;
    file.emitters[0].position = Default::default();
    file.emitters[0].particle_items[0].parent_influence_coord = 2;
    let outer = AvfxBinder {
        bind_point_id: 4,
        life: -1,
        transform_scale: 255,
        properties_start: Some(AvfxBinderProperties {
            bind_target_point_type: 3,
            bind_point_id: 4,
            coord_update_frame: -1,
            ..Default::default()
        }),
        data: Some(AvfxBinderData {
            spring_strength: Some(curve(&[(0, 1.0)])),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut inner = outer.clone();
    inner.data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 1.0), (1, 0.5)]));
    inner.properties_start.as_mut().unwrap().position.x = Some(curve(&[(0, -1.0)]));
    file.binders = vec![outer, inner];
    if powder {
        file.emitters[0].particle_items[0].create_time = 1;
        file.particles[0] = AvfxParticle {
            particle_type: Some(ParticleType::Powder),
            collision_type: -1,
            life: AvfxLife {
                enabled: true,
                value: 20.0,
                ..Default::default()
            },
            simple_anim_enable: true,
            simple: Some(AvfxParticleSimple {
                create_count: 2,
                create_interval: 2,
                create_interval_count: 1,
                create_interval_life: 20,
                block_num: 1,
                bind_parent,
                injection_model_index: -1,
                injection_vertex_bind_model_index: -1,
                coord_accuracy: [1.0; 3],
                scale_start: [1.0; 2],
                scale_end: [1.0; 2],
                scale_rand_x: [1.0; 2],
                scale_rand_y: [1.0; 2],
                uv_cell: [1; 2],
                colors: [[255; 4]; 4],
                frames: [0, 1, 2, 20],
                ..Default::default()
            }),
            data: AvfxParticleData::Powder {
                use_character_movement: false,
                use_character_location: false,
                is_lightning: false,
                directional_light_type: 0,
                center_offset: 0.0,
            },
            ..Default::default()
        };
    }
    file
}

#[test]
fn a_zero_scale_detached_birth_keeps_its_instance_and_draw_callbacks() {
    let make = |scale| {
        let mut file = client_color_playback_file();
        file.emitters[0].scale.x = Some(curve(&[(0, scale), (2, 1.)]));
        let mut sibling = file.emitters[0].particle_items[0].clone();
        sibling.target_index = 1;
        file.particles.push(file.particles[0].clone());
        let item = &mut file.emitters[0].particle_items[0];
        item.parent_influence_coord = 8;
        item.influence_coord_unstickiness = 1.;
        file.emitters[0].particle_items.push(sibling);
        file
    };
    let original = make(0.);
    let control = make(1.);
    let mut original = VfxPlayback::new(client_color_runtime(&original));
    let mut control = VfxPlayback::new(client_color_runtime(&control));
    for frame in 0..4 {
        if frame > 0 {
            step(&mut original, 1.);
            step(&mut control, 1.);
        }
        let visible = quads(&original);
        let all = quads(&control);
        assert_eq!(all.len(), 2);
        assert!(
            visible
                .iter()
                .all(|q| q.position.into_iter().all(f32::is_finite))
        );
        if frame == 0 {
            assert_eq!(visible.len(), 1);
            assert_eq!(visible[0].particle_index, 1);
            assert_eq!(visible[0].draw_order, all[1].draw_order);
        }
        assert_eq!(
            original
                .state
                .as_ref()
                .unwrap()
                .instances
                .particles(0)
                .count(),
            2
        );
        assert_eq!(
            original.client_binder_random_state(),
            control.client_binder_random_state()
        );
    }
}

#[test]
fn detached_children_latch_their_parent_once_per_input() {
    for child_emitter in [false, true] {
        let mut file = fixture();
        let item = &mut file.emitters[0].particle_items[0];
        item.create_time = 1;
        item.parent_influence_coord = 8;
        item.influence_coord_unstickiness = 1.0;
        let life = AvfxLife {
            enabled: true,
            value: 4.0,
            ..Default::default()
        };
        file.particles[0].life = life;
        if child_emitter {
            let mut child = file.emitters[0].clone();
            child.position = Default::default();
            child.life = life;
            child.particle_items[0].parent_influence_coord = 2;
            child.particle_items[0].influence_coord_unstickiness = 0.0;
            let incoming = file.emitters[0].particle_items.pop().unwrap();
            file.emitters[0].emitter_items = vec![AvfxEmitterItem {
                target_index: 1,
                ..incoming
            }];
            file.emitters.push(child);
        }
        let mut value = playback(&file);
        let mut continuous = playback(&file);
        continuous.fallback("test continuous schedule".into());
        for (expected, continuous_expected) in [
            (0.0, 0.75),
            (0.5, 1.375),
            (0.875, 1.78125),
            (0.875, 1.78125),
        ] {
            step(&mut value, 1.0);
            let sample = quads(&value);
            assert_eq!(sample.len(), 1);
            near(sample[0].position[0], expected);
            assert_eq!(sample, quads(&value));
            continuous.advance(1.0 / super::super::AVFX_FPS).unwrap();
            let sample = quads(&continuous);
            assert_eq!(sample.len(), 1);
            near(sample[0].position[0], continuous_expected);
            assert_eq!(sample, quads(&continuous));
        }
    }
}

#[test]
fn dynamic_point_offset_uses_each_input_spring_without_disabled_target_rotation() {
    let mut file = dynamic_point_offset_fixture(false, false);
    let points = [VfxBindPoint {
        parent_bone: None,
        id: 4,
        translate: [5.0, 10.0, 0.0],
        rotate: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
    }];
    let mut value = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
    assert_eq!(value.fallback_reason(), None);
    for (frame, expected_x) in [(0.0, 4.0), (1.0, 3.5), (2.0, 3.25)] {
        if frame > 0.0 {
            step(&mut value, 1.0);
        }
        let root = &value.state.as_ref().unwrap().roots[0];
        near(root.base.position[1], 10.0);
        near(root.base.position[0], expected_x);
        near(quads(&value)[0].position[0], expected_x);
    }
    file.emitters[0].particle_items[0].parent_influence_coord = 3;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: unsupported dynamic Point parent history")
    );
    file.emitters[0].particle_items[0].parent_influence_coord = 2;
    file.emitters[0].particle_items[0].influence_coord_unstickiness = 0.25;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        None
    );
    file.emitters[0].particle_items[0].influence_coord_unstickiness = 0.0;
    file.timelines[0].items[0].end_time = 10;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: unsupported dynamic Point parent history")
    );
    file.timelines[0].items[0].end_time = -1;
    file.particles[0].particle_type = Some(ParticleType::Laser);
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: unsupported dynamic Point parent history")
    );
    file.particles[0].particle_type = Some(ParticleType::Quad);
    file.binders[1]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = Some(curve(&[(0, -1.0), (1, -2.0)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: Timeline and Item Binder combination")
    );
}

#[test]
fn dynamic_point_powder_uses_birth_or_current_root_position_by_binding() {
    let points = [VfxBindPoint {
        parent_bone: None,
        id: 4,
        translate: [5.0, 10.0, 0.0],
        rotate: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
    }];
    for bind_parent in [false, true] {
        let file = dynamic_point_offset_fixture(true, bind_parent);
        let mut value = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
        assert_eq!(value.fallback_reason(), None);
        assert!(quads(&value).is_empty());
        step(&mut value, 1.0);
        let initial = quads(&value);
        assert_eq!(initial.len(), 1);
        near(initial[0].position[0], 3.5);
        step(&mut value, 1.0);
        let later = quads(&value);
        assert_eq!(later.len(), 2);
        near(later[0].position[0], if bind_parent { 3.25 } else { 3.5 });
        step(&mut value, 2.0);
        step(&mut value, 1.0);
        let after_second_birth = quads(&value);
        assert_eq!(after_second_birth.len(), 2);
        near(
            after_second_birth[0].position[0],
            if bind_parent { 3.0625 } else { 3.5 },
        );
        near(
            after_second_birth[1].position[0],
            if bind_parent { 3.0625 } else { 3.25 },
        );
        for _ in 0..40 {
            step(&mut value, 1.0);
        }
        assert_eq!(value.state.as_ref().unwrap().roots[0].history.len(), 1);
    }

    let mut infinite_powder = dynamic_point_offset_fixture(true, false);
    infinite_powder.particles[0].life.value = -1.0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&infinite_powder, &points)).fallback_reason(),
        Some("staged playback: unsupported dynamic Point parent history")
    );
}

#[test]
fn fixed_linear_initial_query_failure_never_creates_phantom_root_children() {
    let mut file = fixture();
    file.timelines[0].items[0].binder_index = 0;
    let properties = |id| AvfxBinderProperties {
        bind_target_point_type: 3,
        bind_point_id: id,
        coord_update_frame: -1,
        ..Default::default()
    };
    file.binders.push(AvfxBinder {
        binder_type: 1,
        bind_point_id: 4,
        life: -1,
        transform_scale: 255,
        properties_start: Some(properties(4)),
        properties_goal: Some(properties(7)),
        data: Some(AvfxBinderData {
            carry_over_factor: Some(curve(&[(0, 0.5)])),
            ..Default::default()
        }),
        ..Default::default()
    });
    let points = [
        VfxBindPoint {
            parent_bone: None,
            id: 4,
            translate: [10.0, 0.0, 0.0],
            rotate: [0.0; 3],
        },
        VfxBindPoint {
            parent_bone: None,
            id: 7,
            translate: [0.0, 10.0, 0.0],
            rotate: [0.0; 3],
        },
    ];
    for mask in 0..4 {
        let selected: Vec<_> = points
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, p)| p.clone())
            .collect();
        let runtime = VfxRuntime::with_bind_points(&file, &selected);
        let ready = mask == 3;
        assert_eq!(runtime.fixed_linear_child_ready(0), ready);
        let mut staged = VfxPlayback::new(runtime.clone());
        assert_eq!(staged.fallback_reason(), None);
        assert_eq!(
            staged.state.as_ref().unwrap().roots.len(),
            usize::from(ready)
        );
        let mut time = 0.0;
        for delta in [0.0, 0.1, 0.2] {
            time += delta;
            step(&mut staged, delta);
            let mut continuous = Vec::new();
            runtime.sample(time, &mut continuous);
            assert_eq!(!continuous.is_empty(), ready, "continuous mask {mask}");
            assert_eq!(!quads(&staged).is_empty(), ready, "staged mask {mask}");
        }
    }
}

#[test]
fn static_linear_item_binder_uses_local_blend_and_direction() {
    let mut file = fixture();
    file.timelines[0].items[0].binder_index = 0;
    file.binders.push(AvfxBinder {
        binder_type: 1,
        bind_point_id: 4,
        life: -1,
        transform_scale: 255,
        properties_start: Some(AvfxBinderProperties {
            bind_target_point_type: 3,
            bind_point_id: 4,
            coord_update_frame: -1,
            ..Default::default()
        }),
        properties_goal: Some(AvfxBinderProperties {
            bind_target_point_type: 3,
            bind_point_id: 7,
            coord_update_frame: -1,
            ..Default::default()
        }),
        data: Some(AvfxBinderData {
            carry_over_factor: Some(curve(&[(0, 0.5)])),
            ..Default::default()
        }),
        ..Default::default()
    });
    let points = [
        VfxBindPoint {
            parent_bone: None,
            id: 4,
            translate: [10.0, 0.0, 0.0],
            rotate: [0.0; 3],
        },
        VfxBindPoint {
            parent_bone: None,
            id: 7,
            translate: [0.0, 10.0, 0.0],
            rotate: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
        },
    ];
    let mut blended = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
    assert_eq!(blended.fallback_reason(), None);
    let root = &blended.state.as_ref().unwrap().roots[0];
    assert_eq!(root.base.position, [5.0, 5.0, 0.0]);
    assert_eq!(root.direction, [-10.0, 10.0, 0.0]);
    near(root.base.transform_point([1.0, 0.0, 0.0])[0], 6.0);
    near(root.base.transform_point([1.0, 0.0, 0.0])[1], 5.0);

    let mut at_start = file.clone();
    at_start.binders[0]
        .data
        .as_mut()
        .unwrap()
        .carry_over_factor
        .as_mut()
        .unwrap()
        .keys[0]
        .z = 0.0;
    let mut start = VfxPlayback::new(VfxRuntime::with_bind_points(&at_start, &points));
    let mut observed_shift = false;
    for delta in [0.0, 0.1, 0.0, 0.2] {
        step(&mut blended, delta);
        step(&mut start, delta);
        observed_shift |= quads(&blended) != quads(&start);
        assert_eq!(blended.fallback_reason(), None);
        assert_eq!(start.fallback_reason(), None);
    }
    assert!(observed_shift);

    file.binders[0].data.as_mut().unwrap().carry_over_factor = Some(curve(&[(0, 0.5), (6, 0.2)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
    file.binders[0].data.as_mut().unwrap().carry_over_factor = Some(curve(&[(0, 0.5)]));
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = Some(curve(&[(0, 0.1)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = None;
    file.timelines[0].binder_index = 0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: unsupported Timeline Binder")
    );
}

#[test]
fn item_binder_uses_signed_low_byte_when_timeline_is_unbound() {
    let mut file = fixture();
    file.timelines[0].binder_index = 255;
    file.timelines[0].items[0].binder_index = 257;
    file.binders.push(AvfxBinder {
        bind_point_id: 4,
        life: -1,
        ..Default::default()
    });
    file.binders.push(AvfxBinder {
        bind_point_id: 7,
        life: -1,
        ..Default::default()
    });
    let points = [
        VfxBindPoint {
            parent_bone: None,
            id: 4,
            translate: [10.0, 0.0, 0.0],
            rotate: [0.0; 3],
        },
        VfxBindPoint {
            parent_bone: None,
            id: 7,
            translate: [20.0, 0.0, 0.0],
            rotate: [0.0; 3],
        },
    ];
    let runtime = VfxRuntime::with_bind_points(&file, &points);
    let mut continuous = Vec::new();
    runtime.sample(0.0, &mut continuous);
    assert_eq!(continuous[0].position, [20.0, 0.0, 0.0]);

    let value = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(quads(&value)[0].position, [20.0, 0.0, 0.0]);
}

#[test]
fn timeline_item_targets_use_signed_low_byte() {
    let mut file = fixture();
    let item = &mut file.timelines[0].items[0];
    item.emitter_index = 256;
    item.effector_index = 254;
    item.clip_index = 253;

    let mut continuous = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut continuous);
    assert_eq!(continuous.len(), 1);
    let value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(quads(&value).len(), 1);

    file.timelines[0].items[0].emitter_index = 254;
    let value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(value.fallback_reason(), None);
    assert!(quads(&value).is_empty());

    file.timelines[0].items[0].emitter_index = 256;
    file.timelines[0].items[0].clip_index = 256;
    let value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(quads(&value).len(), 1);
    file.timelines[0].items[0].emitter_index = 255;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline Clip reference")
    );
    file.timelines[0].items[0].clip_index = 255;
    file.timelines[0].items[0].effector_index = 256;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("Timeline[0]: invalid effector reference")
    );

    file.effectors.push(AvfxEffector::default());
    let value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(value.fallback_reason(), None);
    assert!(quads(&value).is_empty());
    let mut continuous = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut continuous);
    assert!(continuous.is_empty());
    file.effectors.push(AvfxEffector {
        affect_other_vfx: true,
        ..Default::default()
    });
    file.timelines[0].items[0].effector_index = 257;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("Timeline[0]: staged playback excludes VFX-affecting effector")
    );
}

#[test]
fn staged_timeline_binder_rejects_unmodeled_combinations() {
    let mut file = fixture();
    file.timelines[0].binder_index = 0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: invalid Timeline Binder")
    );
    file.binders.push(AvfxBinder {
        life: -1,
        ..Default::default()
    });
    file.timelines[0].items[0].binder_index = 0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline and Item Binder combination")
    );
    file.timelines[0].binder_index = 256;
    file.timelines[0].items[0].binder_index = 256;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline and Item Binder combination")
    );
    file.timelines[0].binder_index = 0;
    file.timelines[0].items[0].binder_index = -1;
    file.binders[0].binder_type = 1;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Timeline Binder")
    );
    file.binders[0].binder_type = 0;
    file.binders[0].life = 10;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Timeline Binder")
    );
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].binder_index = 257;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: invalid Item Binder")
    );
    file.timelines[0].items[0].binder_index = 256;
    file.binders[0].binder_type = 1;
    file.binders[0].life = -1;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
    file.binders[0].binder_type = 0;
    file.binders[0].life = 10;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
    file.binders[0].life = -1;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        None
    );
}

#[test]
fn staged_single_point_binder_rejects_unmodeled_transform() {
    let mut file = fixture();
    file.binders.push(AvfxBinder {
        bind_point_id: 4,
        life: -1,
        transform_scale: 255,
        properties_start: Some(AvfxBinderProperties {
            bind_target_point_type: 3,
            bind_point_id: 4,
            coord_update_frame: -1,
            ..Default::default()
        }),
        data: Some(AvfxBinderData {
            spring_strength: Some(curve(&[(0, 1.0)])),
            ..Default::default()
        }),
        ..Default::default()
    });
    file.timelines[0].binder_index = 0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        None
    );

    file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(2, 1.0), (6, 0.1)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Timeline Binder")
    );
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].binder_index = 0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );

    file.binders[0].data.as_mut().unwrap().spring_strength = Some(curve(&[(0, 1.0)]));
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = Some(curve(&[(0, -0.01)]));
    let offset_playback = playback(&file);
    near(quads(&offset_playback)[0].position[0], -0.01);
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = Some(curve(&[(0, -0.01), (10, 0.0)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .x = None;
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .random_x = Some(curve(&[(0, 0.1)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
    file.binders[0]
        .properties_start
        .as_mut()
        .unwrap()
        .position
        .random_x = None;
    file.binders[0]
        .data
        .as_mut()
        .unwrap()
        .spring_strength_random = Some(curve(&[(0, 0.1)]));
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
    file.binders[0]
        .data
        .as_mut()
        .unwrap()
        .spring_strength_random = None;
    file.binders[0].properties_goal = Some(AvfxBinderProperties::default());
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
}

#[test]
fn staged_static_cone_uses_shape_birth_offset_and_direction() {
    let mut file = fixture();
    file.emitters[0].emitter_type = Some(EmitterType::Cone);
    file.emitters[0].data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        inner_size: curve(&[(0, 1.0)]),
        outer_size: curve(&[(0, 1.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        injection_angle: curve(&[(0, 0.0)]),
        ..Default::default()
    }));

    let value = playback(&file);
    let output = quads(&value);
    assert_eq!(output.len(), 1);
    near(output[0].position[0], 0.0);
    near(output[0].position[1], 0.0);
    near(output[0].position[2], 1.0);
}

#[test]
fn staged_cone_accepts_animated_shape_curve_at_birth() {
    let mut file = fixture();
    file.emitters[0].emitter_type = Some(EmitterType::Cone);
    file.emitters[0].data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        inner_size: curve(&[(0, 0.0), (2, 1.0)]),
        outer_size: curve(&[(0, 1.0)]),
        ..Default::default()
    }));

    let value = playback(&file);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(quads(&value).len(), 1);
}

#[test]
fn staged_static_cone_model_uses_shape_birth_binding() {
    let mut file = fixture();
    file.emitters[0].emitter_type = Some(EmitterType::ConeModel);
    file.emitters[0].data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
        generate_method: 2,
        divide_x: 3,
        divide_y: 3,
        radius: curve(&[(0, 1.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        injection_angle: curve(&[(0, 0.0)]),
        ..Default::default()
    }));

    let value = playback(&file);
    let output = quads(&value);
    assert_eq!(output.len(), 1);
    near(output[0].position[0], 0.0);
    near(output[0].position[1], 0.0);
    near(output[0].position[2], 1.0);
}

#[test]
fn staged_static_cylinder_model_uses_shape_birth_binding() {
    let mut file = fixture();
    file.emitters[0].emitter_type = Some(EmitterType::CylinderModel);
    file.emitters[0].data = Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
        generate_method: 2,
        divide_x: 4,
        divide_y: 0,
        length: curve(&[(0, 2.0)]),
        radius: curve(&[(0, 1.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        ..Default::default()
    }));

    let value = playback(&file);
    let output = quads(&value);
    assert_eq!(output.len(), 1);
    near(output[0].position[0], -1.0);
    near(output[0].position[1], 0.0);
    near(output[0].position[2], 0.0);
}

#[test]
fn staged_cylinder_model_accepts_animated_shape_curve_at_birth() {
    let mut file = fixture();
    file.emitters[0].emitter_type = Some(EmitterType::CylinderModel);
    file.emitters[0].data = Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
        generate_method: 2,
        divide_x: 4,
        divide_y: 0,
        length: curve(&[(0, 1.0), (2, 2.0)]),
        radius: curve(&[(0, 1.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        ..Default::default()
    }));

    let value = playback(&file);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(quads(&value).len(), 1);
}

#[test]
fn collapsed_on_vertex_cylinder_keeps_point_child_vr_and_random_stream() {
    fn run(radius: f32) -> (Vec<usize>, Vec<[u32; 4]>) {
        let mut file = fixture();
        let mut child = file.emitters[0].clone();
        child.position = Default::default();
        child.particle_items[0].create_time = 1;
        child.particle_items[0].parent_influence_coord = 2;
        let root = &mut file.emitters[0];
        root.position = Default::default();
        root.emitter_type = Some(EmitterType::CylinderModel);
        root.data = Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
            generate_method: 3,
            divide_x: 3,
            divide_y: 1,
            length: curve(&[(0, 1.0)]),
            radius: curve(&[(0, radius), (7, 3.0), (15, radius)]),
            injection_speed: curve(&[(0, 2.0)]),
            ..Default::default()
        }));
        root.emitter_items = std::mem::take(&mut root.particle_items);
        root.emitter_items[0].target_index = 1;
        root.emitter_items[0].create_time = 0;
        file.emitters.push(child);
        let particle = &mut file.particles[0];
        particle.rotation_velocity[0] = curve(&[(0, 0.5)]);
        particle.rotation_velocity_random[0] = curve(&[(0, 0.25)]);
        particle.rotation_velocity_random[0].random_type = 4;
        let mut value =
            VfxPlayback::new(client_color_runtime(&file).with_client_particle_constructor());
        let mut counts = Vec::new();
        let mut random = Vec::new();
        for frame in 0..=30 {
            if frame > 0 {
                step(&mut value, 1.0);
            }
            assert_eq!(value.fallback_reason(), None, "frame {frame}");
            let output = quads(&value);
            assert!(output.iter().flat_map(|q| q.position).all(f32::is_finite));
            counts.push(output.len());
            random.push(value.client_binder_random_state().unwrap().words());
        }
        (counts, random)
    }
    let (collapsed, random) = run(0.0);
    let (control, control_random) = run(1.0);
    assert_eq!(random, control_random);
    assert_eq!(collapsed[0], 0);
    assert!(collapsed.iter().any(|&n| n > 0));
    assert!(collapsed.iter().zip(control).any(|(a, b)| *a < b));
}

#[test]
fn staged_cylinder_model_first_speed_is_shared_across_births() {
    let mut file = fixture();
    file.emitters[0].position = Default::default();
    file.emitters[0].create_count = curve(&[(0, 2.0)]);
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.emitters[0].emitter_type = Some(EmitterType::CylinderModel);
    file.emitters[0].data = Some(AvfxEmitterData::CylinderModel(CylinderModelEmitterData {
        generate_method: 2,
        divide_x: 1,
        divide_y: 0,
        radius: curve(&[(0, 1.0)]),
        injection_speed: curve(&[(0, 2.0)]),
        injection_speed_random: curve(&[(0, 1.0)]),
        ..Default::default()
    }));
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 100.0,
        ..Default::default()
    };

    let mut randomized = playback(&file);
    assert_eq!(quads(&randomized).len(), 2);
    step(&mut randomized, 2.0);
    step(&mut randomized, 2.0);
    let output = quads(&randomized);
    assert_eq!(output.len(), 2);
    near(output[0].position[2], output[1].position[2]);

    let Some(AvfxEmitterData::CylinderModel(data)) = &mut file.emitters[0].data else {
        unreachable!()
    };
    data.injection_speed_random = AvfxCurve::default();
    let mut neutral = playback(&file);
    step(&mut neutral, 2.0);
    step(&mut neutral, 2.0);
    assert!((output[0].position[2] - quads(&neutral)[0].position[2]).abs() > 1e-4);

    let Some(AvfxEmitterData::CylinderModel(data)) = &mut file.emitters[0].data else {
        unreachable!()
    };
    data.injection_speed_random = AvfxCurve {
        random_type: 3,
        ..curve(&[(0, 1.0)])
    };
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("Emit[0]: unsupported staged emitter shape or shape randomness")
    );
}

#[test]
fn missing_model_emitter_still_creates_its_child_at_the_emitter() {
    // The constructor clears both vertex pointers. The checked shape
    // callback preserves the three zero birth vectors. Its bound getter
    // returns the emitter's current position for every incoming index.
    let mut file = fixture();
    let emitter = &mut file.emitters[0];
    emitter.emitter_type = Some(EmitterType::Model);
    emitter.position = AvfxCurve3Axis {
        x: Some(curve(&[(0, 1.25)])),
        y: Some(curve(&[(0, -2.)])),
        z: Some(curve(&[(0, 3.5)])),
        ..Default::default()
    };
    emitter.data = Some(AvfxEmitterData::Model(ModelEmitterData {
        model_index: -1,
        injection_speed: curve(&[(0, 7.0)]),
        injection_speed_random: AvfxCurve {
            random_type: 4,
            ..curve(&[(0, 3.0)])
        },
        ..Default::default()
    }));
    let runtime = VfxRuntime::new(&file)
        .with_client_binder_random_state(
            super::super::VfxClientRandomState::from_words([
                123456789, 362436069, 521288629, 88675123,
            ]),
            super::super::VfxClientTrigMode::Sse2,
        )
        .with_client_color_curve_defaults(super::super::VfxClientColorCurveDefaults {
            empty_random_type: 0,
            empty_rgba: [1.; 4],
        })
        .with_client_particle_constructor();
    let mut playback = VfxPlayback::new(runtime);
    assert_eq!(playback.fallback_reason(), None);
    step(&mut playback, 0.);
    let first = quads(&playback);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].position, [1.25, -2., 3.5]);
    let before_sample = playback.client_binder_random_state();
    assert_eq!(quads(&playback), first);
    assert_eq!(playback.client_binder_random_state(), before_sample);
}

#[test]
fn staged_static_model_uses_emit_vertex_birth_binding() {
    let mut file = fixture();
    file.emitters[0].emitter_type = Some(EmitterType::Model);
    file.emitters[0].data = Some(AvfxEmitterData::Model(ModelEmitterData {
        model_index: 0,
        generate_method: 2,
        injection_speed: curve(&[(0, 0.0)]),
        ..Default::default()
    }));
    file.models.push(VfxModelGeometry {
        emit_vertices: vec![VfxEmitVertex {
            position: [1.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            ..Default::default()
        }],
        emit_vertex_numbers: vec![0],
        ..Default::default()
    });

    let output = quads(&playback(&file));
    assert_eq!(output.len(), 1);
    near(output[0].position[0], 1.0);
    near(output[0].position[1], 0.0);
    near(output[0].position[2], 0.0);
}

#[test]
fn staged_model_accepts_animated_shape_rotation_at_birth() {
    let mut file = fixture();
    file.emitters[0].emitter_type = Some(EmitterType::Model);
    file.emitters[0].data = Some(AvfxEmitterData::Model(ModelEmitterData {
        model_index: 0,
        generate_method: 2,
        rotation: EmitterDataRotation {
            angles: [
                curve(&[(0, 0.0), (2, 1.0)]),
                AvfxCurve::default(),
                AvfxCurve::default(),
            ],
            ..Default::default()
        },
        injection_speed: curve(&[(0, 0.0)]),
        ..Default::default()
    }));
    file.models.push(VfxModelGeometry {
        emit_vertices: vec![VfxEmitVertex::default()],
        emit_vertex_numbers: vec![0],
        ..Default::default()
    });

    let value = playback(&file);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(quads(&value).len(), 1);
}

#[test]
fn staged_emitter_accepts_random_creation_intervals() {
    let mut file = fixture();
    file.emitters[0].create_interval_random = curve(&[(0, 2.0)]);
    file.emitters[0].create_interval_random.random_type = 4;
    let mut value = playback(&file);
    assert_eq!(quads(&value).len(), 1);
    step(&mut value, 2.0);
    assert_eq!(quads(&value).len(), 1);
    step(&mut value, 3.0);
    assert!(quads(&value).len() >= 2);
}

#[test]
fn staged_emitter_accepts_random_creation_counts() {
    let mut file = fixture();
    file.emitters[0].create_count = curve(&[(0, 0.0)]);
    file.emitters[0].create_count_random = curve(&[(0, 2.0)]);
    file.emitters[0].create_count_random.random_type = 1;
    let mut value = playback(&file);
    assert_eq!(value.fallback_reason(), None);
    let first = quads(&value).len();
    assert!(first > 0);
    step(&mut value, 2.0);
    assert_eq!(quads(&value).len(), first * 2);
    step(&mut value, 2.0);
    assert_eq!(quads(&value).len(), first * 3);
}

#[test]
fn staged_emitter_ignores_effectors_that_do_not_affect_other_vfx() {
    let mut file = fixture();
    file.emitters[0].effector_index = 0;
    file.effectors.push(AvfxEffector {
        affect_other_vfx: false,
        affect_game: true,
        ..Default::default()
    });
    let value = playback(&file);
    assert_eq!(quads(&value).len(), 1);
}

#[test]
fn staged_timeline_effector_shadows_emitter_and_rejects_vfx_effector() {
    let mut file = fixture();
    file.timelines[0].items[0].effector_index = 0;
    file.effectors.push(AvfxEffector {
        affect_other_vfx: false,
        affect_game: true,
        ..Default::default()
    });
    assert!(quads(&playback(&file)).is_empty());

    file.effectors[0].affect_other_vfx = true;
    let value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(
        value.fallback_reason(),
        Some("Timeline[0]: staged playback excludes VFX-affecting effector")
    );
}

#[test]
fn staged_timeline_skips_items_without_emitters_but_preserves_event_fallbacks() {
    for loop_end in [0, 10] {
        let mut baseline = fixture();
        baseline.timelines[0].loop_end = loop_end;
        baseline.timelines[0].binder_index = -1;
        baseline.timelines[0].items[0].end_time = 100;
        baseline.timelines[0].clip_count = 1;
        baseline.timelines[0].clips.push(AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::Kill),
            raw_type: Some(0x4B49_4C4C),
            ..Default::default()
        });
        baseline.emitters[0].create_interval = curve(&[(0, 100.0)]);
        baseline.particles[0].life = AvfxLife {
            enabled: true,
            value: 100.0,
            ..Default::default()
        };
        baseline.effectors.push(AvfxEffector {
            affect_other_vfx: false,
            affect_game: true,
            ..Default::default()
        });

        let mut file = baseline.clone();
        file.timelines[0].items.push(AvfxTimelineItem {
            emitter_index: -1,
            start_time: 3,
            ..baseline.timelines[0].items[0]
        });
        file.timelines[0].items.push(AvfxTimelineItem {
            emitter_index: -1,
            effector_index: 0,
            start_time: 4,
            ..baseline.timelines[0].items[0]
        });
        file.timelines[0].items.push(AvfxTimelineItem {
            emitter_index: -1,
            start_time: -2,
            ..baseline.timelines[0].items[0]
        });
        let mut expected = playback(&baseline);
        let mut actual = playback(&file);
        for frames in [0.0, 10.0, 10.0] {
            step(&mut expected, frames);
            step(&mut actual, frames);
            assert_eq!(quads(&actual), quads(&expected), "loop_end={loop_end}");
        }

        let mut only_without_emitters = file.clone();
        only_without_emitters.timelines[0].items.remove(0);
        let mut empty = playback(&only_without_emitters);
        assert!(quads(&empty).is_empty());
        step(&mut empty, 20.0);
        assert!(quads(&empty).is_empty());

        file.timelines[0].items[2].clip_index = 0;
        file.timelines[0].items[2].effector_index = -1;
        assert_eq!(
            VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
            Some(if loop_end == 0 {
                "staged playback: KILL requires a shared Timeline"
            } else {
                "staged playback: Timeline Clip reference"
            })
        );
        file.timelines[0].items[2].clip_index = -1;
        file.timelines[0].items[2].effector_index = 0;
        file.effectors[0].affect_other_vfx = true;
        assert_eq!(
            VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
            Some("Timeline[2]: staged playback excludes VFX-affecting effector")
        );
        file.effectors[0].affect_other_vfx = false;
        file.timelines[0].items[2].effector_index = 1;
        assert_eq!(
            VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
            Some("Timeline[2]: invalid effector reference")
        );
        file.timelines[0].items[2].effector_index = 0;
        file.timelines[0].items[1].emitter_index = 1;
        assert_eq!(
            VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
            Some("staged playback: invalid Timeline emitter")
        );
    }
}

fn trigger_fixture(clip_type: AvfxTimelineClipType, ints: [i32; 4], source_start: i32) -> AvfxFile {
    let mut file = fixture();
    let target = file.timelines[0].clone();
    let source = &mut file.timelines[0];
    source.items[0].emitter_index = -1;
    source.items[0].clip_index = 0;
    source.items[0].start_time = source_start;
    source.items[0].end_time = source_start + 1;
    source.clip_count = 1;
    source.clips.push(AvfxTimelineClip {
        clip_type: Some(clip_type),
        raw_ints: Some(ints),
        ..Default::default()
    });
    file.timelines.push(target);
    file.schedulers.push(AvfxScheduler {
        item_count: None,
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 0,
        }],
        triggers: vec![
            AvfxSchedulerItem {
                enabled: false,
                start_time: 0,
                timeline_index: -1,
            };
            12
        ],
    });
    file
}

fn shared_trigger_playback(file: &AvfxFile) -> VfxPlayback {
    let value = VfxPlayback::new(
        VfxRuntime::new(file)
            .with_binder_target_snapshot(&point_targets(10.0))
            .unwrap(),
    );
    assert_eq!(value.fallback_reason(), None);
    value
}

fn ordinary_scheduler_fixture(count: usize, pattern: usize) -> AvfxFile {
    let edges = [8192, 16383, 16384, 65536, -8193, 32767];
    AvfxFile {
        schedulers: vec![AvfxScheduler {
            items: (0..count)
                .map(|i| AvfxSchedulerItem {
                    enabled: match pattern {
                        0 | 3 => true,
                        1 => i >= 32,
                        _ => i % 2 == 0,
                    },
                    start_time: match pattern {
                        0 => [0, 5, 20][i % 3],
                        1 => 0,
                        2 => [-8192, -1, 0, 8191][i % 4],
                        _ => edges[i % 6],
                    },
                    timeline_index: 0,
                })
                .collect(),
            ..Default::default()
        }],
        // Keep the real owned Timeline alive throughout this bounded
        // comparison. Native allocation fails, so its factory arguments
        // and Scheduler work are compared, not its absent child storage.
        timelines: vec![AvfxTimeline {
            binder_index: -1,
            items: vec![AvfxTimelineItem {
                enabled: false,
                start_time: 30000,
                end_time: 30000,
                binder_index: -1,
                emitter_index: -1,
                effector_index: -1,
                clip_index: -1,
                platform: 0,
            }],
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn ordinary_scheduler_aliases_bound_creation_and_keep_unconsumed_pending_count() {
    let mut file = ordinary_scheduler_fixture(33, 0);
    for item in &mut file.schedulers[0].items {
        item.start_time = 0;
    }
    let value = shared_trigger_playback(&file);
    let state = value.state.unwrap();
    assert_eq!(
        state
            .timeline_parents
            .iter()
            .filter(|p| p.constructed)
            .count(),
        32
    );
    assert!(!state.timeline_parents[32].constructed);
    let work = &state.scheduler_ordinary[0];
    assert_eq!(work.consumed, u32::MAX);
    assert!(!work.active);
    assert_eq!(work.flags & 511, 1);
    assert!(!work.life_limit_enabled);

    let mut value = shared_trigger_playback(&ordinary_scheduler_fixture(33, 1));
    step(&mut value, 20.0);
    let state = value.state.unwrap();
    assert!(state.timeline_parents.iter().all(|p| !p.constructed));
    assert_eq!(state.scheduler_ordinary[0].flags & 511, 1);
    assert!(!state.scheduler_ordinary[0].life_limit_enabled);
}

#[test]
fn ordinary_scheduler_later_alias_due_now_prevents_earlier_delayed_factory() {
    let mut file = ordinary_scheduler_fixture(33, 1);
    file.schedulers[0].items[0].enabled = true;
    file.schedulers[0].items[0].start_time = 5;
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 5.0);
    let state = value.state.unwrap();
    assert!(
        state
            .timeline_parents
            .iter()
            .filter(|p| p.constructed)
            .all(|p| p.scheduler_identity == (32, -1))
    );
    assert_eq!(
        state
            .timeline_parents
            .iter()
            .filter(|p| p.constructed)
            .count(),
        1
    );
    assert_eq!(state.scheduler_ordinary[0].flags & 511, 1);
}

#[test]
fn ordinary_scheduler_compiled_mapping_reaches_actual_constructor_clock() {
    let mut file = ordinary_scheduler_fixture(1, 0);
    file.schedulers[0].items[0].start_time = 8192;
    file.schedulers[0].items[0].timeline_index = 65536;
    let value = shared_trigger_playback(&file);
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    assert_eq!(parent.start, -8192.0);
    assert_eq!(parent.child.unwrap().clock.local_age, 8192.0);
}

#[test]
fn ordinary_scheduler_signed_count_skips_unreachable_invalid_definitions() {
    let mut file = ordinary_scheduler_fixture(128, 0);
    for item in &mut file.schedulers[0].items {
        item.timeline_index = 32767;
    }
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 20.0);
    let state = value.state.unwrap();
    assert!(state.timeline_parents.is_empty());
    assert_eq!(state.scheduler_ordinary[0].consumed, u32::MAX);
    assert!(
        state.scheduler_ordinary[0].active,
        "empty native constructor retains +228"
    );
}

#[test]
fn ordinary_scheduler_preview_zero_input_runs_once_and_rewind_prepares_again() {
    let mut value = shared_trigger_playback(&rest_self_fixture());
    assert!(
        quads(&value).is_empty(),
        "ordinary Timeline has not prepared Items yet"
    );
    assert!(value.update_to_with(0.0, VfxFrameInputs::default().targets(&point_targets(10.0))));
    let state = value.state.as_ref().unwrap();
    let input = state.instances.input_update();
    let root = state.instances.root_id(0);
    assert_eq!(quads(&value).len(), 1);
    assert!(value.update_to_with(0.0, VfxFrameInputs::default().targets(&point_targets(20.0))));
    assert_eq!(
        value.state.as_ref().unwrap().instances.input_update(),
        input
    );
    assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), root);
    value.update_to(0.1);
    value.update_to(0.0);
    assert_eq!(
        quads(&value).len(),
        1,
        "seek to zero must run the rebuilt Timeline's Prepare"
    );
    let input = value.state.as_ref().unwrap().instances.input_update();
    let root = value.state.as_ref().unwrap().instances.root_id(0);
    value.update_to(0.0);
    assert_eq!(
        value.state.as_ref().unwrap().instances.input_update(),
        input
    );
    assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), root);
}

#[test]
fn ordinary_scheduler_declared_count_limits_backing_and_rejects_missing_mappings() {
    let mut file = ordinary_scheduler_fixture(33, 0);
    file.schedulers[0].item_count = Some(257); // Reader stores byte1.
    let value = shared_trigger_playback(&file);
    let state = value.state.unwrap();
    assert_eq!(state.timeline_parents.len(), 1);
    assert_eq!(state.timeline_parents[0].scheduler_identity, (0, -1));
    assert_eq!(state.scheduler_ordinary[0].flags & 511, 0);
    file.schedulers[0].item_count = Some(128);
    assert!(
        shared_trigger_playback(&file)
            .state
            .unwrap()
            .timeline_parents
            .is_empty()
    );

    file.schedulers[0].items.truncate(1);
    file.schedulers[0].item_count = Some(2);
    let value = VfxPlayback::new(
        VfxRuntime::new(&file)
            .with_binder_target_snapshot(&point_targets(0.0))
            .unwrap(),
    );
    assert_eq!(
        value.fallback_reason(),
        Some("staged playback: Scheduler compiled Item count exceeds mappings")
    );
}

#[test]
#[ignore = "CPU: original ordinary Scheduler zero-age then later-age sequences"]
fn compare_original_scheduler_ordinary_with_owned_playback() {
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("scheduler-ordinary-client-probe.json")).unwrap(),
    )
    .unwrap();
    let mut compared = 0;
    let mut births = 0;
    for (ordinal, case) in original["sequenceCases"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let file = ordinary_scheduler_fixture(
            case["count"].as_u64().unwrap() as usize,
            case["pattern"].as_u64().unwrap() as usize,
        );
        let mut value = shared_trigger_playback(&file);
        let snapshot = |state: &StagedPlayback, age: f32| {
            let work = &state.scheduler_ordinary[0];
            json!({"flags":work.flags & !0x3fe00,"consumed":work.consumed,"lifeEnabled":work.life_limit_enabled,"active":work.active,"age":age.to_bits(),"countByte":file.schedulers[0].items.len() as u8})
        };
        for (phase, events, final_state, age) in [
            (0, "firstFactories", "firstFinal", 0.0),
            (
                1,
                "secondFactories",
                "secondFinal",
                f32::from_bits(case["secondAge"].as_u64().unwrap() as u32),
            ),
        ] {
            let before = value
                .state
                .as_ref()
                .unwrap()
                .timeline_parents
                .iter()
                .map(|p| p.constructed)
                .collect::<Vec<_>>();
            if phase == 1 {
                value
                    .state
                    .as_mut()
                    .unwrap()
                    .advance(&value.runtime, age)
                    .unwrap();
            }
            let state = value.state.as_ref().unwrap();
            let mut new_parents = state
                .timeline_parents
                .iter()
                .enumerate()
                .filter(|(i, p)| p.constructed && (phase == 0 || !before[*i]))
                .map(|(_, p)| p)
                .collect::<Vec<_>>();
            new_parents.sort_by_key(|p| p.prepare_order);
            let observed = new_parents.iter().map(|p| json!({"index":p.scheduler_identity.0,"age":p.child.unwrap().clock.local_age.to_bits()})).collect::<Vec<_>>();
            let expected = case[events]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| json!({"index":e["index"],"age":e["age"]}))
                .collect::<Vec<_>>();
            assert_eq!(observed, expected, "births {ordinal} phase {phase}");
            births += observed.len();
            assert_eq!(
                snapshot(state, age),
                case[final_state],
                "work {ordinal} phase {phase}"
            );
        }
        compared += 1;
    }
    assert_eq!(compared, 288);
    std::fs::write(output.join("scheduler-ordinary-owned-comparison.json"),serde_json::to_vec_pretty(&json!({"cases":compared,"factoryBirths":births,"differences":0,"productionOwnedPlaybackCompared":true,"scope":"Actual ordinary placeholder selection and constructed Timeline identities/ages/order, plus pending mask/gates, initial zero then later input. Native factory allocation always fails, so registered-child count bits are masked; owned native resources or child flags are NOT compared; native Scheduler second age controlled. Production timelines contain an inert future disabled Item to keep storage alive. No complete Scheduler Time/END, host or GPU."})).unwrap()).unwrap();
}

fn kill_fixture(duration: i32, mode: u32, flag: bool, end: bool) -> AvfxFile {
    let mut file = trigger_fixture(AvfxTimelineClipType::Kill, [duration, 1, 0, 0], 0);
    file.timelines[0].clips[0].raw_floats = Some([
        if end { -1.0 } else { 0.0 },
        if mode == 2 { -1.0 } else { 0.0 },
        if flag { -1.0 } else { 0.0 },
        0.0,
    ]);
    file.timelines[0].items[0].end_time = 100;
    file.timelines[1].items.push(AvfxTimelineItem {
        enabled: true,
        start_time: 100,
        end_time: 100,
        binder_index: -1,
        effector_index: -1,
        emitter_index: -1,
        clip_index: -1,
        platform: 0,
    });
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].particle_items[0].create_time = 1;
    file.emitters[0].color.alpha = Some(curve(&[(0, 0.8), (16, 2.8)]));
    file.particles[0].color.alpha = Some(curve(&[(0, 0.6), (16, 1.6)]));
    file.schedulers[0].items = vec![
        AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 1,
        },
        AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 0,
        },
    ];
    file
}

#[test]
fn kill_deadline_end_precedes_later_sibling_time_properties() {
    for controller_first in [false, true] {
        let file = kill_fixture(4, 2, true, true);
        let mut value = shared_trigger_playback(&file);
        for parent in &mut value.state.as_mut().unwrap().timeline_parents {
            parent.prepare_order =
                usize::from((parent.scheduler_identity.0 == 1) != controller_first);
        }
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 0.0)
            .unwrap();
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 4.0)
            .unwrap();
        assert!(
            !value.state.as_ref().unwrap().document_ended,
            "equality stays live"
        );
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 0.25)
            .unwrap();
        let state = value.state.as_ref().unwrap();
        assert!(state.document_ended);
        let nodes = state.instances.common_tree_states(0);
        assert_eq!(
            nodes[0].numeric.alpha,
            if controller_first {
                0.0
            } else {
                0.8 + 0.125 * 4.0
            },
            "Time property update is skipped after an earlier sibling END"
        );
        assert!(!value.trigger_document(0, 1).unwrap());
        step(&mut value, 0.0);
        step(&mut value, 0.0);
        step(&mut value, 0.0);
        assert!(value.state.as_ref().unwrap().roots.is_empty());
    }
}

#[test]
fn kill_birth_overshoot_waits_for_next_time_and_ignores_item_lifetime() {
    let mut file = kill_fixture(4, 2, true, true);
    file.timelines[0].items[0].end_time = 1;
    file.timelines[0].clips[0].raw_ints = Some([4, 0, 0, 0]);
    let mut value = shared_trigger_playback(&file);
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 6.0)
        .unwrap();
    assert!(!value.state.as_ref().unwrap().document_ended);
    let parent = value
        .state
        .as_ref()
        .unwrap()
        .timeline_parents
        .iter()
        .find(|p| p.scheduler_identity == (1, -1))
        .unwrap();
    assert_eq!(parent.clips[0].lifecycle.clock.nominal_life, 4.0);
    assert_eq!(parent.clips[0].lifecycle.clock.local_age, 6.0);
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 0.0)
        .unwrap();
    assert!(value.state.as_ref().unwrap().document_ended);
}

#[test]
fn kill_targets_repeated_trigger_slots_and_keeps_scheduler_boundaries() {
    let mut file = kill_fixture(4, 2, true, false);
    file.schedulers[0].items[0].enabled = false;
    file.schedulers[0].triggers[3].timeline_index = 1;
    file.schedulers[0].triggers[4].timeline_index = 1;
    file.timelines[0].clips[0].raw_ints = Some([4, -4, 0, 0]);
    let mut other = file.schedulers[0].clone();
    other.items.clear();
    file.schedulers.push(other);
    let mut value = shared_trigger_playback(&file);
    for (scheduler, number) in [(0, 4), (0, 4), (0, 5), (1, 4)] {
        assert!(value.trigger_document(scheduler, number).unwrap());
    }
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 0.0)
        .unwrap();
    let state = value.state.as_ref().unwrap();
    for parent in state
        .timeline_parents
        .iter()
        .filter(|p| p.scheduler_identity.1 >= 0)
    {
        let selected = parent.scheduler_index == Some(0) && parent.scheduler_identity.1 == 3;
        let timeline = parent.child.unwrap();
        assert_eq!(
            timeline.numeric.fade.duration,
            if selected { 4.0 } else { 0.0 }
        );
        assert_eq!(
            timeline.raw_flags() & 0x40380000,
            if selected { 0x40300000 } else { 0 }
        );
    }
    assert_eq!(state.timeline_parents.len(), 5);
}

#[test]
fn kill_selects_timeline_under_outer_point_and_delayed_item_inherits_self_only() {
    let mut file = kill_fixture(4, 2, true, false);
    file.binders = binder_factory_fixture(true, 50, 3, 100).binders;
    let mut outer = file.binders[0].clone();
    outer.properties_start.as_mut().unwrap().generate_delay = 0;
    file.binders.push(outer);
    file.timelines[1].binder_index = 1;
    file.timelines[1].items[0].binder_index = 0;
    let mut value = shared_trigger_playback(&file);
    for delta in [0.0, 2.0] {
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, delta)
            .unwrap();
    }
    let state = value.state.as_ref().unwrap();
    let parent = state
        .timeline_parents
        .iter()
        .find(|p| p.scheduler_identity == (0, -1))
        .unwrap();
    assert_eq!(
        parent
            .point
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .numeric
            .fade
            .duration,
        0.0,
        "selection starts at Timeline below Scheduler Point"
    );
    assert_eq!(parent.child.unwrap().numeric.fade.age, 2.0);
    assert_eq!(binder_lifecycle(&state.roots[0]).numeric.fade.age, 2.0);
    assert_eq!(state.instances.root_id(0), None);
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 1.0)
        .unwrap();
    let state = value.state.as_ref().unwrap();
    let nodes = state.instances.common_tree_states(0);
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].numeric.fade.duration, 4.0);
    assert_eq!(
        nodes[0].numeric.fade.age, 2.0,
        "new emitter copies Point before parent's separate Numeric"
    );
    assert_eq!(nodes[0].numeric.alpha, 0.4);
    assert_eq!(
        nodes[1].flags & 0x40380000,
        0,
        "grandchild initialized before parent inheritance"
    );
    assert_eq!(nodes[1].numeric.alpha, 0.6);
    assert_eq!(binder_lifecycle(&state.roots[0]).numeric.fade.age, 3.0);
}

fn fadi_fixture() -> AvfxFile {
    let mut file = kill_fixture(4, 3, true, true);
    file.timelines[0].clips[0].clip_type = Some(AvfxTimelineClipType::FadeIn);
    file.timelines[0].clips[0].raw_floats = Some([f32::NEG_INFINITY, f32::NAN, -1.0, -1.0]);
    file.timelines[0].items[0].start_time = 2;
    file
}

fn rest_fixture(value: f32) -> AvfxFile {
    let mut file = trigger_fixture(AvfxTimelineClipType::Reset, [99, -7, 1, 9], 0);
    file.timelines[0].clips[0].raw_floats = Some([value, -1.0, f32::NAN, 12.0]);
    file.schedulers[0].items[0].timeline_index = 1;
    file.schedulers[0].triggers[0].timeline_index = 0;
    file.timelines[1].items[0].end_time = 100;
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 100.0,
        ..Default::default()
    };
    file
}

#[test]
fn rest_document_request_is_deferred_and_creates_no_clip() {
    for value in [-0.0, 0.0, 2.0] {
        let file = rest_fixture(value);
        let mut playback = shared_trigger_playback(&file);
        playback
            .state
            .as_mut()
            .unwrap()
            .advance(&playback.runtime, 7.0)
            .unwrap();
        let old_id = playback
            .state
            .as_ref()
            .unwrap()
            .instances
            .root_id(0)
            .unwrap();
        assert!(playback.trigger_document(0, 1).unwrap());
        playback
            .state
            .as_mut()
            .unwrap()
            .advance(&playback.runtime, 1.5)
            .unwrap();
        let state = playback.state.as_ref().unwrap();
        assert!(state.document_reset_pending);
        assert_eq!(state.document_generation, 0);
        assert_eq!(state.elapsed_frames, 8.5);
        assert_eq!(state.instances.root_id(0), Some(old_id));
        assert!(state.timeline_parents.iter().all(|p| p.clips.is_empty()));
        assert!(
            !quads(&playback).is_empty(),
            "request does not retire the old tree"
        );
        playback
            .state
            .as_mut()
            .unwrap()
            .advance(&playback.runtime, 0.0)
            .unwrap();
        let state = playback.state.as_ref().unwrap();
        assert_eq!(state.document_generation, 1);
        assert_eq!(state.elapsed_frames, 0.0);
        assert!(!state.document_reset_pending);
        assert_eq!(
            state.timeline_parents.len(),
            1,
            "external target is destroyed"
        );
        assert!(state.instances.root_id(0).unwrap() > old_id);
    }
}

#[test]
fn rest_document_preserves_framework_remainder_and_process_random_state() {
    let file = rest_fixture(-0.0);
    let mut playback = shared_trigger_playback(&file);
    playback.advance(0.0).unwrap();
    playback
        .state
        .as_mut()
        .unwrap()
        .client_random
        .get_mut()
        .state = [1, 2, 3, 4];
    playback
        .state
        .as_mut()
        .unwrap()
        .client_random
        .get_mut()
        .next_u16();
    assert!(playback.trigger_document(0, 1).unwrap());
    playback.advance(0.003).unwrap();
    assert!(playback.state.as_ref().unwrap().document_reset_pending);
    let random = playback
        .state
        .as_ref()
        .unwrap()
        .client_random
        .borrow()
        .state;
    let old_update = playback.state.as_ref().unwrap().instances.input_update();
    let mut expected_clock = FrameworkClock {
        remainder: playback.clock.remainder,
    };
    let frames = expected_clock.advance(0.001).unwrap();
    playback.advance(0.001).unwrap();
    assert_eq!(
        playback.clock.remainder.to_bits(),
        expected_clock.remainder.to_bits()
    );
    assert_eq!(playback.seconds, f64::from(0.003f32) + f64::from(0.001f32));
    assert_eq!(
        playback.state.as_ref().unwrap().elapsed_frames.to_bits(),
        frames.to_bits()
    );
    assert_eq!(
        playback.state.as_ref().unwrap().instances.input_update(),
        old_update + 1
    );
    assert_eq!(
        playback
            .state
            .as_ref()
            .unwrap()
            .client_random
            .borrow()
            .state,
        random
    );
    assert_eq!(playback.document_generation(), Some(1));
    playback.sample(&mut Vec::new(), &mut Vec::new());
    assert!(playback.update_to(playback.seconds as f32));
    assert_eq!(playback.document_generation(), Some(1));
    playback.reset();
    assert_eq!(playback.document_generation(), Some(0));
}

#[test]
fn rest_coalesces_requests_and_discards_old_external_targets_and_unlocks() {
    let file = rest_fixture(0.0);
    let mut playback = shared_trigger_playback(&file);
    playback
        .state
        .as_mut()
        .unwrap()
        .advance(&playback.runtime, 0.0)
        .unwrap();
    assert!(playback.trigger_document(0, 1).unwrap());
    assert!(playback.trigger_document(0, 1).unwrap());
    playback
        .state
        .as_mut()
        .unwrap()
        .advance(&playback.runtime, 1.0)
        .unwrap();
    let state = playback.state.as_mut().unwrap();
    state.scheduler_unlocked.insert(0);
    let serial = state.external_trigger_serial;
    assert!(
        playback.trigger_document(0, 1).unwrap(),
        "old tree still accepts input"
    );
    playback
        .state
        .as_mut()
        .unwrap()
        .advance(&playback.runtime, 0.0)
        .unwrap();
    let state = playback.state.as_ref().unwrap();
    assert_eq!(state.document_generation, 1);
    assert!(!state.document_reset_pending);
    assert_eq!(state.timeline_parents.len(), 1);
    assert!(state.scheduler_unlocked.is_empty());
    assert_eq!(state.external_trigger_serial, serial + 1);
    assert!(playback.trigger_document(0, 1).unwrap());
    playback
        .state
        .as_mut()
        .unwrap()
        .advance(&playback.runtime, 0.0)
        .unwrap();
    assert!(playback.state.as_ref().unwrap().document_reset_pending);
}

#[test]
fn rest_direct_factory_can_request_after_end_retires_its_timeline() {
    let mut file = rest_fixture(0.0);
    file.timelines[0].clips.insert(
        0,
        AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::End),
            ..Default::default()
        },
    );
    file.timelines[0].clip_count = 2;
    let mut reset_item = file.timelines[0].items[0];
    reset_item.clip_index = 1;
    file.timelines[0].items.push(reset_item);
    let mut playback = shared_trigger_playback(&file);
    playback.advance(0.0).unwrap();
    assert!(playback.trigger_document(0, 1).unwrap());
    playback.advance(0.0).unwrap();
    let state = playback.state.as_ref().unwrap();
    assert!(state.document_ended);
    assert!(
        state.document_reset_pending,
        "REST is not ordinary attachment"
    );
    assert!(!playback.trigger_document(0, 1).unwrap());
    playback.advance(0.0).unwrap();
    assert!(!playback.state.as_ref().unwrap().document_ended);
    assert_eq!(playback.document_generation(), Some(1));
    assert!(playback.trigger_document(0, 1).unwrap());
}

#[test]
fn rest_ordinary_restarts_release_old_instances_and_do_not_accumulate_roots() {
    let mut file = rest_fixture(0.0);
    file.schedulers[0].items.push(AvfxSchedulerItem {
        enabled: true,
        start_time: 0,
        timeline_index: 0,
    });
    let mut playback = shared_trigger_playback(&file);
    let mut previous_id = None;
    for generation in 0..64 {
        playback.advance(1.0 / 30.0).unwrap();
        assert_eq!(playback.fallback_reason(), None);
        let state = playback.state.as_ref().unwrap();
        assert_eq!(state.document_generation, generation);
        assert!(state.document_reset_pending);
        assert_eq!(state.timeline_parents.len(), 2);
        assert_eq!(state.roots.len(), 1);
        assert_eq!(state.instances.common_tree_states(0).len(), 2);
        let id = state.instances.root_id(0).unwrap();
        assert!(previous_id.is_none_or(|previous| id > previous));
        previous_id = Some(id);
    }
}

#[test]
fn rest_reconstruction_deletes_the_pending_later_end() {
    let mut file = rest_fixture(0.0);
    file.timelines[0].clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::End),
        ..Default::default()
    });
    file.timelines[0].clip_count = 2;
    let mut end = file.timelines[0].items[0];
    end.clip_index = 1;
    end.start_time = 20;
    end.end_time = 21;
    file.timelines[0].items.push(end);
    let mut playback = shared_trigger_playback(&file);
    playback
        .state
        .as_mut()
        .unwrap()
        .advance(&playback.runtime, 7.0)
        .unwrap();
    assert!(playback.trigger_document(0, 1).unwrap());
    for delta in [1.0, 1.0, 20.0] {
        playback
            .state
            .as_mut()
            .unwrap()
            .advance(&playback.runtime, delta)
            .unwrap();
    }
    let state = playback.state.as_ref().unwrap();
    assert_eq!(state.document_generation, 1);
    assert!(!state.document_ended);
    assert_eq!(state.timeline_parents.len(), 1);
    assert!(
        state
            .timeline_parents
            .iter()
            .all(|parent| parent.definition.clips.is_empty())
    );
    assert!(!quads(&playback).is_empty());
    assert!(playback.trigger_document(0, 1).unwrap());
}

#[test]
fn rest_reconstruction_uses_current_document_host_for_new_births() {
    let mut file = rest_fixture(0.0);
    file.emitters[0].position = AvfxCurve3Axis::default();
    let [initial, moved] = document_history_hosts();
    let runtime = |host| {
        VfxRuntime::new(&file)
            .with_document_matrix(host)
            .unwrap()
            .with_binder_target_snapshot(&point_targets(10.0))
            .unwrap()
    };
    let mut playback = VfxPlayback::new(runtime(initial));
    playback.advance(0.0).unwrap();
    let old = quads(&playback);
    assert!(playback.trigger_document(0, 1).unwrap());
    playback.advance(0.0).unwrap();
    assert_eq!(quads(&playback), old, "request preserves old birth cache");
    playback
        .advance_with(0.0, VfxFrameInputs::default().document_matrix(moved))
        .unwrap();
    let mut fresh = VfxPlayback::new(runtime(moved));
    fresh.advance(0.0).unwrap();
    assert_eq!(quads(&playback), quads(&fresh));
    assert_ne!(quads(&playback), old);
    assert_eq!(playback.document_generation(), Some(1));
}

#[test]
fn rest_unsupported_binder_rejection_is_atomic_and_document_request_ignores_binder() {
    for value in [-1.0, f32::NAN] {
        let mut file = rest_fixture(value);
        file.binders = binder_factory_fixture(true, -1, 0, 12).binders;
        file.timelines[1].binder_index = 0;
        let mut playback = shared_trigger_playback(&file);
        playback.advance(0.0).unwrap();
        let before = quads(&playback);
        // Preserve an already constructed Point target, then change its
        // replacement definition to the unsupported Linear family.
        playback.runtime.file.binders[0].binder_type = 1;
        assert_eq!(
            playback.trigger_document(0, 1).unwrap_err(),
            "staged playback: unsupported REST Timeline Binder"
        );
        assert_eq!(quads(&playback), before);
        assert!(!playback.state.as_ref().unwrap().document_reset_pending);
    }
    let mut file = rest_fixture(0.0);
    for binder in [0, 127, 255] {
        file.timelines[0].items[0].binder_index = binder;
        let mut playback = shared_trigger_playback(&file);
        assert!(playback.trigger_document(0, 1).unwrap());
        playback.advance(0.0).unwrap();
        assert!(playback.state.as_ref().unwrap().document_reset_pending);
        assert!(
            playback
                .state
                .as_ref()
                .unwrap()
                .timeline_parents
                .iter()
                .all(|p| p.clips.is_empty())
        );
    }
}

#[test]
fn rest_item_destroys_old_tree_without_termination_batches_or_document_reset() {
    for value in [-1.0, f32::NAN] {
        let mut file = rest_fixture(value);
        let mut terminal = file.emitters[0].particle_items[0].clone();
        terminal.create_time = 2;
        terminal.create_count = 4;
        file.emitters[0].particle_items.push(terminal);
        let mut value = shared_trigger_playback(&file);
        value.advance(0.0).unwrap();
        let old_id = value.state.as_ref().unwrap().instances.root_id(0).unwrap();
        assert_eq!(quads(&value).len(), 1);
        value.trigger_document(0, 1).unwrap();
        value.advance(0.0).unwrap();
        let state = value.state.as_ref().unwrap();
        assert_eq!(
            quads(&value).len(),
            1,
            "deletion must not generate four END particles"
        );
        assert!(state.instances.root_id(0).unwrap() > old_id);
        assert_eq!(state.instances.common_tree_states(0).len(), 2);
        assert!(!state.document_reset_pending);
        assert!(!state.document_ended);
        assert_eq!(state.document_generation, 0);
        assert!(state.timeline_parents.iter().all(|p| p.clips.is_empty()));
    }
}

#[test]
fn rest_item_ignores_disabled_mapping_start_and_item_binder() {
    let mut file = rest_fixture(-1.0);
    file.schedulers[0].items[0].enabled = false;
    file.schedulers[0].items[0].start_time = 80;
    file.timelines[0].items[0].binder_index = 127;
    let mut value = shared_trigger_playback(&file);
    assert!(quads(&value).is_empty());
    assert!(value.trigger_document(0, 1).unwrap());
    value.advance(0.0).unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(quads(&value).len(), 1);
    assert!(
        state
            .timeline_parents
            .iter()
            .any(|parent| parent.scheduler_identity == (0, -1)
                && parent.child.unwrap().clock.local_age == 0.0)
    );
    assert!(!state.document_reset_pending);
}

fn rest_self_fixture() -> AvfxFile {
    let mut file = rest_fixture(-1.0);
    file.timelines[0].clips[0].raw_ints = Some([99, 1, 0, 0]);
    let emitter = file.timelines[1].items[0];
    file.timelines[0].items.push(emitter);
    file.schedulers[0].items[0].timeline_index = 0;
    file
}

#[test]
fn rest_self_reconstruction_keeps_old_dispatch_age_and_bounds_retained_roots() {
    let file = rest_self_fixture();
    let mut value = shared_trigger_playback(&file);
    let mut previous_id = None;
    for _ in 0..64 {
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 2.5)
            .unwrap();
        let state = value.state.as_ref().unwrap();
        let parent = &state.timeline_parents[0];
        assert_eq!(state.timeline_parents.len(), 1);
        assert_eq!(state.roots.len(), 1);
        assert_eq!(parent.child.unwrap().clock.local_age, 0.0);
        assert_eq!(parent.child.unwrap().consumed_mask(), u32::MAX & !1);
        assert_eq!(state.instances.curve_ages(0).local, 2.5);
        assert_eq!(state.instances.common_tree_states(0).len(), 2);
        let id = state.instances.root_id(0).unwrap();
        assert!(previous_id.is_none_or(|old| id > old));
        previous_id = Some(id);
        assert_eq!(quads(&value).len(), 1);
    }
}

#[test]
fn rest_self_skips_later_siblings_but_other_scheduler_still_prepares() {
    let mut file = rest_self_fixture();
    file.schedulers[0].items.extend(
        [AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 1,
        }; 2],
    );
    file.schedulers.push(AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 1,
        }],
        ..Default::default()
    });
    let mut value = shared_trigger_playback(&file);
    value.advance(0.0).unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 2);
    assert!(state.timeline_parents[1].children.is_empty());
    assert!(state.timeline_parents[2].children.is_empty());
    assert_eq!(state.timeline_parents[3].children.len(), 1);
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 0.0)
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 4);
    assert_eq!(state.timeline_parents[1].children.len(), 1);
    assert_eq!(state.timeline_parents[2].children.len(), 1);
}

fn retired_rest_fixture(selector: i32, new_count: usize, repeats: i32) -> AvfxFile {
    let item = AvfxTimelineItem {
        enabled: true,
        start_time: 0,
        end_time: 30,
        binder_index: -1,
        emitter_index: -1,
        effector_index: 0,
        clip_index: -1,
        platform: 0,
    };
    let mut rest = item;
    rest.effector_index = -1;
    rest.clip_index = 0;
    AvfxFile {
        timelines: vec![
            AvfxTimeline {
                binder_index: -1,
                items: vec![rest, item],
                clips: vec![AvfxTimelineClip {
                    clip_type: Some(AvfxTimelineClipType::Reset),
                    raw_ints: Some([
                        0,
                        selector + 1,
                        if repeats == 2 { selector + 1 } else { 0 },
                        0,
                    ]),
                    raw_floats: Some([-1.0, 0.0, 0.0, 0.0]),
                    ..Default::default()
                }],
                ..Default::default()
            },
            AvfxTimeline {
                binder_index: -1,
                items: vec![item; new_count],
                ..Default::default()
            },
            AvfxTimeline {
                binder_index: -1,
                items: vec![item],
                ..Default::default()
            },
        ],
        schedulers: vec![AvfxScheduler {
            item_count: Some(3),
            items: (0..4)
                .map(|i| AvfxSchedulerItem {
                    enabled: true,
                    start_time: 0,
                    timeline_index: if i == 0 { 0 } else { 2 },
                })
                .collect(),
            ..Default::default()
        }],
        effectors: vec![AvfxEffector {
            affect_game: true,
            affect_other_vfx: false,
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
#[ignore = "CPU: requires scripts/probe-item-rest-retired.py exact-client real-pool observations"]
fn compare_original_item_rest_retired_with_owned_helpers() {
    use serde_json::{Value, json};
    fn clock(
        flags: u32,
        clock: super::super::VfxBinderBirthClock,
        delta: f32,
        gate: bool,
    ) -> Value {
        json!({"flags":flags,"age":clock.local_age.to_bits(),"total":clock.total_age.to_bits(),
               "previous":clock.previous_age.to_bits(),"delta":delta.to_bits(),"lifeEnabled":gate})
    }
    fn snapshot(
        core: &super::super::scheduler_ordinary::SchedulerOrdinaryState,
        parents: &[TimelineRootState],
        links: &super::super::ownership::PrepareLinks,
        calls: usize,
        rejected: usize,
    ) -> Value {
        let entries = links.entries();
        let children = entries
            .iter()
            .map(|e| {
                let p = &parents[e.3];
                let c = p.child.unwrap();
                let definition = if p.start == 2.5 {
                    1
                } else if p.scheduler_identity.0 == 0 {
                    0
                } else {
                    2
                };
                json!({"identity":p.scheduler_identity.0,"definition":definition,
                "clock":clock(c.raw_flags(),c.clock,c.scaled_delta,c.life_limit_enabled()),
                "consumed":c.consumed_mask(),"active":c.dispatch_active()})
            })
            .collect::<Vec<_>>();
        json!({"schedulerClock":clock(core.flags,core.clock,core.scaled_delta,core.life_limit_enabled),
            "consumed":core.consumed,"active":core.active,"children":children,
            "freeCount":7-entries.len(),"factoryCalls":calls,"rejectedFactories":rejected})
    }
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("item-rest-retired-client-probe.json")).unwrap(),
    )
    .unwrap();
    let cases = original["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 7884);
    let mut snapshots = 0;
    let mut visits_total = 0;
    let mut calls_total = 0;
    let mut rejected_total = 0;
    for (ordinal, case) in cases.iter().enumerate() {
        let selector = case["selector"].as_i64().unwrap() as i32;
        let file = retired_rest_fixture(
            selector,
            case["newCount"].as_u64().unwrap() as usize,
            case["repeats"].as_i64().unwrap() as i32,
        );
        let mut value = shared_trigger_playback(&file);
        for mapping in &mut value.runtime.file.schedulers[0].items {
            mapping.timeline_index = 1;
            mapping.enabled = false;
            mapping.start_time = 80;
        }
        value.runtime.file.schedulers[0].item_count =
            Some(case["countByte"].as_i64().unwrap() as i32);
        let state = value.state.as_mut().unwrap();
        let core = &mut state.scheduler_ordinary[0];
        core.clock.local_age = 2.5;
        core.clock.total_age = 2.5;
        core.clock.previous_age = 2.5;
        core.flags = (core.flags & !0x1801ff)
            | case["pending"].as_u64().unwrap() as u32
            | (case["mode"].as_u64().unwrap() as u32) << 19;
        core.life_limit_enabled = case["pending"] == 0;
        let order = [[0, 1, 2], [1, 0, 2], [1, 2, 0]][case["order"].as_u64().unwrap() as usize];
        let mut entries = Vec::new();
        for (position, index) in order.into_iter().enumerate() {
            let p = &mut state.timeline_parents[index];
            p.prepare_order = position;
            let c = p.child.as_mut().unwrap();
            c.clock.local_age = 2.5;
            c.clock.total_age = 2.5;
            c.clock.previous_age = 2.5;
            entries.push((0, position, true, index));
        }
        let mut links = super::super::ownership::PrepareLinks::new(&entries, true);
        let mut visits = Vec::new();
        let mut calls = 0;
        let mut rejected = 0;
        let mut destroyed = HashSet::new();
        // Deliberate native boundary: END directly before Prepare, without
        // a new Time phase that would destroy these empty retired children.
        state
            .instances
            .control_roots(&file, |preparation| {
                if case["retired"] == true {
                    end_document_tree(
                        &mut state.roots,
                        &mut state.timeline_parents,
                        &mut state.scheduler_ordinary,
                        preparation,
                    )?;
                    state.document_ended = true;
                }
                assert_eq!(
                    snapshot(
                        &state.scheduler_ordinary[0],
                        &state.timeline_parents,
                        &links,
                        calls,
                        rejected
                    ),
                    case["initial"],
                    "case {ordinal} initial"
                );
                let mut current = links.first_in_group(0);
                while let Some(entry) = current {
                    let index = entry.3;
                    visits.push(state.timeline_parents[index].scheduler_identity.0);
                    let mut cursor =
                        state.timeline_parents[index].prepare(&value.runtime, 2.5, 1)?;
                    while let Some(birth) = {
                        let p = &mut state.timeline_parents[index];
                        cursor.as_mut().and_then(|cursor| {
                            p.child
                                .as_mut()
                                .and_then(|child| child.next_due_item(&p.definition, cursor))
                        })
                    } {
                        if let Some(ClipAction::ResetItems(targets)) = state.timeline_parents[index]
                            .clip_templates
                            .get(&birth.item_index)
                            .copied()
                        {
                            for target in targets {
                                match reset_scheduler_item(
                                    &value.runtime,
                                    0,
                                    &mut state.scheduler_ordinary[0],
                                    target,
                                    index,
                                    2.5,
                                    false,
                                    &mut state.roots,
                                    &mut state.timeline_parents,
                                    &mut links,
                                    preparation,
                                    &mut destroyed,
                                )? {
                                    RestItemOutcome::Attached => calls += 1,
                                    RestItemOutcome::Rejected => {
                                        calls += 1;
                                        rejected += 1;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    current = links.after_in_group(entry);
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(
            snapshot(
                &state.scheduler_ordinary[0],
                &state.timeline_parents,
                &links,
                calls,
                rejected
            ),
            case["final"],
            "case {ordinal} final"
        );
        assert_eq!(json!(visits), case["visits"], "case {ordinal} visits");
        assert!(!state.document_reset_pending);
        assert!(state.roots.is_empty());
        assert!(state.timeline_parents.iter().all(|p| p.clips.is_empty()));
        snapshots += 2;
        visits_total += visits.len();
        calls_total += calls;
        rejected_total += rejected;
    }
    std::fs::write(output.join("item-rest-retired-rust-comparison.json"), serde_json::to_vec_pretty(&json!({
        "cases":cases.len(),"boundarySnapshots":snapshots,"prepareVisits":visits_total,
        "factoryCalls":calls_total,"rejectedFactories":rejected_total,"differences":0,
        "productionOwnedHelpersCompared":true,"fullStagedPipelineCompared":false,
        "scope":"Actual selected REST root factory/delete/Attach and Scheduler state, Timeline Prepare/cursor and live links. Controlled original END -> Prepare boundary, initial definitions/order/clocks/modes/count/pending; inert game Effector. Full raw clocks/flags/masks/gates/active/ordered children and visit identities compared. Logical occupancy compared, not physical pool slots. No complete Time/Numeric/Document/Point/resources/RNG/host/GPU."})).unwrap()).unwrap();
}

#[test]
fn rest_after_same_cursor_end_constructs_then_rejects_missing_child() {
    let mut file = retired_rest_fixture(3, 2, 2);
    file.schedulers[0].item_count = Some(4);
    file.schedulers[0].items[3].start_time = 80;
    file.schedulers[0].items[3].timeline_index = 1;
    let source = &mut file.timelines[0];
    let mut end = source.items[0];
    end.clip_index = 1;
    source.items.insert(0, end);
    source.clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::End),
        ..Default::default()
    });
    let mut value = shared_trigger_playback(&file);
    value.advance(0.0).unwrap();
    let state = value.state.as_ref().unwrap();
    assert!(state.document_ended);
    assert!(!state.document_reset_pending);
    assert!(state.scheduler_ordinary[0].retired());
    assert_eq!(state.scheduler_ordinary[0].flags & 511, 1);
    assert!(!state.scheduler_ordinary[0].life_limit_enabled);
    assert_eq!(state.scheduler_ordinary[0].consumed, u32::MAX ^ 8);
    assert_eq!(scheduler_registered_children(&state.timeline_parents, 0), 3);
    assert!(
        !state
            .timeline_parents
            .iter()
            .any(|p| p.scheduler_identity == (3, -1) && p.constructed)
    );
    assert!(state.roots.is_empty());
}

#[test]
fn rest_live_deletion_only_respects_authored_count_and_keeps_other_visits() {
    for count in [0, 1, 128] {
        let mut file = retired_rest_fixture(1, 2, 2);
        file.timelines[0].items[0].start_time = 3;
        let mut value = shared_trigger_playback(&file);
        value.advance(0.0).unwrap();
        value.runtime.file.schedulers[0].item_count = Some(count);
        value.advance(3.0).unwrap();
        let state = value.state.as_ref().unwrap();
        assert_eq!(scheduler_registered_children(&state.timeline_parents, 0), 2);
        assert_eq!(state.scheduler_ordinary[0].flags >> 9 & 511, 2);
        assert_eq!(state.scheduler_ordinary[0].flags & 511, 0);
        assert!(
            !state
                .timeline_parents
                .iter()
                .any(|p| p.scheduler_identity == (1, -1))
        );
        assert!(
            state
                .timeline_parents
                .iter()
                .all(|p| p.child.unwrap().consumed_mask() == u32::MAX)
        );
        assert!(!state.document_reset_pending);
    }
}

#[test]
fn rest_invalid_storage_diagnostics_precede_deletion_and_counter_mutation() {
    for retired in [false, true] {
        let mut file = retired_rest_fixture(if retired { 1 } else { 0 }, 1, 2);
        if retired {
            let source = &mut file.timelines[0];
            let mut end = source.items[0];
            end.clip_index = 1;
            source.items.insert(0, end);
            source.clips.push(AvfxTimelineClip {
                clip_type: Some(AvfxTimelineClipType::End),
                ..Default::default()
            });
        }
        let mut value = shared_trigger_playback(&file);
        if !retired {
            value.runtime.file.schedulers[0].item_count = Some(0);
        }
        let error = value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 0.0)
            .unwrap_err();
        assert_eq!(
            error,
            if retired {
                "staged playback: REST retired Scheduler retains freed registered storage"
            } else {
                "staged playback: REST self-deletion leaves freed Timeline storage"
            }
        );
        let state = value.state.as_ref().unwrap();
        assert_eq!(scheduler_registered_children(&state.timeline_parents, 0), 3);
        assert!(state.timeline_parents.iter().all(|p| p.child.is_some()));
        assert_eq!(state.scheduler_ordinary[0].flags & 511, 0);
        // The public adapter reports this through its whole-file fallback,
        // rather than returning a partially mutated tree to sampling.
        value = shared_trigger_playback(&file);
        if !retired {
            value.runtime.file.schedulers[0].item_count = Some(0);
        }
        value.advance(0.0).unwrap();
        assert_eq!(value.fallback_reason(), Some(error.as_str()));
        assert!(value.state.is_none());
    }
}

#[test]
fn rest_deletion_only_destroys_visible_tree_without_end_particles() {
    let mut file = rest_fixture(-1.0);
    let mut terminal = file.emitters[0].particle_items[0].clone();
    terminal.create_time = 2;
    terminal.create_count = 4;
    file.emitters[0].particle_items.push(terminal);
    let mut value = shared_trigger_playback(&file);
    value.advance(0.0).unwrap();
    assert_eq!(quads(&value).len(), 1);
    value.runtime.file.schedulers[0].item_count = Some(0);
    value.trigger_document(0, 1).unwrap();
    value.advance(0.0).unwrap();
    assert_eq!(value.fallback_reason(), None);
    assert!(quads(&value).is_empty());
    let state = value.state.as_ref().unwrap();
    assert!(state.roots.is_empty());
    assert_eq!(scheduler_registered_children(&state.timeline_parents, 0), 1);
    assert_eq!(state.timeline_parents[0].scheduler_identity, (-1, 0));
    assert!(!state.document_ended);
    assert!(!state.document_reset_pending);
}

#[test]
fn rest_replacement_inherits_scheduler_cached_fade_before_numeric() {
    let mut file = retired_rest_fixture(1, 2, 1);
    file.timelines[0].items[0].start_time = 3;
    let mut value = shared_trigger_playback(&file);
    value.advance(0.0).unwrap();
    value.configure_scheduler_fade(0, 4, 2, false).unwrap();
    value.advance(1.0 / 30.0).unwrap();
    assert_eq!(
        value.state.as_ref().unwrap().scheduler_ordinary[0]
            .numeric
            .fade
            .age,
        1.0
    );
    value.runtime.file.schedulers[0].items[1].timeline_index = 1;
    value.advance(2.0 / 30.0).unwrap();
    assert_eq!(value.fallback_reason(), None);
    let state = value.state.as_ref().unwrap();
    let child = state
        .timeline_parents
        .iter()
        .find(|p| p.scheduler_identity == (1, -1))
        .unwrap()
        .child
        .unwrap();
    assert_eq!(state.scheduler_ordinary[0].numeric.fade.age, 3.0);
    assert_eq!(child.raw_flags() & 0x180000, 0x100000);
    assert_eq!(child.numeric.fade.age, 1.0);
    assert_eq!(child.scaled_delta, 0.0);
    assert_eq!(child.numeric.alpha, 0.75);
    assert_eq!(child.consumed_mask(), u32::MAX);
}

#[test]
fn rest_scheduler_mode_three_skips_selection_after_same_cursor_end() {
    let mut file = retired_rest_fixture(1, 1, 2);
    let source = &mut file.timelines[0];
    let mut end = source.items[0];
    end.clip_index = 1;
    source.items.insert(0, end);
    source.clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::End),
        ..Default::default()
    });
    let mut value = shared_trigger_playback(&file);
    // Only the Scheduler is controlled: existing child dispatch stays mode0.
    value.state.as_mut().unwrap().scheduler_ordinary[0].configure_fade(4, 3, false);
    value.advance(0.0).unwrap();
    let state = value.state.as_ref().unwrap();
    assert!(state.document_ended);
    assert_eq!(scheduler_registered_children(&state.timeline_parents, 0), 3);
    assert!(
        state
            .timeline_parents
            .iter()
            .all(|p| p.child.unwrap().consumed_mask() == u32::MAX)
    );
}

#[test]
#[ignore = "CPU: requires scripts/probe-item-rest-walk.py exact-client Scheduler observations"]
fn compare_original_item_rest_with_actual_owned_playback() {
    use serde_json::json;
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: serde_json::Value = serde_json::from_slice(
        &std::fs::read(output.join("item-rest-walk-client-probe.json")).unwrap(),
    )
    .unwrap();
    let cases = original["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 270);
    let mut node_states = 0;
    for (ordinal, case) in cases.iter().enumerate() {
        let item = AvfxTimelineItem {
            enabled: true,
            start_time: 0,
            end_time: 30,
            emitter_index: -1,
            effector_index: 0,
            binder_index: -1,
            clip_index: -1,
            platform: 0,
        };
        let mut source = AvfxTimeline {
            binder_index: -1,
            items: vec![item; 2],
            ..Default::default()
        };
        source.items[0].effector_index = -1;
        source.items[0].clip_index = 0;
        source.clip_count = 1;
        let target = case["target"].as_i64().unwrap() as i32;
        source.clips.push(AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::Reset),
            raw_ints: Some([
                0,
                target.wrapping_add(1),
                if case["repeats"] == 2 {
                    target.wrapping_add(1)
                } else {
                    0
                },
                0,
            ]),
            raw_floats: Some([-1.0, 0.0, 0.0, 0.0]),
            ..Default::default()
        });
        let fresh = AvfxTimeline {
            binder_index: -1,
            items: vec![item; case["newCount"].as_u64().unwrap() as usize],
            ..Default::default()
        };
        let sibling = AvfxTimeline {
            binder_index: -1,
            items: vec![item],
            ..Default::default()
        };
        let file = AvfxFile {
            timelines: vec![source, fresh, sibling],
            effectors: vec![AvfxEffector {
                affect_other_vfx: false,
                affect_game: true,
                ..Default::default()
            }],
            schedulers: vec![AvfxScheduler {
                items: (0..3)
                    .map(|i| AvfxSchedulerItem {
                        enabled: true,
                        start_time: 0,
                        timeline_index: if i == 0 { 0 } else { 2 },
                    })
                    .collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut value = shared_trigger_playback(&file);
        // Like the native fixture, retain constructed old definitions but
        // point all compiled mappings at definition 1, disabled/late.
        for mapping in &mut value.runtime.file.schedulers[0].items {
            mapping.timeline_index = 1;
            mapping.enabled = false;
            mapping.start_time = 80;
        }
        let age = f32::from_bits(case["inputAge"].as_u64().unwrap() as u32);
        let order = [[0, 1, 2], [1, 0, 2], [1, 2, 0]][case["order"].as_u64().unwrap() as usize];
        for (position, slot) in order.into_iter().enumerate() {
            let parent = &mut value.state.as_mut().unwrap().timeline_parents[slot];
            parent.prepare_order = position;
            let clock = &mut parent.child.as_mut().unwrap().clock;
            clock.local_age = age;
            clock.total_age = age;
            clock.previous_age = age;
            clock.nominal_life = 31.0;
        }
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 0.0)
            .unwrap();
        let state = value.state.as_ref().unwrap();
        let mut parents = state.timeline_parents.iter().collect::<Vec<_>>();
        parents.sort_by_key(|p| p.prepare_order);
        let observed = parents
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let slot = p.scheduler_identity.0;
                let source = if p
                    .definition
                    .items
                    .first()
                    .is_some_and(|i| i.clip_index == 0)
                {
                    0
                } else if slot == target && (0..3).contains(&target) {
                    1
                } else {
                    2
                };
                json!({"slot":slot, "age":p.child.unwrap().clock.local_age.to_bits(),
                "consumed":p.child.unwrap().consumed_mask(), "definition":source,
                "next":parents.get(i + 1).map_or(-1, |p| p.scheduler_identity.0)})
            })
            .collect::<Vec<_>>();
        assert_eq!(
            observed,
            *case["final"].as_array().unwrap(),
            "case {ordinal} final tree"
        );
        assert!(!state.document_reset_pending);
        assert!(!state.document_ended);
        assert!(state.roots.is_empty());
        assert!(state.timeline_parents.iter().all(|p| p.clips.is_empty()));
        node_states += observed.len();
    }
    std::fs::write(output.join("item-rest-owned-rust-comparison.json"),
        serde_json::to_string_pretty(&json!({"cases":cases.len(),"finalNodeStates":node_states,
            "differences":0,"productionOwnedPlaybackCompared":true,
            "scope":"Actual StagedPlayback REST dispatch, deletion/reconstruction and live registration. Initial definitions/order/ages and remapped disabled/late mappings controlled to match native fixture. Final identity/age/mask/definition/next order, no Clip/Document reset compared; downstream game Effector/no-op factory and host controlled. No Point, retired Scheduler, invalid-index deletion, full host or GPU."})).unwrap()).unwrap();
}

#[test]
fn rest_matches_oldest_registered_item_before_due_pending_duplicate() {
    let mut file = rest_fixture(-1.0);
    file.schedulers[0].items[0].start_time = 5;
    let mut value = shared_trigger_playback(&file);
    value.trigger_document(0, 1).unwrap();
    value.advance(0.0).unwrap();
    let old_id = value.state.as_ref().unwrap().instances.root_id(0).unwrap();
    assert_eq!(quads(&value).len(), 1);
    // A second trigger is registered BEFORE the pending ordinary Item is
    // due. Scheduler dispatch appends that pending factory at time five;
    // REST must still delete the previously registered ordinary instance.
    value.trigger_document(0, 1).unwrap();
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 5.0)
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(quads(&value).len(), 2);
    assert_eq!(state.roots.len(), 2);
    assert!((0..state.roots.len()).all(|i| state.instances.root_id(i) != Some(old_id)));
    let mut live = state
        .timeline_parents
        .iter()
        .filter(|p| p.scheduler_identity == (0, -1))
        .collect::<Vec<_>>();
    live.sort_by_key(|p| p.prepare_order);
    assert_eq!(live.len(), 2);
    assert!(live.iter().all(|p| p.child.unwrap().clock.local_age == 0.0));
    assert!(!state.document_reset_pending);
}

#[test]
fn rest_point_replacement_drops_old_roots_and_uses_current_target() {
    let mut file = rest_fixture(-1.0);
    file.binders = binder_factory_fixture(true, 30, 0, -1).binders;
    file.timelines[1].binder_index = 0;
    file.timelines[0].items[0].binder_index = 127;
    let mut terminal = file.emitters[0].particle_items[0].clone();
    terminal.create_time = 2;
    terminal.create_count = 4;
    file.emitters[0].particle_items.push(terminal);
    let mut value = shared_trigger_playback(&file);
    value.advance(0.0).unwrap();
    let old_id = value.state.as_ref().unwrap().instances.root_id(0).unwrap();
    value.runtime.binder_targets = Some(point_targets(35.0));
    value.trigger_document(0, 1).unwrap();
    value.advance(0.0).unwrap();
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 1);
    assert_ne!(state.instances.root_id(0), Some(old_id));
    assert_eq!(quads(&value).len(), 1);
    near(quads(&value)[0].position[0], 35.0);
    assert!(
        state
            .timeline_parents
            .iter()
            .any(|p| p.point.is_some() && p.scheduler_identity == (0, -1))
    );
    assert!(!state.document_reset_pending);
}

#[test]
fn rest_pending_points_without_inner_timeline_are_not_selected() {
    let mut file = rest_fixture(-1.0);
    file.binders = binder_factory_fixture(true, 30, 5, -1).binders;
    file.timelines[1].binder_index = 0;
    file.timelines[0].clips[0].raw_ints = Some([0, 1, 1, 0]);
    let mut value = shared_trigger_playback(&file);
    value.trigger_document(0, 1).unwrap();
    value.advance(0.0).unwrap();
    let points = value
        .state
        .as_ref()
        .unwrap()
        .timeline_parents
        .iter()
        .filter(|p| p.point.is_some())
        .collect::<Vec<_>>();
    assert_eq!(points.len(), 3);
    assert!(points.iter().all(|p| p.child.is_none()));
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 5.0)
        .unwrap();
    assert_eq!(quads(&value).len(), 3);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 3);
    assert!(
        state
            .timeline_parents
            .iter()
            .filter(|p| p.point.is_some())
            .all(|p| p.child.is_some())
    );
}

#[test]
fn delayed_point_timeline_keeps_life_check_disabled_until_factory_consumed() {
    for life in [0, 1] {
        let mut file = rest_fixture(-1.0);
        file.binders = binder_factory_fixture(true, life, 5, -1).binders;
        file.timelines[1].binder_index = 0;
        let mut value = shared_trigger_playback(&file);
        let point = value.state.as_ref().unwrap().timeline_parents[0]
            .point
            .as_ref()
            .unwrap()
            .instance
            .lifecycle;
        assert_eq!(point.raw_flags() & 511, 1);
        assert!(!point.life_limit_enabled);
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 5.0)
            .unwrap();
        let state = value.state.as_ref().unwrap();
        let parent = &state.timeline_parents[0];
        let point = parent.point.as_ref().unwrap().instance.lifecycle;
        assert_eq!(point.raw_flags() & 511, 0);
        assert!(point.life_limit_enabled);
        assert!(!point.retired());
        assert_eq!(point.clock.local_age.to_bits(), (-0.0f32).to_bits());
        assert_eq!(
            parent.child.unwrap().clock.local_age.to_bits(),
            (-0.0f32).to_bits()
        );
        assert_eq!(quads(&value).len(), 1);
    }
}

#[test]
fn rest_point_self_replacement_reuses_inner_dispatch_and_bounds_roots() {
    let mut file = rest_self_fixture();
    file.binders = binder_factory_fixture(true, 30, 0, -1).binders;
    file.timelines[0].binder_index = 0;
    let mut value = shared_trigger_playback(&file);
    let mut old_id = None;
    for _ in 0..64 {
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 2.5)
            .unwrap();
        let state = value.state.as_ref().unwrap();
        assert_eq!(state.timeline_parents.len(), 1);
        assert_eq!(state.roots.len(), 1);
        assert_eq!(
            state.timeline_parents[0]
                .point
                .as_ref()
                .unwrap()
                .instance
                .lifecycle
                .clock
                .local_age,
            0.0
        );
        assert_eq!(
            state.timeline_parents[0].child.unwrap().clock.local_age,
            0.0
        );
        assert_eq!(state.instances.curve_ages(0).local, 2.5);
        let id = state.instances.root_id(0).unwrap();
        assert!(old_id.is_none_or(|old| id > old));
        old_id = Some(id);
        assert_eq!(quads(&value).len(), 1);
    }
}

#[test]
fn rest_self_replacement_rejects_native_freed_storage_boundaries_before_deletion() {
    for variant in 1..=4 {
        let mut file = rest_self_fixture();
        file.binders = binder_factory_fixture(true, 30, 0, -1).binders;
        file.timelines[0].binder_index = if variant == 4 { -1 } else { 0 };
        let mut value = shared_trigger_playback(&file);
        // Start old Timeline without dispatch, as in the native fixture.
        let state = value.state.as_mut().unwrap();
        let old = state.timeline_parents[0].child.unwrap();
        if variant == 1 {
            value.runtime.file.binders[0]
                .properties_start
                .as_mut()
                .unwrap()
                .generate_delay = 5;
        }
        if variant == 2 {
            value.runtime.binder_targets = Some(Vec::new());
        }
        if variant == 3 {
            value.runtime.file.timelines[0].binder_index = -1;
        }
        if variant == 4 {
            value.runtime.file.timelines[0].binder_index = 0;
        }
        assert_eq!(
            state.advance(&value.runtime, 0.0).unwrap_err(),
            "staged playback: REST self-replacement leaves freed Timeline storage"
        );
        assert_eq!(state.timeline_parents.len(), 1);
        assert_eq!(
            state.timeline_parents[0].binder_index,
            if variant == 4 { None } else { Some(0) }
        );
        assert_eq!(state.timeline_parents[0].child.unwrap().clock, old.clock);
        assert!(!state.document_reset_pending);
    }
}

#[test]
#[ignore = "CPU: requires scripts/probe-item-rest-point.py exact-client Point ownership observations"]
fn compare_original_item_rest_point_with_owned_playback() {
    use serde_json::json;
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: serde_json::Value = serde_json::from_slice(
        &std::fs::read(output.join("item-rest-point-client-probe.json")).unwrap(),
    )
    .unwrap();
    fn normalized(node: &serde_json::Value) -> serde_json::Value {
        let mut value = node.clone();
        let o = value.as_object_mut().unwrap();
        o.remove("slot");
        o.remove("next");
        o.insert(
            "children".into(),
            json!(
                node["children"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(normalized)
                    .collect::<Vec<_>>()
            ),
        );
        value
    }
    let mut compared = 0;
    let mut nodes = 0;
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        let item = AvfxTimelineItem {
            enabled: true,
            start_time: 0,
            end_time: 30,
            emitter_index: -1,
            effector_index: 0,
            binder_index: -1,
            clip_index: -1,
            platform: 0,
        };
        let mut source = AvfxTimeline {
            binder_index: -1,
            items: vec![item; 2],
            ..Default::default()
        };
        source.items[0].effector_index = -1;
        source.items[0].clip_index = 0;
        source.clip_count = 1;
        source.clips.push(AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::Reset),
            raw_ints: Some([0, 1, if case["repeats"] == 2 { 1 } else { 0 }, 0]),
            raw_floats: Some([-1.0, 0.0, 0.0, 0.0]),
            ..Default::default()
        });
        let fresh = AvfxTimeline {
            binder_index: if case["freshPoint"] == 1 { 1 } else { -1 },
            items: vec![item],
            ..Default::default()
        };
        let old = AvfxTimeline {
            binder_index: 0,
            items: vec![item],
            ..Default::default()
        };
        let mut binder = binder_factory_fixture(true, -1, 0, -1).binders.remove(0);
        binder.properties_start.as_mut().unwrap().generate_delay =
            if case["ready"] == 1 { 0 } else { 5 };
        let mut fresh_binder = binder.clone();
        fresh_binder
            .properties_start
            .as_mut()
            .unwrap()
            .generate_delay = case["delay"].as_i64().unwrap() as i32;
        let mut mappings = vec![];
        if case["present"] == 1 {
            mappings.push(AvfxSchedulerItem {
                enabled: true,
                start_time: 0,
                timeline_index: 2,
            });
        }
        mappings.push(AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 0,
        });
        let file = AvfxFile {
            timelines: vec![source, fresh, old],
            binders: vec![binder, fresh_binder],
            effectors: vec![AvfxEffector {
                affect_other_vfx: false,
                affect_game: true,
                ..Default::default()
            }],
            schedulers: vec![AvfxScheduler {
                items: mappings,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut value = shared_trigger_playback(&file);
        value.runtime.file.schedulers[0].items = vec![AvfxSchedulerItem {
            enabled: false,
            start_time: 80,
            timeline_index: 1,
        }];
        if case["querySuccess"] == 0 {
            value.runtime.binder_targets = Some(Vec::new());
        }
        let state = value.state.as_mut().unwrap();
        for p in &mut state.timeline_parents {
            let is_source = p.definition.items.len() == 2;
            p.prepare_order = if case["order"] == 0 {
                usize::from(!is_source)
            } else {
                usize::from(is_source)
            };
            if is_source {
                p.scheduler_identity = (1, -1);
                let clock = &mut p.child.as_mut().unwrap().clock;
                clock.local_age = 2.5;
                clock.total_age = 2.5;
                clock.previous_age = 2.5;
                clock.nominal_life = 31.0;
            }
        }
        state.advance(&value.runtime, 0.0).unwrap();
        let mut live = state.timeline_parents.iter().collect::<Vec<_>>();
        live.sort_by_key(|p| p.prepare_order);
        let timeline_node = |p: &TimelineRootState| {
            let child = p.child.unwrap();
            json!({"kind":3,"age":child.clock.local_age.to_bits(),"delay":0,"flags":child.raw_flags(),"children":[],"definition":if p.definition.items.len()==2 {0}else{1},"ordinary":p.scheduler_identity.0,"consumed":child.consumed_mask()})
        };
        let observed=live.iter().map(|p|if let Some(point)=&p.point {let life=point.instance.lifecycle;json!({"kind":9,"age":life.clock.local_age.to_bits(),"delay":life.clock.delay.to_bits(),"flags":life.raw_flags(),"children":if p.child.is_some() {vec![timeline_node(p)]}else{vec![]}})}else{timeline_node(p)}).collect::<Vec<_>>();
        let expected = case["final"]
            .as_array()
            .unwrap()
            .iter()
            .map(normalized)
            .collect::<Vec<_>>();
        assert_eq!(observed, expected, "case {ordinal}");
        assert!(state.roots.is_empty());
        assert!(!state.document_reset_pending);
        nodes += observed.len()
            + live
                .iter()
                .filter(|p| p.point.is_some() && p.child.is_some())
                .count();
        compared += 1;
    }
    assert_eq!(compared, 128);
    // Two additional original fixtures execute immediate Point self-reuse
    // and full Time -> Prepare across a delayed zero-life Point factory.
    for variant in [0, 5] {
        let native: serde_json::Value = serde_json::from_slice(
            &std::fs::read(output.join(format!("item-rest-point-self-{variant}.json"))).unwrap(),
        )
        .unwrap();
        let item = AvfxTimelineItem {
            enabled: true,
            start_time: 0,
            end_time: 30,
            emitter_index: -1,
            effector_index: 0,
            binder_index: -1,
            clip_index: -1,
            platform: 0,
        };
        let mut source = AvfxTimeline {
            binder_index: 0,
            items: vec![item; if variant == 0 { 2 } else { 1 }],
            ..Default::default()
        };
        if variant == 0 {
            source.items[0].effector_index = -1;
            source.items[0].clip_index = 0;
            source.clip_count = 1;
            source.clips.push(AvfxTimelineClip {
                clip_type: Some(AvfxTimelineClipType::Reset),
                raw_ints: Some([0, 1, 0, 0]),
                raw_floats: Some([-1.0, 0.0, 0.0, 0.0]),
                ..Default::default()
            });
        }
        let fresh = AvfxTimeline {
            binder_index: 1,
            items: vec![item],
            ..Default::default()
        };
        let binder = binder_factory_fixture(
            true,
            if variant == 5 { 0 } else { -1 },
            if variant == 5 { 5 } else { 0 },
            -1,
        )
        .binders
        .remove(0);
        let file = AvfxFile {
            timelines: vec![source, fresh],
            binders: vec![binder.clone(), binder],
            effectors: vec![AvfxEffector {
                affect_other_vfx: false,
                affect_game: true,
                ..Default::default()
            }],
            schedulers: vec![AvfxScheduler {
                items: vec![AvfxSchedulerItem {
                    enabled: true,
                    start_time: 0,
                    timeline_index: 0,
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut value = shared_trigger_playback(&file);
        if variant == 0 {
            value.runtime.file.schedulers[0].items[0].timeline_index = 1;
        }
        let state = value.state.as_mut().unwrap();
        if variant == 0 {
            let parent = &mut state.timeline_parents[0];
            let c = &mut parent.child.as_mut().unwrap().clock;
            c.local_age = 2.5;
            c.total_age = 2.5;
            c.previous_age = 2.5;
            let c = &mut parent.point.as_mut().unwrap().instance.lifecycle.clock;
            c.local_age = 2.5;
            c.total_age = 2.5;
            c.previous_age = 2.5;
        } else {
            let p = &state.timeline_parents[0]
                .point
                .as_ref()
                .unwrap()
                .instance
                .lifecycle;
            assert_eq!(p.raw_flags() & 511, 1);
            assert_eq!(
                p.life_limit_enabled,
                native["initialLifeEnabled"].as_bool().unwrap()
            );
        }
        state
            .advance(&value.runtime, if variant == 5 { 5.0 } else { 0.0 })
            .unwrap();
        assert_eq!(state.timeline_parents.len(), 1);
        let p = &state.timeline_parents[0];
        let point = p.point.as_ref().unwrap().instance.lifecycle;
        let child = p.child.unwrap();
        let observed = json!({"kind":9,"age":point.clock.local_age.to_bits(),"delay":point.clock.delay.to_bits(),"flags":point.raw_flags(),"children":[{"kind":3,"age":child.clock.local_age.to_bits(),"delay":0,"flags":child.raw_flags(),"children":[],"definition":1,"ordinary":0,"consumed":child.consumed_mask()}]});
        assert_eq!(
            observed,
            normalized(&native["final"][0]),
            "additional variant {variant}"
        );
        if variant == 5 {
            assert_eq!(
                point.life_limit_enabled,
                native["finalLifeEnabled"].as_bool().unwrap()
            );
        }
        nodes += 2;
        compared += 1;
    }

    std::fs::write(output.join("item-rest-point-rust-comparison.json"),serde_json::to_string_pretty(&json!({"cases":compared,"finalSemanticNodeStates":nodes,"originalMatrixCases":128,"immediatePointSelfReuseCases":1,"pendingPointLifeGateCases":1,"differences":0,"productionOwnedPlaybackCompared":true,"scope":"Actual Point/direct deletion/rebuild and ordered final ownership, kind/age/delay/flags/inner masks. Controlled old definitions/order/ages, listener target success and game Effector. Native physical pool slot numbers and per-factory visits omitted; includes immediate same-class Point self-reuse and zero-life delayed factory gate. No multi-target Binder, unsafe self branches, full Emitter resources/host/GPU."})).unwrap()).unwrap();
}

#[test]
#[ignore = "CPU: requires scripts/probe-item-rest-pending.py exact-client pending factory observations"]
fn compare_original_item_rest_pending_factory_with_owned_playback() {
    use serde_json::json;
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: serde_json::Value = serde_json::from_slice(
        &std::fs::read(output.join("item-rest-pending-client-probe.json")).unwrap(),
    )
    .unwrap();
    let mut compared = 0;
    let mut node_states = 0;
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        // Scheduler mode 2/3 and raw pending bit masks are a separate
        // Common lifecycle contract; this comparison covers mode zero.
        if case["mode"] != 0 {
            continue;
        }
        let item = AvfxTimelineItem {
            enabled: true,
            start_time: 0,
            end_time: 30,
            emitter_index: -1,
            effector_index: 0,
            binder_index: -1,
            clip_index: -1,
            platform: 0,
        };
        let mut source = AvfxTimeline {
            binder_index: -1,
            items: vec![item; 2],
            ..Default::default()
        };
        source.items[0].effector_index = -1;
        source.items[0].clip_index = 0;
        source.clip_count = 1;
        source.clips.push(AvfxTimelineClip {
            clip_type: Some(AvfxTimelineClipType::Reset),
            raw_ints: Some([0, 1, if case["repeats"] == 2 { 1 } else { 0 }, 0]),
            raw_floats: Some([-1.0, 0.0, 0.0, 0.0]),
            ..Default::default()
        });
        let fresh = AvfxTimeline {
            binder_index: -1,
            items: vec![item],
            ..Default::default()
        };
        let file = AvfxFile {
            timelines: vec![source, fresh.clone(), fresh],
            effectors: vec![AvfxEffector {
                affect_other_vfx: false,
                affect_game: true,
                ..Default::default()
            }],
            schedulers: vec![AvfxScheduler {
                items: vec![
                    AvfxSchedulerItem {
                        enabled: true,
                        start_time: 0,
                        timeline_index: 2,
                    },
                    AvfxSchedulerItem {
                        enabled: true,
                        start_time: 0,
                        timeline_index: 0,
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut value = shared_trigger_playback(&file);
        let start = case["start"].as_i64().unwrap() as f32;
        let age = f32::from_bits(case["inputAge"].as_u64().unwrap() as u32);
        // Preserve the two controlled old definitions/identities from the
        // native fixture, then remap ordinary index zero for reconstruction.
        value.runtime.file.schedulers[0].items = vec![AvfxSchedulerItem {
            enabled: case["enabled"] == 1,
            start_time: start as i32,
            timeline_index: 1,
        }];
        let mut pending = TimelineRootState::new(
            &value.runtime,
            &value.runtime.file.timelines[1],
            None,
            Some(0),
            start,
            2,
            false,
        )
        .unwrap();
        pending.constructed = false;
        pending.child = None;
        pending.scheduler_identity = (0, -1);
        let state = value.state.as_mut().unwrap();
        state.scheduler_ordinary[0] = super::super::scheduler_ordinary::SchedulerOrdinaryState {
            flags: 0x3f000001,
            consumed: !1,
            life_limit_enabled: false,
            active: true,
            clock: super::super::VfxBinderBirthClock::new(age, -1, 0.0),
            scaled_delta: 0.0,
            numeric: super::super::VfxCommonNumericState::default(),
            linked: true,
        };
        state.elapsed_frames = age;
        for (index, parent) in state.timeline_parents.iter_mut().enumerate() {
            parent.prepare_order = if case["order"] == 0 { 1 - index } else { index };
            let clock = &mut parent.child.as_mut().unwrap().clock;
            clock.local_age = age;
            clock.total_age = age;
            clock.previous_age = age;
            clock.nominal_life = 31.0;
        }
        if case["enabled"] == 1 {
            state.timeline_parents.push(pending);
        }
        state.advance(&value.runtime, 0.0).unwrap();
        let mut live = state
            .timeline_parents
            .iter()
            .enumerate()
            .filter(|(_, p)| p.constructed)
            .collect::<Vec<_>>();
        live.sort_by_key(|(_, p)| p.prepare_order);
        let pool_slot = |i: usize| [1, 0, 2][i];
        let observed = live.iter().enumerate().map(|(i,(slot,p))|json!({"slot":pool_slot(*slot),"age":p.child.unwrap().clock.local_age.to_bits(),"consumed":p.child.unwrap().consumed_mask(),"definition":if p.definition.items.len()==2 {0}else if p.definition==value.runtime.file.timelines[2] && p.prepare_order<2 {2}else{1},"next":live.get(i+1).map_or(-1,|(slot,_)|pool_slot(*slot))})).collect::<Vec<_>>();
        assert_eq!(
            observed,
            *case["final"].as_array().unwrap(),
            "case {ordinal}"
        );
        assert!(!state.document_reset_pending);
        assert!(state.roots.is_empty());
        node_states += observed.len();
        compared += 1;
    }
    assert_eq!(compared, 96);
    std::fs::write(output.join("item-rest-pending-rust-comparison.json"),serde_json::to_string_pretty(&json!({"cases":compared,"finalNodeStates":node_states,"differences":0,"productionOwnedPlaybackCompared":true,"scope":"Actual pending construction/tail registration before REST sibling walk, oldest duplicate selection and repeated direct replacement. Controlled initial definitions/ages/order and pending placeholder; mode zero only. No full Scheduler mask/constructor/mode lifecycle, Point/retired storage, host or GPU."})).unwrap()).unwrap();
}

#[test]
fn scheduler_end_consumes_due_factories_and_reaps_empty_storage_with_pending_work() {
    for end_age in [0, 5] {
        let mut file = trigger_fixture(AvfxTimelineClipType::End, [0; 4], end_age);
        file.schedulers.push(AvfxScheduler {
            items: vec![AvfxSchedulerItem {
                enabled: true,
                start_time: 5,
                timeline_index: 1,
            }],
            ..Default::default()
        });
        let mut value = shared_trigger_playback(&file);
        step(&mut value, end_age as f32);
        let state = value.state.as_ref().unwrap();
        assert!(state.document_ended);
        let scheduler = &state.scheduler_ordinary[1];
        assert!(scheduler.linked && scheduler.retired());
        assert_eq!(scheduler.flags & 511, u32::from(end_age == 0));
        assert_eq!(scheduler.life_limit_enabled, end_age == 5);
        assert_eq!(scheduler.active, end_age == 0);
        assert!(
            !state
                .timeline_parents
                .iter()
                .any(|p| p.scheduler_index == Some(1) && p.child.is_some())
        );
        value.advance(0.0).unwrap();
        let state = value.state.as_ref().unwrap();
        assert!(!state.scheduler_ordinary[1].linked);
        assert_eq!(
            state.scheduler_ordinary[1].flags & 511,
            u32::from(end_age == 0)
        );
        assert!(
            !state
                .timeline_parents
                .iter()
                .any(|p| p.scheduler_index == Some(1))
        );
        assert!(quads(&value).is_empty());
    }
}

#[test]
fn scheduler_life_expiry_freezes_self_and_reaps_children_before_owner() {
    let file = AvfxFile {
        timelines: vec![AvfxTimeline {
            binder_index: -1,
            ..Default::default()
        }],
        schedulers: vec![AvfxScheduler {
            items: vec![AvfxSchedulerItem {
                enabled: true,
                start_time: 0,
                timeline_index: 0,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut value = shared_trigger_playback(&file);
    value.state.as_mut().unwrap().scheduler_ordinary[0]
        .clock
        .nominal_life = 1.0;
    step(&mut value, 2.5);
    let state = value.state.as_ref().unwrap();
    let s = &state.scheduler_ordinary[0];
    assert!(s.retired() && s.linked);
    assert_eq!(
        (s.clock.local_age, s.clock.total_age, s.clock.previous_age),
        (1.0, 2.5, 2.5)
    );
    assert!(!state.document_ended);
    assert_eq!(s.flags & 0x3fe00, 512);
    assert!(state.timeline_parents[0].child.unwrap().retired());
    step(&mut value, 2.0);
    let state = value.state.as_ref().unwrap();
    let s = &state.scheduler_ordinary[0];
    assert!(
        s.linked,
        "Scheduler tested before its last child was destroyed"
    );
    assert_eq!(
        (s.clock.local_age, s.clock.total_age, s.clock.previous_age),
        (1.0, 2.5, 4.5)
    );
    assert_eq!(s.flags & 0x3fe00, 0);
    assert!(state.timeline_parents.is_empty());
    value.advance(0.0).unwrap();
    assert!(!value.state.as_ref().unwrap().scheduler_ordinary[0].linked);
}

#[test]
fn document_trigger_ordinal_skips_destroyed_scheduler_storage() {
    let file = AvfxFile {
        timelines: vec![AvfxTimeline {
            binder_index: -1,
            ..Default::default()
        }],
        schedulers: vec![
            AvfxScheduler::default(),
            AvfxScheduler {
                triggers: vec![AvfxSchedulerItem {
                    enabled: false,
                    start_time: 99,
                    timeline_index: 0,
                }],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let mut value = shared_trigger_playback(&file);
    value.state.as_mut().unwrap().scheduler_ordinary[0].retire();
    value.advance(0.0).unwrap();
    assert!(value.trigger_document(0, 1).unwrap());
    assert_eq!(
        value.state.as_ref().unwrap().timeline_parents[0].scheduler_index,
        Some(1)
    );
    assert!(!value.trigger_document(1, 1).unwrap());
}

#[test]
#[ignore = "CPU: requires scripts/probe-scheduler-lifecycle.py exact-client tree observations"]
fn compare_original_scheduler_lifecycle_with_owned_playback() {
    use super::super::scheduler_ordinary::SchedulerOrdinaryState;
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("scheduler-lifecycle-client-probe.json")).unwrap(),
    )
    .unwrap();
    fn clock(flags: u32, c: super::super::VfxBinderBirthClock, delta: f32, gate: bool) -> Value {
        json!({"flags":flags,"age":c.local_age.to_bits(),"total":c.total_age.to_bits(),"previous":c.previous_age.to_bits(),"delta":delta.to_bits(),"lifeEnabled":gate})
    }
    fn snapshot(
        schedulers: &[SchedulerOrdinaryState],
        parents: &[TimelineRootState],
        calls: usize,
        rejected: usize,
    ) -> Value {
        let mut occupied = 0;
        let schedulers = schedulers.iter().enumerate().filter(|(_,s)|s.linked).map(|(group,s)| {
            occupied += 1;
            let mut children = parents.iter().filter(|p|p.scheduler_index==Some(group) && p.child.is_some()).collect::<Vec<_>>();
            children.sort_by_key(|p|p.prepare_order);
            occupied += children.len();
            let children = children.iter().map(|p| {
                let n=p.child.unwrap();
                json!({"identity":p.scheduler_identity.0,"clock":clock(n.raw_flags(),n.clock,n.scaled_delta,n.life_limit_enabled()),"consumed":n.consumed_mask(),"active":n.dispatch_active()})
            }).collect::<Vec<_>>();
            json!({"group":group,"clock":clock(s.flags,s.clock,s.scaled_delta,s.life_limit_enabled),"consumed":s.consumed,"active":s.active,"children":children})
        }).collect::<Vec<_>>();
        json!({"schedulers":schedulers,"freeCount":8-occupied,"factoryCalls":calls,"rejectedFactories":rejected})
    }
    fn expected(v: &Value) -> Value {
        let mut v = v.clone();
        v.as_object_mut().unwrap().remove("document");
        v
    }
    fn dispatch(
        runtime: &VfxRuntime,
        roots: &[Root],
        parents: &mut Vec<TimelineRootState>,
        schedulers: &mut [SchedulerOrdinaryState],
        calls: &mut usize,
        rejected: &mut usize,
    ) {
        for (group, s) in schedulers.iter_mut().enumerate() {
            let pending = s.flags & 511;
            let retired = s.retired();
            dispatch_ordinary_scheduler(runtime, group, s.clock.local_age, s, roots, parents, None)
                .unwrap();
            let n = ((pending - (s.flags & 511)) & 511) as usize;
            *calls += n;
            if retired {
                *rejected += n;
            }
        }
    }
    let mut compared = 0;
    let mut snapshots = 0;
    let mut inputs = 0;
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        let count = case["count"].as_u64().unwrap() as usize;
        // The production allocator has no artificial capacity8 exhaustion.
        // Count33 stays covered by the independent real-pool oracle.
        if count == 33 {
            continue;
        }
        let start = case["start"].as_i64().unwrap() as i32;
        let file = AvfxFile {
            timelines: vec![AvfxTimeline {
                binder_index: -1,
                ..Default::default()
            }],
            schedulers: (0..2)
                .map(|group| AvfxScheduler {
                    items: (0..if group == 0 { count } else { 2 })
                        .map(|i| AvfxSchedulerItem {
                            enabled: true,
                            start_time: if group == 0 { start } else { i as i32 * 5 },
                            timeline_index: 0,
                        })
                        .collect(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut value = shared_trigger_playback(&file);
        let state = value.state.as_mut().unwrap();
        // Native starts immediately after ctor; optional +60 initialization
        // is separate. Reset only controlled initial storage/host settings.
        for p in &mut state.timeline_parents {
            p.constructed = false;
            p.child = None;
            p.ended = false;
            p.prepared_input = None;
        }
        state.scheduler_ordinary = file
            .schedulers
            .iter()
            .map(SchedulerOrdinaryState::new)
            .collect();
        for s in &mut state.scheduler_ordinary {
            s.clock.nominal_life = f32::from_bits(case["life"].as_u64().unwrap() as u32);
            s.flags |= (case["mode"].as_u64().unwrap() as u32) << 19;
            if case["timeEnabled"] == false {
                s.flags &= !0x1000000;
            }
        }
        let mut calls = 0;
        let mut rejected = 0;
        if case["initialized"] == true {
            dispatch(
                &value.runtime,
                &state.roots,
                &mut state.timeline_parents,
                &mut state.scheduler_ordinary,
                &mut calls,
                &mut rejected,
            );
        }
        assert_eq!(
            snapshot(
                &state.scheduler_ordinary,
                &state.timeline_parents,
                calls,
                rejected
            ),
            expected(&case["initial"]),
            "case {ordinal} initial"
        );
        snapshots += 1;
        for (tick, phase) in case["inputs"].as_array().unwrap().iter().enumerate() {
            let delta = f32::from_bits(phase["delta"].as_u64().unwrap() as u32);
            state.instances.begin_input_update().unwrap();
            let input_update = state.instances.input_update();
            let input_end = state.elapsed_frames + delta;
            let mut order = state
                .timeline_parents
                .iter()
                .enumerate()
                .filter(|(_, p)| p.constructed)
                .map(|(i, p)| (p.scheduler_index.unwrap(), p.prepare_order, true, i))
                .collect::<Vec<_>>();
            order.sort_by_key(|e| (e.0, e.1));
            let mut operations = trace::OPERATION_LIMIT;
            state
                .instances
                .update_with_budget_custom_phases(
                    &file,
                    delta,
                    &mut operations,
                    |step, preparation| {
                        if step == trace::VfxTracePhase::Advance {
                            advance_owned_tree(
                                &value.runtime,
                                delta,
                                input_end,
                                input_update,
                                &mut state.roots,
                                &mut state.timeline_parents,
                                &order,
                                &mut state.scheduler_ordinary,
                                &mut state.document_ended,
                                preparation,
                            )?;
                            assert_eq!(
                                snapshot(
                                    &state.scheduler_ordinary,
                                    &state.timeline_parents,
                                    calls,
                                    rejected
                                ),
                                expected(&phase["afterTime"]),
                                "case {ordinal} tick {tick} after Time"
                            );
                            if case["endAt"].as_i64().unwrap() == tick as i64 {
                                state.document_ended = true;
                                end_document_tree(
                                    &mut state.roots,
                                    &mut state.timeline_parents,
                                    &mut state.scheduler_ordinary,
                                    preparation,
                                )?;
                            }
                            assert_eq!(
                                snapshot(
                                    &state.scheduler_ordinary,
                                    &state.timeline_parents,
                                    calls,
                                    rejected
                                ),
                                expected(&phase["beforePrepare"]),
                                "case {ordinal} tick {tick} before Prepare"
                            );
                        } else if step == trace::VfxTracePhase::Prepare {
                            dispatch(
                                &value.runtime,
                                &state.roots,
                                &mut state.timeline_parents,
                                &mut state.scheduler_ordinary,
                                &mut calls,
                                &mut rejected,
                            );
                            for p in &mut state.timeline_parents {
                                if p.child.is_some() {
                                    assert!(
                                        p.prepare(&value.runtime, input_end, input_update)?
                                            .is_none()
                                    );
                                }
                            }
                            assert_eq!(
                                snapshot(
                                    &state.scheduler_ordinary,
                                    &state.timeline_parents,
                                    calls,
                                    rejected
                                ),
                                expected(&phase["afterPrepare"]),
                                "case {ordinal} tick {tick} after Prepare"
                            );
                        }
                        // Native probe does not execute Numeric; compare same phases.
                        Ok(())
                    },
                )
                .unwrap();
            state.elapsed_frames = input_end;
            inputs += 1;
            snapshots += 3;
        }
        compared += 1;
    }
    assert_eq!(compared, 864);
    std::fs::write(output.join("scheduler-lifecycle-owned-comparison.json"),serde_json::to_vec_pretty(&json!({"cases":compared,"inputs":inputs,"phaseSnapshots":snapshots,"differences":0,"productionOwnedPlaybackCompared":true,"scope":"Actual Scheduler self Time, ordered child Time/destruction, recursive Document END and ordinary factory/attachment with zero-Item Timeline children. Exact live Scheduler/child order, flags, clocks, gates, masks, callback activity and occupancy match original native pool. Controlled initial clock/mode/host settings and optional zero-delta initialization; Document phase routing supplied, Numeric omitted. Physical slot addresses and count33 capacity failures excluded; no full Document constructor/Prepare, Binder/Emitter resources, live host or GPU."})).unwrap()).unwrap();
}

fn scheduler_fade_fixture() -> AvfxFile {
    AvfxFile {
        timelines: vec![AvfxTimeline {
            binder_index: -1,
            ..Default::default()
        }],
        schedulers: vec![AvfxScheduler {
            items: vec![
                AvfxSchedulerItem {
                    enabled: true,
                    start_time: 0,
                    timeline_index: 0,
                },
                AvfxSchedulerItem {
                    enabled: true,
                    start_time: 2,
                    timeline_index: 0,
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn scheduler_fade_control_waits_for_numeric_and_late_attachment_keeps_cached_age() {
    let file = scheduler_fade_fixture();
    let mut value = shared_trigger_playback(&file);
    let input = value.state.as_ref().unwrap().instances.input_update();
    assert!(value.configure_scheduler_fade(0, 4, 5, false).unwrap());
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.instances.input_update(), input);
    assert_eq!(state.elapsed_frames, 0.0);
    assert_eq!(state.scheduler_ordinary[0].numeric.alpha, 1.0);
    assert_eq!(state.scheduler_ordinary[0].flags & 511, 1);
    let pending = state
        .timeline_parents
        .iter()
        .find(|p| !p.constructed)
        .unwrap();
    assert!(
        pending.child.is_none(),
        "future definitions are not registered descendants"
    );
    step(&mut value, 0.5);
    assert_eq!(
        value.state.as_ref().unwrap().scheduler_ordinary[0]
            .numeric
            .alpha,
        0.125
    );
    step(&mut value, 1.5);
    let state = value.state.as_ref().unwrap();
    assert_eq!(
        state.scheduler_ordinary[0].numeric.alpha, 0.0625,
        "no-op provider preserves previous alpha"
    );
    let late = state
        .timeline_parents
        .iter()
        .find(|p| p.scheduler_identity == (1, -1))
        .unwrap()
        .child
        .unwrap();
    assert_eq!(late.clock.local_age, 0.0);
    assert_eq!(late.scaled_delta, 0.0);
    assert_eq!(
        late.numeric.fade.age, 0.5,
        "attachment preceded this input's owner Numeric"
    );
    assert_eq!(
        late.numeric.alpha, 0.125,
        "owner alpha is not copied at attachment"
    );
}

#[test]
fn scheduler_disabled_numeric_self_still_refreshes_registered_children() {
    let file = scheduler_fade_fixture();
    let mut value = shared_trigger_playback(&file);
    assert!(value.configure_scheduler_fade(0, 4, 1, false).unwrap());
    value.state.as_mut().unwrap().scheduler_ordinary[0].flags &= !0x4000000;
    step(&mut value, 0.5);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.scheduler_ordinary[0].numeric.alpha, 1.0);
    assert_eq!(state.scheduler_ordinary[0].numeric.fade.age, 0.0);
    assert_eq!(
        state.timeline_parents[0].child.unwrap().numeric.alpha,
        0.125
    );
}

#[test]
fn scheduler_fade_mode_three_defers_factories_and_recontrol_resumes_consumption() {
    let file = scheduler_fade_fixture();
    let mut value = shared_trigger_playback(&file);
    assert!(value.configure_scheduler_fade(0, 1, 3, true).unwrap());
    step(&mut value, 2.0);
    let state = value.state.as_ref().unwrap();
    assert!(!state.scheduler_ordinary[0].retired());
    assert_eq!(state.scheduler_ordinary[0].numeric.alpha, 0.0);
    assert_eq!(state.scheduler_ordinary[0].flags & 511, 1);
    assert_eq!(state.scheduler_ordinary[0].consumed, !2);
    assert!(value.configure_scheduler_fade(0, 4, 1, false).unwrap());
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.scheduler_ordinary[0].flags & 511, 0);
    assert_eq!(state.scheduler_ordinary[0].consumed, u32::MAX);
    assert!(
        state
            .timeline_parents
            .iter()
            .any(|p| p.scheduler_identity == (1, -1) && p.child.is_some())
    );
}

#[test]
fn scheduler_fade_recurses_through_point_timeline_and_visible_emitter_tree() {
    let mut file = fixture();
    file.binders = binder_factory_fixture(true, 30, 0, -1).binders;
    file.timelines[0].binder_index = 0;
    file.schedulers = vec![AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 0,
        }],
        ..Default::default()
    }];
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 0.0);
    let initial = quads(&value);
    assert!(!initial.is_empty());
    assert!(value.configure_scheduler_fade(0, 4, 2, true).unwrap());
    let state = value.state.as_ref().unwrap();
    let parent = &state.timeline_parents[0];
    assert_eq!(
        parent
            .point
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .numeric
            .fade
            .duration,
        4.0
    );
    assert_eq!(parent.child.unwrap().numeric.fade.duration, 4.0);
    let nodes = state.instances.common_tree_states(0);
    assert!(nodes.len() >= 2);
    assert!(
        nodes
            .iter()
            .all(|n| n.flags & 0x40380000 == 0x40300000 && n.numeric.fade.duration == 4.0)
    );
    step(&mut value, 2.0);
    let draw = quads(&value);
    assert!(!draw.is_empty());
    assert!(draw[0].color[3] < initial[0].color[3]);
    assert!(draw.iter().all(|q| q.color.iter().all(|v| v.is_finite())));
    assert!(!value.state.as_ref().unwrap().scheduler_ordinary[0].retired());
}

#[test]
fn scheduler_fade_reaches_timeline_created_later_by_a_delayed_point() {
    let mut file = scheduler_fade_fixture();
    file.schedulers[0].items.truncate(1);
    file.binders = binder_factory_fixture(true, 30, 2, -1).binders;
    file.timelines[0].binder_index = 0;
    let mut value = shared_trigger_playback(&file);
    assert!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .is_none()
    );
    assert!(value.configure_scheduler_fade(0, 4, 1, false).unwrap());
    step(&mut value, 0.5);
    assert!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .is_none()
    );
    step(&mut value, 1.5);
    let state = value.state.as_ref().unwrap();
    let parent = &state.timeline_parents[0];
    let point = parent.point.as_ref().unwrap().instance.lifecycle;
    let child = parent.child.unwrap();
    assert_eq!(point.numeric.fade.age, 2.0);
    assert_eq!(point.numeric.alpha, 0.0625);
    assert_eq!(child.numeric.fade.duration, 4.0);
    assert_eq!(child.numeric.fade.age, 0.5);
    assert_eq!(
        child.numeric.alpha, 0.125,
        "Point alpha is not copied and birth missed this input's Time"
    );
    assert_eq!(child.clock.local_age, 0.0);
}

#[test]
fn scheduler_numeric_end_from_clip_precedes_the_next_scheduler_numeric() {
    let mut file = kill_fixture(4, 2, true, true);
    file.schedulers.push(AvfxScheduler::default());
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 0.0);
    assert!(!value.state.as_ref().unwrap().document_ended);
    assert!(value.configure_scheduler_fade(0, -1, 2, false).unwrap());
    assert!(value.configure_scheduler_fade(1, 4, 1, false).unwrap());
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert!(state.document_ended);
    assert_eq!(state.scheduler_ordinary[0].numeric.alpha, 0.0);
    assert_eq!(
        state.scheduler_ordinary[1].numeric.alpha, 1.0,
        "later Scheduler Numeric gated after reentrant Document END"
    );
    assert_eq!(state.scheduler_ordinary[1].numeric.fade.age, 0.0);
    let controller = state
        .timeline_parents
        .iter()
        .find(|p| !p.clips.is_empty())
        .unwrap();
    assert_eq!(
        controller.clips[0].lifecycle.clock.local_age, 0.0,
        "END was from fade Numeric, not Time deadline"
    );
}

#[test]
fn scheduler_fade_uses_live_ordinals_and_seek_discards_external_control() {
    let mut file = scheduler_fade_fixture();
    file.schedulers.insert(0, AvfxScheduler::default());
    let mut value = shared_trigger_playback(&file);
    value.state.as_mut().unwrap().scheduler_ordinary[0].retire();
    step(&mut value, 0.0);
    assert!(!value.configure_scheduler_fade(-1, 4, 1, false).unwrap());
    assert!(!value.configure_scheduler_fade(1, 4, 1, false).unwrap());
    assert!(value.configure_scheduler_fade(0, 4, 1, false).unwrap());
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.scheduler_ordinary[1].numeric.fade.duration, 4.0);
    assert_eq!(state.scheduler_ordinary[0].numeric.fade.duration, 0.0);
    step(&mut value, 0.5);
    assert!(value.update_to(0.0));
    let state = value.state.as_ref().unwrap();
    assert!(
        state
            .scheduler_ordinary
            .iter()
            .all(|s| s.linked && s.numeric.fade.duration == 0.0)
    );
    assert!(
        state
            .timeline_parents
            .iter()
            .filter_map(|p| p.child)
            .all(|c| c.numeric.fade.duration == 0.0)
    );
}

#[test]
#[ignore = "CPU: requires scripts/probe-scheduler-numeric.py exact-client Numeric observations"]
fn compare_original_scheduler_numeric_with_public_playback() {
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("scheduler-numeric-client-probe.json")).unwrap(),
    )
    .unwrap();
    fn clock(
        flags: u32,
        c: super::super::VfxBinderBirthClock,
        delta: f32,
        gate: bool,
        n: super::super::VfxCommonNumericState,
    ) -> Value {
        json!({"flags":flags,"age":c.local_age.to_bits(),"total":c.total_age.to_bits(),"previous":c.previous_age.to_bits(),"delta":delta.to_bits(),"lifeEnabled":gate,"alpha":n.alpha.to_bits(),"fadeAge":n.fade.age.to_bits(),"duration":n.fade.duration.to_bits()})
    }
    fn snapshot(state: &StagedPlayback) -> Value {
        let mut occupied = 0;
        let schedulers=state.scheduler_ordinary.iter().enumerate().filter(|(_,s)|s.linked).map(|(group,s)| {
            occupied+=1;
            let mut children=state.timeline_parents.iter().filter(|p|p.scheduler_index==Some(group) && p.child.is_some()).collect::<Vec<_>>();
            children.sort_by_key(|p|p.prepare_order);occupied+=children.len();
            let children=children.iter().map(|p| {
                let n=p.child.unwrap();
                json!({"identity":p.scheduler_identity.0,"clock":clock(n.raw_flags(),n.clock,n.scaled_delta,n.life_limit_enabled(),n.numeric),"consumed":n.consumed_mask(),"active":n.dispatch_active()})
            }).collect::<Vec<_>>();
            json!({"group":group,"clock":clock(s.flags,s.clock,s.scaled_delta,s.life_limit_enabled,s.numeric),"consumed":s.consumed,"active":s.active,"children":children})
        }).collect::<Vec<_>>();
        let pending = state
            .scheduler_ordinary
            .iter()
            .map(|s| s.flags & 511)
            .sum::<u32>();
        json!({"schedulers":schedulers,"freeCount":8-occupied,"factoryCalls":4-pending,"rejectedFactories":0})
    }
    fn normalize(v: &mut Value) -> usize {
        let mut nans = 0;
        match v {
            Value::Array(a) => {
                for v in a {
                    nans += normalize(v)
                }
            }
            Value::Object(o) => {
                for (key, v) in o {
                    if matches!(
                        key.as_str(),
                        "alpha" | "age" | "total" | "previous" | "delta" | "fadeAge" | "duration"
                    ) && v
                        .as_u64()
                        .is_some_and(|bits| f32::from_bits(bits as u32).is_nan())
                    {
                        *v = json!("nan");
                        nans += 1;
                    } else {
                        nans += normalize(v)
                    }
                }
            }
            _ => {}
        }
        nans
    }
    let mut compared = 0;
    let mut inputs = 0;
    let mut snapshots = 0;
    let mut nans = 0;
    for (ordinal, case) in original["cases"].as_array().unwrap().iter().enumerate() {
        let start = case["start"].as_i64().unwrap() as i32;
        let file = AvfxFile {
            timelines: vec![AvfxTimeline {
                binder_index: -1,
                ..Default::default()
            }],
            schedulers: (0..2)
                .map(|_| AvfxScheduler {
                    items: vec![
                        AvfxSchedulerItem {
                            enabled: true,
                            start_time: 0,
                            timeline_index: 0,
                        },
                        AvfxSchedulerItem {
                            enabled: true,
                            start_time: start,
                            timeline_index: 0,
                        },
                    ],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut value = shared_trigger_playback(&file);
        {
            let state = value.state.as_mut().unwrap();
            state.scheduler_ordinary[0].numeric.alpha = 0.8;
            state.scheduler_ordinary[1].numeric.alpha = 0.625;
        }
        if case["controlAt"] == 0 {
            assert!(
                value
                    .configure_scheduler_fade(
                        0,
                        case["duration"].as_i64().unwrap() as i32,
                        case["mode"].as_u64().unwrap() as u32,
                        case["flag"].as_bool().unwrap()
                    )
                    .unwrap()
            );
        }
        {
            let s = &mut value.state.as_mut().unwrap().scheduler_ordinary[0];
            match case["gates"].as_u64().unwrap() {
                1 => s.flags &= !0x4000000,
                2 => s.flags &= !0x1000000,
                3 => s.flags &= !0x20000000,
                _ => {}
            }
        }
        let mut observed = snapshot(value.state.as_ref().unwrap());
        let mut expected = case["initial"].clone();
        nans += normalize(&mut observed);
        normalize(&mut expected);
        assert_eq!(observed, expected, "case {ordinal} initial");
        snapshots += 1;
        for (tick, input) in case["inputs"].as_array().unwrap().iter().enumerate() {
            if case["controlAt"] == 1 && tick == 1 {
                assert!(
                    value
                        .configure_scheduler_fade(
                            0,
                            case["duration"].as_i64().unwrap() as i32,
                            case["mode"].as_u64().unwrap() as u32,
                            case["flag"].as_bool().unwrap()
                        )
                        .unwrap()
                );
            }
            if case["again"] == true && tick == 5 {
                assert!(value.configure_scheduler_fade(0, 4, 1, false).unwrap());
            }
            let mut observed = snapshot(value.state.as_ref().unwrap());
            let mut expected = input["beforeTime"].clone();
            nans += normalize(&mut observed);
            normalize(&mut expected);
            assert_eq!(observed, expected, "case {ordinal} tick {tick} beforeTime");
            snapshots += 1;
            // Public Framework adapter and full Staged Time/Prepare/Numeric.
            step(
                &mut value,
                f32::from_bits(input["delta"].as_u64().unwrap() as u32),
            );
            let mut observed = snapshot(value.state.as_ref().unwrap());
            let mut expected = input["afterNumeric"].clone();
            nans += normalize(&mut observed);
            normalize(&mut expected);
            assert_eq!(
                observed, expected,
                "case {ordinal} tick {tick} afterNumeric"
            );
            snapshots += 1;
            inputs += 1;
        }
        compared += 1;
    }
    assert_eq!(compared, 1024);
    std::fs::write(output.join("scheduler-numeric-public-comparison.json"),serde_json::to_vec_pretty(&json!({"cases":compared,"inputs":inputs,"phaseSnapshots":snapshots,"nanStateObservations":nans,"differences":0,"productionPublicPlaybackCompared":true,"scope":"Public live-ordinal recursive Scheduler fade control and Framework adapter through full Staged Time/Prepare/Numeric/compaction. Exact ordered live Scheduler/zero-Item Timeline clocks, flags, cached alpha/fade, masks/gates/callback activity, occupancy and consumed factory totals match original native pool before each input and after Numeric. Initial cached Scheduler alpha and update gates controlled. Finite floats/infinities bit-exact; NaN classified without payload/sign. No full Document constructor/global-alpha adjustment, Binder/Emitter resource factories, live host or GPU."})).unwrap()).unwrap();
}

#[test]
#[ignore = "CPU: requires scripts/probe-document-rest.py output from exact installed client"]
fn compare_original_document_rest_manager_with_actual_playback() {
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("document-rest-client-probe.json")).unwrap(),
    )
    .unwrap();
    let cases = original["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 768);
    let mut compared = 0;
    let mut inputs = 0;
    for case in cases {
        // Host suspension/freeze, parameter provider and queued manager
        // trigger modes execute in the probe but are not this playback API.
        if case["requested"] == true
            || case["maskMode"] != 0
            || case["provider"] == true
            || case["suspended"] == true
            || case["frozen"] == true
        {
            continue;
        }
        let mut file = rest_fixture(if case["negativeZero"] == true {
            -0.0
        } else {
            2.0
        });
        file.timelines[0].items[0].binder_index = case["binder"].as_i64().unwrap() as i32;
        let mut playback = shared_trigger_playback(&file);
        playback
            .state
            .as_mut()
            .unwrap()
            .advance(&playback.runtime, 7.0)
            .unwrap();
        if case["requestInTime"] == true {
            assert!(playback.trigger_document(0, 1).unwrap());
        }
        let events = case["events"].as_array().unwrap();
        let times = events
            .iter()
            .filter(|event| event["kind"] == "time")
            .collect::<Vec<_>>();
        assert_eq!(times.len(), 3);
        for (input, time) in times.iter().enumerate() {
            playback
                .state
                .as_mut()
                .unwrap()
                .advance(
                    &playback.runtime,
                    if case["zeroDelta"] == true { 0.0 } else { 1.5 },
                )
                .unwrap();
            let state = playback.state.as_ref().unwrap();
            assert_eq!(
                state.elapsed_frames.to_bits(),
                time["age"].as_u64().unwrap() as u32
            );
            assert_eq!(
                state.document_generation,
                time["generation"].as_u64().unwrap()
            );
            assert_eq!(
                state.document_reset_pending,
                input == 0 && case["requestInTime"] == true
            );
            inputs += 1;
        }
        let state = playback.state.as_ref().unwrap();
        assert_eq!(
            state.document_generation,
            case["final"]["generation"].as_u64().unwrap()
        );
        assert_eq!(
            state.elapsed_frames.to_bits(),
            case["final"]["age"].as_u64().unwrap() as u32
        );
        assert_eq!(
            state.document_reset_pending,
            case["final"]["requested"].as_bool().unwrap()
        );
        compared += 1;
    }
    assert_eq!((compared, inputs), (24, 72));
    std::fs::write(output.join("document-rest-comparison.json"), serde_json::to_string_pretty(&json!({
        "originalManagerCases": cases.len(), "actualPlaybackCases": compared, "actualPlaybackInputs": inputs,
        "differences": 0,
        "scope": "Original REST Clip factory and manager worker with controlled TLS/pool/locks, Document ctor/dtor/Time and trigger callbacks. 768 original cases cover preexisting request, request in Time hook, negative zero/positive Float0, ignored Item Binder -1/0/127, trigger mode, provider copy, host suspension/freeze and zero delta; those host controls are not claimed implemented. 24 matching live StagedPlayback cases/72 inputs compare Document generation, local age and pending request through an actual external REST Item and subsequent replacement. Time hook's request models next-input timing, not full original Prepare traversal. Eight ordinary regressions cover no Clip allocation, zero input, coalescing, stale external/unlock destruction, Framework/RNG/identity continuity, END then REST, deletion of later END, repeated replacement and current host birth caches. Full Document construction/destruction/manager host, selected-Item REST, independent Clip Binder, complete factory/RNG/global/provider/GPU/client pixels not validated."
    })).unwrap()).unwrap();
}

fn ullp_fixture(all: bool) -> AvfxFile {
    let mut file = kill_fixture(4, 3, true, false);
    file.timelines[0].clips[0].clip_type = Some(AvfxTimelineClipType::UnlockLoopPoint);
    file.timelines[0].clips[0].raw_floats =
        Some([if all { -0.0 } else { f32::NAN }, 0.0, 0.0, 0.0]);
    file.timelines[0].items[0].start_time = 2;
    file.timelines[1].loop_start = 0;
    file.timelines[1].loop_end = 3;
    file.timelines[1].items[0].end_time = 100;
    file.emitters[0].loop_start = 0;
    file.emitters[0].loop_end = 3;
    file.particles[0].loop_start = 0;
    file.particles[0].loop_end = 3;
    file
}

#[test]
fn ullp_unlocks_existing_timeline_emitter_particle_and_retires_only_clip() {
    for all in [false, true] {
        let file = ullp_fixture(all);
        let mut value = shared_trigger_playback(&file);
        for delta in [0.0, 2.0, 2.0] {
            value
                .state
                .as_mut()
                .unwrap()
                .advance(&value.runtime, delta)
                .unwrap();
        }
        let state = value.state.as_ref().unwrap();
        let target = state
            .timeline_parents
            .iter()
            .find(|p| p.scheduler_identity == (0, -1))
            .unwrap();
        let timeline = target.child.unwrap();
        assert_eq!(timeline.clock.local_age, 4.0);
        assert_eq!(timeline.loop_generation(), 0);
        assert_eq!(timeline.raw_flags() & 0x80c00000, 0x00800000);
        let nodes = state.instances.common_tree_states(0);
        assert_eq!(nodes.len(), 2);
        assert!(
            nodes
                .iter()
                .all(|n| n.age == 4.0 && n.flags & 0x80c00000 == 0x00800000)
        );
        assert!(!state.document_ended);
        assert!(
            state
                .timeline_parents
                .iter()
                .find(|p| p.scheduler_identity == (1, -1))
                .unwrap()
                .clips
                .is_empty()
        );
    }
}

#[test]
fn ullp_scheduler_unlock_reaches_future_timeline_and_new_emitter_descendants() {
    let mut file = ullp_fixture(true);
    file.schedulers[0].triggers[3].timeline_index = 1;
    let mut value = shared_trigger_playback(&file);
    for delta in [0.0, 2.0] {
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, delta)
            .unwrap();
    }
    assert!(value.trigger_document(0, 4).unwrap());
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 0.0)
        .unwrap();
    let state = value.state.as_ref().unwrap();
    let (parent_index, parent) = state
        .timeline_parents
        .iter()
        .enumerate()
        .find(|(_, p)| p.scheduler_identity == (-1, 3))
        .unwrap();
    assert_eq!(parent.child.unwrap().raw_flags() & 0x80c00000, 0x00800000);
    let (root, _) = state
        .roots
        .iter()
        .enumerate()
        .find(|(_, r)| r.timeline_parent.is_some_and(|(p, _)| p == parent_index))
        .unwrap();
    let nodes = state.instances.common_tree_states(root);
    assert!(nodes.iter().all(|n| n.flags & 0x80c00000 == 0x00800000));
}

#[test]
fn ullp_delayed_point_attachment_unlocks_preconstructed_particle_descendants() {
    let mut file = ullp_fixture(true);
    file.binders = binder_factory_fixture(true, 50, 3, 100).binders;
    let mut outer = file.binders[0].clone();
    outer.properties_start.as_mut().unwrap().generate_delay = 0;
    file.binders.push(outer);
    file.timelines[1].binder_index = 1;
    file.timelines[1].items[0].binder_index = 0;
    let mut value = shared_trigger_playback(&file);
    for delta in [0.0, 2.0] {
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, delta)
            .unwrap();
    }
    assert_eq!(value.state.as_ref().unwrap().instances.root_id(0), None);
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 1.0)
        .unwrap();
    let nodes = value
        .state
        .as_ref()
        .unwrap()
        .instances
        .common_tree_states(0);
    assert_eq!(nodes.len(), 2);
    assert!(nodes.iter().all(|n| n.flags & 0x80c00000 == 0x00800000));
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 3.0)
        .unwrap();
    let nodes = value
        .state
        .as_ref()
        .unwrap()
        .instances
        .common_tree_states(0);
    assert!(nodes.iter().all(|n| n.age == 3.0));
}

#[test]
fn authored_kill_then_fadi_replaces_selected_live_descendant_fade() {
    let mut file = kill_fixture(8, 3, true, false);
    let mut fade = file.timelines[0].clips[0].clone();
    fade.clip_type = Some(AvfxTimelineClipType::FadeIn);
    fade.raw_ints = Some([4, 1, 0, 0]);
    fade.raw_floats = Some([-1.0; 4]);
    file.timelines[0].clips.push(fade);
    let mut item = file.timelines[0].items[0].clone();
    item.start_time = 2;
    item.clip_index = 1;
    file.timelines[0].items.push(item);
    let mut value = shared_trigger_playback(&file);
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 0.0)
        .unwrap();
    let nodes = value
        .state
        .as_ref()
        .unwrap()
        .instances
        .common_tree_states(0);
    assert_eq!(nodes.len(), 2);
    assert!(nodes.iter().all(|n| n.flags & 0x40380000 == 0x40380000));
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 2.0)
        .unwrap();
    let state = value.state.as_ref().unwrap();
    let nodes = state.instances.common_tree_states(0);
    assert!(nodes.iter().all(|n| n.flags & 0x40380000 == 0x40080000));
    assert!(
        nodes
            .iter()
            .all(|n| n.numeric.fade.age == 2.0 && n.numeric.fade.duration == 4.0)
    );
    assert_eq!(nodes[0].numeric.alpha, 0.4);
    assert_eq!(nodes[1].numeric.alpha, 0.3);
    assert!(!state.document_ended);
}

#[test]
fn fadi_replaces_prior_fade_ignoring_float_parameters_and_item_life() {
    let file = fadi_fixture();
    let mut value = shared_trigger_playback(&file);
    let target = &mut value.state.as_mut().unwrap().timeline_parents[0];
    target.child.as_mut().unwrap().configure_fade(8, 2, true);
    for delta in [0.0, 2.0] {
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, delta)
            .unwrap();
    }
    let state = value.state.as_ref().unwrap();
    let target = state
        .timeline_parents
        .iter()
        .find(|p| p.scheduler_identity == (0, -1))
        .unwrap();
    assert_eq!(target.child.unwrap().raw_flags() & 0x40380000, 0x40080000);
    let nodes = state.instances.common_tree_states(0);
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].numeric.alpha, 0.4);
    assert_eq!(nodes[1].numeric.alpha, 0.3);
    let controller = state
        .timeline_parents
        .iter()
        .find(|p| p.scheduler_identity == (1, -1))
        .unwrap();
    assert_eq!(controller.clips[0].lifecycle.clock.nominal_life, 0.0);
    assert!(!controller.clips[0].end_document_on_retire);
    value
        .state
        .as_mut()
        .unwrap()
        .advance(&value.runtime, 2.0)
        .unwrap();
    let state = value.state.as_ref().unwrap();
    assert!(!state.document_ended);
    let nodes = state.instances.common_tree_states(0);
    assert_eq!(nodes[0].numeric.alpha, 1.05);
    assert_eq!(nodes[1].numeric.alpha, 0.725);
    assert!(nodes.iter().all(|n| n.flags & 0x40000 == 0));
}

#[test]
fn fadi_resumes_mode_three_dispatch_in_actual_owner_order() {
    for controller_first in [false, true] {
        let file = fadi_fixture();
        let mut value = shared_trigger_playback(&file);
        for parent in &mut value.state.as_mut().unwrap().timeline_parents {
            if parent.scheduler_identity == (0, -1) {
                parent.child.as_mut().unwrap().configure_fade(8, 3, true);
            }
            parent.prepare_order =
                usize::from((parent.scheduler_identity.0 == 1) != controller_first);
        }
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 0.0)
            .unwrap();
        assert_eq!(state_root_count(&value), 0);
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 2.0)
            .unwrap();
        assert_eq!(state_root_count(&value), usize::from(controller_first));
        value
            .state
            .as_mut()
            .unwrap()
            .advance(&value.runtime, 0.0)
            .unwrap();
        let state = value.state.as_ref().unwrap();
        let nodes = state.instances.common_tree_states(0);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].flags & 0x40380000, 0x40080000);
        assert_eq!(
            nodes[1].flags & 0x40380000,
            0,
            "initialized descendant predates parent attachment inheritance"
        );
        assert!(!state.document_ended);
    }
}

fn state_root_count(value: &VfxPlayback) -> usize {
    value.state.as_ref().unwrap().roots.len()
}

#[test]
#[ignore = "CPU: original owned KILL tree versus actual staged playback"]
fn compare_original_owned_kill_trees() {
    compare_original_owned_control_trees("owned-kill", AvfxTimelineClipType::Kill, 192);
}

#[test]
#[ignore = "CPU: original owned FADI tree versus actual staged playback"]
fn compare_original_owned_fadi_trees() {
    compare_original_owned_control_trees("owned-fadi", AvfxTimelineClipType::FadeIn, 144);
}

#[test]
#[ignore = "CPU: original owned ULLP tree versus actual staged playback"]
fn compare_original_owned_ullp_trees() {
    compare_original_owned_control_trees("owned-ullp", AvfxTimelineClipType::UnlockLoopPoint, 48);
}

fn compare_original_owned_control_trees(
    prefix: &str,
    clip_type: AvfxTimelineClipType,
    expected_cases: usize,
) {
    let fadi = clip_type == AvfxTimelineClipType::FadeIn;
    let ullp = clip_type == AvfxTimelineClipType::UnlockLoopPoint;
    let flag_mask = if ullp { 0xfffc0000 } else { 0x7f3c0000 };
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: serde_json::Value = serde_json::from_slice(
        &std::fs::read(directory.join(format!("{prefix}-client-probe.json"))).unwrap(),
    )
    .unwrap();
    let mut finite = 0usize;
    let mut nan = 0usize;
    let cases = original["cases"].as_array().unwrap();
    assert_eq!(cases.len(), expected_cases);
    let mut inputs = 0;
    for (case_index, case) in cases.iter().enumerate() {
        let duration = case["duration"].as_i64().unwrap() as i32;
        let mode = case["mode"].as_u64().unwrap() as u32;
        let flag = case["flag"].as_bool().unwrap();
        let end = case["end"].as_bool().unwrap();
        let first = case["targetFirst"].as_bool().unwrap();
        let triggered = case["triggered"].as_bool().unwrap();
        let own = case["selfTarget"].as_bool().unwrap();
        let mut file = trigger_fixture(
            clip_type,
            [
                duration,
                if triggered { -4 } else { 1 },
                if own { 2 } else { 0 },
                0,
            ],
            0,
        );
        file.timelines[0].clips[0].raw_floats = Some([
            if end { -1.0 } else { 0.0 },
            if mode == 2 { -1.0 } else { 0.0 },
            if flag { -1.0 } else { 0.0 },
            0.0,
        ]);
        file.timelines[0].items[0].end_time = 100;
        if fadi || ullp {
            file.timelines[0].items[0].start_time = 2;
        }
        file.timelines[1].items.push(AvfxTimelineItem {
            enabled: true,
            start_time: 100,
            end_time: 100,
            binder_index: -1,
            effector_index: -1,
            emitter_index: -1,
            clip_index: -1,
            platform: 0,
        });
        if ullp {
            file.timelines[0].clips[0].raw_floats = Some([
                f32::from_bits(case["allBits"].as_u64().unwrap() as u32),
                0.0,
                0.0,
                0.0,
            ]);
            file.timelines[1].loop_start = 0;
            file.timelines[1].loop_end = 3;
            file.timelines[1].items[0].end_time = 100;
            file.emitters[0].loop_start = 0;
            file.emitters[0].loop_end = 3;
            file.particles[0].loop_start = 0;
            file.particles[0].loop_end = 3;
        }
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.emitters[0].particle_items[0].create_time = 1;
        file.emitters[0].color.alpha = Some(curve(&[(0, 0.8), (16, 2.8)]));
        file.particles[0].color.alpha = Some(curve(&[(0, 0.6), (16, 1.6)]));
        let ordinary_target = AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 1,
        };
        // Ordinary identity 0 is the target, identity 1 is the controller.
        file.schedulers[0].items = vec![
            ordinary_target.clone(),
            AvfxSchedulerItem {
                enabled: true,
                start_time: 0,
                timeline_index: 0,
            },
        ];
        if triggered {
            file.schedulers[0].items[0].enabled = false;
            file.schedulers[0].triggers[3].timeline_index = 1;
        }
        let mut playback = shared_trigger_playback(&file);
        if triggered {
            assert!(playback.trigger_document(0, 4).unwrap());
        }
        // Controlled constructor registration order, independently varied
        // from the stored ordinary Item/trigger identities.
        for parent in &mut playback.state.as_mut().unwrap().timeline_parents {
            let target = parent.scheduler_identity
                == (
                    if triggered { -1 } else { 0 },
                    if triggered { 3 } else { -1 },
                );
            parent.prepare_order = usize::from(target != first);
            if target && ullp && case["initialUnlocked"].as_bool().unwrap() {
                parent.child.as_mut().unwrap().unlock_loop_point();
            }
            if target && fadi {
                let mode = case["initialMode"].as_u64().unwrap() as u32;
                if mode != 0 {
                    parent.child.as_mut().unwrap().configure_fade(
                        8,
                        mode,
                        case["initialFlag"].as_bool().unwrap(),
                    );
                }
            }
        }
        for (step_index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let delta = f32::from_bits(step["delta"].as_u64().unwrap() as u32);
            // Original probe supplies manager deltas, after Framework quantization.
            playback
                .state
                .as_mut()
                .unwrap()
                .advance(&playback.runtime, delta)
                .unwrap();
            let state = playback.state.as_ref().unwrap();
            assert_eq!(
                state.document_ended,
                step["ended"].as_bool().unwrap(),
                "case={case_index},step={step_index}"
            );
            if ullp {
                assert_eq!(
                    state.scheduler_unlocked.contains(&0),
                    step["schedulerUnlocked"].as_bool().unwrap(),
                    "case={case_index},step={step_index}"
                );
            }
            let target = state.timeline_parents.iter().find(|parent| {
                parent.scheduler_identity
                    == (
                        if triggered { -1 } else { 0 },
                        if triggered { 3 } else { -1 },
                    )
            });
            let controller = state
                .timeline_parents
                .iter()
                .find(|parent| parent.scheduler_identity == (1, -1));
            let root = state.roots.iter().enumerate().find(|(_, root)| {
                root.timeline_parent.is_some_and(|(parent, _)| {
                    target
                        .is_some_and(|target| std::ptr::eq(&state.timeline_parents[parent], target))
                })
            });
            let tree = root.map_or_else(Vec::new, |(index, _)| {
                state.instances.common_tree_states(index)
            });
            for (index, expected) in step["states"].as_array().unwrap().iter().enumerate() {
                let timeline = match index {
                    0 => target.and_then(|p| p.child),
                    1 => controller.and_then(|p| p.child),
                    _ => None,
                };
                let clip = (index == 4)
                    .then(|| controller.and_then(|p| p.clips.first()))
                    .flatten();
                let node = if index == 2 {
                    tree.first()
                } else if index == 3 {
                    tree.get(1)
                } else {
                    None
                };
                let registered = timeline.is_some() || clip.is_some() || node.is_some();
                assert_eq!(
                    registered,
                    expected["registered"].as_bool().unwrap(),
                    "case={case_index},step={step_index},node={index},expected={expected}"
                );
                if !registered {
                    continue;
                }
                let (flags, children, numeric, delta, age, total, previous) =
                    if let Some(t) = timeline {
                        (
                            t.raw_flags(),
                            usize::from(t.registered_children()),
                            t.numeric,
                            t.scaled_delta,
                            t.clock.local_age,
                            t.clock.total_age,
                            Some(t.clock.previous_age),
                        )
                    } else if let Some(c) = clip {
                        let t = c.lifecycle;
                        (
                            t.raw_flags(),
                            usize::from(t.registered_children()),
                            t.numeric,
                            t.scaled_delta,
                            t.clock.local_age,
                            t.clock.total_age,
                            Some(t.clock.previous_age),
                        )
                    } else {
                        let n = node.unwrap();
                        (
                            n.flags, n.children, n.numeric, n.delta, n.age, n.total, None,
                        )
                    };
                assert_eq!(
                    flags & flag_mask,
                    expected["flags"].as_u64().unwrap() as u32,
                    "case={case_index},step={step_index},node={index}"
                );
                assert_eq!(
                    children,
                    expected["children"].as_u64().unwrap() as usize,
                    "case={case_index},step={step_index},node={index}"
                );
                let mut compare = |value: f32, key: &str| {
                    let bits = expected[key].as_u64().unwrap() as u32;
                    if f32::from_bits(bits).is_nan() {
                        assert!(value.is_nan());
                        nan += 1
                    } else {
                        assert_eq!(
                            value.to_bits(),
                            bits,
                            "case={case_index},step={step_index},node={index},key={key},actual={value},expected={}",
                            f32::from_bits(bits)
                        );
                        finite += 1
                    }
                };
                compare(numeric.alpha, "alpha");
                compare(numeric.fade.duration, "duration");
                compare(numeric.fade.age, "fadeAge");
                compare(delta, "delta");
                compare(age, "age");
                compare(total, "total");
                if let Some(previous) = previous {
                    compare(previous, "previous")
                }
            }
            inputs += 1;
        }
    }
    std::fs::write(directory.join(format!("{prefix}-comparison.json")),serde_json::to_vec_pretty(&serde_json::json!({"cases":cases.len(),"inputs":inputs,"finiteBitComparisons":finite,"nanClassifications":nan,"differences":0,"control":format!("{clip_type:?}"),"scope":"Actual StagedPlayback owner Time/Prepare/Numeric, raw KILL/FADI/ULLP parameters, ordinary Item and trigger-slot identity, registration order, cached alpha/fade/clocks, loop/unlock flags (ULLP mask) and collection versus original Common, selected KILL +08/+10, FADI +08 or ULLP +08/Common/Scheduler unlock and selectors. Constructor registration order, Timeline dispatch/factories, properties and transforms controlled; manager deltas supplied after Framework quantization, global +18 disabled. No complete original emitter factories, RNG, Clip Binder, live host or GPU/client pixels."})).unwrap()).unwrap();
}

#[test]
fn end_retires_outer_and_item_binders_and_collects_each_owned_level() {
    let mut file = trigger_fixture(AvfxTimelineClipType::End, [0; 4], 3);
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.binders = binder_factory_fixture(true, -1, 0, 12).binders;
    file.timelines[1].binder_index = 0;
    file.timelines[1].items[0].binder_index = 0;
    file.schedulers[0].items.insert(
        0,
        AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 1,
        },
    );
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 0.0);
    assert_eq!(quads(&value).len(), 1);
    step(&mut value, 3.0);
    let state = value.state.as_ref().unwrap();
    assert!(
        state.timeline_parents[0]
            .point
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .retired()
    );
    assert!(
        state.roots[0]
            .point_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .retired()
    );
    assert!(quads(&value).is_empty());
    for _ in 0..5 {
        step(&mut value, 0.0);
    }
    let state = value.state.as_ref().unwrap();
    assert!(state.roots.is_empty());
    assert!(state.timeline_parents.is_empty());
    assert_eq!(value.fallback_reason(), None);
}

#[test]
fn end_clip_retires_the_document_tree_and_rejects_same_prepare_births() {
    let mut file = trigger_fixture(AvfxTimelineClipType::End, [0; 4], 2);
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.schedulers[0].items.insert(
        0,
        AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 1,
        },
    );
    // This Item is due after END in the same dispatch, and this Scheduler
    // factory is due after its owner was retired. Neither may attach.
    let mut later_item = file.timelines[1].items[0].clone();
    later_item.start_time = 2;
    file.timelines[0].items.push(later_item);
    file.schedulers[0].items.push(AvfxSchedulerItem {
        enabled: true,
        start_time: 2,
        timeline_index: 1,
    });
    file.schedulers[0].triggers[0].timeline_index = 1;
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 0.0);
    assert_eq!(quads(&value).len(), 1);
    let old_id = value.state.as_ref().unwrap().instances.root_id(0).unwrap();
    step(&mut value, 2.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 1);
    assert_eq!(state.instances.root_id(0), Some(old_id));
    assert!(quads(&value).is_empty());
    assert!(
        state
            .timeline_parents
            .iter()
            .filter_map(|p| p.child)
            .all(|p| p.retired())
    );
    // END freezes local ages; it does not clamp to nominal life or erase
    // ownership. Empty descendants disappear on subsequent Time passes.
    near(
        state.timeline_parents[1].child.unwrap().clock.local_age,
        2.0,
    );
    step(&mut value, 0.0);
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
    step(&mut value, 0.0);
    assert!(value.state.as_ref().unwrap().roots.is_empty());
    step(&mut value, 0.0);
    assert!(value.state.as_ref().unwrap().timeline_parents.is_empty());
    assert!(!value.trigger_document(0, 1).unwrap());
    value.reset();
    step(&mut value, 0.0);
    assert_eq!(quads(&value).len(), 1);
}

#[test]
fn external_document_trigger_attaches_now_and_receives_next_time_before_prepare() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [3, 0, 0, 0], 5);
    file.timelines[0].items.clear();
    file.timelines[0].clips.clear();
    // This fixture exercises external targets alone. An enabled ordinary
    // empty Timeline is still a native object and has its own lifetime.
    file.schedulers[0].items.clear();
    file.timelines[1].binder_index = 127; // Native trigger bypasses BnNo.
    file.timelines[1].items[0].start_time = 2;
    file.schedulers[0].triggers[3] = AvfxSchedulerItem {
        enabled: false,
        start_time: 99,
        timeline_index: 1,
    };
    let mut value = shared_trigger_playback(&file);
    let seconds = value.seconds;
    let input = value.state.as_ref().unwrap().instances.input_update();
    assert!(value.trigger_document(0, 4).unwrap());
    let state = value.state.as_ref().unwrap();
    assert_eq!(value.seconds, seconds);
    assert_eq!(state.instances.input_update(), input);
    assert_eq!(state.timeline_parents.len(), 1);
    near(
        state.timeline_parents[0].child.unwrap().clock.local_age,
        0.0,
    );
    assert!(state.roots.is_empty());
    assert!(quads(&value).is_empty());
    step(&mut value, 3.0);
    assert_eq!(value.fallback_reason(), None);
    let state = value.state.as_ref().unwrap();
    near(
        state.timeline_parents[0].child.unwrap().clock.local_age,
        3.0,
    );
    assert_eq!(state.roots.len(), 1);
    near(
        state
            .instances
            .particles(0)
            .next()
            .unwrap()
            .emitter_curve_age,
        1.0,
    );
    assert_eq!(quads(&value).len(), 1);
    // A later external call starts at zero despite Document elapsed time.
    assert!(value.trigger_document(0, 4).unwrap());
    let state = value.state.as_ref().unwrap();
    near(
        state
            .timeline_parents
            .last()
            .unwrap()
            .child
            .unwrap()
            .clock
            .local_age,
        0.0,
    );
    value.reset();
    assert!(value.state.as_ref().unwrap().timeline_parents.is_empty());
}

#[test]
fn external_document_trigger_invalid_target_and_unsupported_clip_are_atomic() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [1, 0, 0, 0], 5);
    file.timelines[0].items.clear();
    file.timelines[0].clips.clear();
    file.schedulers[0].triggers[1].timeline_index = 100;
    file.schedulers[0].triggers[2].timeline_index = 0;
    file.timelines[0].items.push(AvfxTimelineItem {
        enabled: false,
        start_time: 0,
        end_time: 1,
        binder_index: -1,
        emitter_index: -1,
        effector_index: -1,
        clip_index: 0,
        platform: 0,
    });
    file.timelines[0].clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::Kill),
        ..Default::default()
    });
    // The disabled Item is harmless at startup; activate it on the
    // trigger-only target copy to exercise complete preflight rejection.
    let mut unsupported = file.timelines[0].clone();
    unsupported.items[0].enabled = true;
    file.timelines.push(unsupported);
    file.schedulers[0].triggers[2].timeline_index = 2;
    let mut value = shared_trigger_playback(&file);
    let before = quads(&value);
    let parent_count = value.state.as_ref().unwrap().timeline_parents.len();
    let input = value.state.as_ref().unwrap().instances.input_update();
    for (scheduler, number) in [(-1, 1), (100, 1), (0, -1), (0, 1)] {
        assert!(!value.trigger_document(scheduler, number).unwrap());
    }
    for number in [0, 2, 3, 13] {
        assert!(value.trigger_document(0, number).is_err());
    }
    let state = value.state.as_ref().unwrap();
    assert_eq!(quads(&value), before);
    assert_eq!(state.timeline_parents.len(), parent_count);
    assert_eq!(state.instances.input_update(), input);
    assert_eq!(state.external_trigger_serial, 0);
    assert_eq!(value.seconds, 0.0);
    assert_eq!(value.fallback_reason(), None);
}

#[test]
fn external_document_trigger_keeps_mixed_scheduler_prepare_order() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [1, 0, 0, 0], 5);
    let normal = file.timelines[1].clone();
    file.timelines = vec![normal.clone(), normal.clone(), normal];
    for index in 0..3 {
        file.timelines[index].items[0].emitter_index = index as i32;
    }
    let emitter = file.emitters[0].clone();
    file.emitters = vec![emitter.clone(), emitter.clone(), emitter];
    let particle = file.particles[0].clone();
    file.particles = vec![particle.clone(), particle.clone(), particle];
    for index in 0..3 {
        file.emitters[index].create_interval = curve(&[(0, 1.0)]);
        file.emitters[index].particle_items[0].target_index = index as i32;
        file.particles[index].life.value = 100.0;
    }
    file.schedulers[0].triggers[0].timeline_index = 2;
    let mut second = file.schedulers[0].clone();
    second.items[0].timeline_index = 1;
    file.schedulers.push(second);
    let mut value = shared_trigger_playback(&file);
    assert!(value.trigger_document(0, 1).unwrap());
    step(&mut value, 1.0);
    assert_eq!(value.fallback_reason(), None);
    let state = value.state.as_ref().unwrap();
    let latest = |definition| {
        let root = state
            .roots
            .iter()
            .position(|root| root.index == definition)
            .unwrap();
        state
            .instances
            .particles(root)
            .map(|particle| particle.id)
            .max()
            .unwrap()
    };
    assert!(latest(0) < latest(2));
    assert!(latest(2) < latest(1));
}

#[test]
fn external_document_trigger_reclaims_finished_targets_and_enforces_live_capacity() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [0, 0, 0, 0], 5);
    file.timelines[0].items.clear();
    file.timelines[0].clips.clear();
    // This fixture exercises external targets alone. An enabled ordinary
    // empty Timeline is still a native object and has its own lifetime.
    file.schedulers[0].items.clear();
    file.timelines[1].items[0].end_time = 1;
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 1.0,
        ..Default::default()
    };
    file.schedulers[0].triggers[0].timeline_index = 1;
    let mut value = shared_trigger_playback(&file);
    for _ in 0..300 {
        assert!(value.trigger_document(0, 1).unwrap());
        step(&mut value, 1.0);
        step(&mut value, 4.0);
        // Common unlinks an empty retired child in the following Time,
        // after emitter/particle removal has updated child registration.
        for _ in 0..3 {
            step(&mut value, 0.0);
        }
        assert!(quads(&value).is_empty());
        assert!(value.state.as_ref().unwrap().timeline_parents.is_empty());
    }
    // Undispatched live targets occupy slots; rejecting another call
    // must not erase them or switch ordinary playback into fallback.
    for _ in 0..256 {
        assert!(value.trigger_document(0, 1).unwrap());
    }
    let input = value.state.as_ref().unwrap().instances.input_update();
    assert!(
        value
            .trigger_document(0, 1)
            .unwrap_err()
            .contains("parent limit")
    );
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 256);
    assert_eq!(state.external_trigger_serial, 556);
    assert_eq!(state.instances.input_update(), input);
    assert_eq!(value.fallback_reason(), None);
    value.reset();
    assert!(value.state.as_ref().unwrap().timeline_parents.is_empty());
}

#[test]
fn shared_trigger_target_prepares_in_birth_input_but_does_not_receive_its_time() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [3, 0, 0, 0], 5);
    file.schedulers[0].triggers[3] = AvfxSchedulerItem {
        enabled: false,
        start_time: 99,
        timeline_index: 1,
    };
    file.timelines[1].items[0].binder_index = 0;
    file.binders = binder_factory_fixture(true, -1, 0, 12).binders;
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 100.0,
        ..Default::default()
    };
    let mut value = shared_trigger_playback(&file);
    assert!(quads(&value).is_empty());
    assert!(value.state.as_ref().unwrap().roots.is_empty());
    step(&mut value, 4.0);
    assert!(quads(&value).is_empty());
    step(&mut value, 2.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 1);
    let point = state.roots[0].point_binder.as_ref().unwrap();
    near(point.instance.lifecycle.clock.local_age, 0.0);
    assert_eq!(point.prepared_input, Some(state.instances.input_update()));
    assert_eq!(quads(&value).len(), 1);
    near(quads(&value)[0].position[0], 10.0);
    value
        .advance_with(
            1.0 / 30.0,
            VfxFrameInputs::default().targets(&point_targets(20.0)),
        )
        .unwrap();
    assert_eq!(value.fallback_reason(), None);
    near(
        value.state.as_ref().unwrap().roots[0]
            .point_binder
            .as_ref()
            .unwrap()
            .instance
            .lifecycle
            .clock
            .local_age,
        1.0,
    );
    // A finite delayed Item belongs to the new Timeline clock, not the
    // source's overshoot or authored trigger-map start.
    file.timelines[1].items[0].start_time = 3;
    let mut delayed = shared_trigger_playback(&file);
    step(&mut delayed, 6.0);
    assert!(delayed.state.as_ref().unwrap().roots.is_empty());
    step(&mut delayed, 2.0);
    assert!(quads(&delayed).is_empty());
    step(&mut delayed, 2.0);
    let point = delayed.state.as_ref().unwrap().roots[0]
        .point_binder
        .as_ref()
        .unwrap();
    near(point.instance.lifecycle.clock.local_age, 1.0);
    assert_eq!(quads(&delayed).len(), 1);
    near(quads(&delayed)[0].position[0], 11.0);
}

#[test]
fn shared_trigger_appends_after_scheduler_siblings_before_next_scheduler() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [1, 0, 0, 0], 0);
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    for index in 1..3 {
        let mut emitter = file.emitters[0].clone();
        emitter.position.x = Some(curve(&[(0, index as f32 * 100.0)]));
        file.emitters.push(emitter);
        let mut timeline = file.timelines[1].clone();
        timeline.items[0].emitter_index = index;
        file.timelines.push(timeline);
    }
    file.schedulers[0].triggers[1].timeline_index = 1;
    file.schedulers[0].items.push(AvfxSchedulerItem {
        enabled: true,
        start_time: 0,
        timeline_index: 2,
    });
    file.schedulers.push(AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 3,
        }],
        ..Default::default()
    });
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 0.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(
        state
            .roots
            .iter()
            .map(|root| root.index)
            .collect::<Vec<_>>(),
        [1, 0, 2]
    );
    assert_eq!(
        (0..3)
            .map(|i| state.instances.root_id(i).unwrap())
            .collect::<Vec<_>>(),
        [0, 2, 4]
    );
    assert_eq!(
        quads(&value)
            .iter()
            .map(|quad| quad.position[0])
            .collect::<Vec<_>>(),
        [100.0, 0.0, 200.0]
    );
}

#[test]
fn shared_trigger_point_delay_uses_child_clock_and_target_uses_scheduler_source() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [1, 0, 0, 0], 2);
    file.binders = binder_factory_fixture(true, -1, 3, 12).binders;
    file.timelines[0].binder_index = 0;
    file.schedulers[0].triggers[1].timeline_index = 1;
    // The trigger factory bypasses the ordinary Timeline Binder factory.
    file.timelines[1].binder_index = 1;
    file.binders.push(AvfxBinder {
        binder_type: 7,
        ..Default::default()
    });
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 4.0); // Point initializes child at age 1 after GenD.
    assert!(quads(&value).is_empty());
    step(&mut value, 1.0);
    assert_eq!(quads(&value).len(), 1);
    near(quads(&value)[0].position[0], 0.0);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.timeline_parents.len(), 2);
    assert_eq!(state.timeline_parents[1].binder_index, None);
    assert!(state.roots[0].point_binder.is_none());
    near(
        state.timeline_parents[1].child.unwrap().clock.local_age,
        0.0,
    );
}

#[test]
fn shared_trigger_loop_rearms_clips_and_reclaims_completed_target_timelines() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [1, 0, 0, 0], 0);
    file.timelines[0].loop_end = 2;
    file.timelines[1].items[0].end_time = 1;
    file.schedulers[0].triggers[1].timeline_index = 1;
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 1.0,
        ..Default::default()
    };
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 0.0);
    for _ in 0..600 {
        step(&mut value, 1.0);
        let state = value.state.as_ref().unwrap();
        assert!(state.roots.len() <= 2);
        assert!(state.timeline_parents.len() <= 4);
        assert!(
            state
                .timeline_parents
                .iter()
                .map(|parent| parent.clips.len())
                .sum::<usize>()
                <= 2
        );
    }
    assert_eq!(
        value.state.as_ref().unwrap().timeline_parents[0]
            .child
            .unwrap()
            .loop_generation(),
        300
    );
}

#[test]
fn shared_trigger_infinite_clip_keeps_its_parent_registered_without_binder_retirement() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [1, 0, 0, 0], 0);
    file.timelines[0].items[0].end_time = -1;
    let mut value = shared_trigger_playback(&file);
    step(&mut value, 0.0);
    step(&mut value, 10.0);
    let parent = &value.state.as_ref().unwrap().timeline_parents[0];
    assert!(parent.child.unwrap().retired());
    assert_eq!(parent.child.unwrap().registered_children(), 1);
    assert_eq!(parent.clips.len(), 1);
    assert!(!parent.clips[0].lifecycle.retired());
    near(parent.clips[0].lifecycle.clock.local_age, 10.0);
    step(&mut value, 10.0);
    assert_eq!(value.state.as_ref().unwrap().timeline_parents.len(), 1);
}

#[test]
fn shared_trigger_chain_joins_same_prepare_and_recursive_cycle_falls_back() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [1, 0, 0, 0], 0);
    let mut middle = file.timelines[0].clone();
    middle.clips[0].raw_ints = Some([2, 0, 0, 0]);
    file.timelines[1] = middle;
    file.timelines.push(fixture().timelines.remove(0));
    file.schedulers[0].triggers[1].timeline_index = 1;
    file.schedulers[0].triggers[2].timeline_index = 2;
    let mut value = shared_trigger_playback(&file);
    assert!(quads(&value).is_empty());
    step(&mut value, 0.0);
    assert_eq!(quads(&value).len(), 1);
    assert_eq!(value.state.as_ref().unwrap().timeline_parents.len(), 3);
    file.schedulers[0].triggers[2].timeline_index = 0;
    let mut cycle = shared_trigger_playback(&file);
    cycle.advance(0.0).unwrap();
    assert!(matches!(
        cycle.fallback_reason(),
        Some(
            "staged playback: Timeline trigger recursion limit"
                | "staged playback: Timeline parent limit"
        )
    ));
}

#[test]
fn staged_trigger_clips_spawn_visible_scheduler_targets() {
    for (clip_type, ints, slots) in [
        (AvfxTimelineClipType::Trigger, [11, 0, 0, 0], vec![11]),
        (
            AvfxTimelineClipType::RandomTrigger,
            [8, 10, 0, 0],
            vec![8, 9, 10],
        ),
    ] {
        let mut file = fixture();
        let target = file.timelines[0].clone();
        file.timelines[0].items[0].emitter_index = -1;
        file.timelines[0].items[0].clip_index = 0;
        file.timelines[0].items[0].end_time = 1;
        file.timelines[0].clips.push(AvfxTimelineClip {
            clip_type: Some(clip_type),
            raw_ints: Some(ints),
            ..Default::default()
        });
        file.timelines.push(target);
        let mut triggers = vec![
            AvfxSchedulerItem {
                enabled: false,
                start_time: 0,
                timeline_index: -1,
            };
            12
        ];
        for slot in slots {
            triggers[slot] = AvfxSchedulerItem {
                enabled: true,
                start_time: 99,
                timeline_index: 1,
            };
        }
        file.schedulers.push(AvfxScheduler {
            item_count: None,
            items: vec![AvfxSchedulerItem {
                enabled: true,
                start_time: 0,
                timeline_index: 0,
            }],
            triggers,
        });
        let value = VfxPlayback::new(VfxRuntime::new(&file));
        assert_eq!(value.fallback_reason(), None, "{clip_type:?}");
        assert_eq!(quads(&value).len(), 1, "{clip_type:?}");
        assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
    }
}

#[test]
fn staged_trigger_target_starts_after_source_update_without_inheriting_delta() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [3, 0, 0, 0], 5);
    file.schedulers[0].triggers[3] = AvfxSchedulerItem {
        enabled: true,
        start_time: 99,
        timeline_index: 1,
    };
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 100.0,
        ..Default::default()
    };

    let mut value = playback(&file);
    assert!(quads(&value).is_empty());
    step(&mut value, 4.0);
    assert!(quads(&value).is_empty());
    step(&mut value, 2.0);
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
    assert_eq!(quads(&value).len(), 1);
    near(
        value.state.as_ref().unwrap().instances.curve_ages(0).local,
        0.0,
    );
    step(&mut value, 1.0);
    near(
        value.state.as_ref().unwrap().instances.curve_ages(0).local,
        0.0,
    );
    step(&mut value, 1.0);
    near(
        value.state.as_ref().unwrap().instances.curve_ages(0).local,
        1.0,
    );

    file.timelines[1].items[0].start_time = 3;
    let mut delayed = playback(&file);
    step(&mut delayed, 6.0);
    assert_eq!(delayed.state.as_ref().unwrap().roots.len(), 1);
    assert!(quads(&delayed).is_empty());
    step(&mut delayed, 2.0);
    assert!(quads(&delayed).is_empty());
    step(&mut delayed, 2.0);
    assert_eq!(quads(&delayed).len(), 1);
    near(
        delayed
            .state
            .as_ref()
            .unwrap()
            .instances
            .curve_ages(0)
            .local,
        1.0,
    );
}

#[test]
fn staged_random_trigger_uses_one_shared_draw_for_an_inclusive_slot_range() {
    let mut file = trigger_fixture(AvfxTimelineClipType::RandomTrigger, [8, 10, 0, 0], 2);
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    for slot in 8..=10 {
        let mut target = file.timelines[1].clone();
        target.items[0].emitter_index = (slot - 8) as i32;
        if slot != 8 {
            file.timelines.push(target);
            let mut emitter = file.emitters[0].clone();
            emitter.position.x = Some(curve(&[(0, (slot - 8) as f32 * 100.0)]));
            file.emitters.push(emitter);
        }
        file.schedulers[0].triggers[slot] = AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: (slot - 7) as i32,
        };
    }

    for shared in [false, true] {
        for (state, expected_x) in [([1, 2, 3, 4], 0.0), ([0, 0, 0, 65_535], 200.0)] {
            let mut value = if shared {
                shared_trigger_playback(&file)
            } else {
                playback(&file)
            };
            value
                .state
                .as_mut()
                .unwrap()
                .client_random
                .replace(ClientXorShift128 { state });
            step(&mut value, 2.0);
            assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
            let emitted = quads(&value);
            assert_eq!(emitted.len(), 1);
            near(emitted[0].position[0], expected_x);
        }
    }
}

#[test]
fn explicit_client_snapshot_controls_random_trigger_in_both_dispatch_paths() {
    for shared in [false, true] {
        for (words, expected_x) in [([1, 2, 3, 4], 0.0), ([0, 0, 0, 65_535], 200.0)] {
            let mut file = trigger_fixture(AvfxTimelineClipType::RandomTrigger, [8, 10, 0, 0], 2);
            file.emitters[0].create_interval = curve(&[(0, 100.0)]);
            for slot in 8..=10 {
                let mut target = file.timelines[1].clone();
                target.items[0].emitter_index = (slot - 8) as i32;
                if slot != 8 {
                    file.timelines.push(target);
                    let mut emitter = file.emitters[0].clone();
                    emitter.position.x = Some(curve(&[(0, (slot - 8) as f32 * 100.0)]));
                    file.emitters.push(emitter);
                }
                file.schedulers[0].triggers[slot] = AvfxSchedulerItem {
                    enabled: true,
                    start_time: 0,
                    timeline_index: (slot - 7) as i32,
                };
            }
            let seed = super::super::VfxClientRandomState::from_words(words);
            let mut runtime = VfxRuntime::new(&file)
                .with_client_binder_random_state(seed, super::super::VfxClientTrigMode::Sse2);
            if shared {
                runtime = runtime
                    .with_binder_target_snapshot(&point_targets(10.0))
                    .unwrap();
            }
            let mut value = VfxPlayback::new(runtime);
            assert_eq!(value.fallback_reason(), None);
            // The legacy fallback stream must not choose the explicit snapshot's slot.
            value
                .state
                .as_ref()
                .unwrap()
                .client_random
                .replace(ClientXorShift128 { state: [0; 4] });
            step(&mut value, 2.0);
            let mut expected = seed;
            expected.next_u16();
            let emitted = quads(&value);
            assert_eq!(emitted.len(), 1);
            near(emitted[0].position[0], expected_x);
            assert_eq!(value.client_binder_random_state(), Some(expected));
            assert_eq!(
                value.state.as_ref().unwrap().client_random.borrow().state,
                [0; 4]
            );
            assert_eq!(quads(&value), emitted);
            assert_eq!(value.client_binder_random_state(), Some(expected));
            value.reset();
            step(&mut value, 2.0);
            assert_eq!(quads(&value), emitted);
            assert_eq!(value.client_binder_random_state(), Some(expected));
        }
    }
}

#[test]
fn staged_trigger_chain_runs_in_attachment_order_and_cycles_fallback() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [1, 0, 0, 0], 0);
    let mut middle = file.timelines[0].clone();
    middle.clips[0].raw_ints = Some([2, 0, 0, 0]);
    file.timelines[1] = middle;
    let mut terminal = fixture().timelines.remove(0);
    terminal.items[0].start_time = 0;
    file.timelines.push(terminal);
    file.schedulers[0].triggers[1] = AvfxSchedulerItem {
        enabled: true,
        start_time: 0,
        timeline_index: 1,
    };
    file.schedulers[0].triggers[2] = AvfxSchedulerItem {
        enabled: true,
        start_time: 0,
        timeline_index: 2,
    };
    let value = playback(&file);
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 1);
    assert_eq!(quads(&value).len(), 1);

    file.schedulers[0].triggers[2].timeline_index = 0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline trigger recursion limit")
    );
}

#[test]
fn staged_trigger_target_uses_item_binder_and_preserves_binder_fallbacks() {
    let mut file = trigger_fixture(AvfxTimelineClipType::Trigger, [4, 0, 0, 0], 0);
    file.schedulers[0].triggers[4] = AvfxSchedulerItem {
        enabled: true,
        start_time: 0,
        timeline_index: 1,
    };
    file.timelines[1].items[0].binder_index = 0;
    file.binders.push(AvfxBinder {
        bind_point_id: 4,
        life: -1,
        properties_start: Some(AvfxBinderProperties {
            bind_target_point_type: 3,
            bind_point_id: 4,
            coord_update_frame: -1,
            ..Default::default()
        }),
        ..Default::default()
    });
    let points = [VfxBindPoint {
        parent_bone: None,
        id: 4,
        translate: [10.0, 2.0, 3.0],
        rotate: [0.0; 3],
    }];
    let value = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(quads(&value).len(), 1);
    assert_eq!(quads(&value)[0].position, [10.0, 2.0, 3.0]);

    file.binders[0].life = 5;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points)).fallback_reason(),
        Some("staged playback: unsupported Item Binder")
    );
    file.binders[0].life = -1;
    file.timelines[1].binder_index = 0;
    let value = VfxPlayback::new(VfxRuntime::with_bind_points(&file, &points));
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(quads(&value)[0].position, [10.0, 2.0, 3.0]);
}

#[test]
fn staged_scheduler_offset_is_added_to_timeline_start() {
    let mut file = fixture();
    file.timelines[0].items[0].start_time = 2;
    file.schedulers = vec![AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 3,
            timeline_index: 0,
        }],
        ..Default::default()
    }];
    let mut value = playback(&file);
    step(&mut value, 4.0);
    assert!(quads(&value).is_empty());
    step(&mut value, 1.0);
    assert_eq!(quads(&value).len(), 1);
}

#[test]
fn staged_simple_timeline_loop_restarts_roots_and_keeps_tails() {
    let mut file = fixture();
    file.timelines[0].loop_end = 10;
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].end_time = 100;
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 100.0,
        ..Default::default()
    };

    let mut value = playback(&file);
    assert_eq!(quads(&value).len(), 1);
    step(&mut value, 9.0);
    assert_eq!(quads(&value).len(), 1);
    step(&mut value, 1.0);
    assert_eq!(quads(&value).len(), 2);
    step(&mut value, 10.0);
    assert_eq!(quads(&value).len(), 3);
}

#[test]
fn staged_timeline_tracks_overlapping_live_roots_across_loop_boundaries() {
    let mut file = fixture();
    file.timelines[0].binder_index = -1;
    file.timelines[0].loop_end = 1;
    file.timelines[0].items[0].end_time = -1;
    file.emitters[0].life.enabled = false;
    file.emitters[0].particle_items.clear();

    let mut value = playback(&file);
    for _ in 0..300 {
        step(&mut value, 1.0);
    }
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 301);
}

#[test]
fn staged_timeline_loop_retires_empty_roots_without_losing_tails() {
    let mut file = fixture();
    file.timelines[0].loop_end = 10;
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].end_time = 1;
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 15.0,
        ..Default::default()
    };

    let mut value = playback(&file);
    assert_eq!(quads(&value).len(), 1);
    step(&mut value, 10.0);
    assert_eq!(quads(&value).len(), 2);
    step(&mut value, 10.0);
    assert_eq!(quads(&value).len(), 2);
    step(&mut value, 10.0);
    assert_eq!(quads(&value).len(), 2);
    assert_eq!(value.state.as_ref().unwrap().roots.len(), 3);

    step(&mut value, 2_600.0);
    assert_eq!(quads(&value).len(), 2);
    let state = value.state.as_ref().unwrap();
    assert_eq!(state.roots.len(), 3);
    assert!(state.instances.root_id(0).unwrap() > 256);
}

#[test]
fn staged_timeline_loop_shares_one_operation_budget_per_input_update() {
    let mut file = fixture();
    file.timelines[0].loop_end = 1;
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].end_time = 0;
    file.emitters[0].particle_items.clear();

    let mut value = playback(&file);
    value.advance(1_000.0).unwrap();
    assert_eq!(
        value.fallback_reason(),
        Some("creation trace operation limit")
    );
}

#[test]
fn staged_timeline_loop_does_not_play_rejected_finish_helpers() {
    let mut file = fixture();
    file.timelines[0].loop_end = 10;
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].end_time = 1;
    let item = &mut file.emitters[0].particle_items[0];
    item.create_time = 2;
    item.create_count = 2;
    item.generate_delay = 2;

    let mut value = playback(&file);
    step(&mut value, 20.0);
    assert!(quads(&value).is_empty());
    step(&mut value, 0.0);
    assert!(quads(&value).is_empty());
    step(&mut value, 2.0);
    assert!(quads(&value).is_empty());
}

#[test]
fn staged_repeat_segment_timeline_loop_keeps_previous_roots() {
    let mut file = fixture();
    file.timelines[0].loop_start = 30;
    file.timelines[0].loop_end = 60;
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].start_time = 35;
    file.timelines[0].items[0].end_time = 50;
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 40.0,
        ..Default::default()
    };

    let mut value = playback(&file);
    let mut single = file.clone();
    single.timelines[0].loop_start = 0;
    single.timelines[0].loop_end = 0;
    let mut first_root = playback(&single);
    assert!(quads(&value).is_empty());
    for (delta, count) in [
        (35.0, 1),
        (24.0, 1),
        (1.0, 1),
        (4.0, 1),
        (1.0, 2),
        (10.0, 2),
        (1.0, 1),
        (19.0, 2),
    ] {
        step(&mut value, delta);
        step(&mut first_root, delta);
        let current = quads(&value);
        assert_eq!(current.len(), count, "after {delta} frames");
        if (value.state.as_ref().unwrap().elapsed_frames - 65.0).abs() < 1e-5 {
            assert_eq!(&current[..1], quads(&first_root));
        }
    }

    let item = file.timelines[0].items[0];
    file.timelines[0].items.push(AvfxTimelineItem {
        start_time: 10,
        emitter_index: -1,
        ..item
    });
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_none()
    );
    file.timelines[0].items[0].start_time = 10;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline loop prefix item")
    );
}

#[test]
fn staged_repeat_segment_starts_at_loop_start_after_scheduler_offset() {
    let mut file = fixture();
    file.timelines[0].loop_start = 30;
    file.timelines[0].loop_end = 60;
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].start_time = 30;
    file.timelines[0].items[0].end_time = 45;
    file.schedulers.push(AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 5,
            timeline_index: 0,
        }],
        ..Default::default()
    });
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 40.0,
        ..Default::default()
    };

    let mut value = playback(&file);
    for (delta, count) in [(34.0, 0), (1.0, 1), (29.0, 1), (1.0, 2), (11.0, 1)] {
        step(&mut value, delta);
        assert_eq!(quads(&value).len(), count, "after {delta} frames");
    }
}

#[test]
fn staged_timeline_loop_only_rejects_referenced_clips() {
    let mut file = fixture();
    file.timelines[0].loop_end = 10;
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].end_time = 100;
    file.timelines[0].clip_count = 1;
    file.timelines[0].clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::Kill),
        raw_type: Some(0x4B49_4C4C),
        ..Default::default()
    });
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 100.0,
        ..Default::default()
    };

    let mut value = playback(&file);
    step(&mut value, 10.0);
    assert_eq!(quads(&value).len(), 2);

    let disabled_item = AvfxTimelineItem {
        enabled: false,
        clip_index: 0,
        ..file.timelines[0].items[0]
    };
    file.timelines[0].items.push(disabled_item);
    let mut value = playback(&file);
    step(&mut value, 10.0);
    assert_eq!(quads(&value).len(), 2);

    file.timelines[0].items[0].clip_index = 0;
    file.timelines[0].items[0].emitter_index = -1;
    let value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(
        value.fallback_reason(),
        Some("staged playback: Timeline Clip reference")
    );

    file.timelines[0].items[0].clip_index = -1;
    file.timelines[0].items[0].emitter_index = 0;
    file.timelines[0].loop_start = 1;
    let value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(
        value.fallback_reason(),
        Some("staged playback: Timeline loop prefix item")
    );
    file.timelines[0].loop_start = 0;
    file.timelines[0].binder_index = 0;
    let value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(
        value.fallback_reason(),
        Some("staged playback: Timeline loop Binder")
    );
    file.timelines[0].binder_index = 256;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("staged playback: Timeline loop Binder")
    );
    file.timelines[0].binder_index = 255;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        None
    );
}

#[test]
fn staged_timeline_loop_does_not_start_items_at_or_after_loop_end() {
    let mut baseline = fixture();
    baseline.timelines[0].loop_end = 10;
    baseline.timelines[0].binder_index = -1;
    baseline.timelines[0].items[0].end_time = 100;
    baseline.timelines[0].clip_count = 1;
    baseline.timelines[0].clips.push(AvfxTimelineClip {
        clip_type: Some(AvfxTimelineClipType::Kill),
        raw_type: Some(0x4B49_4C4C),
        ..Default::default()
    });
    baseline.emitters[0].create_interval = curve(&[(0, 100.0)]);
    baseline.particles[0].life = AvfxLife {
        enabled: true,
        value: 100.0,
        ..Default::default()
    };

    let mut with_unreachable = baseline.clone();
    for start_time in [10, 15] {
        with_unreachable.timelines[0].items.push(AvfxTimelineItem {
            start_time,
            end_time: 100,
            clip_index: if start_time == 10 { 0 } else { -1 },
            emitter_index: if start_time == 15 { -1 } else { 0 },
            ..baseline.timelines[0].items[0]
        });
    }
    let mut expected = playback(&baseline);
    let mut actual = playback(&with_unreachable);
    assert_eq!(quads(&actual), quads(&expected));
    for frames in [10.0, 5.0, 5.0] {
        step(&mut expected, frames);
        step(&mut actual, frames);
        let actual_quads = quads(&actual);
        let expected_quads = quads(&expected);
        assert_eq!(
            actual_quads.len(),
            expected_quads.len(),
            "after {frames} frames"
        );
        assert_eq!(actual_quads, expected_quads);
    }

    let mut with_reachable = baseline.clone();
    with_reachable.timelines[0].items.push(AvfxTimelineItem {
        start_time: 9,
        end_time: 100,
        ..baseline.timelines[0].items[0]
    });
    let mut reachable = playback(&with_reachable);
    for (frames, count) in [(9.0, 2), (1.0, 3), (9.0, 4)] {
        step(&mut reachable, frames);
        assert_eq!(quads(&reachable).len(), count, "after {frames} frames");
    }
}

#[test]
fn staged_timeline_loop_ignores_unfired_trigger_and_keeps_root_tails() {
    let mut file = fixture();
    file.timelines[0].loop_end = 10;
    file.timelines[0].binder_index = -1;
    file.timelines[0].items[0].end_time = 100;
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 100.0,
        ..Default::default()
    };
    file.schedulers = vec![AvfxScheduler {
        items: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 2,
            timeline_index: 0,
        }],
        triggers: vec![AvfxSchedulerItem {
            enabled: true,
            start_time: 5,
            timeline_index: 0,
        }],
        ..Default::default()
    }];

    let mut without_trigger = file.clone();
    without_trigger.schedulers[0].triggers.clear();
    let mut expected = playback(&without_trigger);
    let mut actual = playback(&file);
    assert_eq!(quads(&actual), quads(&expected));
    for (frames, count) in [(2.0, 1), (9.0, 1), (1.0, 2), (10.0, 3)] {
        step(&mut expected, frames);
        step(&mut actual, frames);
        assert_eq!(quads(&actual), quads(&expected), "after {frames} frames");
        assert_eq!(quads(&actual).len(), count, "after {frames} frames");
    }

    file.schedulers[0].items.clear();
    let mut trigger_only = playback(&file);
    assert!(quads(&trigger_only).is_empty());
    step(&mut trigger_only, 22.0);
    assert!(quads(&trigger_only).is_empty());
}

#[test]
fn staged_child_emitter_uses_its_own_definition_and_local_curve_age() {
    let mut file = fixture();
    file.emitters[0].emitter_items = vec![AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        create_time: 1,
        create_count: 1,
        create_probability: 100,
        parameter_link: -1,
        ..Default::default()
    }];
    file.emitters.push(AvfxEmitter {
        emitter_type: Some(EmitterType::Point),
        effector_index: -1,
        create_count: curve(&[(0, 1.0)]),
        create_interval: curve(&[(0, 2.0)]),
        position: AvfxCurve3Axis {
            x: Some(curve(&[(0, 5.0)])),
            ..Default::default()
        },
        particle_items: vec![AvfxEmitterItem {
            enabled: true,
            target_index: 0,
            parameter_link: -1,
            create_probability: 100,
            create_count: 1,
            ..Default::default()
        }],
        ..Default::default()
    });
    let value = playback(&file);
    let output = quads(&value);
    assert_eq!(output.len(), 2);
    assert!(
        output
            .iter()
            .any(|quad| (quad.position[0] - 5.0).abs() < 1e-5)
    );
}

#[test]
fn staged_nested_child_emitter_follows_each_owner_base() {
    let mut file = fixture();
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items = vec![AvfxEmitterItem {
        enabled: true,
        target_index: 1,
        create_count: 1,
        create_probability: 100,
        parameter_link: -1,
        ..Default::default()
    }];
    file.emitters[0].position = AvfxCurve3Axis::default();
    file.emitters.push(AvfxEmitter {
        emitter_type: Some(EmitterType::Point),
        effector_index: -1,
        create_count: curve(&[(0, 1.0)]),
        create_interval: curve(&[(0, 2.0)]),
        position: AvfxCurve3Axis {
            x: Some(curve(&[(0, 5.0)])),
            ..Default::default()
        },
        emitter_items: vec![AvfxEmitterItem {
            enabled: true,
            target_index: 2,
            create_count: 1,
            create_probability: 100,
            parameter_link: -1,
            ..Default::default()
        }],
        ..Default::default()
    });
    file.emitters.push(AvfxEmitter {
        emitter_type: Some(EmitterType::Point),
        effector_index: -1,
        create_count: curve(&[(0, 1.0)]),
        create_interval: curve(&[(0, 2.0)]),
        position: AvfxCurve3Axis {
            x: Some(curve(&[(0, 7.0)])),
            ..Default::default()
        },
        particle_items: vec![AvfxEmitterItem {
            enabled: true,
            target_index: 0,
            parameter_link: -1,
            create_probability: 100,
            create_count: 1,
            ..Default::default()
        }],
        ..Default::default()
    });

    let value = playback(&file);
    let output = quads(&value);
    assert_eq!(output.len(), 1);
    near(output[0].position[0], 12.0);
}

#[test]
fn disc_and_polygon_use_staged_lifetimes_and_curve_ages() {
    let mut disc_file = fixture();
    disc_file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Disc),
        collision_type: -1,
        data: AvfxParticleData::Disc(AvfxParticleDataDisc {
            parts_count: 1,
            parts_count_u: 2,
            parts_count_v: 2,
            angle: curve(&[(0, 0.0), (10, 10.0)]),
            scaling_scale: 100,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut disc_playback = playback(&disc_file);
    assert_eq!(quads(&disc_playback)[0].disc.unwrap().angle, 0.0);
    step(&mut disc_playback, 5.0);
    let discs = quads(&disc_playback);
    assert_eq!(discs.len(), 2);
    near(discs[0].disc.unwrap().angle, 5.0);
    assert!(discs.iter().all(|quad| quad.polygon.is_none()));
    step(&mut disc_playback, 1.0);
    near(quads(&disc_playback)[0].disc.unwrap().angle, 6.0);

    let mut polygon_file = fixture();
    polygon_file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Polygon),
        collision_type: -1,
        scale: AvfxCurve3Axis {
            z: Some(curve(&[(0, 2.0), (10, 4.0)])),
            ..Default::default()
        },
        data: AvfxParticleData::Polygon(AvfxParticleDataPolygon {
            count: curve(&[(0, 3.0), (10, 13.0)]),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut polygon_playback = playback(&polygon_file);
    assert_eq!(quads(&polygon_playback)[0].polygon.unwrap().count, 3);
    step(&mut polygon_playback, 5.0);
    let polygons = quads(&polygon_playback);
    assert_eq!(polygons.len(), 2);
    assert_eq!(polygons[0].polygon.unwrap().count, 8);
    near(polygons[0].polygon.unwrap().scale_z, 2.0);
    assert_eq!(quads(&polygon_playback)[0].polygon, polygons[0].polygon);
    assert!(polygons.iter().all(|quad| quad.disc.is_none()));
    step(&mut polygon_playback, 1.0);
    assert_eq!(quads(&polygon_playback)[0].polygon.unwrap().count, 9);
    near(quads(&polygon_playback)[0].polygon.unwrap().scale_z, 3.0);
}

#[test]
fn laser_and_windmill_use_staged_lifetimes_and_curve_ages() {
    let mut laser_file = fixture();
    laser_file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Laser),
        collision_type: -1,
        scale: AvfxCurve3Axis {
            z: Some(curve(&[(0, 2.0), (10, 4.0)])),
            ..Default::default()
        },
        data: AvfxParticleData::Laser(AvfxParticleDataLaser {
            length: curve(&[(0, 2.0), (10, 4.0)]),
            width: curve(&[(0, 1.0), (10, 3.0)]),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut laser_playback = playback(&laser_file);
    near(quads(&laser_playback)[0].laser.unwrap().length, 2.0);
    step(&mut laser_playback, 5.0);
    let lasers = quads(&laser_playback);
    assert_eq!(lasers.len(), 2);
    near(lasers[0].laser.unwrap().length, 3.0);
    near(lasers[0].laser.unwrap().width, 2.0);
    near(lasers[0].laser.unwrap().scale[2], 2.0);
    assert!(lasers.iter().all(|quad| quad.windmill_uv_type == 0));
    step(&mut laser_playback, 1.0);
    near(quads(&laser_playback)[0].laser.unwrap().length, 3.2);
    near(quads(&laser_playback)[0].laser.unwrap().width, 2.2);
    near(quads(&laser_playback)[0].laser.unwrap().scale[2], 3.0);

    let mut windmill_file = fixture();
    windmill_file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Windmill),
        collision_type: -1,
        scale: AvfxCurve3Axis {
            x: Some(curve(&[(0, 2.0), (10, 4.0)])),
            ..Default::default()
        },
        data: AvfxParticleData::Windmill { uv_type: 1 },
        ..Default::default()
    };
    let mut windmill_playback = playback(&windmill_file);
    let initial = quads(&windmill_playback);
    assert_eq!(initial[0].windmill_uv_type, 1);
    near(initial[0].size[0], 1.0);
    step(&mut windmill_playback, 5.0);
    let windmills = quads(&windmill_playback);
    assert_eq!(windmills.len(), 2);
    assert!(windmills.iter().all(|quad| quad.laser.is_none()));
    near(windmills[0].size[0], 1.0);
    step(&mut windmill_playback, 1.0);
    near(quads(&windmill_playback)[0].size[0], 1.5);
}

#[test]
fn powder_and_decals_use_staged_lifetimes_and_curve_ages() {
    let mut powder_file = fixture();
    powder_file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Powder),
        collision_type: -1,
        scale: AvfxCurve3Axis {
            x: Some(curve(&[(0, 2.0), (10, 4.0)])),
            ..Default::default()
        },
        data: AvfxParticleData::Powder {
            use_character_movement: false,
            use_character_location: false,
            is_lightning: false,
            directional_light_type: 0,
            center_offset: 0.0,
        },
        ..Default::default()
    };
    let mut powder_playback = playback(&powder_file);
    let initial = quads(&powder_playback);
    assert!(initial[0].powder_single);
    near(initial[0].size[0], 1.0);
    step(&mut powder_playback, 5.0);
    let powders = quads(&powder_playback);
    assert_eq!(powders.len(), 2);
    assert!(powders.iter().all(|quad| quad.powder_single));
    near(powders[0].size[0], 1.0);
    step(&mut powder_playback, 1.0);
    near(quads(&powder_playback)[0].size[0], 1.5);

    let mut decal_file = fixture();
    decal_file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Decal),
        collision_type: -1,
        scale: AvfxCurve3Axis {
            z: Some(curve(&[(0, 2.0), (10, 4.0)])),
            ..Default::default()
        },
        data: AvfxParticleData::Decal(AvfxParticleDataDecal {
            scaling_scale: 0.75,
            ddtt: 2,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut decal_playback = playback(&decal_file);
    let initial = quads(&decal_playback)[0].decal.unwrap();
    assert!(!initial.ring);
    assert_eq!((initial.scaling_scale, initial.depth_type), (0.75, 2));
    near(initial.scale_z, 2.0);
    step(&mut decal_playback, 5.0);
    let decals = quads(&decal_playback);
    assert_eq!(decals.len(), 2);
    near(decals[0].decal.unwrap().scale_z, 2.0);
    step(&mut decal_playback, 1.0);
    near(quads(&decal_playback)[0].decal.unwrap().scale_z, 3.0);

    let mut ring_file = fixture();
    ring_file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::DecalRing),
        collision_type: -1,
        scale: AvfxCurve3Axis {
            z: Some(curve(&[(0, 2.0), (10, 4.0)])),
            ..Default::default()
        },
        data: AvfxParticleData::DecalRing(AvfxParticleDataDecalRing {
            width: curve(&[(0, 1.0), (10, 3.0)]),
            scaling_scale: 0.5,
            ring_fan: 0.25,
            ddtt: 1,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut ring_playback = playback(&ring_file);
    let initial = quads(&ring_playback)[0].decal.unwrap();
    assert!(initial.ring);
    assert_eq!((initial.scaling_scale, initial.ring_fan), (0.5, 0.25));
    near(initial.ring_width, 1.0);
    step(&mut ring_playback, 5.0);
    near(quads(&ring_playback)[0].decal.unwrap().ring_width, 2.0);
    near(quads(&ring_playback)[0].decal.unwrap().scale_z, 2.0);
    step(&mut ring_playback, 1.0);
    near(quads(&ring_playback)[0].decal.unwrap().ring_width, 2.2);
    near(quads(&ring_playback)[0].decal.unwrap().scale_z, 3.0);
}

#[test]
fn polygon_and_ring_draw_curves_use_start_age_without_a_normal_update() {
    for prewarm in [false, true] {
        for kind in [ParticleType::Polygon, ParticleType::DecalRing] {
            let mut file = fixture();
            let item = &mut file.emitters[0].particle_items[0];
            item.create_time = 1;
            item.start_frame = 4;
            item.start_frame_null_update = prewarm;
            let particle = &mut file.particles[0];
            particle.particle_type = Some(kind);
            particle.data = match kind {
                ParticleType::Polygon => AvfxParticleData::Polygon(AvfxParticleDataPolygon {
                    count: curve(&[(0, 3.0), (10, 13.0)]),
                    ..Default::default()
                }),
                _ => AvfxParticleData::DecalRing(AvfxParticleDataDecalRing {
                    width: curve(&[(0, 1.0), (10, 3.0)]),
                    ddtt: 0,
                    ..Default::default()
                }),
            };
            let mut value = playback(&file);
            let initial = quads(&value);
            assert_eq!(initial.len(), 1);
            match kind {
                ParticleType::Polygon => assert_eq!(initial[0].polygon.unwrap().count, 7),
                _ => near(initial[0].decal.unwrap().ring_width, 1.8),
            }
            assert_eq!(quads(&value), initial);
            step(&mut value, 1.0);
            let next = quads(&value);
            match kind {
                ParticleType::Polygon => assert_eq!(next[0].polygon.unwrap().count, 8),
                _ => near(next[0].decal.unwrap().ring_width, 2.0),
            }
        }
    }
}

#[test]
fn staged_powder_and_decal_admission_keeps_strict_exclusions() {
    let mut file = fixture();
    file.particles[0].particle_type = Some(ParticleType::Powder);
    file.particles[0].simple_anim_enable = true;
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_some_and(|reason| reason.contains("Smpl"))
    );

    for depth_type in [3, 4, 5, 6] {
        file.particles[0] = AvfxParticle {
            particle_type: Some(ParticleType::Decal),
            collision_type: -1,
            data: AvfxParticleData::Decal(AvfxParticleDataDecal {
                ddtt: depth_type,
                ..Default::default()
            }),
            ..Default::default()
        };
        let playback = VfxPlayback::new(VfxRuntime::new(&file));
        if depth_type <= 5 {
            assert!(
                playback.fallback_reason().is_none(),
                "{:?}",
                playback.fallback_reason()
            );
        } else {
            assert!(
                playback
                    .fallback_reason()
                    .unwrap()
                    .contains("unsupported staged Decal DDTT=6")
            );
        }
    }

    file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::DecalRing),
        collision_type: -1,
        data: AvfxParticleData::Decal(AvfxParticleDataDecal::default()),
        ..Default::default()
    };
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_some_and(|reason| reason.contains("typed Decal data"))
    );
}

#[test]
fn client_xorshift128_matches_the_tls_update_recurrence() {
    let mut random = ClientXorShift128 {
        state: [1, 2, 3, 4],
    };
    assert_eq!(random.next_u16(), 2061);
    assert_eq!(random.state, [2, 3, 4, 2061]);
    assert_eq!(random.next_u16(), 6175);
    assert_eq!(random.state, [3, 4, 2061, 6175]);
}

fn simple_line_fixture() -> AvfxFile {
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Line),
        collision_type: -1,
        simple_anim_enable: true,
        simple: Some(AvfxParticleSimple {
            create_count: 1,
            create_interval: 1,
            create_interval_count: 1,
            create_interval_life: 100,
            block_num: 1,
            injection_model_index: -1,
            injection_vertex_bind_model_index: -1,
            coord_accuracy: [1.0; 3],
            velocity_min: 0.1,
            velocity_max: 0.1,
            line_length_max: 10.0,
            colors: [[255; 4]; 4],
            frames: [0, 33, 66, 100],
            ..Default::default()
        }),
        data: AvfxParticleData::Line(AvfxParticleDataLine::default()),
        ..Default::default()
    };
    file
}

#[test]
fn client_line_updates_consume_the_shared_stream_in_submission_order() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let mut file = simple_line_fixture();
    file.emitters[0].position = Default::default();
    let second = file.particles[0].clone();
    file.particles.push(second);
    let mut item = file.emitters[0].particle_items[0];
    item.target_index = 1;
    file.emitters[0].particle_items.push(item);
    for (index, particle) in file.particles.iter_mut().enumerate() {
        particle.draw_priority = if index == 0 { 3 } else { -3 };
        let s = particle.simple.as_mut().unwrap();
        s.create_count = index as i32 + 2;
        s.create_interval = 0;
        s.create_interval_life = 2;
        s.create_life_random = 2;
        s.create_new_after_delete = true;
    }
    let seed = VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]);
    let build = |f: &AvfxFile| {
        VfxPlayback::new(
            VfxRuntime::new(f)
                .with_client_binder_random_state(seed, VfxClientTrigMode::Sse2)
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.; 4],
                })
                .with_client_particle_constructor(),
        )
    };
    let mut value = build(&file);
    let mut expected: Vec<_> = file
        .particles
        .iter()
        .map(|p| {
            let s = p.simple.as_ref().unwrap();
            super::super::powder::SpawnerState::new_line(
                (0..s.create_count as u64)
                    .map(|i| super::super::powder::SimpleSlot::new_line(s, 0, 0, i, None)),
                0,
            )
        })
        .collect();
    for frames in [1., 2., 0., 1.] {
        let mut words = value.client_binder_random_state().unwrap();
        step(&mut value, frames);
        assert_eq!(value.client_binder_random_state(), Some(words));
        for i in [1, 0] {
            expected[i]
                .advance(
                    file.particles[i].simple.as_ref().unwrap(),
                    frames,
                    true,
                    Some(&mut words),
                    |_, _, _| ([0.; 3], [0.; 3]),
                )
                .unwrap();
        }
        let draw = quads(&value);
        assert_eq!(value.client_binder_random_state(), Some(words));
        let state = value.state.as_ref().unwrap();
        let slots = state.powder_states.borrow();
        for particle in state.instances.particles(0) {
            let view = |s: &super::super::powder::SpawnerState| {
                s.slots
                    .iter()
                    .map(|slot| (slot.phase, slot.age.to_bits(), slot.generation))
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                view(&slots[&particle.id]),
                view(&expected[particle.definition])
            );
        }
        drop(slots);
        assert_eq!(draw, quads(&value));
        assert_eq!(value.client_binder_random_state(), Some(words));
    }

    // Each of two slots activates in the first substep. The remaining 19
    // active substeps consume one word per slot, before the sibling's birth.
    file.emitters[0].particle_items[0].start_frame = 2;
    file.emitters[0].particle_items[0].start_frame_null_update = true;
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_life_random = 0;
    simple.create_interval_life = 100;
    let warmed = build(&file);
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .create_interval_life = 0;
    let control = build(&file);
    let mut words = control.client_binder_random_state().unwrap();
    for _ in 0..38 {
        words.next_u16();
    }
    assert_eq!(warmed.client_binder_random_state(), Some(words));
    assert_eq!(quads(&warmed).len(), 2);
    assert_eq!(warmed.client_binder_random_state(), Some(words));
}

#[test]
fn simple_line_lifetime_does_not_use_powder_uv_loop_retirement() {
    let mut file = simple_line_fixture();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_interval_life = 10;
    simple.uv_loop_count = 1;
    simple.uv_interval = 1;
    let mut value = playback(&file);
    step(&mut value, 5.0);
    step(&mut value, 1.0);
    assert_eq!(quads(&value).len(), 1);
    step(&mut value, 5.0);
    step(&mut value, 1.0);
    assert!(quads(&value).is_empty());
}

fn one_simple_line(playback: &VfxPlayback) -> VfxQuad {
    let values = quads(playback);
    assert_eq!(values.len(), 1);
    let value = values.into_iter().next().unwrap();
    assert!(value.line.and_then(|line| line.endpoint_offset).is_some());
    value
}

fn polyline_fixture() -> AvfxFile {
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Polyline),
        collision_type: -1,
        rotation_direction_base: 2,
        position: AvfxCurve3Axis {
            x: Some(curve(&[(0, 0.0), (20, 20.0)])),
            ..Default::default()
        },
        data: AvfxParticleData::Polyline(AvfxParticleDataPolyline {
            create_line_type: 1,
            point_count: 4,
            point_count_center: 2,
            use_edge: true,
            width: curve(&[(0, 1.0)]),
            width_begin: curve(&[(0, 1.0)]),
            width_center: curve(&[(0, 1.0)]),
            width_end: curve(&[(0, 1.0)]),
            ..Default::default()
        }),
        ..Default::default()
    };
    file
}

fn one_polyline(playback: &VfxPlayback) -> VfxQuad {
    let values = quads(playback);
    assert_eq!(values.len(), 1);
    assert!(values[0].polyline.is_some());
    values.into_iter().next().unwrap()
}

#[test]
fn weapon_polyline_submission_matches_original_multi_history_writers() {
    #[derive(serde::Deserialize)]
    struct Fixture {
        sources: Vec<[[f32; 3]; 3]>,
        cases: Vec<Case>,
    }
    #[derive(serde::Deserialize)]
    struct Case {
        columns: usize,
        rows: Vec<Vec<Vec<[f32; 3]>>>,
    }
    let fixture: Fixture =
        serde_json::from_str(include_str!("fixtures/polyline-weapon.json")).unwrap();
    for case in fixture.cases {
        for continuous in [false, true] {
            let mut file = polyline_fixture();
            if continuous {
                file.emitters[0].emitter_type = Some(EmitterType::Unknown(99));
            }
            let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
                unreachable!()
            };
            data.bind_weapon = true;
            data.bind_weapon_type = 1;
            data.use_edge = case.columns == 3;
            data.is_local = true;
            data.length = curve(&[(0, 30.)]);
            data.point_count_end_distortion = 1;
            data.width = curve(&[(0, 17.)]);
            data.point_distortion = curve(&[(0, 3.)]);
            data.softness = curve(&[(0, 0.5)]);
            let mut value = VfxPlayback::new(VfxRuntime::new(&file));
            assert_eq!(value.fallback_reason().is_some(), continuous);
            for (index, (&source, rows)) in fixture.sources.iter().zip(&case.rows).enumerate() {
                value.set_weapon_trail_points([Some([[90.; 3]; 3]), Some(source)], &[]);
                if index > 0 {
                    value.advance(1. / 30.).unwrap();
                }
                let quad = one_polyline(&value);
                let line = quad.polyline.as_deref().unwrap();
                assert_eq!(line.point_end_distortion(), [255; 4]);
                let [left, right] = line.weapon_edges.as_ref().unwrap();
                for (i, row) in rows.iter().enumerate() {
                    for axis in 0..3 {
                        near(left[i][axis], row[0][axis]);
                        near(right[i][axis], row[case.columns - 1][axis]);
                        if case.columns == 3 {
                            near(line.points()[i][axis], row[1][axis]);
                        }
                    }
                }
                assert_eq!(quad, one_polyline(&value));
            }
            value.reset();
            let restored = one_polyline(&value).polyline.unwrap();
            assert_eq!(
                restored.weapon_edges.as_ref().unwrap()[0],
                [fixture.sources[2][0]; 4]
            );
        }
    }
}

#[test]
fn weapon_polyline_item_binder_targets_stay_ordered_across_both_schedulers() {
    for continuous in [false, true] {
        let mut file = point_item_file(0);
        file.particles[0] = polyline_fixture().particles.remove(0);
        let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
            unreachable!()
        };
        data.bind_weapon = true;
        data.length = curve(&[(0, 30.)]);
        if continuous {
            file.emitters[0].emitter_type = Some(EmitterType::Unknown(99));
        }
        let runtime = VfxRuntime::new(&file)
            .with_binder_target_objects(&[target_object_source(10.), target_object_source(20.)])
            .unwrap();
        let mut value = VfxPlayback::new(runtime);
        assert_eq!(
            value.fallback_reason().is_some(),
            continuous,
            "{:?}",
            value.fallback_reason()
        );
        let hand = |x| [Some([[x; 3]; 3]), None];
        value.set_weapon_trail_points(hand(90.), &[hand(3.), hand(7.)]);
        value.advance(0.).unwrap();
        let drawn = quads(&value);
        assert_eq!(drawn.len(), 2);
        for (quad, x) in drawn.iter().zip([3., 7.]) {
            assert_eq!(
                quad.polyline
                    .as_deref()
                    .unwrap()
                    .weapon_edges
                    .as_ref()
                    .unwrap()[0],
                [[x; 3]; 4]
            );
        }
        value.set_weapon_trail_points(hand(90.), &[hand(5.)]);
        value.advance(1. / 30.).unwrap();
        let drawn = quads(&value);
        assert_eq!(drawn.len(), 2);
        let first = drawn[0].polyline.as_deref().unwrap();
        assert_eq!(first.weapon_edges.as_ref().unwrap()[0][0], [5.; 3]);
        assert!(drawn[1].polyline.as_deref().unwrap().weapon_edges.is_none());
    }
}

#[test]
fn staged_static_polyline_uses_current_position_without_history() {
    for use_edge in [false, true] {
        let mut file = polyline_fixture();
        file.particles[0].rotation_direction_base = 1;
        let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
            unreachable!()
        };
        data.create_line_type = 0;
        data.length = curve(&[(0, 2.0)]);
        data.is_local = true;
        data.use_edge = use_edge;

        let mut value = playback(&file);
        let initial = one_polyline(&value).polyline.unwrap();
        assert_eq!(initial.points()[0], [0.0; 3]);
        assert_eq!(initial.points()[3], [0.0, 2.0, 0.0]);
        for delta in [1.0, 2.0, 4.0] {
            step(&mut value, delta);
        }
        let current = one_polyline(&value);
        let polyline = current.polyline.as_deref().unwrap();
        let points = polyline.points();
        assert_eq!(points[0], [3.0, 0.0, 0.0]);
        assert_eq!(points[3], [3.0, 2.0, 0.0]);
        assert_eq!(one_polyline(&value), current);
        assert!(
            value
                .state
                .as_ref()
                .unwrap()
                .polyline_history
                .borrow()
                .is_empty()
        );
    }
}

#[test]
fn connected_static_ribbon_follows_both_binder_getters_after_target_moves() {
    for continuous in [false, true] {
        let mut file = dynamic_linear_fixture(2);
        file.particles[0] = polyline_fixture().particles.remove(0);
        let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
            unreachable!()
        };
        data.create_line_type = 0;
        data.connect_target = true;
        data.connect_target_reverse = true;
        data.length = curve(&[(0, 0.25)]);
        if continuous {
            file.emitters[0].emitter_type = Some(EmitterType::Unknown(99));
        }
        let initial = dynamic_linear_targets(false);
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_binder_target_snapshot(&initial)
                .unwrap(),
        );
        assert_eq!(
            value.fallback_reason().is_some(),
            continuous,
            "{:?}",
            value.fallback_reason()
        );
        let first = one_polyline(&value).polyline.unwrap();
        assert!(first.reverse_uv);
        assert_eq!(first.points()[0], [0.0; 3]);
        assert_eq!(first.points()[3], [1.0, 0.0, 0.0]);
        assert_eq!(first.uv_span, -4.0);
        if !continuous {
            value
                .advance_with(
                    1.0 / 30.0,
                    VfxFrameInputs::default().targets(&dynamic_linear_targets(true)),
                )
                .unwrap();
            let moved = one_polyline(&value).polyline.unwrap();
            assert_eq!(moved.points()[0], [4.0, -1.0, 0.0]);
            assert_eq!(moved.points()[3], [5.0, -1.0, 0.0]);
        }
    }
}

#[test]
fn static_polyline_direction_and_radial_coordinate_match_native_points() {
    // Final centers from 0x1403f6140, transformed back through the
    // current Binder for bLcl. Raw PICd 4 folds to coordinate mode 2.
    for (local, rbdt, straight, radial) in [
        (false, 2, [8., 19., 14.], [8.240771, 19.571833, 14.4213505]),
        (
            false,
            3,
            [9.5, 25., 10.25],
            [9.748769, 25.654654, 10.518408],
        ),
        (true, 2, [8., 19., 14.], [8.295542, 19.7093, 14.295542]),
        (
            true,
            3,
            [2., 22., 10.625],
            [1.9089235, 23.366148, 10.772999],
        ),
    ] {
        for (coordinate, has_cf, expected) in [
            (0, false, straight),
            (0, true, straight),
            (2, true, radial),
            (4, true, radial),
        ] {
            let mut file = polyline_fixture();
            file.emitters[0].particle_items[0].parent_influence_coord = coordinate;
            file.emitters[0].position = Default::default();
            let particle = &mut file.particles[0];
            particle.rotation_direction_base = rbdt;
            let AvfxParticleData::Polyline(data) = &mut particle.data else {
                unreachable!()
            };
            data.create_line_type = 0;
            data.is_local = local;
            data.length = curve(&[(0, 3.)]);
            if has_cf {
                data.cf = curve(&[(0, 1.)]);
            }
            let runtime = VfxRuntime::new(&file);
            let mut submissions = 0;
            runtime.sample_ambient(0., &mut |ctx, item, particle| {
                let AvfxParticleData::Polyline(data) = &particle.data else {
                    unreachable!()
                };
                let mut ctx = *ctx;
                ctx.motion.direction = [0.5, 2., -0.25];
                ctx.binder_base = EmitterBase {
                    binder_target: Some(-1),
                    linear: [[0., 2., 0.], [-1., 0., 0.], [0., 0., 0.5]],
                    ..EmitterBase::root([3., 7., 9.])
                };
                ctx.cached_xyz = Some([[1.; 3], [0.; 3], [8., 19., 11.]]);
                let ages = ctx.curve_ages();
                let ribbon = if polyline::needs_submitted_points(particle, data) {
                    let mut history = polyline::DrawHistory::default();
                    polyline::update_draw_history(
                        &mut history,
                        None,
                        &ctx,
                        item,
                        particle,
                        data,
                        ages,
                        || 0,
                    );
                    polyline::draw_history(&history, &ctx, item, particle, data, ages, ages)
                        .unwrap()
                } else {
                    let mut packets = Vec::new();
                    runtime.push_quad_at(&ctx, item, particle, ages, ages, &mut packets);
                    *packets.pop().unwrap().polyline.unwrap()
                };
                assert_eq!(ribbon.points()[0], [8., 19., 11.]);
                for (value, native) in ribbon.points()[3].into_iter().zip(expected) {
                    near(value, native);
                }
                submissions += 1;
            });
            assert_eq!(submissions, 1);
        }
    }
}

#[test]
fn local_connected_ribbons_match_native_binder_space_and_moving_history() {
    // Original 0x1403f15b0 and 0x1403f2c70, zero width, rotating/scaled
    // Binder, moving translation and independently moving particle.
    let expected_history = [
        [[8., 19., 11.]; 4],
        [
            [7., 20., 11.],
            [7.666733, 19.333267, 11.],
            [8.333466, 18.666534, 11.],
            [9., 18., 11.],
        ],
        [
            [6., 21., 11.],
            [7.333364, 19.666637, 11.],
            [8.666734, 18.333267, 11.],
            [10., 17., 11.],
        ],
    ];
    for (mode, edge) in [(0, false), (0, true), (1, false), (1, true)] {
        let mut file = polyline_fixture();
        let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
            unreachable!()
        };
        data.create_line_type = mode;
        data.use_edge = edge;
        data.is_local = true;
        data.connect_target = true;
        data.length = curve(&[(0, 30.)]);
        let runtime = VfxRuntime::new(&file);
        let mut history = polyline::DrawHistory::default();
        let mut submissions = 0;
        runtime.sample_ambient(0., &mut |ctx, item, particle| {
            let AvfxParticleData::Polyline(data) = &particle.data else {
                unreachable!()
            };
            let mut ctx = *ctx;
            for (i, expected) in expected_history.iter().enumerate() {
                let t = i as f32;
                ctx.binder_base = EmitterBase {
                    binder_target: Some(-1),
                    linear: [[0., 2., 0.], [-1., 0., 0.], [0., 0., 0.5]],
                    connected_points: Some([[4. + t, 7., 2.], [4. + t, 10., 2.]]),
                    ..EmitterBase::root([3. + t, 7. - t, 9.])
                };
                ctx.cached_xyz = Some([[1.; 3], [0.; 3], [8. - t, 19. + t, 11.]]);
                let ages = ctx.curve_ages();
                polyline::update_draw_history(
                    &mut history,
                    None,
                    &ctx,
                    item,
                    particle,
                    data,
                    ages,
                    || 0,
                );
                let ribbon =
                    polyline::draw_history(&history, &ctx, item, particle, data, ages, ages)
                        .unwrap();
                for (j, point) in ribbon.points().iter().enumerate() {
                    let native = if mode == 0 {
                        [-4. + t - j as f32, 15. + t, 10.]
                    } else {
                        expected[j]
                    };
                    for axis in 0..3 {
                        near(point[axis], native[axis]);
                    }
                }
                if mode == 0 {
                    near(ribbon.uv_span, 0.1);
                }
                submissions += 1;
            }
        });
        assert_eq!(submissions, 3);
    }
}

#[test]
fn static_weapon_ribbon_spans_element_three_and_five_with_regular_width() {
    for use_edge in [false, true] {
        let mut file = polyline_fixture();
        let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
            unreachable!()
        };
        data.create_line_type = 0;
        data.bind_weapon = true;
        data.is_local = true;
        data.use_edge = use_edge;
        data.point_count_end_distortion = 1;
        data.point_distortion = curve(&[(0, 4.)]);
        data.length = curve(&[(0, 0.1)]);
        let mut value = playback(&file);
        value.set_weapon_trail_points([Some([[1., 5., 2.], [40.; 3], [7., 5., 2.]]), None], &[]);
        let ribbon = one_polyline(&value).polyline.unwrap();
        assert_eq!(
            ribbon.points(),
            [[1., 5., 2.], [3., 5., 2.], [5., 5., 2.], [7., 5., 2.]]
        );
        assert_eq!(ribbon.point_end_distortion(), [0, 255, 255, 0]);
        assert_eq!(ribbon.widths, [1.; 3]);
        assert!(ribbon.weapon_edges.is_none());
    }
}

#[test]
fn static_point_distortion_consumes_three_draws_per_interior_point() {
    let mut file = polyline_fixture();
    let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.create_line_type = 0;
    data.length = curve(&[(0, 2.0)]);
    data.point_distortion = curve(&[(0, 0.25)]);
    data.bind_weapon = true; // With no weapon endpoints the client uses this center line.
    let words = super::super::VfxClientRandomState::from_words([1, 2, 3, 4]);
    let runtime = VfxRuntime::new(&file)
        .with_client_binder_random_state(words, super::super::VfxClientTrigMode::Sse2);
    let (mut first, mut second) = (Vec::new(), Vec::new());
    runtime.sample(0.0, &mut first);
    runtime.sample(0.0, &mut second);
    assert_eq!(first, second);
    assert_eq!(runtime.client_binder_random_state(), Some(words));
    let value = playback(&file);
    let state = value.state.as_ref().unwrap();
    let mut expected = state.client_random.borrow().clone();
    let offsets: [[f32; 3]; 2] = std::array::from_fn(|_| {
        polyline::position_history_point_distortion(
            0.25,
            std::array::from_fn(|_| expected.next_for_runtime(&value.runtime)),
        )
    });
    let actual = one_polyline(&value).polyline.unwrap();
    let mut points = polyline::linear_polyline_points([0.0; 3], [0.0, 0.0, 2.0], 4);
    for (point, offset) in points[1..3].iter_mut().zip(offsets) {
        *point = std::array::from_fn(|a| point[a] + offset[a]);
    }
    assert_eq!(actual.points(), points);
    assert_eq!(one_polyline(&value).polyline.unwrap(), actual);
}

#[test]
fn static_softness_uses_the_previous_submitted_points() {
    let mut file = polyline_fixture();
    let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.create_line_type = 0;
    data.length = curve(&[(0, 2.0)]);
    data.softness = curve(&[(0, 0.5)]);
    let mut value = playback(&file);
    let first = one_polyline(&value).polyline.unwrap();
    step(&mut value, 1.0);
    step(&mut value, 2.0);
    let second = one_polyline(&value);
    let points = second.polyline.as_deref().unwrap();
    let fresh = polyline::linear_polyline_points(
        second.position,
        [
            second.position[0],
            second.position[1],
            second.position[2] + 2.0,
        ],
        4,
    );
    let expected = polyline::soften_polyline_points(&fresh, first.points(), 0.5).unwrap();
    assert_eq!(points.points(), expected);
    assert_eq!(one_polyline(&value), second);
}

#[test]
fn polyline_prewarm_separates_properties_draw_geometry_and_cached_colors() {
    for history in [false, true] {
        for prewarm in [false, true] {
            let mut file = polyline_fixture();
            let item = &mut file.emitters[0].particle_items[0];
            item.start_frame = 4;
            item.start_frame_null_update = prewarm;
            file.particles[0].rotation_direction_base = 1;
            file.particles[0].gravity = curve(&[(0, 1.0)]);
            let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
                unreachable!()
            };
            data.create_line_type = i32::from(history);
            data.length = curve(&[(0, 2.0), (10, 12.0)]);
            data.width = curve(&[(0, 1.0), (10, 11.0)]);
            data.color_begin.alpha = Some(curve(&[(0, 0.2), (10, 0.7)]));
            let mut value = playback(&file);
            let first = one_polyline(&value);
            let polyline = first.polyline.as_deref().unwrap();
            let position = if prewarm { [3.0, 10.0, 0.0] } else { [0.0; 3] };
            for axis in 0..3 {
                near(polyline.points()[0][axis], position[axis]);
            }
            near(polyline.widths[0], 5.0);
            near(polyline.colors[0][3], 0.2);
            if history {
                assert_eq!(polyline.points(), [position; 4]);
            } else {
                near(polyline.points()[3][1], position[1] + 6.0);
            }
            assert_eq!(one_polyline(&value), first);
            step(&mut value, 1.0);
            let next = one_polyline(&value).polyline.unwrap();
            near(next.points()[0][0], 4.0);
            near(next.points()[0][1], if prewarm { 15.0 } else { 1.0 });
            near(next.widths[0], 6.0);
            near(next.colors[0][3], 0.4);
            if history {
                assert_eq!(next.points()[1], position);
            }
        }
    }
}

#[test]
fn continuous_polyline_tracks_submissions_across_skipped_draws_zero_updates_and_seek() {
    let mut file = polyline_fixture();
    // A file-wide staged admission failure still leaves the ordinary center-line writer active.
    file.emitters[0].emitter_type = Some(EmitterType::Unknown(99));
    let mut value = VfxPlayback::new(VfxRuntime::new(&file));
    assert!(value.fallback_reason().is_some());
    let first = one_polyline(&value).polyline.unwrap();
    assert_eq!(first.points(), [[0.0; 3]; 4]);
    value.advance(0.125).unwrap();
    value.advance(0.125).unwrap();
    let second = one_polyline(&value).polyline.unwrap();
    near(second.points()[0][0], 7.5);
    assert_eq!(second.points()[1..], [[0.0; 3]; 3]);
    assert_eq!(
        one_polyline(&value).polyline.as_deref(),
        Some(second.as_ref())
    );
    value.advance(0.0).unwrap();
    assert_eq!(
        one_polyline(&value).polyline.as_deref(),
        Some(second.as_ref())
    );
    assert!(value.update_to(0.0));
    assert_eq!(
        one_polyline(&value).polyline.as_deref(),
        Some(first.as_ref())
    );
}

#[test]
fn polyline_history_advances_on_submitted_draws_and_reads_are_stable() {
    let file = polyline_fixture();
    let mut value = playback(&file);
    assert_eq!(
        one_polyline(&value).polyline.unwrap().points(),
        [[0.0; 3]; 4]
    );

    step(&mut value, 1.0);
    step(&mut value, 2.0);
    step(&mut value, 4.0);
    let sampled = one_polyline(&value);
    assert_eq!(
        sampled.polyline.as_deref().unwrap().points(),
        [
            [3.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
        ]
    );
    assert_eq!(one_polyline(&value), sampled, "sampling is read-only");

    step(&mut value, 0.0);
    assert_eq!(
        one_polyline(&value).polyline,
        sampled.polyline,
        "zero updates do not shift history"
    );
    value.reset();
    assert_eq!(
        one_polyline(&value).polyline.unwrap().points(),
        [[0.0; 3]; 4]
    );
}

#[test]
fn staged_world_polyline_ignores_radial_cf() {
    let mut file = polyline_fixture();
    file.emitters[0].particle_items[0].parent_influence_coord = 0;
    let mut reference = playback(&file);
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.cf = curve(&[(0, 1.0)]);
    }
    let mut actual = playback(&file);
    assert_eq!(actual.fallback_reason(), None);
    for _ in 0..3 {
        assert_eq!(
            one_polyline(&actual).polyline,
            one_polyline(&reference).polyline
        );
        step(&mut actual, 1.0);
        step(&mut reference, 1.0);
    }
}

#[test]
fn staged_polyline_carries_the_selected_not_billboard_axis() {
    let mut file = polyline_fixture();
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.not_billboard = true;
        data.not_billboard_base_axis_type = 2;
    }
    let value = playback(&file);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(
        one_polyline(&value).polyline.unwrap().not_billboard_axis,
        Some([0.0, 0.0, 1.0])
    );

    let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.not_billboard_base_axis_type = 3;
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_some()
    );
}

#[test]
fn staged_polyline_point_distortion_advances_three_shared_draws_per_update() {
    let mut file = polyline_fixture();
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.point_distortion = curve(&[(0, 0.5)]);
    }
    let mut value = playback(&file);
    assert_eq!(value.fallback_reason(), None);

    step(&mut value, 1.0);
    let first = one_polyline(&value).polyline.unwrap();
    assert!(first.points()[0][0].abs() <= 0.5);
    assert!(first.points()[0][1].abs() <= 0.5);
    assert!(first.points()[0][2].abs() <= 0.5);
    assert_eq!(
        one_polyline(&value).polyline.as_deref(),
        Some(first.as_ref())
    );

    step(&mut value, 0.0);
    assert_eq!(
        one_polyline(&value).polyline.as_deref(),
        Some(first.as_ref())
    );
    step(&mut value, 2.0);
    let second = one_polyline(&value).polyline.unwrap();
    assert_eq!(second.points()[1], first.points()[0]);
    assert!((0.5..=1.5).contains(&second.points()[0][0]));
    assert!(second.points()[0][1].abs() <= 0.5);
    assert!(second.points()[0][2].abs() <= 0.5);
    assert_ne!(second.points()[0], first.points()[0]);

    value.reset();
    step(&mut value, 1.0);
    assert_eq!(
        one_polyline(&value).polyline.as_deref(),
        Some(first.as_ref())
    );
}

#[test]
fn staged_polyline_spline_resamples_submitted_history() {
    let mut file = polyline_fixture();
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.is_spline = true;
        data.length = curve(&[(0, 1.5)]);
    }
    let mut value = playback(&file);
    assert_eq!(value.fallback_reason(), None);

    let _ = one_polyline(&value);
    step(&mut value, 1.0);
    let _ = one_polyline(&value);
    step(&mut value, 2.0);
    let _ = one_polyline(&value);
    step(&mut value, 4.0);
    assert_eq!(
        one_polyline(&value).polyline.unwrap().points(),
        [
            [3.0, 0.0, 0.0],
            [2.5, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [1.5, 0.0, 0.0],
        ]
    );
}

#[test]
fn staged_unconnected_non_edge_local_spline_keeps_forward_uvs() {
    let mut file = polyline_fixture();
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.use_edge = false;
        data.is_spline = true;
        data.is_local = true;
        data.bind_weapon_type = 1;
        data.tag_number = 3;
        data.length = curve(&[(0, 1.5)]);
    }
    let mut value = playback(&file);
    assert_eq!(value.fallback_reason(), None);

    let _ = one_polyline(&value);
    step(&mut value, 1.0);
    let _ = one_polyline(&value);
    step(&mut value, 2.0);
    let _ = one_polyline(&value);
    step(&mut value, 4.0);
    let polyline = one_polyline(&value).polyline.unwrap();
    assert_eq!(
        polyline.points(),
        [
            [3.0, 0.0, 0.0],
            [2.5, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [1.5, 0.0, 0.0],
        ]
    );
    assert!(!polyline.reverse_uv);
    assert_eq!(polyline.uv_span, 1.0);
}

#[test]
fn staged_polyline_spline_invalid_length_does_not_fall_back_to_a_quad() {
    let mut file = polyline_fixture();
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.is_spline = true;
        data.length = curve(&[(0, 0.0)]);
    }
    let value = playback(&file);
    assert_eq!(value.fallback_reason(), None);
    assert!(quads(&value).is_empty());
}

#[test]
fn staged_non_edge_polyline_accepts_non_spline_local_history() {
    let mut file = polyline_fixture();
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.use_edge = false;
        data.is_local = true;
        data.point_count_end_distortion = 1;
    }
    let mut value = playback(&file);
    assert_eq!(value.fallback_reason(), None);

    let _ = one_polyline(&value);
    step(&mut value, 1.0);
    let _ = one_polyline(&value);
    step(&mut value, 2.0);
    let _ = one_polyline(&value);
    let polyline = one_polyline(&value).polyline.unwrap();
    assert!(!polyline.use_edge);
    assert_eq!(
        polyline.points(),
        [[1.0, 0.0, 0.0], [0.0; 3], [0.0; 3], [0.0; 3]]
    );
    assert_eq!(polyline.point_end_distortion(), [0, 255, 255, 0]);
}

#[test]
fn staged_sphere_model_polyline_keeps_shape_birth_and_history_motion() {
    let mut file = polyline_fixture();
    file.emitters[0].emitter_type = Some(EmitterType::SphereModel);
    file.emitters[0].data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
        generate_method: 3,
        divide_x: 4,
        divide_y: 2,
        radius: curve(&[(0, 2.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        ..Default::default()
    }));
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.use_edge = false;
    }
    let mut value = playback(&file);
    assert_eq!(
        one_polyline(&value).polyline.unwrap().points(),
        [[0.0, 2.0, 0.0]; 4]
    );

    step(&mut value, 1.0);
    step(&mut value, 2.0);
    assert_eq!(
        one_polyline(&value).polyline.unwrap().points(),
        [
            [1.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ]
    );
}

#[test]
fn staged_sphere_model_shape_counter_is_shared_across_creation_items() {
    let mut file = polyline_fixture();
    file.emitters[0].emitter_type = Some(EmitterType::SphereModel);
    file.emitters[0].data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
        generate_method: 3,
        divide_x: 4,
        divide_y: 2,
        radius: curve(&[(0, 2.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        ..Default::default()
    }));
    let second = file.emitters[0].particle_items[0];
    file.emitters[0].particle_items.push(second);
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.use_edge = false;
    }

    let value = playback(&file);
    assert_eq!(value.fallback_reason(), None);
    let values = quads(&value);
    assert_eq!(values.len(), 2);
    assert_eq!(
        values[0].polyline.as_deref().unwrap().points(),
        [[0.0, 2.0, 0.0]; 4]
    );
    let second = values[1].polyline.as_deref().unwrap();
    for point in second.points() {
        near(point[0], 0.0);
        near(point[1], 0.0);
        near(point[2], 2.0);
    }
}

#[test]
fn staged_shape_counter_ignores_capacity_rejections() {
    let mut file = polyline_fixture();
    let emitter = &mut file.emitters[0];
    emitter.emitter_type = Some(EmitterType::SphereModel);
    emitter.data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
        generate_method: 3,
        divide_x: 4,
        divide_y: 2,
        radius: curve(&[(0, 2.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        ..Default::default()
    }));
    emitter.child_limit = 1;
    emitter.create_count = curve(&[(0, 2.0)]);
    emitter.create_interval = curve(&[(0, 1.0)]);
    emitter.position = Default::default();
    emitter.particle_items[0].create_time = 0;
    file.particles[0].life = crate::parser::AvfxLife {
        enabled: true,
        value: 10.0,
        ..Default::default()
    };
    file.particles[0].position = Default::default();
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.use_edge = false;
    }

    let mut value = playback(&file);
    assert_eq!(
        one_polyline(&value).polyline.unwrap().points(),
        [[0.0, 2.0, 0.0]; 4]
    );
    let mut retired = false;
    let mut replacement = None;
    for _ in 0..30 {
        step(&mut value, 1.0);
        let values = quads(&value);
        if values.is_empty() {
            retired = true;
        } else if retired {
            replacement = values.into_iter().next().unwrap().polyline;
            break;
        }
    }
    let replacement = replacement.expect("capacity did not admit a replacement");
    for point in replacement.points() {
        near(point[0], 0.0);
        near(point[1], 0.0);
        near(point[2], 2.0);
    }
}

#[test]
fn default_polyline_cf_softness_match_original_positions_and_replay() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/polyline-history.json")).unwrap();
    // The point-writer capture supplies its TLS input. This public fixture
    // also runs emitter/property consumers, whose full native prefix is
    // not captured here, so compare positions with PnDs disabled. The full
    // point-writer matrix separately compares nonzero PnDs and exact RNG.
    for case in cases
        .iter()
        .filter(|c| c["production"] == true && c["distortion"] == 0)
    {
        let read = |name: &str| f32::from_bits(case[name].as_u64().unwrap() as u32);
        let mut file = polyline_fixture();
        // Binary-exact timestamps and key interval keep this point-writer
        // regression independent of Framework and curve interpolation rounding.
        file.particles[0].position.x = Some(curve(&[(0, 0.0), (32, 32.0)]));
        file.emitters[0].particle_items[0].create_time = 0;
        file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
        file.emitters[0].position = Default::default();
        file.emitters[0].emitter_type = Some(EmitterType::SphereModel);
        file.emitters[0].data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
            generate_method: 3,
            divide_x: 4,
            divide_y: 2,
            radius: curve(&[(0, 2.0)]),
            injection_speed: curve(&[(0, 0.0)]),
            ..Default::default()
        }));
        file.particles[0].rotation_direction_base = case["axis"].as_i64().unwrap() as i32;
        file.emitters[0].particle_items[0].parent_influence_coord =
            case["axis"].as_i64().unwrap() as i32;
        let AvfxParticleData::Polyline(data) = &mut file.particles[0].data else {
            unreachable!()
        };
        data.length = curve(&[(0, read("length"))]);
        data.cf = curve(&[(0, read("cf"))]);
        data.softness = curve(&[(0, read("softness"))]);
        data.point_distortion = curve(&[(0, read("distortion"))]);
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor(),
        );
        let check = |value: &VfxPlayback, index: usize| {
            assert_eq!(value.fallback_reason(), None, "{case}");
            let output = one_polyline(value);
            let row = &case["steps"][index];
            let points: Vec<[u32; 3]> = output
                .polyline
                .as_deref()
                .unwrap()
                .points()
                .iter()
                .map(|point| point.map(f32::to_bits))
                .collect();
            assert_eq!(
                serde_json::json!(points),
                row["points"],
                "{case} step {index}"
            );
            let random = value.client_binder_random_state();
            assert_eq!(one_polyline(value), output);
            assert_eq!(value.client_binder_random_state(), random);
        };
        check(&value, 0);
        let initial_random = value.client_binder_random_state();
        for (index, frames) in [7.5, 7.5, 0.0, 7.5, 7.5].into_iter().enumerate() {
            step(&mut value, frames);
            check(&value, index + 1);
        }
        value.reset();
        check(&value, 6);
        assert_eq!(value.client_binder_random_state(), initial_random);
        step(&mut value, 7.5);
        check(&value, 1);
    }
}

#[test]
fn staged_sphere_model_polyline_applies_cf_from_current_emitter_origin() {
    let mut file = polyline_fixture();
    file.emitters[0].particle_items[0].parent_influence_coord = 2;
    file.emitters[0].emitter_type = Some(EmitterType::SphereModel);
    file.emitters[0].data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
        generate_method: 3,
        divide_x: 4,
        divide_y: 2,
        radius: curve(&[(0, 2.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        ..Default::default()
    }));
    if let AvfxParticleData::Polyline(data) = &mut file.particles[0].data {
        data.cf = curve(&[(0, 1.0)]);
    }
    let mut value = playback(&file);
    assert_eq!(
        one_polyline(&value).polyline.unwrap().points(),
        [
            [0.0, 2.0, 0.0],
            [0.0, 2.25, 0.0],
            [0.0, 2.5, 0.0],
            [0.0, 2.75, 0.0],
        ]
    );

    step(&mut value, 1.0);
    let polyline = one_polyline(&value).polyline.unwrap();
    let points = polyline.points();
    near(points[0][1], 2.0);
    near(points[1][1], 2.25);
    near(points[2][1], 2.75);
    near(points[3][1], 3.25);
    let random = value.client_binder_random_state();
    assert_eq!(one_polyline(&value).polyline, Some(polyline));
    assert_eq!(value.client_binder_random_state(), random);
    value.reset();
    assert_eq!(
        one_polyline(&value).polyline.unwrap().points()[3],
        [0.0, 2.75, 0.0]
    );
}

#[test]
fn staged_sphere_model_accepts_first_speed_and_rejects_always_speed() {
    let mut file = polyline_fixture();
    file.emitters[0].emitter_type = Some(EmitterType::SphereModel);
    file.emitters[0].data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
        generate_method: 3,
        divide_x: 4,
        divide_y: 2,
        radius: curve(&[(0, 2.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        injection_speed_random: curve(&[(0, 1.0)]),
        ..Default::default()
    }));
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_none()
    );

    let Some(AvfxEmitterData::SphereModel(data)) = &mut file.emitters[0].data else {
        unreachable!()
    };
    data.injection_speed_random.random_type = 4;
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_some()
    );
    let Some(AvfxEmitterData::SphereModel(data)) = &mut file.emitters[0].data else {
        unreachable!()
    };
    data.injection_speed_random = AvfxCurve::default();
    data.radius = curve(&[(0, 1.0), (2, 2.0)]);
    file.emitters[0].any_direction = true;
    file.emitters[0].injection_angle[1] = curve(&[(0, 0.0), (2, 1.0)]);
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_none()
    );
}

#[test]
fn staged_sphere_model_random_lifetimes_are_per_instance_and_repeatable() {
    let mut file = polyline_fixture();
    file.emitters[0].emitter_type = Some(EmitterType::SphereModel);
    file.emitters[0].data = Some(AvfxEmitterData::SphereModel(SphereModelEmitterData {
        generate_method: 3,
        divide_x: 4,
        divide_y: 2,
        radius: curve(&[(0, 2.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        ..Default::default()
    }));
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].particle_items[0].create_count = 8;
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 12.0,
        value_random: 2.0,
        random_type: 0,
    };

    let sample_counts = |mut value: VfxPlayback| {
        let mut counts = vec![quads(&value).len()];
        for _ in 0..15 {
            step(&mut value, 1.0);
            counts.push(quads(&value).len());
        }
        counts
    };
    let first = sample_counts(playback(&file));
    let second = sample_counts(playback(&file));
    assert_eq!(first, second);
    assert_eq!(first[0], 8);
    assert_eq!(first[15], 0);
    assert!(first.iter().any(|&count| (1..8).contains(&count)));
    assert!(first.windows(2).all(|pair| pair[1] <= pair[0]));
}

#[test]
fn staged_point_random_lifetimes_are_per_instance_and_repeatable() {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.emitters[0].particle_items[0].create_time = 1;
    file.emitters[0].particle_items[0].create_count = 8;
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 12.0,
        value_random: 2.0,
        random_type: 4,
    };

    let sample_counts = |mut value: VfxPlayback| {
        assert!(value.fallback_reason().is_none());
        let mut counts = vec![quads(&value).len()];
        for _ in 0..16 {
            step(&mut value, 1.0);
            counts.push(quads(&value).len());
        }
        counts
    };
    let first = sample_counts(playback(&file));
    let second = sample_counts(playback(&file));
    assert_eq!(first, second);
    assert_eq!(first[0], 8);
    assert_eq!(first[16], 0);
    assert!(first.iter().any(|&count| (1..8).contains(&count)));
    assert!(first.windows(2).all(|pair| pair[1] <= pair[0]));
}

#[test]
fn staged_override_random_lifetimes_are_selected_once_per_instance() {
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    file.emitters[0].particle_items[0].create_count = 9;
    file.emitters[0].particle_items[0].override_life = true;
    file.emitters[0].particle_items[0].override_life_value = 12;
    file.emitters[0].particle_items[0].override_life_random = 2;
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 12.0,
        ..Default::default()
    };

    let sample_counts = |mut value: VfxPlayback| {
        assert!(value.fallback_reason().is_none());
        let mut counts = vec![quads(&value).len()];
        for _ in 0..16 {
            step(&mut value, 1.0);
            counts.push(quads(&value).len());
        }
        counts
    };
    let first = sample_counts(playback(&file));
    let second = sample_counts(playback(&file));
    assert_eq!(first, second);
    assert_eq!(first[0], 9);
    assert_eq!(first[16], 0);
    assert!(first.iter().any(|&count| (1..9).contains(&count)));
    assert!(first.windows(2).all(|pair| pair[1] <= pair[0]));

    file.particles[0].life.value = -1.0;
    let mut unlimited = playback(&file);
    step(&mut unlimited, 100.0);
    assert_eq!(quads(&unlimited).len(), 9);
}

#[test]
fn staged_negative_loop_starts_write_back_to_negative_instance_ages() {
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    file.emitters[0].loop_start = -2;
    file.emitters[0].loop_end = 3;
    file.particles[0].loop_start = -2;
    file.particles[0].loop_end = 3;
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 10.0,
        ..Default::default()
    };

    let mut value = playback(&file);
    step(&mut value, 4.0);
    let state = value.state.as_ref().unwrap();
    let particle = state.instances.particles(0).next().unwrap();
    near(particle.age, -1.0);
    near(particle.total_age, 4.0);

    step(&mut value, 1.0);
    let state = value.state.as_ref().unwrap();
    near(state.instances.curve_ages(0).local, -1.0);
    let particle = state.instances.particles(0).next().unwrap();
    near(particle.render_curve_age, -1.0);
    near(particle.age, 0.0);
    near(particle.total_age, 5.0);
    assert_eq!(quads(&value).len(), 1);

    step(&mut value, 20.0);
    assert_eq!(quads(&value).len(), 1);
}

#[test]
fn staged_unbound_simple_powder_keeps_slot_lifecycles_and_repeatable_state() {
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    file.emitters[0].particle_items[0].parent_influence_coord = 2;
    file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Powder),
        collision_type: -1,
        life: AvfxLife {
            enabled: true,
            value: 20.0,
            ..Default::default()
        },
        simple_anim_enable: true,
        simple: Some(AvfxParticleSimple {
            create_count: 3,
            create_interval: 2,
            create_interval_count: 1,
            create_interval_life: 4,
            create_new_after_delete: true,
            block_num: 1,
            injection_model_index: -1,
            injection_vertex_bind_model_index: -1,
            coord_accuracy: [1.0; 3],
            scale_start: [1.0; 2],
            scale_end: [1.0; 2],
            scale_rand_x: [1.0; 2],
            scale_rand_y: [1.0; 2],
            uv_cell: [1; 2],
            colors: [[255; 4]; 4],
            frames: [0, 1, 2, 4],
            ..Default::default()
        }),
        data: AvfxParticleData::Powder {
            use_character_movement: false,
            use_character_location: false,
            is_lightning: false,
            directional_light_type: 0,
            center_offset: 0.0,
        },
        ..Default::default()
    };
    file.particles[0].position.x = Some(curve(&[(0, 0.0), (20, 20.0)]));

    let counts = |mut value: VfxPlayback| {
        let mut counts = vec![quads(&value).len()];
        for _ in 0..3 {
            step(&mut value, 2.0);
            let first = quads(&value);
            assert_eq!(quads(&value), first);
            counts.push(first.len());
        }
        counts
    };
    let first = counts(playback(&file));
    let second = counts(playback(&file));
    assert_eq!(first, second);
    // Slots start waiting. At frame 2 the delayed second slot activates;
    // f32 accumulation reaches the third slot's delay on the later input.
    assert_eq!(first, [0, 2, 2, 3]);

    let mut bound_file = file.clone();
    bound_file.particles[0].simple.as_mut().unwrap().bind_parent = true;
    let mut bound = playback(&bound_file);
    assert!(quads(&bound).is_empty());
    step(&mut bound, 0.1);
    let birth_position = quads(&bound)[0].position[0];
    step(&mut bound, 4.0);
    let followed_position = quads(&bound)[0].position[0];
    assert!(birth_position.is_finite() && followed_position.is_finite());

    for mutate in 0..8 {
        let mut unsupported = file.clone();
        let simple = unsupported.particles[0].simple.as_mut().unwrap();
        match mutate {
            0 => simple.injection_position_type = 3,
            1 => {
                simple.injection_direction_type = 5;
                simple.velocity_max = 1.;
            }
            2 => simple.base_direction_type = 5,
            3 => {
                simple.injection_position_type = 1;
                simple.injection_model_index = 0;
            }
            4 => simple.injection_vertex_bind_model_index = 0,
            5 => {
                let AvfxParticleData::Powder {
                    use_character_movement,
                    ..
                } = &mut unsupported.particles[0].data
                else {
                    unreachable!()
                };
                *use_character_movement = true;
            }
            6 => {
                let AvfxParticleData::Powder {
                    use_character_location,
                    ..
                } = &mut unsupported.particles[0].data
                else {
                    unreachable!()
                };
                *use_character_location = true;
            }
            _ => {
                unsupported.particles[0]
                    .simple
                    .as_mut()
                    .unwrap()
                    .create_interval_on_movement = 1.0;
            }
        }
        let playback = VfxPlayback::new(VfxRuntime::new(&unsupported));
        if mutate >= 6 {
            assert_eq!(
                playback.fallback_reason(),
                None,
                "inactive movement fields {mutate}"
            );
        } else {
            let reason = playback.fallback_reason().unwrap();
            if mutate == 5 {
                assert!(reason.contains("CIM"));
            }
        }
    }
}

#[test]
fn simple_line_birth_position_and_velocity_use_particle_basis() {
    let mut file = simple_line_fixture();
    file.particles[0].simple.as_mut().unwrap().create_area = [0.3, 0.4, 0.5];
    let sample = |file: &AvfxFile| {
        let mut value = playback(file);
        assert!(quads(&value).is_empty());
        step(&mut value, 0.1);
        let initial = one_simple_line(&value);
        step(&mut value, 5.0);
        step(&mut value, 1.0);
        let age = value
            .state
            .as_ref()
            .unwrap()
            .powder_states
            .borrow()
            .values()
            .next()
            .unwrap()
            .slots[0]
            .age;
        ([initial, one_simple_line(&value)], age)
    };
    let (base, _) = sample(&file);
    file.particles[0].rotation.z = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.particles[0].scale = AvfxCurve3Axis {
        x: Some(curve(&[(0, -2.0)])),
        y: Some(curve(&[(0, 3.0)])),
        z: Some(curve(&[(0, 4.0)])),
        ..Default::default()
    };
    let (actual, age) = sample(&file);
    for (source, target) in base.iter().zip(&actual) {
        let [x, y, z] = source.position;
        for (got, want) in target
            .position
            .into_iter()
            .zip([-3.0 * y, -2.0 * x, 4.0 * z])
        {
            near(got, want);
        }
        let [x, y, z] = source.line.unwrap().endpoint_offset.unwrap();
        for (got, want) in target
            .line
            .unwrap()
            .endpoint_offset
            .unwrap()
            .into_iter()
            .zip([-3.0 * y, -2.0 * x, 4.0 * z])
        {
            near(got, want);
        }
    }
    // Decay is applied after the rotated velocity has entered world axes.
    file.particles[0].simple.as_mut().unwrap().coord_accuracy = [1.0, 0.5, 1.0];
    let (decayed, _) = sample(&file);
    let motion: [f32; 3] =
        std::array::from_fn(|axis| actual[1].position[axis] - actual[0].position[axis]);
    let ratios = [
        1.0,
        0.1 * (1.0 - 0.5_f32.powi((age * 10.0).round() as i32)) / age,
        1.0,
    ];
    for axis in 0..3 {
        near(
            decayed[1].position[axis],
            actual[0].position[axis] + motion[axis] * ratios[axis],
        );
    }
}

#[test]
fn simple_line_prewarm_replays_steps_and_rebirth_resets_draw_history() {
    let mut file = simple_line_fixture();
    let mut explicit = playback(&file);
    assert!(quads(&explicit).is_empty());
    step(&mut explicit, 0.1);
    let born = one_simple_line(&explicit);
    assert_eq!(born.position, [0.0; 3]);
    assert_eq!(born.line.unwrap().endpoint_offset, Some([0.0; 3]));

    let mut reference = playback(&file);
    for _ in 0..20 {
        step(&mut reference, 1.0);
    }
    let expected = one_simple_line(&reference);
    file.emitters[0].particle_items[0].start_frame = 20;
    file.emitters[0].particle_items[0].start_frame_null_update = true;
    let prewarmed = playback(&file);
    let actual = one_simple_line(&prewarmed);
    for axis in 0..3 {
        near(actual.position[axis], expected.position[axis]);
    }
    assert_eq!(
        actual.line.unwrap().endpoint_offset,
        expected.line.unwrap().endpoint_offset
    );
    assert_eq!(one_simple_line(&prewarmed), actual);
    let mut collapsed_file = file.clone();
    collapsed_file.emitters[0].particle_items[0].start_frame = 0;
    let mut collapsed = playback(&collapsed_file);
    step(&mut collapsed, 20.0);
    assert_ne!(one_simple_line(&collapsed).position, actual.position);

    let mut rebirth_file = simple_line_fixture();
    rebirth_file.particles[0].position.x = Some(curve(&[(0, 0.0), (20, 20.0)]));
    let simple = rebirth_file.particles[0].simple.as_mut().unwrap();
    simple.create_interval_life = 1;
    simple.create_new_after_delete = true;
    let mut value = playback(&rebirth_file);
    step(&mut value, 0.1);
    let _ = one_simple_line(&value);
    step(&mut value, 1.0);
    let recreated = one_simple_line(&value);
    near(recreated.position[0], 0.1);
    assert_eq!(recreated.line.unwrap().endpoint_offset, Some([0.0; 3]));
    assert_eq!(one_simple_line(&value), recreated);
}

#[test]
fn simple_line_history_uses_actual_sample_cadence_and_repeated_reads_are_stable() {
    let file = simple_line_fixture();
    let mut value = playback(&file);
    assert!(quads(&value).is_empty());
    step(&mut value, 0.1);
    let initial = one_simple_line(&value);
    assert_eq!(initial.line.unwrap().endpoint_offset, Some([0.0; 3]));
    assert_eq!(one_simple_line(&value), initial, "sampling is read-only");

    step(&mut value, 1.0);
    let first = one_simple_line(&value);
    assert_eq!(one_simple_line(&value), first, "cached delta is stable");
    step(&mut value, 1.0);
    step(&mut value, 3.0);
    let skipped = one_simple_line(&value);
    let expected: [f32; 3] =
        std::array::from_fn(|axis| skipped.position[axis] - first.position[axis]);
    let actual = skipped.line.unwrap().endpoint_offset.unwrap();
    for axis in 0..3 {
        near(actual[axis], expected[axis]);
    }
    assert_eq!(
        one_simple_line(&value),
        skipped,
        "read does not consume history"
    );
    step(&mut value, 0.0);
    assert_eq!(
        one_simple_line(&value).line.unwrap().endpoint_offset,
        skipped.line.unwrap().endpoint_offset,
        "zero updates reuse the submitted endpoint delta"
    );
}

#[test]
fn simple_line_slots_use_model_vertex_and_normal_at_birth() {
    // 0x1403e52f0 / 0x1403e5970 / 0x1403ecf20 on retail 2026.11.03:
    // model vertex order 2,0,1; pairs of slots share the head's input.
    use crate::parser::{VfxEmitVertex, VfxModelGeometry};
    let mut file = simple_line_fixture();
    file.models.push(VfxModelGeometry {
        emit_vertex_numbers: vec![2, 0, 1],
        emit_vertices: [
            ([2., 1., 3.], [0., -4., 3.]),
            ([0., 5., 2.], [0., 0., -1.]),
            ([-1., 3., 2.], [3., 4., 0.]),
        ]
        .map(|(position, normal)| VfxEmitVertex {
            position,
            normal,
            ..Default::default()
        })
        .to_vec(),
        ..Default::default()
    });
    file.particles[0].position.x = Some(curve(&[(0, 5.)]));
    file.particles[0].position.y = Some(curve(&[(0, 6.)]));
    file.particles[0].position.z = Some(curve(&[(0, 7.)]));
    file.particles[0].rotation.z = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.particles[0].scale = AvfxCurve3Axis {
        x: Some(curve(&[(0, 2.)])),
        y: Some(curve(&[(0, 3.)])),
        z: Some(curve(&[(0, 4.)])),
        ..Default::default()
    };
    for (bound, first, third) in [
        (
            -1,
            [-3.9999723, 4.000084, 14.999664],
            [2.0001261, 9.999832, 18.999962],
        ),
        (
            0,
            [-3.9799776, 4.0543385, 14.932314],
            [2.0815072, 9.966157, 18.973305],
        ),
    ] {
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.injection_position_type = 1;
        simple.injection_direction_type = 5;
        simple.injection_model_index = 0;
        simple.injection_vertex_bind_model_index = bound;
        simple.create_count = 3;
        simple.create_interval = 0;
        simple.block_num = 2;
        simple.velocity_min = 2.;
        simple.velocity_max = 2.;
        let mut value = playback(&file);
        assert_eq!(value.fallback_reason(), None);
        step(&mut value, 0.1);
        let state = value.state.as_ref().unwrap().powder_states.borrow();
        let slots = &state.values().next().unwrap().slots;
        for (i, (pos, velocity)) in [
            (first, [-4.8, 2.4, 0.]),
            (first, [-4.8, 2.4, 0.]),
            (third, [4.8, 0., 4.8]),
        ]
        .into_iter()
        .enumerate()
        {
            for (a, b) in slots[i]
                .birth_position
                .into_iter()
                .chain(slots[i].velocity)
                .zip(pos.into_iter().chain(velocity))
            {
                assert!(
                    (a - b).abs() < 0.00002,
                    "slot {i} bound={bound}: {a} != {b}"
                );
            }
        }
    }
}

#[test]
fn retained_smpl_slots_are_required_at_the_first_actual_particle_birth() {
    let mut file = powder_motion_fixture(1, true, -1, 0.0);
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_model_index = -1;
    file.emitters[0].create_count = curve(&[(0, 0.0), (4, 1.0)]);
    file.emitters[0].create_interval = curve(&[(0, 1.0)]);
    file.emitters[0].particle_items[0].create_time = 0;

    let mut live = playback(&file);
    let failure = (1..=8)
        .find(|_| {
            live.advance(1.0 / crate::AVFX_FPS).unwrap();
            live.fallback_reason().is_some()
        })
        .expect("periodic item should have produced a Powder instance");
    assert!(failure >= 2);
    let reason = live.fallback_reason().unwrap();
    assert!(
        reason.contains("retained slot position at instance"),
        "{reason}"
    );

    file.emitters[0].create_count = curve(&[(0, 0.0)]);
    let mut silent = playback(&file);
    for _ in 0..8 {
        step(&mut silent, 1.0);
        assert!(quads(&silent).is_empty());
    }

    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_model_index = 0;
    file.models[0].emit_vertex_numbers = vec![99];
    let malformed = VfxPlayback::new(VfxRuntime::new(&file));
    let reason = malformed.fallback_reason().unwrap();
    assert!(
        reason.contains("model position") && !reason.contains("at instance"),
        "{reason}"
    );
}

#[test]
fn captured_smpl_slots_keep_individual_positions_and_block_head_velocities() {
    use super::super::VfxSimpleSlotCaptures;

    // First allocation on page B of a controlled original 0x1403e5100
    // construction. The 3-slot block has BlkN=2 and no emission model.
    let mut bytes = vec![0; 240];
    for (i, slot) in bytes.chunks_exact_mut(80).enumerate() {
        let axis = (i + 1) % 3;
        slot[0x1c + 4 * axis..0x20 + 4 * axis].copy_from_slice(&(-1.0_f32).to_le_bytes());
        slot[0x2c..0x30].copy_from_slice(&(2.0 + i as f32).to_le_bytes());
        for (lane, word) in [1000 * i as i16, 8000, -16000].into_iter().enumerate() {
            slot[0x44 + 2 * lane..0x46 + 2 * lane].copy_from_slice(&word.to_le_bytes());
        }
    }
    for mut file in [
        simple_line_fixture(),
        powder_motion_fixture(1, true, -1, 0.),
    ] {
        file.models.clear();
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.injection_position_type = 1;
        simple.injection_direction_type = 5;
        simple.injection_model_index = -1;
        simple.injection_vertex_bind_model_index = -1;
        simple.bind_parent = true;
        simple.create_count = 3;
        simple.create_interval = 0;
        simple.block_num = 2;
        simple.velocity_min = 2.;
        simple.velocity_max = 2.;
        let capture = |id, bytes: Vec<u8>| {
            std::sync::Arc::new(VfxSimpleSlotCaptures([(0, [(id, bytes)].into())].into()))
        };
        let runtime = VfxRuntime::new(&file);
        assert!(
            runtime
                .clone()
                .with_simple_slot_captures(capture(1, vec![0; 239]))
                .is_err()
        );
        let mut invalid = bytes.clone();
        invalid[0x2c..0x30].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(
            runtime
                .clone()
                .with_simple_slot_captures(capture(1, invalid))
                .is_err()
        );
        // The raw normal at slot 1 is never used once the head's velocity is copied.
        let mut unused = bytes.clone();
        unused[80 + 0x1c..80 + 0x20].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(
            runtime
                .clone()
                .with_simple_slot_captures(capture(1, unused))
                .is_ok()
        );
        let missing = VfxPlayback::new(
            runtime
                .clone()
                .with_simple_slot_captures(capture(0, bytes.clone()))
                .unwrap(),
        );
        assert!(missing.fallback_reason().unwrap().contains("at instance 1"));
        let mut value = VfxPlayback::new(
            runtime
                .with_simple_slot_captures(capture(1, bytes.clone()))
                .unwrap(),
        );
        for _ in 0..2 {
            assert_eq!(value.fallback_reason(), None);
            step(&mut value, 0.1);
            let states = value.state.as_ref().unwrap().powder_states.borrow();
            let slots = &states[&1].slots;
            assert_eq!(
                slots.iter().map(|s| s.birth_position).collect::<Vec<_>>(),
                [[0., 0.5, -1.], [0.09375, 0.75, -1.5], [0.25, 1., -2.],]
            );
            assert_eq!(
                slots.iter().map(|s| s.velocity).collect::<Vec<_>>(),
                [[0., -2., 0.], [0., -2., 0.], [-2., 0., 0.],]
            );
            drop(states);
            assert_eq!(quads(&value), quads(&value));
            value.reset();
        }
    }
}

#[test]
fn both_smpl_draws_read_each_captured_binding_before_applying_the_parent_matrix() {
    use super::super::VfxSimpleSlotCaptures;

    let mut bytes = vec![0; 240];
    for (i, slot) in bytes.chunks_exact_mut(80).enumerate() {
        slot[0x44..0x4a].copy_from_slice(&[25, 206, 100, 60, 176, i as u8 * 50]);
        slot[0x2c..0x30].copy_from_slice(&(2.0 + i as f32).to_le_bytes());
        slot[0x30..0x34].copy_from_slice(&(10.0 + i as f32).to_le_bytes());
    }
    for mut file in [simple_line_fixture(), powder_motion_fixture(1, true, 7, 1.)] {
        file.models.clear();
        let particle = &mut file.particles[0];
        particle.position = AvfxCurve3Axis {
            x: Some(curve(&[(0, 5.)])),
            y: Some(curve(&[(0, 6.)])),
            z: Some(curve(&[(0, 7.)])),
            ..Default::default()
        };
        particle.rotation.z = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
        particle.scale = AvfxCurve3Axis {
            x: Some(curve(&[(0, 2.)])),
            y: Some(curve(&[(0, 3.)])),
            z: Some(curve(&[(0, 4.)])),
            ..Default::default()
        };
        let simple = particle.simple.as_mut().unwrap();
        simple.injection_position_type = 1;
        simple.injection_model_index = -1;
        simple.injection_vertex_bind_model_index = 7;
        simple.bind_parent = true;
        simple.block_num = 2;
        simple.create_count = 3;
        simple.create_interval = 0;
        simple.velocity_flattery_rate = 1.;
        simple.velocity_flattery_speed = 0.;
        let captures = std::sync::Arc::new(VfxSimpleSlotCaptures(
            [(0, [(1, bytes.clone())].into())].into(),
        ));
        let mut value = VfxPlayback::new(
            VfxRuntime::new(&file)
                .with_simple_slot_captures(captures)
                .unwrap(),
        );
        step(&mut value, 0.1);
        let output = quads(&value);
        assert_eq!(output.len(), 3);
        for (q, expected) in output.iter().zip([
            [29., 18., 7.],
            [31.400002, 19.2, 29.],
            [33.800003, 20.400002, 55.],
        ]) {
            for (got, want) in q.position.into_iter().zip(expected) {
                assert!((got - want).abs() < 1e-5, "{got} != {want}");
            }
        }
    }
}

#[test]
fn simple_line_history_resets_and_rejects_unsupported_bindings() {
    let mut file = simple_line_fixture();
    let mut value = playback(&file);
    assert!(quads(&value).is_empty());
    step(&mut value, 0.1);
    let _ = one_simple_line(&value);
    step(&mut value, 4.0);
    step(&mut value, 1.0);
    let moved = one_simple_line(&value);
    assert_ne!(moved.line.unwrap().endpoint_offset, Some([0.0; 3]));
    value.reset();
    assert!(quads(&value).is_empty());
    step(&mut value, 0.1);
    assert_eq!(
        one_simple_line(&value).line.unwrap().endpoint_offset,
        Some([0.0; 3])
    );

    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_model_index = 0;
    // SIPT=0 and SIDT=0 never consult IJMN. Model positions do.
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_none()
    );
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_position_type = 1;
    let fallback = VfxPlayback::new(VfxRuntime::new(&file));
    assert!(fallback.fallback_reason().is_some());
}

#[test]
fn point_root_zero_direction_survives_staged_rotation_and_prewarm() {
    for kind in [
        ParticleType::Quad,
        ParticleType::Model,
        ParticleType::LightModel,
    ] {
        let mut file = if kind == ParticleType::Quad {
            fixture()
        } else {
            mesh_fixture(kind)
        };
        let curve3 = |values: [f32; 3]| AvfxCurve3Axis {
            x: Some(curve(&[(0, values[0])])),
            y: Some(curve(&[(0, values[1])])),
            z: Some(curve(&[(0, values[2])])),
            ..Default::default()
        };
        file.emitters[0].rotation = curve3([0.7, -0.4, 0.9]);
        file.emitters[0].scale = curve3([-2.0, 3.0, 4.0]);
        file.particles[0].position = curve3([0.2, 0.3, 0.4]);
        file.particles[0].rotation_direction_base = rotation_direction_base::NONE;
        for mode in [0, 1, 2, 3, 8] {
            file.emitters[0].particle_items[0].parent_influence_coord = mode;
            file.emitters[0].particle_items[0].start_frame = 2;
            file.emitters[0].particle_items[0].start_frame_null_update = true;
            let mut reference = playback(&file);
            let mut directed = file.clone();
            directed.emitters[0].particle_items[0].local_direction = 1;
            let mut actual = playback(&directed);
            for delta in [0.0, 1.0, 4.0, 0.5] {
                step(&mut reference, delta);
                step(&mut actual, delta);
                let mut expected = (Vec::new(), Vec::new());
                let mut got = (Vec::new(), Vec::new());
                reference.sample(&mut expected.0, &mut expected.1);
                actual.sample(&mut got.0, &mut got.1);
                assert!(!expected.0.is_empty() || !expected.1.is_empty());
                assert_eq!(got, expected, "{kind:?} PICd={mode} delta={delta}");
            }
        }
    }
}

#[test]
fn normalized_picd_modes_share_staged_parent_semantics() {
    for (raw, normalized) in [(4, 2), (5, 3), (6, 0), (7, 1), (9, 8)] {
        let mut raw_file = fixture();
        raw_file.emitters[0].particle_items[0].parent_influence_coord = raw;
        let mut normalized_file = raw_file.clone();
        normalized_file.emitters[0].particle_items[0].parent_influence_coord = normalized;
        let mut raw_playback = playback(&raw_file);
        let mut normalized_playback = playback(&normalized_file);
        assert_eq!(raw_playback.fallback_reason(), None, "raw PICd={raw}");
        assert_eq!(
            normalized_playback.fallback_reason(),
            None,
            "normalized PICd={normalized}"
        );
        for delta in [0.0, 1.0, 4.0, 0.5] {
            step(&mut raw_playback, delta);
            step(&mut normalized_playback, delta);
            assert_eq!(
                quads(&raw_playback),
                quads(&normalized_playback),
                "PICd={raw} normalized={normalized} delta={delta}"
            );
        }
    }
}

#[test]
fn emitter_vr_is_inert_for_zero_velocity_staged_roots() {
    let mut file = fixture();
    let mut baseline = playback(&file);
    for axis in 0..3 {
        file.emitters[0].rotation_velocity[axis] = curve(&[(0, 0.3 + axis as f32)]);
        file.emitters[0].rotation_velocity_random[axis] = curve(&[(0, 0.7)]);
    }
    let mut actual = playback(&file);
    for delta in [0.0, 1.0, 4.0, 0.5, 20.0] {
        step(&mut baseline, delta);
        step(&mut actual, delta);
        assert_eq!(quads(&actual), quads(&baseline));
    }
}

#[test]
fn staged_child_emitter_vr_reaches_particle_geometry_at_birth_and_prepare() {
    let mut file = fixture();
    let mut child = file.emitters[0].clone();
    child.position = Default::default();
    child.rotation_velocity[0] = curve(&[(0, std::f32::consts::FRAC_PI_2)]);
    child.particle_items[0].parent_influence_coord = 2;
    child.particle_items[0].create_time = 1;
    child.create_interval = curve(&[(0, 1000.0)]);
    let root = &mut file.emitters[0];
    root.emitter_type = Some(EmitterType::ConeModel);
    root.data = Some(AvfxEmitterData::ConeModel(particle_oracle_cone()));
    root.position = Default::default();
    root.create_interval = curve(&[(0, 1000.0)]);
    root.emitter_items = std::mem::take(&mut root.particle_items);
    root.emitter_items[0].create_time = 1;
    root.emitter_items[0].target_index = 1;
    file.emitters.push(child);
    let mut value = playback(&file);
    let mut positions = Vec::new();
    for delta in [0., 0., 2.5, 0.5, 4.] {
        step(&mut value, delta);
        let drawn = quads(&value);
        positions.push(drawn[0].position);
        assert_eq!(quads(&value), drawn);
    }
    // One 0.125 displacement at construction and one per Prepare, including
    // zero deltas. Ordinary Draw is read-only.
    for (index, position) in positions.iter().enumerate() {
        assert_eq!(position[0], 0.0);
        assert_eq!(position[1], -0.125 * (index + 2) as f32);
        assert!(position[2].abs() < 4e-8);
    }
    value.reset();
    for (delta, expected) in [0., 0., 2.5, 0.5, 4.].into_iter().zip(positions) {
        step(&mut value, delta);
        assert_eq!(quads(&value)[0].position, expected);
    }
}

fn gravity_fixture(kind: ParticleType) -> AvfxFile {
    let mut file = if kind == ParticleType::Quad {
        fixture()
    } else {
        mesh_fixture(kind)
    };
    file.emitters[0].particle_items[0].create_time = 1;
    file.particles[0].gravity = curve(&[(0, 1.0)]);
    file
}

fn heights(value: &VfxPlayback) -> Vec<f32> {
    let mut quads = Vec::new();
    let mut meshes = Vec::new();
    value.sample(&mut quads, &mut meshes);
    quads
        .iter()
        .map(|p| p.position[1])
        .chain(meshes.iter().map(|p| p.position[1]))
        .collect()
}

#[test]
fn gravity_retains_update_history_and_sampling_is_read_only() {
    for kind in [
        ParticleType::Quad,
        ParticleType::Model,
        ParticleType::LightModel,
    ] {
        let file = gravity_fixture(kind);
        let mut split = playback(&file);
        step(&mut split, 1.0);
        step(&mut split, 1.0);
        near(heights(&split)[0], 3.0);
        near(heights(&split)[0], 3.0);
        step(&mut split, 0.0);
        near(heights(&split)[0], 3.0);
        let mut whole = playback(&file);
        step(&mut whole, 2.0);
        near(heights(&whole)[0], 4.0);
        split.reset();
        near(heights(&split)[0], 0.0);
    }
}

#[test]
fn first_random_gravity_keeps_one_instance_coefficient_and_update_history() {
    let mut file = gravity_fixture(ParticleType::Quad);
    file.particles[0].gravity = curve(&[(0, 0.0)]);
    file.particles[0].gravity_random = AvfxCurve {
        random_type: 1,
        ..curve(&[(0, 1.0), (10, 3.0)])
    };
    let mut split = playback(&file);
    step(&mut split, 1.0);
    let first = heights(&split)[0];
    assert!(first > 0.0 && first < 1.3);
    step(&mut split, 1.0);
    let second = heights(&split)[0];
    // The same First coefficient scales amplitudes 1.2 and 1.4.
    near(second / first, 1.0 + (1.2 + 1.4) / 1.2);

    let mut replay = playback(&file);
    step(&mut replay, 1.0);
    step(&mut replay, 1.0);
    near(heights(&replay)[0], second);
}

#[test]
fn always_gravity_redraws_on_zero_delta_callbacks_without_moving_until_next_step() {
    for kind in [
        ParticleType::Quad,
        ParticleType::Model,
        ParticleType::LightModel,
    ] {
        for emitter_random in [false, true] {
            let mut file = gravity_fixture(kind);
            file.emitters[0].gravity = curve(&[(0, 0.0)]);
            file.particles[0].gravity = curve(&[(0, 0.0)]);
            if emitter_random {
                file.emitters[0].particle_items[0].create_time = 0;
                file.emitters[0].create_interval = curve(&[(0, 1.0)]);
            }
            let random = AvfxCurve {
                random_type: 4,
                ..curve(&[(0, 10.0)])
            };
            if emitter_random {
                file.emitters[0].gravity_random = random;
            } else {
                file.particles[0].gravity_random = random;
            }

            let mut with_zero = playback(&file);
            step(&mut with_zero, 1.0);
            let before_zero = heights(&with_zero);
            assert_eq!(before_zero, heights(&with_zero));
            step(&mut with_zero, 0.0);
            assert_eq!(before_zero, heights(&with_zero));
            step(&mut with_zero, 1.0);
            let after_zero = heights(&with_zero);

            let mut without_zero = playback(&file);
            step(&mut without_zero, 1.0);
            step(&mut without_zero, 1.0);
            let without_zero_heights = heights(&without_zero);
            let index = if emitter_random {
                after_zero.len() - 1
            } else {
                0
            };
            assert_eq!(after_zero.len(), without_zero_heights.len());
            assert!(
                (after_zero[index] - without_zero_heights[index]).abs() > 1.0e-5,
                "kind={kind:?}, emitter_random={emitter_random}, before={before_zero:?}, after={after_zero:?}, direct={without_zero_heights:?}"
            );

            let mut replay = playback(&file);
            step(&mut replay, 1.0);
            step(&mut replay, 0.0);
            step(&mut replay, 1.0);
            assert_eq!(after_zero, heights(&replay));

            if emitter_random {
                file.emitters[0].gravity_random.random_type = 1;
            } else {
                file.particles[0].gravity_random.random_type = 1;
            }
            let mut first_with_zero = playback(&file);
            step(&mut first_with_zero, 1.0);
            step(&mut first_with_zero, 0.0);
            step(&mut first_with_zero, 1.0);
            let mut first_without_zero = playback(&file);
            step(&mut first_without_zero, 1.0);
            step(&mut first_without_zero, 1.0);
            assert_eq!(heights(&first_with_zero), heights(&first_without_zero));
        }
    }
}

#[test]
fn emitter_first_random_gravity_moves_births_with_stable_state() {
    let mut file = gravity_fixture(ParticleType::Quad);
    file.emitters[0].gravity = curve(&[(0, 0.0)]);
    file.particles[0].gravity = curve(&[(0, 0.0)]);
    file.emitters[0].gravity_random = AvfxCurve {
        random_type: 2,
        ..curve(&[(0, -1.0)])
    };
    let mut value = playback(&file);
    step(&mut value, 1.0);
    let first = heights(&value)[0];
    assert!(first >= 0.0 && first <= 1.0);
    step(&mut value, 1.0);
    near(heights(&value)[0], first * 3.0);
}

#[test]
fn gravity_prewarm_and_newborn_preparation_use_type_specific_phases() {
    for kind in [
        ParticleType::Quad,
        ParticleType::Model,
        ParticleType::LightModel,
    ] {
        for null_update in [false, true] {
            let mut file = gravity_fixture(kind);
            file.particles[0].gravity = curve(&[(0, 0.0), (20, 20.0)]);
            let item = &mut file.emitters[0].particle_items[0];
            item.start_frame = 2;
            item.start_frame_null_update = null_update;
            let warm = if null_update && kind != ParticleType::Quad {
                1.0
            } else {
                0.0
            };
            let mut initial = playback(&file);
            near(heights(&initial)[0], warm);
            step(&mut initial, 2.0);
            // Normal gravity samples current age 4, after property caching at 2.
            near(heights(&initial)[0], warm * 3.0 + 16.0);

            file.emitters[0].particle_items[0].generate_delay = 1;
            let mut delayed = playback(&file);
            assert!(heights(&delayed).is_empty());
            step(&mut delayed, 2.0);
            // A newborn retains the last prewarm delta (1); assigned age
            // without prewarm retains the constructor's zero delta.
            let born = if null_update { warm * 2.0 + 2.0 } else { 0.0 };
            near(heights(&delayed)[0], born);
            step(&mut delayed, 0.0);
            near(heights(&delayed)[0], born);
            step(&mut delayed, 1.0);
            near(
                heights(&delayed)[0],
                born + if null_update { warm + 5.0 } else { 3.0 },
            );
        }
    }
}

#[test]
fn gravity_loops_preserve_velocity_and_use_rated_delta() {
    let mut file = gravity_fixture(ParticleType::Quad);
    file.particles[0].gravity = curve(&[(0, 0.0), (20, 20.0)]);
    file.particles[0].loop_end = 3;
    let mut value = playback(&file);
    for expected in [1.0, 4.0, 7.0, 11.0] {
        step(&mut value, 1.0);
        near(heights(&value)[0], expected);
    }
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 8.0,
        ..Default::default()
    };
    file.particles[0].loop_end = 0;
    let item = &mut file.emitters[0].particle_items[0];
    item.override_life = true;
    item.override_life_value = 4;
    let mut value = playback(&file);
    step(&mut value, 1.0);
    near(heights(&value)[0], 8.0);
    step(&mut value, 1.0);
    near(heights(&value)[0], 32.0);
}

#[test]
fn emitter_gravity_precedes_birth_and_freezes_after_root_finish() {
    for mode in [0, 1, 2, 3, 8] {
        let mut file = gravity_fixture(ParticleType::Quad);
        file.timelines[0].items[0].end_time = 2;
        file.emitters[0].gravity = curve(&[(0, 0.0), (20, 20.0)]);
        file.emitters[0].create_interval = curve(&[(0, 1.0)]);
        let item = &mut file.emitters[0].particle_items[0];
        item.create_time = 0;
        item.parent_influence_coord = mode;
        item.influence_coord_pos = true;
        let mut value = playback(&file);
        step(&mut value, 1.0);
        let follows = mode == 1 || mode == 2 || mode == 8;
        assert_eq!(heights(&value), [if follows { 2.0 } else { 1.0 }, 1.0]);
        step(&mut value, 1.0);
        assert_eq!(
            heights(&value),
            if follows {
                vec![7.0, 5.0, 4.0]
            } else {
                vec![3.0, 2.0, 4.0]
            }
        );
        // Root finishes before preparation; its children retain gravity and
        // the final parent transform while their own motion keeps advancing.
        step(&mut value, 1.0);
        assert_eq!(
            heights(&value),
            if follows {
                vec![10.0, 7.0, 5.0]
            } else {
                vec![6.0, 4.0, 5.0]
            }
        );
    }
}

#[test]
fn gravity_uses_quantized_updates_and_world_y_outside_coordinate_transforms() {
    let mut file = gravity_fixture(ParticleType::Quad);
    file.particles[0].gravity = curve(&[(0, -1.0)]);
    file.emitters[0].rotation.z = Some(curve(&[(0, 1.0)]));
    file.emitters[0].scale.y = Some(curve(&[(0, -3.0)]));
    file.emitters[0].particle_items[0].parent_influence_coord = 3;
    let particle = &mut file.particles[0];
    particle.rotation.z = Some(curve(&[(0, 2.0)]));
    particle.scale.y = Some(curve(&[(0, -2.0)]));
    particle.air_resistance = curve(&[(0, 0.0)]);
    for order in 0..6 {
        file.particles[0].coord_compute_order = order;
        let mut value = playback(&file);
        for _ in 0..3 {
            value.advance(0.001).unwrap();
            near(heights(&value)[0], 0.0);
        }
        for invalid in [f32::NAN, -1.0, f32::INFINITY] {
            assert!(value.advance(invalid).is_err());
        }
        value.advance(0.001).unwrap();
        near(heights(&value)[0], -0.01);
        value.advance(0.01).unwrap();
        near(heights(&value)[0], -0.13);
    }
}

#[test]
fn gravity_overflow_discards_partial_staged_state() {
    let mut file = gravity_fixture(ParticleType::Quad);
    file.particles[0].gravity = curve(&[(0, f32::MAX)]);
    let runtime = VfxRuntime::new(&file);
    let mut value = playback(&file);
    value.advance(2.0 / 30.0).unwrap();
    assert_eq!(value.fallback_reason(), Some("staged gravity overflow"));
    let mut expected = Vec::new();
    runtime.sample(2.0 / 30.0, &mut expected);
    assert_eq!(quads(&value), expected);
    // The scheduling-only trace does not gain a dependency on motion.
    assert!(
        runtime
            .trace_emitter_updates(0, -1.0, &[2.0 / 30.0])
            .is_ok()
    );
}

#[test]
fn cached_particle_properties_and_live_parent_getters_use_separate_ages() {
    let mut file = fixture();
    let item = &mut file.emitters[0].particle_items[0];
    item.create_time = 1;
    item.parent_influence_coord = 1;
    item.parent_influence_color = 2;
    item.influence_coord_pos = true;
    item.influence_coord_scale = true;
    item.influence_coord_rot = true;
    item.start_frame = 1;
    let emitter = &mut file.emitters[0];
    emitter.scale.x = Some(curve(&[(0, 1.0), (4, 3.0)]));
    emitter.rotation.z = Some(curve(&[(0, 0.0), (4, 1.0)]));
    emitter.color.alpha = Some(curve(&[(0, 1.0), (4, 0.0)]));
    let particle = &mut file.particles[0];
    particle.position.x = Some(curve(&[(0, 0.0), (20, 20.0)]));
    particle.scale.x = Some(curve(&[(0, 1.0), (4, 5.0)]));
    particle.rotation.z = Some(curve(&[(0, 0.0), (4, 2.0)]));
    particle.color.alpha = Some(curve(&[(0, 1.0), (4, 0.0)]));
    let mut value = playback(&file);
    assert_eq!(quads(&value)[0].position, [0.0; 3]);
    step(&mut value, 2.0);
    step(&mut value, 2.0);
    // Parent cache age = 2; child's assigned age makes its cache age = 3.
    let quad = &quads(&value)[0];
    near(quad.position[0], 5.0);
    near(quad.size[0], 4.0);
    near(quad.orientation[2], 1.0_f32.sin());
    near(quad.orientation[3], 1.0_f32.cos());
    near(quad.color[3], 0.125);
}

#[test]
fn delayed_creation_keeps_callback_counts_and_birth_snapshots() {
    let mut file = fixture();
    let item = &mut file.emitters[0].particle_items[0];
    item.create_time = 1;
    item.create_count = 3;
    item.generate_delay = 2;
    item.generate_delay_by_one = true;
    item.parent_influence_color = 1;
    file.emitters[0].color.alpha = Some(curve(&[(0, 1.0), (20, 0.0)]));
    let mut value = playback(&file);
    assert!(quads(&value).is_empty());
    step(&mut value, 10.0);
    let first = quads(&value);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].position, [0.0; 3]);
    assert_eq!(first[0].color[3], 1.0);
    assert_eq!(quads(&value), first);
    step(&mut value, 0.0);
    let second = quads(&value);
    assert_eq!(second.len(), 2);
    near(second[1].position[0], 10.0);
    near(second[1].color[3], 0.5);
    assert_eq!(second[0], first[0]);
    step(&mut value, 0.0);
    assert_eq!(quads(&value).len(), 3);
    step(&mut value, 0.0);
    assert_eq!(quads(&value).len(), 3);
}

fn powder_motion_fixture(
    position_type: i32,
    bind_parent: bool,
    bind_model: i32,
    rate: f32,
) -> AvfxFile {
    let mut file = fixture();
    file.emitters[0].position = Default::default();
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.models = vec![VfxModelGeometry {
        emit_vertices: vec![VfxEmitVertex {
            position: [3.0, 0.0, 0.0],
            ..Default::default()
        }],
        emit_vertex_numbers: vec![0],
        ..Default::default()
    }];
    file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Powder),
        collision_type: -1,
        rotation: AvfxCurve3Axis {
            z: Some(curve(&[(0, std::f32::consts::FRAC_PI_2)])),
            ..Default::default()
        },
        scale: AvfxCurve3Axis {
            x: Some(curve(&[(0, 2.0)])),
            ..Default::default()
        },
        simple_anim_enable: true,
        simple: Some(AvfxParticleSimple {
            create_count: 1,
            create_interval_life: 100,
            injection_position_type: position_type,
            injection_direction_type: 1,
            injection_model_index: 0,
            injection_vertex_bind_model_index: bind_model,
            bind_parent,
            velocity_flattery_rate: rate,
            scale_start: [1.0; 2],
            scale_end: [1.0; 2],
            scale_rand_x: [1.0; 2],
            scale_rand_y: [1.0; 2],
            colors: [[255; 4]; 4],
            ..Default::default()
        }),
        data: AvfxParticleData::Powder {
            use_character_movement: false,
            use_character_location: false,
            is_lightning: false,
            directional_light_type: 0,
            center_offset: 0.0,
        },
        ..Default::default()
    };
    file
}

fn activated_powder(file: &AvfxFile) -> VfxPlayback {
    let mut value = playback(file);
    assert!(quads(&value).is_empty());
    step(&mut value, 0.1);
    value
}

fn sample_powder_frame(file: &AvfxFile, staged: bool) -> [f32; 3] {
    let output = if staged {
        let mut value = playback(file);
        step(&mut value, 0.1); // activation only; no movement on this substep
        step(&mut value, 1.0);
        step(&mut value, 0.0);
        quads(&value)
    } else {
        let mut output = Vec::new();
        VfxRuntime::new(file).sample(1.0 / 30.0, &mut output);
        output
    };
    assert_eq!(output.len(), 1);
    output[0].position
}

#[test]
fn staged_powder_updates_motion_once_and_caps_each_input() {
    let mut file = powder_motion_fixture(0, false, -1, 0.0);
    file.emitters[0].particle_items[0].create_time = 1;
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: -1.0,
        ..Default::default()
    };
    file.particles[0].rotation = Default::default();
    file.particles[0].scale = Default::default();
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.create_interval_life = 0;
    simple.injection_direction_type = 2;
    simple.velocity_min = 2.0;
    simple.velocity_max = 2.0;
    simple.coord_accuracy = [1.0; 3];
    let mut value = playback(&file);
    assert!(quads(&value).is_empty());
    step(&mut value, 0.0);
    assert!(quads(&value).is_empty());
    step(&mut value, 0.1);
    near(quads(&value)[0].position[0], 0.0); // activation-only substep
    step(&mut value, 0.1);
    near(quads(&value)[0].position[0], 0.2); // the next substep moves once
    let snapshot = quads(&value);
    for _ in 0..4 {
        assert_eq!(quads(&value), snapshot);
    }
    step(&mut value, 0.0);
    assert_eq!(quads(&value), snapshot);

    // Repeated f32 subtraction leaves a positive remainder after the
    // fifth subtraction from .5, so this input executes SIX substeps.
    let mut fractional = playback(&file);
    step(&mut fractional, 0.1);
    step(&mut fractional, 0.5);
    near(quads(&fractional)[0].position[0], 1.2);

    let mut tenths = playback(&file);
    step(&mut tenths, 0.1);
    for _ in 0..9 {
        step(&mut tenths, 0.1);
    }
    near(quads(&tenths)[0].position[0], 1.8);

    // Large constructor ages lose .1 when added in f32. The received
    // delta still advances Powder, and assigning start age is not a birth.
    let mut aged_file = file.clone();
    aged_file.emitters[0].particle_items[0].start_frame = 10_000_000;
    let mut aged = playback(&aged_file);
    assert!(quads(&aged).is_empty());
    step(&mut aged, 0.1);
    step(&mut aged, 0.1);
    near(quads(&aged)[0].position[0], 0.2);

    let mut ten = playback(&file);
    let mut hundred = playback(&file);
    step(&mut ten, 10.0);
    step(&mut hundred, 100.0);
    assert_eq!(quads(&ten), quads(&hundred));
    let first = quads(&ten)[0].position[0];
    step(&mut ten, 10.0);
    assert!(quads(&ten)[0].position[0] > first + 19.9);
    ten.reset();
    assert!(quads(&ten).is_empty());

    let mut expensive = file.clone();
    expensive.particles[0].simple.as_mut().unwrap().create_count = 6000;
    let mut exhausted = playback(&expensive);
    exhausted.advance(10.0 / 30.0).unwrap();
    assert_eq!(
        exhausted.fallback_reason(),
        Some("staged playback: Powder substep budget")
    );
    assert!(exhausted.state.is_none());

    // Parent property loops must not reset the slot's incremental clock.
    let mut looped = file.clone();
    looped.particles[0].loop_start = 0;
    looped.particles[0].loop_end = 1;
    let mut baseline = playback(&file);
    let mut looping = playback(&looped);
    for _ in 0..4 {
        step(&mut baseline, 0.75);
        step(&mut looping, 0.75);
        assert_eq!(quads(&baseline), quads(&looping));
    }
}

#[test]
fn powder_prewarm_keeps_each_slot_update_and_birth_property_age() {
    for animated in [false, true] {
        let mut file = powder_motion_fixture(0, false, -1, 0.0);
        file.emitters[0].particle_items[0].create_time = 1;
        file.particles[0].rotation = Default::default();
        file.particles[0].scale = Default::default();
        file.particles[0].life.enabled = false;
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.create_new_after_delete = true;
        simple.create_interval_life = if animated { 2 } else { 0 };
        simple.injection_direction_type = 2;
        simple.velocity_min = 1.0;
        simple.velocity_max = 1.0;
        simple.coord_accuracy = [1.0; 3];
        if animated {
            file.particles[0].position.x = Some(curve(&[(0, 0.0), (30, 30.0)]));
        }
        let mut reference = playback(&file);
        for _ in 0..20 {
            step(&mut reference, 1.0);
        }
        file.emitters[0].particle_items[0].start_frame = 20;
        file.emitters[0].particle_items[0].start_frame_null_update = true;
        let mut warmed = playback(&file);
        assert_eq!(quads(&warmed).len(), 1);
        assert_eq!(quads(&warmed), quads(&reference), "animated={animated}");
        step(&mut warmed, 0.0);
        assert_eq!(quads(&warmed).len(), 1);
        assert_eq!(quads(&warmed), quads(&reference));
        step(&mut reference, 1.0);
        step(&mut warmed, 1.0);
        assert_eq!(quads(&warmed).len(), 1);
        assert_eq!(quads(&warmed), quads(&reference));
    }
}

#[test]
fn nested_powder_prewarm_latches_each_parent_emitter_age() {
    for depth in [1, 2] {
        let mut file = powder_motion_fixture(0, false, -1, 0.0);
        file.emitters[0].particle_items[0].create_time = 1;
        file.emitters[0].particle_items[0].parent_influence_coord = 2;
        file.particles[0].rotation = Default::default();
        file.particles[0].scale = Default::default();
        file.particles[0].life.enabled = false;
        file.particles[0].position.x = Some(curve(&[(0, 0.5)]));
        let simple = file.particles[0].simple.as_mut().unwrap();
        simple.create_new_after_delete = true;
        simple.create_interval_life = 2;
        simple.velocity_min = 0.0;
        simple.velocity_max = 0.0;
        let mut child = file.emitters[0].clone();
        child.position.x = Some(curve(&[(0, 0.0), (30, 30.0)]));
        child.scale.x = Some(curve(&[(0, 1.0), (30, 2.0)]));
        child.rotation.z = Some(curve(&[(0, 0.0), (30, 1.0)]));
        file.emitters[0].particle_items.clear();
        file.emitters[0].emitter_items = vec![AvfxEmitterItem {
            enabled: true,
            target_index: 1,
            create_time: 1,
            create_count: 1,
            create_probability: 100,
            parameter_link: -1,
            ..Default::default()
        }];
        file.emitters.push(child);
        if depth == 2 {
            let mut leaf = file.emitters[1].clone();
            leaf.position = Default::default();
            leaf.scale = Default::default();
            leaf.rotation = Default::default();
            file.emitters[1].particle_items.clear();
            file.emitters[1].emitter_items = vec![AvfxEmitterItem {
                enabled: true,
                target_index: 2,
                create_time: 1,
                create_count: 1,
                create_probability: 100,
                parameter_link: -1,
                parent_influence_coord: 2,
                ..Default::default()
            }];
            file.emitters.push(leaf);
        }
        if depth == 2 {
            let mut constructor = file.clone();
            constructor.emitters[1].position.x = Some(curve(&[(0, 5.0)]));
            constructor.emitters[2].particle_items[0].start_frame = 1;
            constructor.emitters[2].particle_items[0].start_frame_null_update = true;
            let initial = quads(&playback(&constructor));
            assert_eq!(initial.len(), 1);
            near(initial[0].position[0], 5.5);
            constructor.emitters[1].gravity = curve(&[(0, 1.0)]);
            constructor.emitters[2].particle_items[0].generate_delay = 1;
            let mut delayed = playback(&constructor);
            assert!(quads(&delayed).is_empty());
            step(&mut delayed, 1.0);
            let born = quads(&delayed);
            assert_eq!(born.len(), 1);
            near(born[0].position[1], 1.0);
        }
        if depth == 2 {
            let mut initial_file = file.clone();
            initial_file.emitters[2].particle_items[0].parent_influence_coord = 3;
            let mut initial_space = playback(&initial_file);
            for _ in 0..20 {
                step(&mut initial_space, 1.0);
            }
            let initial_particles = quads(&initial_space);
            assert_eq!(initial_particles.len(), 1);
            near(initial_particles[0].position[0], 0.5);
            near(initial_particles[0].position[1], 0.0);
            // Freeze a child emitter beneath two moving/current levels,
            // while its Powder follows that frozen emitter (Always).
            let mut leaf = initial_file.emitters[2].clone();
            leaf.particle_items[0].parent_influence_coord = 2;
            initial_file.emitters[2].particle_items.clear();
            initial_file.emitters[2].emitter_items = vec![AvfxEmitterItem {
                enabled: true,
                target_index: 3,
                create_time: 1,
                create_count: 1,
                create_probability: 100,
                parameter_link: -1,
                parent_influence_coord: 3,
                ..Default::default()
            }];
            initial_file.emitters.push(leaf);
            let mut initial_emitter = playback(&initial_file);
            for _ in 0..20 {
                step(&mut initial_emitter, 1.0);
            }
            let particles = quads(&initial_emitter);
            assert_eq!(particles.len(), 1);
            near(particles[0].position[0], 0.5);
            near(particles[0].position[1], 0.0);
        }
        let mut reference = playback(&file);
        for _ in 0..20 {
            step(&mut reference, 1.0);
        }
        file.emitters[0].emitter_items[0].start_frame = 20;
        file.emitters[0].emitter_items[0].start_frame_null_update = true;
        let warmed = playback(&file);
        assert_eq!(quads(&warmed).len(), 1);
        assert_eq!(quads(&warmed), quads(&reference));
    }
}

#[test]
fn powder_prewarm_budget_discards_partial_slot_state() {
    let mut file = powder_motion_fixture(0, false, -1, 0.0);
    let item = &mut file.emitters[0].particle_items[0];
    item.create_time = 1;
    item.start_frame = 120;
    item.start_frame_null_update = true;
    file.particles[0].simple.as_mut().unwrap().create_count = 2000;
    let admitted = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(admitted.fallback_reason(), None);
    file.particles[0].simple.as_mut().unwrap().create_count = 22_000;
    let value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(
        value.fallback_reason(),
        Some("staged playback: Powder substep budget")
    );
    assert!(value.state.is_none());
}

#[test]
fn powder_external_positions_do_not_spawn_without_a_source() {
    for raw_type in [2, 258] {
        for bind_parent in [false, true] {
            for staged in [false, true] {
                let mut file = powder_motion_fixture(raw_type, bind_parent, 0, 1.0);
                let simple = file.particles[0].simple.as_mut().unwrap();
                simple.create_count = 4;
                simple.velocity_min = 2.0;
                simple.velocity_max = 2.0;
                simple.coord_gravity = [1.0; 3];
                simple.create_new_after_delete = true;
                let mut playback = playback(&file);
                let mut output = Vec::new();
                for frame in [0.0, 1.0, 20.0, 200.0] {
                    if staged {
                        playback.update_to(frame / 30.0);
                        output = quads(&playback);
                    } else {
                        VfxRuntime::new(&file).sample(frame / 30.0, &mut output);
                    }
                    assert!(
                        output.is_empty(),
                        "SIPT={raw_type}, staged={staged}, frame={frame}"
                    );
                }
            }
        }
    }
}

#[test]
fn powder_negative_uv_interval_retires_in_continuous_and_staged_output() {
    for staged in [false, true] {
        for loops in [-1, 0, 1] {
            for recreate in [false, true] {
                let mut file = powder_motion_fixture(0, false, -1, 0.0);
                let simple = file.particles[0].simple.as_mut().unwrap();
                simple.uv_interval = 254; // signed byte -2
                simple.uv_loop_count = loops;
                simple.create_new_after_delete = recreate;
                for frame in [0.0, 1.0, 2.0, 3.0] {
                    let output = if staged {
                        let mut value = playback(&file);
                        step(&mut value, frame);
                        step(&mut value, 0.0);
                        quads(&value)
                    } else {
                        let mut output = Vec::new();
                        VfxRuntime::new(&file).sample(frame / 30.0, &mut output);
                        output
                    };
                    let visible = if staged {
                        frame > 0.0 && (loops <= 0 || recreate || frame <= 2.0)
                    } else {
                        loops <= 0 || recreate || frame < 2.0
                    };
                    assert_eq!(
                        output.len(),
                        usize::from(visible),
                        "staged={staged}, loops={loops}, recreate={recreate}, frame={frame}"
                    );
                }
            }
        }
    }
}

#[test]
fn powder_sidt_one_poles_reach_continuous_and_staged_positions() {
    for bind_parent in [false, true] {
        for staged in [false, true] {
            for (angle, expected_x) in [(0.0, -2.0), (std::f32::consts::PI, 2.0)] {
                // Fixture rotates local Y onto -X by 90 degrees.
                let mut file = powder_motion_fixture(0, bind_parent, -1, 0.0);
                let simple = file.particles[0].simple.as_mut().unwrap();
                simple.injection_direction_type = 1;
                simple.injection_radial_dir = [angle; 2];
                simple.velocity_min = 2.0;
                simple.velocity_max = 2.0;
                simple.coord_accuracy = [1.0; 3];
                let position = sample_powder_frame(&file, staged);
                near(position[0], expected_x);
                near(position[1], 0.0);
                near(position[2], 0.0);
            }
        }
    }
}

#[test]
fn powder_blocks_advance_birth_models_once_per_block_and_copy_positions() {
    for bind_parent in [false, true] {
        for staged in [false, true] {
            for frame in [1.0, 6.0] {
                let mut file = powder_motion_fixture(1, bind_parent, -1, 0.0);
                file.particles[0].rotation = Default::default();
                file.particles[0].scale = Default::default();
                file.models[0].emit_vertices = [
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [-1.0, 0.0, 0.0],
                ]
                .into_iter()
                .enumerate()
                .map(|(i, normal)| VfxEmitVertex {
                    position: [10.0 * (i + 1) as f32, 0.0, 0.0],
                    normal,
                    ..Default::default()
                })
                .collect();
                file.models[0].emit_vertex_numbers = vec![2, 0, 3, 1];
                let simple = file.particles[0].simple.as_mut().unwrap();
                simple.block_num = 2;
                simple.create_count = 6;
                simple.create_interval_life = 5;
                simple.create_new_after_delete = true;
                simple.injection_direction_type = 5;
                simple.coord_accuracy = [1.0; 3];
                simple.velocity_min = 2.0;
                simple.velocity_max = 2.0;
                let output = if staged {
                    let mut value = activated_powder(&file);
                    step(&mut value, frame);
                    step(&mut value, 0.0);
                    quads(&value)
                } else {
                    let mut output = Vec::new();
                    VfxRuntime::new(&file).sample(frame / 30.0, &mut output);
                    output
                };
                assert_eq!(output.len(), 6);
                for (quad, expected) in output.iter().zip([
                    [30.0, 0.0, 2.0],
                    [30.0, 0.0, 2.0],
                    [12.0, 0.0, 0.0],
                    [12.0, 0.0, 0.0],
                    [38.0, 0.0, 0.0],
                    [38.0, 0.0, 0.0],
                ]) {
                    for axis in 0..3 {
                        near(quad.position[axis], expected[axis]);
                    }
                }
            }
        }
    }
}

#[test]
fn powder_blocks_copy_binding_points_but_advance_binding_model_each_slot() {
    for bind_parent in [false, true] {
        for staged in [false, true] {
            let mut file = powder_motion_fixture(1, bind_parent, 0, 1.0);
            file.particles[0].rotation = Default::default();
            file.particles[0].scale = Default::default();
            file.models[0].emit_vertices = [10.0, 20.0, 30.0, 40.0]
                .map(|x| VfxEmitVertex {
                    position: [x, 0.0, 0.0],
                    ..Default::default()
                })
                .to_vec();
            file.models[0].emit_vertex_numbers = vec![2, 0, 3, 1];
            let simple = file.particles[0].simple.as_mut().unwrap();
            simple.block_num = 2;
            simple.create_count = 6;
            let output = if staged {
                let mut value = playback(&file);
                step(&mut value, 1.0);
                step(&mut value, 0.0);
                quads(&value)
            } else {
                let mut output = Vec::new();
                VfxRuntime::new(&file).sample(1.0 / 30.0, &mut output);
                output
            };
            assert_eq!(output.len(), 6);
            for (quad, x) in output.iter().zip([30.0, 30.0, 40.0, 40.0, 30.0, 30.0]) {
                near(quad.position[0], x);
                near(quad.position[1], 0.0);
                near(quad.position[2], 0.0);
            }
        }
    }
}

#[test]
fn powder_model_normal_uses_packed_velocity_before_parent_transform() {
    for bind_parent in [false, true] {
        for staged in [false, true] {
            for speed in [-2.0, 2.0] {
                let mut file = powder_motion_fixture(0, bind_parent, -1, 0.0);
                file.models[0].emit_vertices[0].normal = [1.0, 2.0, -3.0];
                let simple = file.particles[0].simple.as_mut().unwrap();
                simple.injection_direction_type = 5;
                simple.velocity_min = speed;
                simple.velocity_max = speed;
                simple.coord_accuracy = [1.0; 3];
                let position = sample_powder_frame(&file, staged);
                // Packed [26,53,-80] / 100, then X scale 2 and Z roll 90°.
                let expected = [-0.53 * speed, 0.52 * speed, -0.8 * speed];
                for axis in 0..3 {
                    near(position[axis], expected[axis]);
                }
            }
        }
    }
}

#[test]
fn powder_velocity_latches_birth_basis_unless_parent_bound() {
    for bind_parent in [false, true] {
        for staged in [false, true] {
            let mut file = powder_motion_fixture(0, bind_parent, -1, 0.0);
            file.particles[0].rotation.z =
                Some(curve(&[(0, 0.0), (1, std::f32::consts::FRAC_PI_2)]));
            let simple = file.particles[0].simple.as_mut().unwrap();
            simple.injection_direction_type = 2;
            simple.coord_accuracy = [1.0; 3];
            simple.velocity_min = 2.0;
            simple.velocity_max = 2.0;
            let moving = sample_powder_frame(&file, staged);
            let expected = if bind_parent {
                [0.0, 4.0, 0.0]
            } else {
                [4.0, 0.0, 0.0]
            };
            for axis in 0..3 {
                near(moving[axis], expected[axis]);
            }
        }
    }
}

#[test]
fn powder_velocity_transforms_before_world_decay_or_after_local_decay() {
    for position_type in [0, 1] {
        for bind_parent in [false, true] {
            for bind_model in [-1, 0] {
                for staged in [false, true] {
                    let mut file =
                        powder_motion_fixture(position_type, bind_parent, bind_model, 0.5);
                    let simple = file.particles[0].simple.as_mut().unwrap();
                    simple.injection_direction_type = 2;
                    simple.coord_accuracy = [0.5, 1.0, 1.0];
                    simple.velocity_min = 0.0;
                    simple.velocity_max = 0.0;
                    let baseline = sample_powder_frame(&file, staged);
                    let simple = file.particles[0].simple.as_mut().unwrap();
                    simple.velocity_min = 2.0;
                    simple.velocity_max = 2.0;
                    let moving = sample_powder_frame(&file, staged);
                    // Ten explicit substeps distinguish decay in world Y
                    // from decay in local X before the 90-degree rotation.
                    let local = bind_parent || position_type == 2;
                    let mut velocity = if local { 2.0_f64 } else { 4.0 };
                    let mut distance = 0.0;
                    for _ in 0..10 {
                        velocity *= if local { 0.5 } else { 1.0 };
                        distance += velocity * 0.1;
                    }
                    if position_type != 2 && bind_parent {
                        distance *= 2.0;
                    }
                    if position_type != 2 && bind_model >= 0 {
                        distance *= 0.5;
                    }
                    let expected = if position_type == 2 {
                        [distance as f32, 0.0, 0.0]
                    } else {
                        [0.0, distance as f32, 0.0]
                    };
                    for axis in 0..3 {
                        assert!(
                            (moving[axis] - baseline[axis] - expected[axis]).abs() < 1e-4,
                            "SIPT={position_type}, bBnP={bind_parent}, VBMN={bind_model}, staged={staged}: {moving:?} vs {baseline:?}, delta={expected:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn powder_gravity_obeys_vertex_binding_and_parent_draw_space() {
    for position_type in [0, 1] {
        for bind_parent in [false, true] {
            for bind_model in [-1, 0] {
                for rate in [0.0, 0.5, 1.0] {
                    let mut file =
                        powder_motion_fixture(position_type, bind_parent, bind_model, rate);
                    for staged in [false, true] {
                        file.particles[0].simple.as_mut().unwrap().coord_gravity = [0.0; 3];
                        let baseline = sample_powder_frame(&file, staged);
                        file.particles[0].simple.as_mut().unwrap().coord_gravity = [2.0, 0.0, 0.0];
                        let gravity = sample_powder_frame(&file, staged);
                        let expected = if position_type != 2 && bind_model >= 0 {
                            [0.0; 3]
                        } else if position_type != 2 && bind_parent {
                            [0.0, 2.0, 0.0]
                        } else {
                            [1.0, 0.0, 0.0]
                        };
                        for axis in 0..3 {
                            assert!(
                                (gravity[axis] - baseline[axis] - expected[axis]).abs() < 1e-4,
                                "SIPT={position_type}, bBnP={bind_parent}, VBMN={bind_model}, FltR={rate}, staged={staged}: {gravity:?} vs {baseline:?}, delta={expected:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn staged_powder_vertex_binding_applies_flattery_to_motion() {
    let mut file = fixture();
    file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Powder),
        collision_type: -1,
        simple_anim_enable: true,
        simple: Some(AvfxParticleSimple {
            create_count: 1,
            create_interval_life: 100,
            injection_model_index: 0,
            injection_vertex_bind_model_index: 1,
            velocity_flattery_rate: 1.0,
            scale_start: [1.0; 2],
            scale_end: [1.0; 2],
            scale_rand_x: [1.0; 2],
            scale_rand_y: [1.0; 2],
            colors: [[255; 4]; 4],
            ..Default::default()
        }),
        data: AvfxParticleData::Powder {
            use_character_movement: false,
            use_character_location: false,
            is_lightning: false,
            directional_light_type: 0,
            center_offset: 0.0,
        },
        ..Default::default()
    };
    file.models = vec![
        VfxModelGeometry {
            emit_vertices: vec![VfxEmitVertex {
                position: [1.0, 1.0, 3.0],
                ..Default::default()
            }],
            emit_vertex_numbers: vec![0],
            ..Default::default()
        },
        VfxModelGeometry {
            emit_vertices: vec![VfxEmitVertex {
                position: [5.0, 0.0, 0.0],
                ..Default::default()
            }],
            emit_vertex_numbers: vec![0],
            ..Default::default()
        },
    ];
    let value = activated_powder(&file);
    let output = quads(&value);
    assert_eq!(output.len(), 1);
    assert_eq!(output[0].position, [5.0, 0.0, 0.0]);
}

#[test]
fn staged_powder_sipt_controls_model_position_and_binding() {
    let mut file = fixture();
    file.emitters[0].position = Default::default();
    file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Powder),
        collision_type: -1,
        position: AvfxCurve3Axis {
            x: Some(curve(&[(0, 0.0), (20, 20.0)])),
            ..Default::default()
        },
        simple_anim_enable: true,
        simple: Some(AvfxParticleSimple {
            create_count: 1,
            create_interval_life: 100,
            injection_position_type: 1,
            injection_model_index: 0,
            injection_vertex_bind_model_index: 1,
            velocity_flattery_rate: 1.0,
            scale_start: [1.0; 2],
            scale_end: [1.0; 2],
            scale_rand_x: [1.0; 2],
            scale_rand_y: [1.0; 2],
            colors: [[255; 4]; 4],
            ..Default::default()
        }),
        data: AvfxParticleData::Powder {
            use_character_movement: false,
            use_character_location: false,
            is_lightning: false,
            directional_light_type: 0,
            center_offset: 0.0,
        },
        ..Default::default()
    };
    file.models = vec![
        VfxModelGeometry {
            emit_vertices: vec![
                VfxEmitVertex {
                    position: [99.0, 0.0, 0.0],
                    ..Default::default()
                },
                VfxEmitVertex {
                    position: [1.0, 1.0, 3.0],
                    ..Default::default()
                },
            ],
            emit_vertex_numbers: vec![1, 0],
            ..Default::default()
        },
        VfxModelGeometry {
            emit_vertices: vec![VfxEmitVertex {
                position: [5.0, 0.0, 0.0],
                ..Default::default()
            }],
            emit_vertex_numbers: vec![0],
            ..Default::default()
        },
    ];

    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .velocity_flattery_rate = 0.0;
    let injection_only = quads(&activated_powder(&file));
    assert_eq!(injection_only.len(), 1);
    let packed_birth = super::super::powder::packed_position([1.0, 1.0, 3.0], true);
    assert_eq!(injection_only[0].position, packed_birth);
    let mut moving_emitter = activated_powder(&file);
    step(&mut moving_emitter, 1.0);
    step(&mut moving_emitter, 1.0);
    assert_eq!(quads(&moving_emitter)[0].position, packed_birth);

    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .velocity_flattery_rate = 0.5;
    let halfway = quads(&activated_powder(&file));
    assert_eq!(halfway.len(), 1);
    assert_eq!(
        halfway[0].position,
        std::array::from_fn(|axis| 0.5 * (packed_birth[axis] + [5.0, 0.0, 0.0][axis]))
    );

    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .velocity_flattery_rate = 1.0;
    let mut attached = activated_powder(&file);
    let position_only = quads(&attached);
    assert_eq!(position_only.len(), 1);
    assert_eq!(position_only[0].position, [5.0, 0.0, 0.0]);
    step(&mut attached, 1.0);
    step(&mut attached, 1.0);
    near(quads(&attached)[0].position[0], 6.1);

    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.injection_model_index = 256;
    simple.injection_vertex_bind_model_index = 257;
    simple.velocity_flattery_rate = 0.0;
    assert_eq!(
        quads(&activated_powder(&file))[0].position,
        super::super::powder::packed_position([1.0, 1.0, 3.0], true)
    );
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .velocity_flattery_rate = 1.0;
    assert_eq!(quads(&activated_powder(&file))[0].position, [5.0, 0.0, 0.0]);
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_vertex_bind_model_index = 255;
    assert_eq!(
        quads(&activated_powder(&file))[0].position,
        super::super::powder::packed_position([1.0, 1.0, 3.0], false)
    );

    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_position_type = 2;
    file.particles[0].simple.as_mut().unwrap().create_area = [0.75, 1.25, 0.5];
    file.particles[0].position.x = Some(curve(&[(0, 7.0), (20, 27.0)]));
    for bind_parent in [false, true] {
        file.particles[0].simple.as_mut().unwrap().bind_parent = bind_parent;
        let mut no_binding = activated_powder(&file);
        assert!(quads(&no_binding).is_empty());
        step(&mut no_binding, 1.0);
        step(&mut no_binding, 1.0);
        assert!(quads(&no_binding).is_empty());
    }
}

#[test]
fn staged_powder_sipt_zero_and_one_separate_model_position_from_normal() {
    let mut file = fixture();
    file.emitters[0].position = Default::default();
    file.particles[0] = AvfxParticle {
        particle_type: Some(ParticleType::Powder),
        collision_type: -1,
        simple_anim_enable: true,
        simple: Some(AvfxParticleSimple {
            create_count: 1,
            create_interval_life: 100,
            injection_position_type: 1,
            injection_direction_type: 5,
            injection_model_index: 0,
            injection_vertex_bind_model_index: -1,
            coord_accuracy: [1.0; 3],
            velocity_min: 2.0,
            velocity_max: 2.0,
            scale_start: [1.0; 2],
            scale_end: [1.0; 2],
            scale_rand_x: [1.0; 2],
            scale_rand_y: [1.0; 2],
            colors: [[255; 4]; 4],
            ..Default::default()
        }),
        data: AvfxParticleData::Powder {
            use_character_movement: false,
            use_character_location: false,
            is_lightning: false,
            directional_light_type: 0,
            center_offset: 0.0,
        },
        ..Default::default()
    };
    file.models = vec![VfxModelGeometry {
        emit_vertices: vec![VfxEmitVertex {
            position: [1.0, 1.0, 3.0],
            normal: [0.0, 0.0, 1.0],
            ..Default::default()
        }],
        emit_vertex_numbers: vec![0],
        ..Default::default()
    }];
    let packed_birth = super::super::powder::packed_position([1.0, 1.0, 3.0], false);

    for position_type in [0, 1] {
        file.particles[0]
            .simple
            .as_mut()
            .unwrap()
            .injection_position_type = position_type;
        let birth = if position_type == 0 {
            [0.0; 3]
        } else {
            packed_birth
        };
        let mut value = activated_powder(&file);
        assert_eq!(quads(&value)[0].position, birth);
        step(&mut value, 1.0);
        let position = quads(&value)[0].position;
        for axis in 0..3 {
            near(
                position[axis],
                birth[axis] + if axis == 2 { 2.0 } else { 0.0 },
            );
        }
    }

    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.injection_position_type = 0;
    simple.injection_model_index = 256;
    assert_eq!(quads(&activated_powder(&file))[0].position, [0.0; 3]);
    let simple = file.particles[0].simple.as_mut().unwrap();
    simple.injection_direction_type = 0;
    simple.injection_model_index = 511;
    simple.velocity_min = 0.0;
    simple.velocity_max = 0.0;
    assert_eq!(quads(&activated_powder(&file))[0].position, [0.0; 3]);

    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_position_type = 2;
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_direction_type = 5;
    // No source and zero speed: the previous normal cannot affect velocity.
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_none()
    );
    file.particles[0].simple.as_mut().unwrap().velocity_min = 1.;
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_some()
    );
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_position_type = 1;
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_direction_type = 6;
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_some()
    );
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_direction_type = 5;
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_model_index = -1;
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_some()
    );
    file.particles[0]
        .simple
        .as_mut()
        .unwrap()
        .injection_model_index = 0;
    file.models[0].emit_vertex_numbers.clear();
    assert!(
        VfxPlayback::new(VfxRuntime::new(&file))
            .fallback_reason()
            .is_some()
    );
}

#[test]
fn helpers_hold_capacity_and_rejected_attempts_still_rotate_later_particles() {
    let mut file = fixture();
    let emitter = &mut file.emitters[0];
    emitter.child_limit = 1;
    emitter.create_interval = curve(&[(0, 1.0)]);
    emitter.particle_items[0].by_injection_angle[2] = 0.25;
    emitter.particle_items.push(AvfxEmitterItem {
        create_time: 1,
        generate_delay: 1,
        ..emitter.particle_items[0]
    });
    let mut value = playback(&file);
    assert!(quads(&value).is_empty());
    step(&mut value, 1.0);
    assert!(quads(&value).is_empty());
    step(&mut value, 1.0);
    let actual = quads(&value);
    assert_eq!(actual.len(), 1);
    near(actual[0].position[0], 1.0);
    near(actual[0].orientation[2], 0.25_f32.sin());
    near(actual[0].orientation[3], 0.25_f32.cos());
}

#[test]
fn quad_prewarm_and_age_assignment_do_not_refresh_initial_curve_cache() {
    for null_update in [false, true] {
        let mut file = fixture();
        let item = &mut file.emitters[0].particle_items[0];
        item.create_time = 1;
        item.start_frame = 4;
        item.start_frame_null_update = null_update;
        file.particles[0].position.x = Some(curve(&[(0, 0.0), (10, 10.0)]));
        let mut value = playback(&file);
        near(quads(&value)[0].position[0], 0.0);
        step(&mut value, 1.0);
        near(quads(&value)[0].position[0], 4.0);
    }
}

#[test]
fn powder_prewarm_refreshes_properties_and_integrates_gravity() {
    for null_update in [false, true] {
        let mut file = fixture();
        let item = &mut file.emitters[0].particle_items[0];
        item.create_time = 1;
        item.start_frame = 4;
        item.start_frame_null_update = null_update;
        let particle = &mut file.particles[0];
        particle.particle_type = Some(ParticleType::Powder);
        particle.data = AvfxParticleData::Powder {
            use_character_movement: false,
            use_character_location: false,
            is_lightning: false,
            directional_light_type: 0,
            center_offset: 0.0,
        };
        particle.position.x = Some(curve(&[(0, 0.0), (10, 10.0)]));
        particle.gravity = curve(&[(0, 1.0)]);
        let mut value = playback(&file);
        let initial = quads(&value);
        assert_eq!(initial.len(), 1);
        near(initial[0].position[0], if null_update { 3.0 } else { 0.0 });
        near(initial[0].position[1], if null_update { 10.0 } else { 0.0 });
        assert_eq!(quads(&value), initial);
        step(&mut value, 1.0);
        near(quads(&value)[0].position[0], 4.0);
        near(
            quads(&value)[0].position[1],
            if null_update { 15.0 } else { 1.0 },
        );
    }
}

#[test]
fn special_particle_prewarm_separates_properties_uv_and_disc_data() {
    for kind in [
        ParticleType::Laser,
        ParticleType::Disc,
        ParticleType::Polygon,
        ParticleType::Decal,
        ParticleType::DecalRing,
        ParticleType::Quad,
        ParticleType::Windmill,
    ] {
        for prewarm in [false, true] {
            let mut file = fixture();
            let item = &mut file.emitters[0].particle_items[0];
            item.create_time = 1;
            item.start_frame = 4;
            item.start_frame_null_update = prewarm;
            let particle = &mut file.particles[0];
            particle.particle_type = Some(kind);
            particle.position.x = Some(curve(&[(0, 0.0), (10, 10.0)]));
            particle.gravity = curve(&[(0, 1.0)]);
            particle.texture_color1 = Some(AvfxParticleTexture {
                enabled: true,
                ..Default::default()
            });
            particle.uv_sets.push(AvfxUvSet {
                scroll: AvfxCurve2Axis {
                    x: Some(curve(&[(0, 0.0), (10, 1.0)])),
                    ..Default::default()
                },
                ..Default::default()
            });
            particle.data = match kind {
                ParticleType::Laser => AvfxParticleData::Laser(AvfxParticleDataLaser {
                    length: curve(&[(0, 2.0), (10, 4.0)]),
                    width: curve(&[(0, 1.0), (10, 3.0)]),
                    ..Default::default()
                }),
                ParticleType::Disc => AvfxParticleData::Disc(AvfxParticleDataDisc {
                    parts_count: 1,
                    parts_count_u: 2,
                    parts_count_v: 2,
                    scaling_scale: 100,
                    angle: curve(&[(0, 0.0), (10, 10.0)]),
                    color_edge_inner: AvfxColorCurve {
                        alpha: Some(curve(&[(0, 0.2), (10, 0.7)])),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ParticleType::Polygon => AvfxParticleData::Polygon(AvfxParticleDataPolygon {
                    count: curve(&[(0, 3.0)]),
                    ..Default::default()
                }),
                ParticleType::Decal => AvfxParticleData::Decal(AvfxParticleDataDecal {
                    ddtt: 0,
                    ..Default::default()
                }),
                ParticleType::DecalRing => AvfxParticleData::DecalRing(AvfxParticleDataDecalRing {
                    ddtt: 0,
                    ..Default::default()
                }),
                ParticleType::Windmill => AvfxParticleData::Windmill { uv_type: 0 },
                _ => particle.data.clone(),
            };
            let mut value = playback(&file);
            let initial = quads(&value);
            assert_eq!(initial.len(), 1, "{kind:?}");
            let refresh = prewarm && !matches!(kind, ParticleType::Quad | ParticleType::Windmill);
            near(initial[0].position[0], if refresh { 3.0 } else { 0.0 });
            near(initial[0].position[1], if refresh { 10.0 } else { 0.0 });
            near(initial[0].uv_origins[0][0], 0.0);
            if let Some(disc) = initial[0].disc {
                near(disc.angle, 4.0);
                near(disc.color_inner[3], 0.2);
            }
            if let Some(laser) = initial[0].laser {
                near(laser.length, 2.8);
                near(laser.width, 1.8);
            }
            assert_eq!(quads(&value), initial);
            step(&mut value, 1.0);
            let next = quads(&value);
            near(next[0].position[0], 4.0);
            near(next[0].position[1], if refresh { 15.0 } else { 1.0 });
            near(next[0].uv_origins[0][0], 0.4);
            if let Some(laser) = next[0].laser {
                near(laser.length, 3.0);
                near(laser.width, 2.0);
            }
            if let Some(disc) = next[0].disc {
                near(disc.angle, 5.0);
                near(disc.color_inner[3], 0.4);
            }
        }
    }
}

#[test]
fn ordinary_line_separates_draw_length_cached_colors_and_prewarm() {
    for prewarm in [false, true] {
        let mut file = fixture();
        let item = &mut file.emitters[0].particle_items[0];
        item.create_time = 1;
        item.start_frame = 4;
        item.start_frame_null_update = prewarm;
        let particle = &mut file.particles[0];
        particle.particle_type = Some(ParticleType::Line);
        particle.position.x = Some(curve(&[(0, 0.0), (10, 10.0)]));
        particle.gravity = curve(&[(0, 1.0)]);
        particle.scale.z = Some(curve(&[(0, 2.0), (10, 4.0)]));
        particle.color.alpha = Some(curve(&[(0, 0.5), (10, 1.0)]));
        particle.data = AvfxParticleData::Line(AvfxParticleDataLine {
            length: curve(&[(0, 2.0), (10, 4.0)]),
            color_begin: AvfxColorCurve {
                alpha: Some(curve(&[(0, 0.2), (10, 0.7)])),
                ..Default::default()
            },
            color_end: AvfxColorCurve {
                alpha: Some(curve(&[(0, 0.8), (10, 0.3)])),
                ..Default::default()
            },
            ..Default::default()
        });
        let mut value = playback(&file);
        let initial = quads(&value);
        assert_eq!(initial.len(), 1);
        let line = initial[0].line.unwrap();
        near(line.length, 2.8);
        near(line.scale[2], if prewarm { 2.6 } else { 2.0 });
        near(line.color_begin[3], 0.2 * if prewarm { 0.65 } else { 0.5 });
        near(line.color_end[3], 0.8 * if prewarm { 0.65 } else { 0.5 });
        near(initial[0].position[0], if prewarm { 3.0 } else { 0.0 });
        near(initial[0].position[1], if prewarm { 10.0 } else { 0.0 });
        assert_eq!(quads(&value), initial);
        step(&mut value, 1.0);
        let next = quads(&value);
        let line = next[0].line.unwrap();
        near(line.length, 3.0);
        near(line.scale[2], 2.8);
        near(line.color_begin[3], 0.4 * 0.7);
        near(line.color_end[3], 0.6 * 0.7);
        near(next[0].position[0], 4.0);
        near(next[0].position[1], if prewarm { 15.0 } else { 1.0 });
    }
}

fn model_texture_fixture(case: &serde_json::Value) -> AvfxParticle {
    let mode = case["mode"].as_u64().unwrap() as u32;
    let source = case["source"].as_u64().unwrap();
    let mut tx_random = curve(&[(0, 0.5)]);
    tx_random.random_type = mode;
    let mut tp_random = curve(&[(0, 0.25)]);
    tp_random.random_type = mode;
    let light = case["light"] == true;
    AvfxParticle {
        particle_type: Some(if light {
            ParticleType::LightModel
        } else {
            ParticleType::Model
        }),
        collision_type: -1,
        texture_color1: Some(AvfxParticleTexture {
            enabled: source != 4,
            use_screen_copy: source == 1 || source == 2,
            previous_frame_copy: source == 2,
            use_chara_portrait: source == 3,
            texture_list: vec![0, 1, 255, 254],
            tex_n: Some(curve(&[(0, 1.25)])),
            tex_n_random: Some(tx_random),
            ..Default::default()
        }),
        texture_palette: Some(AvfxParticleTexturePalette {
            enabled: case["palette"] == true,
            texture_index: 7,
            offset: curve(&[(0, -0.5)]),
            offset_random: tp_random,
            ..Default::default()
        }),
        data: if light {
            AvfxParticleData::LightModel { model_index: 0 }
        } else {
            AvfxParticleData::Model {
                model_number_random_value: 0,
                model_number_random_type: 0,
                model_number_random_interval: 2,
                fresnel_type: 0,
                directional_light_type: 0,
                point_light_type: 0,
                is_lightning: false,
                is_morph: false,
                model_indexes: if case["emptyModels"] == true {
                    vec![]
                } else {
                    vec![0, 1]
                },
                animation_number: None,
                morph: None,
                fresnel_curve: None,
                fresnel_curve_random: None,
                fresnel_rotation: None,
                color_begin: Default::default(),
                color_end: Default::default(),
            }
        },
        ..Default::default()
    }
}

fn compare_model_texture_case(case: &serde_json::Value) -> usize {
    use super::super::particle_curves::{
        VfxClientParticleCurveEnvironment, VfxClientParticleCurveState,
    };
    use super::super::{
        VfxClientColorCurveDefaults, VfxClientColorCurveState, VfxClientRandomState,
    };
    let particle = model_texture_fixture(case);
    let defaults = VfxClientColorCurveDefaults {
        empty_random_type: 0,
        empty_rgba: [1.0; 4],
    };
    let env = VfxClientParticleCurveEnvironment::default();
    let mut random = VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]);
    VfxClientColorCurveState::construct(&Default::default(), defaults, &mut random);
    let file = AvfxFile::default();
    let runtime = VfxRuntime::new(&file);
    let mut samples = 0;
    for instance in case["instances"].as_array().unwrap() {
        let (mut state, color) =
            VfxClientParticleCurveState::construct(&particle, defaults, &mut random).unwrap();
        assert_eq!(
            serde_json::json!([
                state.texture_index.first_percentage(),
                state.palette_offset.first_percentage()
            ]),
            instance["first"]
        );
        for _ in 0..2 {
            state.evaluate(&particle, [0.0; 2], [0.0; 3], &mut random);
            color.evaluate(&particle.color, 0.0, 0.0, &mut random);
        }
        assert_eq!(
            serde_json::json!(random.words()),
            instance["constructionState"]
        );
        let mut model = ModelNumberState {
            value: -1,
            bucket: -1,
            random_base: 0,
        };
        for row in instance["steps"].as_array().unwrap() {
            let ages =
                ["age", "total"].map(|name| f32::from_bits(row[name].as_u64().unwrap() as u32));
            let textures = env.textures(0, state, &particle, ages, &mut random);
            assert_eq!(
                serde_json::json!(textures.texture_index.unwrap_or(-1)),
                row["texture"],
                "{case}"
            );
            assert_eq!(
                serde_json::json!(textures.palette_offset.unwrap_or(0.0).to_bits()),
                row["paletteOffset"],
                "{case}"
            );
            if case["light"] != true {
                let mut model_random = ClientXorShift128 {
                    state: random.words(),
                };
                staged_model_index(
                    &runtime,
                    &particle,
                    CurveAges {
                        local: ages[0],
                        total: ages[1],
                    },
                    &mut model,
                    &mut model_random,
                );
                random = VfxClientRandomState::from_words(model_random.state);
            }
            assert_eq!(serde_json::json!(model.value), row["modelValue"], "{case}");
            assert_eq!(
                serde_json::json!(model.bucket),
                row["modelBucket"],
                "{case}"
            );
            assert_eq!(serde_json::json!(random.words()), row["state"], "{case}");
            samples += 1;
        }
    }
    samples
}

#[test]
fn model_texture_float_uniforms_and_selection_order_match_original_capture() {
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/model-texture-draw.json")).unwrap();
    assert_eq!(
        cases
            .as_array()
            .unwrap()
            .iter()
            .map(compare_model_texture_case)
            .sum::<usize>(),
        384
    );
}

#[test]
#[ignore = "requires scripts/probe-model-texture-draw.py original CPU capture"]
fn compare_original_model_texture_draw_order() {
    let output =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let capture: serde_json::Value = serde_json::from_slice(
        &std::fs::read(output.join("model-texture-draw-client-probe.json")).unwrap(),
    )
    .unwrap();
    let cases = capture["cases"].as_array().unwrap();
    let samples = cases.iter().map(compare_model_texture_case).sum::<usize>();
    assert_eq!((cases.len(), samples), (80, 960));
    std::fs::write(output.join("model-texture-draw-rust-comparison.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "definitions": cases.len(), "instances": cases.len()*2, "drawStatesCompared": samples,
        "statesCompared": samples+cases.len()*2, "differences": 0,
        "scope": "Original full base constructor, Model wrapper, shared float TC1/TP dispatcher and normal Model selection; LightModel shared dispatcher only. Two instances share compiled pairs; First/Always, five texture sources, TP enabled/disabled, empty/two-slot MdNo, repeated/negative ages. Native MdNo entries invalid, no original mesh submission. Common, Draw properties, Fresnel, geometry/resource/provider controlled; no complete derived constructor or GPU."
    })).unwrap()).unwrap();
}

#[test]
fn default_model_texture_draw_before_selection_reaches_meshes_and_replays() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/model-texture-draw.json")).unwrap();
    for case in cases.as_array().unwrap() {
        for invalid_models in [false, true] {
            let mut file = fixture();
            file.emitters[0].position = Default::default();
            file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
            file.particles[0] = model_texture_fixture(case);
            if invalid_models {
                if let AvfxParticleData::Model { model_indexes, .. } = &mut file.particles[0].data {
                    if !model_indexes.is_empty() {
                        model_indexes.fill(255);
                    }
                }
            }
            file.models = vec![
                VfxModelGeometry {
                    draw: Some(VfxDrawModel {
                        vertices: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
                            .map(|position| VfxDrawVertex {
                                position,
                                position_w: 1.0,
                                normal: [128, 128, 255, 0],
                                tangent: [255, 128, 128, 0],
                                uvs: [[0.0; 2]; 4],
                                color: [255; 4],
                            })
                            .to_vec(),
                        indices: vec![0, 1, 2],
                    }),
                    ..Default::default()
                };
                2
            ];
            if !invalid_models && (case["light"] == true || case["emptyModels"] != true) {
                let mut continuous_file = file.clone();
                continuous_file.particles[0]
                    .texture_palette
                    .as_mut()
                    .unwrap()
                    .offset_random = Default::default();
                let mut output = Vec::new();
                VfxRuntime::new(&continuous_file).sample_mesh(0.0, &mut output);
                assert_eq!(output.len(), 1);
                assert_eq!(output[0].palette_offset.to_bits(), (-0.5f32).to_bits());
            }
            let runtime = VfxRuntime::new(&file)
                .with_client_binder_random_state(
                    VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                    VfxClientTrigMode::Sse2,
                )
                .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.0; 4],
                })
                .with_client_particle_constructor();
            let mut value = VfxPlayback::new(runtime);
            let check = |value: &VfxPlayback, row: &serde_json::Value| {
                let output = meshes(value);
                assert_eq!(value.fallback_reason(), None, "{case}");
                if case["light"] != true && (case["emptyModels"] == true || invalid_models) {
                    assert!(output.is_empty());
                } else {
                    assert_eq!(output.len(), 1, "{case}");
                    assert_eq!(
                        serde_json::json!(output[0].texture_indexes[0]),
                        row["texture"],
                        "{case}"
                    );
                    assert_eq!(
                        serde_json::json!(output[0].palette_offset.to_bits()),
                        row["paletteOffset"],
                        "{case}"
                    );
                    let expected_model = if case["light"] == true {
                        0
                    } else {
                        row["modelValue"].as_i64().unwrap() % 2
                    };
                    assert_eq!(output[0].model_index as i64, expected_model);
                }
                assert_eq!(
                    serde_json::json!(value.client_binder_random_state().unwrap().words()),
                    row["state"],
                    "{case}"
                );
                assert_eq!(meshes(value), output);
                assert_eq!(
                    serde_json::json!(value.client_binder_random_state().unwrap().words()),
                    row["state"]
                );
            };
            for (i, delta) in [0.0, 3.5, 6.5, 0.0].into_iter().enumerate() {
                step(&mut value, delta);
                check(&value, &case["instances"][0]["steps"][i]);
            }
            value.reset();
            step(&mut value, 0.0);
            check(&value, &case["instances"][0]["steps"][0]);
        }
    }
}

fn mesh_fixture(kind: ParticleType) -> AvfxFile {
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    file.models.push(VfxModelGeometry {
        draw: Some(VfxDrawModel {
            vertices: Vec::new(),
            indices: Vec::new(),
        }),
        ..Default::default()
    });
    let particle = &mut file.particles[0];
    particle.particle_type = Some(kind);
    particle.position.x = Some(curve(&[(0, 0.0), (20, 20.0)]));
    particle.texture_color1 = Some(AvfxParticleTexture {
        enabled: true,
        ..Default::default()
    });
    particle.uv_sets.push(AvfxUvSet {
        scroll: AvfxCurve2Axis {
            x: Some(curve(&[(0, 0.0), (20, 20.0)])),
            ..Default::default()
        },
        ..Default::default()
    });
    particle.data = if kind == ParticleType::LightModel {
        AvfxParticleData::LightModel { model_index: 0 }
    } else {
        AvfxParticleData::Model {
            model_number_random_value: 0,
            model_number_random_type: 0,
            model_number_random_interval: 0,
            fresnel_type: 2,
            directional_light_type: 0,
            point_light_type: 0,
            is_lightning: false,
            is_morph: false,
            model_indexes: vec![0],
            animation_number: None,
            morph: None,
            fresnel_curve: Some(curve(&[(0, 0.0), (20, 20.0)])),
            fresnel_curve_random: None,
            fresnel_rotation: Some(AvfxCurve3Axis {
                z: Some(curve(&[(0, 0.0), (20, 2.0)])),
                ..Default::default()
            }),
            color_begin: AvfxColorCurve {
                alpha: Some(curve(&[(0, 1.0), (20, 0.0)])),
                ..Default::default()
            },
            color_end: AvfxColorCurve {
                alpha: Some(curve(&[(0, 0.0), (20, 1.0)])),
                ..Default::default()
            },
        }
    };
    file
}

#[test]
fn continuous_and_staged_sampling_share_order_across_quad_and_mesh() {
    for reverse in [false, true] {
        let mut file = mesh_fixture(ParticleType::Model);
        file.global.draw_layer = if reverse { 10 } else { 4 };
        file.global.soft_key_offset = if reverse { -1.25 } else { 0.625 };
        let mut quad = file.particles[0].clone();
        quad.particle_type = Some(ParticleType::Quad);
        quad.data = AvfxParticleData::None;
        file.particles.push(quad.clone());
        file.particles.push(quad);
        for priority in [7, -7] {
            let mut decal = file.particles[1].clone();
            decal.particle_type = Some(ParticleType::Decal);
            decal.data = AvfxParticleData::Decal(AvfxParticleDataDecal {
                ddtt: 0,
                ..Default::default()
            });
            decal.draw_priority = priority;
            file.particles.push(decal);
        }
        let item = file.emitters[0].particle_items[0].clone();
        file.emitters[0].particle_items = [1, 3, 0, 4, 2]
            .map(|target_index| AvfxEmitterItem {
                target_index,
                ..item.clone()
            })
            .to_vec();

        file.global.draw_order = i32::from(reverse);
        for particle in &mut file.particles[..3] {
            particle.draw_priority = 257;
        }
        file.particles[1].position.x = Some(curve(&[(0, 1.0)]));
        file.particles[2].position.x = Some(curve(&[(0, 2.0)]));
        let expected_x = if reverse { [2.0, 1.0] } else { [1.0, 2.0] };
        let runtime = VfxRuntime::new(&file);
        let mut quads = Vec::new();
        let mut meshes = Vec::new();
        runtime.sample(0.0, &mut quads);
        runtime.sample_mesh(0.0, &mut meshes);
        assert!(quads.iter().all(|q| q.draw_layer == file.global.draw_layer));
        assert!(
            quads
                .iter()
                .all(|q| q.soft_key_offset == file.global.soft_key_offset)
        );
        assert!(
            meshes
                .iter()
                .all(|m| m.draw_layer == file.global.draw_layer)
        );
        assert!(
            meshes
                .iter()
                .all(|m| m.soft_key_offset == file.global.soft_key_offset)
        );
        assert_eq!(
            quads
                .iter()
                .filter(|q| q.decal.is_some())
                .map(|q| q.draw_order)
                .collect::<Vec<_>>(),
            [Some(0), Some(1)]
        );
        quads.retain(|q| q.decal.is_none());
        assert!(quads.iter().all(|quad| quad.draw_priority == 1));
        assert!(meshes.iter().all(|mesh| mesh.draw_priority == 1));
        assert_eq!(
            quads
                .iter()
                .map(|quad| quad.position[0])
                .collect::<Vec<_>>(),
            expected_x
        );
        assert_eq!(
            quads.iter().map(|quad| quad.draw_order).collect::<Vec<_>>(),
            [Some(0), Some(2)]
        );
        assert_eq!(
            meshes
                .iter()
                .map(|mesh| mesh.draw_order)
                .collect::<Vec<_>>(),
            [Some(1)]
        );

        let staged = playback(&file);
        staged.sample(&mut quads, &mut meshes);
        assert!(quads.iter().all(|q| q.draw_layer == file.global.draw_layer));
        assert!(
            quads
                .iter()
                .all(|q| q.soft_key_offset == file.global.soft_key_offset)
        );
        assert!(
            meshes
                .iter()
                .all(|m| m.draw_layer == file.global.draw_layer)
        );
        assert!(
            meshes
                .iter()
                .all(|m| m.soft_key_offset == file.global.soft_key_offset)
        );
        assert_eq!(
            quads
                .iter()
                .filter(|q| q.decal.is_some())
                .map(|q| q.draw_order)
                .collect::<Vec<_>>(),
            [Some(0), Some(1)]
        );
        quads.retain(|q| q.decal.is_none());
        assert!(quads.iter().all(|quad| quad.draw_priority == 1));
        assert!(meshes.iter().all(|mesh| mesh.draw_priority == 1));
        assert_eq!(
            quads
                .iter()
                .map(|quad| quad.position[0])
                .collect::<Vec<_>>(),
            expected_x
        );
        assert_eq!(
            quads.iter().map(|quad| quad.draw_order).collect::<Vec<_>>(),
            [Some(0), Some(2)]
        );
        assert_eq!(
            meshes
                .iter()
                .map(|mesh| mesh.draw_order)
                .collect::<Vec<_>>(),
            [Some(1)]
        );
    }
}

fn meshes(playback: &VfxPlayback) -> Vec<VfxMeshInstance> {
    let mut quads = Vec::new();
    let mut meshes = Vec::new();
    playback.sample(&mut quads, &mut meshes);
    assert!(quads.is_empty());
    meshes
}

#[test]
fn mesh_prewarm_separates_property_uv_and_fresnel_ages() {
    for kind in [ParticleType::Model, ParticleType::LightModel] {
        for null_update in [false, true] {
            let mut file = mesh_fixture(kind);
            let item = &mut file.emitters[0].particle_items[0];
            item.start_frame = 4;
            item.start_frame_null_update = null_update;
            let mut value = playback(&file);
            let initial = meshes(&value);
            assert_eq!(initial.len(), 1);
            near(initial[0].position[0], if null_update { 3.0 } else { 0.0 });
            near(initial[0].uv_origins[0][0], 0.0);
            if kind == ParticleType::Model {
                let fresnel = initial[0].fresnel.unwrap();
                near(fresnel.exponent, 4.0);
                near(fresnel.color_begin[3], 1.0);
                near(fresnel.color_end[3], 0.0);
                assert_eq!(fresnel.direction, [0.0, -1.0, 0.0]);
            }
            assert_eq!(meshes(&value), initial);
            step(&mut value, 2.0);
            let updated = meshes(&value);
            near(updated[0].position[0], 4.0);
            near(updated[0].uv_origins[0][0], 4.0);
            if kind == ParticleType::Model {
                let fresnel = updated[0].fresnel.unwrap();
                near(fresnel.exponent, 6.0);
                near(fresnel.color_begin[3], 0.8);
                near(fresnel.color_end[3], 0.2);
                near(fresnel.direction[0], 0.4_f32.sin());
                near(fresnel.direction[1], -0.4_f32.cos());
            }
        }
    }
}

#[test]
fn quad_capacity_does_not_hide_staged_meshes() {
    let mut file = mesh_fixture(ParticleType::LightModel);
    file.particles.push(AvfxParticle {
        particle_type: Some(ParticleType::Quad),
        collision_type: -1,
        ..Default::default()
    });
    let item = file.emitters[0].particle_items[0];
    file.emitters[0].particle_items.insert(
        0,
        AvfxEmitterItem {
            target_index: 1,
            ..item
        },
    );
    let mut runtime = VfxRuntime::new(&file);
    runtime.max_quads = 1;
    let value = VfxPlayback::new(runtime);
    assert!(value.fallback_reason().is_none());
    let mut quads = Vec::new();
    let mut meshes = Vec::new();
    value.sample(&mut quads, &mut meshes);
    assert_eq!((quads.len(), meshes.len()), (1, 1));
}

#[test]
fn mesh_cache_ages_follow_lifetime_rate_and_loop_writeback() {
    let mut file = mesh_fixture(ParticleType::Model);
    let particle = &mut file.particles[0];
    particle.life.enabled = true;
    particle.life.value = 10.0;
    particle.loop_start = 1;
    particle.loop_end = 5;
    let item = &mut file.emitters[0].particle_items[0];
    item.start_frame = 4;
    item.start_frame_null_update = true;
    item.override_life = true;
    item.override_life_value = 20;
    let mut value = playback(&file);
    let initial = meshes(&value)[0];
    near(initial.position[0], 1.5);
    near(initial.uv_origins[0][0], 0.0);
    near(initial.fresnel.unwrap().exponent, 2.0);
    step(&mut value, 2.0);
    let updated = meshes(&value)[0];
    near(updated.position[0], 2.0);
    near(updated.uv_origins[0][0], 2.0);
    near(updated.fresnel.unwrap().exponent, 1.0);
}

#[test]
fn staged_add_properties_use_total_age_after_particle_loop_writeback() {
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    let particle = &mut file.particles[0];
    particle.loop_start = 1;
    particle.loop_end = 5;
    let mut add = curve(&[(0, 0.0), (4, 4.0)]);
    add.post_behavior = crate::parser::BEHAVIOR_ADD;
    let mut repeat = add.clone();
    repeat.post_behavior = crate::parser::BEHAVIOR_REPEAT;
    particle.scale.x = Some(add.clone());
    particle.scale.y = Some(repeat);
    particle.texture_color1 = Some(AvfxParticleTexture {
        enabled: true,
        ..Default::default()
    });
    particle.uv_sets.push(AvfxUvSet {
        scroll: AvfxCurve2Axis {
            x: Some(add),
            ..Default::default()
        },
        ..Default::default()
    });

    let mut value = playback(&file);
    step(&mut value, 10.0);
    step(&mut value, 0.0);
    let quad = &quads(&value)[0];
    near(quad.size[0], 5.0);
    near(quad.size[1], 1.0);
    near(quad.uv_origins[0][0], 10.0);
}

#[test]
fn staged_add_color_uses_total_age_after_particle_loop_writeback() {
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    let particle = &mut file.particles[0];
    particle.loop_start = 1;
    particle.loop_end = 5;
    let mut alpha = curve(&[(0, 0.0), (4, 1.0)]);
    alpha.post_behavior = crate::parser::BEHAVIOR_ADD;
    particle.color.alpha = Some(alpha.clone());

    let mut value = playback(&file);
    step(&mut value, 10.0);
    step(&mut value, 0.0);
    let instance = value
        .state
        .as_ref()
        .unwrap()
        .instances
        .particles(0)
        .next()
        .unwrap();
    assert!(instance.curve_total_age > instance.curve_age);
    let expected = alpha.value_at(instance.curve_age, instance.curve_total_age, 1.0);
    let local_only = alpha.value_at(instance.curve_age, instance.curve_age, 1.0);
    assert_ne!(expected, local_only);
    near(quads(&value)[0].color[3], expected);
}

#[test]
fn empty_and_out_of_range_mesh_selections_skip_only_the_current_draw() {
    let base = mesh_fixture(ParticleType::Model);
    for pool in [
        vec![],
        vec![base.models.len() as i32],
        vec![128],
        vec![254],
        vec![255],
    ] {
        let mut file = base.clone();
        let AvfxParticleData::Model { model_indexes, .. } = &mut file.particles[0].data else {
            unreachable!()
        };
        *model_indexes = pool.clone();
        let runtime = VfxRuntime::new(&file);
        let mut value = VfxPlayback::new(runtime.clone());
        assert_eq!(value.fallback_reason(), None);
        assert!(meshes(&value).is_empty());
        value.advance(0.125).unwrap();
        let mut expected = Vec::new();
        runtime.sample_mesh(0.125, &mut expected);
        assert_eq!(meshes(&value), expected);
    }
}

#[test]
fn model_morph_blends_adjacent_pool_entries_at_draw_age() {
    use super::super::VfxModelMorph;

    let mut file = mesh_fixture(ParticleType::Model);
    file.models.resize(3, file.models[0].clone());
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    let AvfxParticleData::Model {
        is_morph,
        model_indexes,
        animation_number,
        morph,
        ..
    } = &mut file.particles[0].data
    else {
        unreachable!()
    };
    *is_morph = true;
    *model_indexes = vec![2, 0, 1, 255];
    *animation_number = Some(curve(&[(0, 3.0)]));
    *morph = Some(curve(&[(0, -0.5), (2, 1.5), (4, 3.5)]));

    for (time, expected) in [
        (
            0.0,
            Some((
                2,
                VfxModelMorph {
                    model_index: 0,
                    weight: -0.5,
                },
            )),
        ),
        (
            1.0,
            Some((
                2,
                VfxModelMorph {
                    model_index: 0,
                    weight: 0.5,
                },
            )),
        ),
        (
            2.0,
            Some((
                0,
                VfxModelMorph {
                    model_index: 1,
                    weight: 0.5,
                },
            )),
        ),
        (3.0, None),
    ] {
        let runtime = VfxRuntime::new(&file);
        let mut direct = Vec::new();
        runtime.sample_mesh(time / 30.0, &mut direct);
        let mut staged = playback(&file);
        step(&mut staged, time);
        let extract = |output: Vec<VfxMeshInstance>| {
            assert!(output.len() <= 1);
            output.first().map(|m| (m.model_index, m.morph.unwrap()))
        };
        assert_eq!(extract(direct), expected, "continuous frame {time}");
        assert_eq!(extract(meshes(&staged)), expected, "staged frame {time}");
    }
}

#[test]
fn morph_uses_constructor_random_but_skips_number_interval_callbacks() {
    let mut base = mesh_fixture(ParticleType::Model);
    base.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    let AvfxParticleData::Model {
        is_morph,
        model_number_random_interval,
        model_number_random_value,
        ..
    } = &mut base.particles[0].data
    else {
        unreachable!()
    };
    *is_morph = true;
    *model_number_random_interval = 2;
    *model_number_random_value = 7;

    let mut no_interval = base.clone();
    let AvfxParticleData::Model {
        model_number_random_interval,
        ..
    } = &mut no_interval.particles[0].data
    else {
        unreachable!()
    };
    *model_number_random_interval = 0;

    let mut no_random = base.clone();
    let AvfxParticleData::Model {
        model_number_random_value,
        ..
    } = &mut no_random.particles[0].data
    else {
        unreachable!()
    };
    *model_number_random_value = 0;
    let no_random = playback(&no_random);
    let mut expected = *no_random.state.as_ref().unwrap().client_random.borrow();
    expected.next_u16();

    let mut value = playback(&base);
    let mut control = playback(&no_interval);
    let random_state = |p: &VfxPlayback| p.state.as_ref().unwrap().client_random.borrow().state;
    assert_eq!(random_state(&value), expected.state);
    for frames in [0.0, 3.0, 5.0, 0.0] {
        step(&mut value, frames);
        step(&mut control, frames);
        let before = random_state(&value);
        assert_eq!(meshes(&value), meshes(&control));
        assert_eq!(random_state(&value), before);
        assert_eq!(random_state(&control), before);
    }
}

#[test]
fn morph_endpoint_indices_are_signed_and_terminal_weights_extrapolate() {
    use super::super::model_morph_pair;
    let pair = |pool: &[i32], value| {
        model_morph_pair(pool, value, 127)
            .map(|(first, target)| (first, target.model_index, target.weight))
    };
    assert_eq!(pair(&[], 0.0), None);
    assert_eq!(pair(&[126], 5.0), Some((126, 126, 5.0)));
    assert_eq!(pair(&[127], 5.0), None);
    assert!(model_morph_pair(&[0], 0.0, 128).is_none());
    assert_eq!(pair(&[2, 1, 0], 3.25), Some((1, 0, 2.25)));
    assert_eq!(pair(&[128, 0], 0.0), None);
    assert_eq!(pair(&[0, 255], 0.0), None);
    assert_eq!(pair(&[0], f32::NAN), None);
}

#[test]
fn staged_model_pool_selection_is_stable_between_reads() {
    let mut file = mesh_fixture(ParticleType::Model);
    file.models.push(file.models[0].clone());
    let AvfxParticleData::Model {
        model_indexes,
        animation_number,
        ..
    } = &mut file.particles[0].data
    else {
        unreachable!()
    };
    *model_indexes = vec![0, 1, 255];
    *animation_number = Some(curve(&[(0, 1.0)]));
    let value = playback(&file);
    assert!(value.fallback_reason().is_none());
    assert_eq!(meshes(&value)[0].model_index, 1);
    assert_eq!(meshes(&value)[0].model_index, 1);

    let AvfxParticleData::Model {
        model_number_random_value,
        model_number_random_type,
        animation_number,
        ..
    } = &mut file.particles[0].data
    else {
        unreachable!()
    };
    *model_number_random_value = 2;
    *model_number_random_type = 0;
    *animation_number = Some(curve(&[(0, 0.0)]));
    let value = playback(&file);
    let mut control = file.clone();
    let AvfxParticleData::Model {
        model_number_random_value,
        ..
    } = &mut control.particles[0].data
    else {
        unreachable!()
    };
    *model_number_random_value = 0;
    let control = playback(&control);
    let random_after_birth = value.state.as_ref().unwrap().client_random.borrow().state;
    assert_ne!(
        random_after_birth,
        control.state.as_ref().unwrap().client_random.borrow().state
    );
    let birth_state = *value
        .state
        .as_ref()
        .unwrap()
        .model_number_state
        .borrow()
        .values()
        .next()
        .unwrap();
    assert!((-2..=2).contains(&birth_state.random_base));
    let first = meshes(&value);
    let repeated = meshes(&value);
    assert_eq!(first, repeated);
    assert_eq!(
        value.state.as_ref().unwrap().client_random.borrow().state,
        random_after_birth
    );

    let AvfxParticleData::Model {
        model_number_random_interval,
        ..
    } = &mut file.particles[0].data
    else {
        unreachable!()
    };
    *model_number_random_interval = 2;
    let mut value = playback(&file);
    let _ = meshes(&value);
    let initial = *value
        .state
        .as_ref()
        .unwrap()
        .model_number_state
        .borrow()
        .values()
        .next()
        .unwrap();
    let _ = meshes(&value);
    let repeated = *value
        .state
        .as_ref()
        .unwrap()
        .model_number_state
        .borrow()
        .values()
        .next()
        .unwrap();
    assert_eq!(initial.bucket, repeated.bucket);
    assert_eq!(initial.value, repeated.value);
    step(&mut value, 3.0);
    let _ = meshes(&value);
    let advanced = *value
        .state
        .as_ref()
        .unwrap()
        .model_number_state
        .borrow()
        .values()
        .next()
        .unwrap();
    assert_ne!(initial.bucket, advanced.bucket);
}

#[test]
fn staged_model_birth_random_follows_creation_order_and_ignores_output_capacity() {
    let mut file = mesh_fixture(ParticleType::Model);
    file.emitters[0].particle_items[0].create_count = 3;
    let AvfxParticleData::Model {
        model_number_random_value,
        model_number_random_type,
        ..
    } = &mut file.particles[0].data
    else {
        unreachable!()
    };
    *model_number_random_value = 7;
    *model_number_random_type = 1;

    let mut control_file = file.clone();
    let AvfxParticleData::Model {
        model_number_random_value,
        ..
    } = &mut control_file.particles[0].data
    else {
        unreachable!()
    };
    *model_number_random_value = 0;
    let control = playback(&control_file);
    let mut expected_random = *control.state.as_ref().unwrap().client_random.borrow();
    let expected = (0..3)
        .map(|_| super::super::model_number_random_base_from_unit(7, 1, expected_random.next_u16()))
        .collect::<Vec<_>>();

    let mut runtime = VfxRuntime::new(&file);
    runtime.max_quads = 1;
    let value = VfxPlayback::new(runtime);
    let state = value.state.as_ref().unwrap();
    let mut actual = state
        .model_number_state
        .borrow()
        .iter()
        .map(|(&id, state)| (id, state.random_base))
        .collect::<Vec<_>>();
    actual.sort_unstable_by_key(|&(id, _)| id);
    assert_eq!(
        actual.iter().map(|&(_, base)| base).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(state.client_random.borrow().state, expected_random.state);

    let before_sample = state.client_random.borrow().state;
    assert_eq!(meshes(&value).len(), 1);
    assert_eq!(state.client_random.borrow().state, before_sample);
    assert_eq!(
        state.model_number_state.borrow().len(),
        3,
        "capacity-limited output retains every live Model state"
    );
}

#[test]
fn staged_model_rebirth_consumes_a_new_constructor_draw() {
    let mut file = mesh_fixture(ParticleType::Model);
    file.emitters[0].create_interval = curve(&[(0, 2.0)]);
    file.emitters[0].particle_items[0].create_time = 0;
    file.particles[0].life.enabled = true;
    file.particles[0].life.value = 1.0;
    let AvfxParticleData::Model {
        model_number_random_value,
        model_number_random_type,
        ..
    } = &mut file.particles[0].data
    else {
        unreachable!()
    };
    *model_number_random_value = 9;
    *model_number_random_type = 2;

    let mut value = playback(&file);
    let state = value.state.as_ref().unwrap();
    let first_id = *state.model_number_state.borrow().keys().next().unwrap();
    let mut expected_random = *state.client_random.borrow();
    let expected_base =
        super::super::model_number_random_base_from_unit(9, 2, expected_random.next_u16());

    step(&mut value, 2.0);
    let state = value.state.as_ref().unwrap();
    let states = state.model_number_state.borrow();
    assert_eq!(states.len(), 1);
    let (&second_id, second) = states.iter().next().unwrap();
    assert_ne!(second_id, first_id);
    assert_eq!(second.random_base, expected_base);
    assert_eq!(state.client_random.borrow().state, expected_random.state);
}

#[test]
fn independent_decals_ignore_priority_reverse_and_depth_order() {
    for mode in [0, 1, 2] {
        let mut file = fixture();
        file.global.draw_order = mode;
        let template = file.particles[0].clone();
        let item = file.emitters[0].particle_items[0];
        file.particles.clear();
        file.emitters[0].particle_items.clear();
        for (index, kind) in [
            ParticleType::Quad,
            ParticleType::Decal,
            ParticleType::Quad,
            ParticleType::DecalRing,
            ParticleType::Decal,
        ]
        .into_iter()
        .enumerate()
        {
            let mut particle = template.clone();
            particle.particle_type = Some(kind);
            particle.position.x = Some(curve(&[(0, index as f32)]));
            particle.draw_priority = [0, 7, 0, -7, 3][index];
            particle.data = match kind {
                ParticleType::Decal => AvfxParticleData::Decal(AvfxParticleDataDecal {
                    ddtt: 0,
                    ..Default::default()
                }),
                ParticleType::DecalRing => AvfxParticleData::DecalRing(AvfxParticleDataDecalRing {
                    ddtt: 0,
                    ..Default::default()
                }),
                _ => particle.data,
            };
            file.particles.push(particle);
            file.emitters[0].particle_items.push(AvfxEmitterItem {
                target_index: index as i32,
                ..item
            });
        }
        let runtime = VfxRuntime::new(&file);
        let mut continuous = Vec::new();
        runtime.sample(0.0, &mut continuous);
        let independent: Vec<_> = continuous
            .iter()
            .filter(|q| q.decal.is_some())
            .map(|q| (q.position[0], q.draw_order))
            .collect();
        assert_eq!(
            independent,
            [(1.0, Some(0)), (3.0, Some(1)), (4.0, Some(2))],
            "continuous DwOT={mode}"
        );
        // Continuous sampling has no captured Depth keys; only Reverse
        // changes its ordinary traversal order.
        let ordinary: Vec<_> = continuous
            .iter()
            .filter(|q| q.decal.is_none())
            .map(|q| (q.position[0], q.draw_order))
            .collect();
        let expected = if mode == 1 { [2.0, 0.0] } else { [0.0, 2.0] };
        assert_eq!(ordinary, [(expected[0], Some(0)), (expected[1], Some(1))]);
        let value = playback(&file);
        let mut quads = Vec::new();
        let mut meshes = Vec::new();
        value
            .sample_with_depth_keys(
                |_, definition| Some(if definition == 2 { 0 } else { 9 }),
                &mut quads,
                &mut meshes,
            )
            .unwrap();
        let independent: Vec<_> = quads
            .iter()
            .filter(|q| q.decal.is_some())
            .map(|q| (q.position[0], q.draw_order))
            .collect();
        assert_eq!(
            independent,
            [(1.0, Some(0)), (3.0, Some(1)), (4.0, Some(2))],
            "DwOT={mode}"
        );
        let ordinary: Vec<_> = quads
            .iter()
            .filter(|q| q.decal.is_none())
            .map(|q| (q.position[0], q.draw_order))
            .collect();
        let expected = if mode == 0 { [0.0, 2.0] } else { [2.0, 0.0] };
        assert_eq!(ordinary, [(expected[0], Some(0)), (expected[1], Some(1))]);
    }
}

#[test]
fn depth_keys_are_requested_only_for_ordinary_geometry() {
    let mut file = fixture();
    file.global.draw_order = 2;
    for ring in [false, true] {
        let mut particle = file.particles[0].clone();
        particle.particle_type = Some(if ring {
            ParticleType::DecalRing
        } else {
            ParticleType::Decal
        });
        particle.data = if ring {
            AvfxParticleData::DecalRing(AvfxParticleDataDecalRing {
                ddtt: 0,
                ..Default::default()
            })
        } else {
            AvfxParticleData::Decal(AvfxParticleDataDecal {
                ddtt: 0,
                ..Default::default()
            })
        };
        file.particles.push(particle);
        let item = file.emitters[0].particle_items[0];
        file.emitters[0].particle_items.push(AvfxEmitterItem {
            target_index: file.particles.len() as i32 - 1,
            ..item
        });
    }
    let value = playback(&file);
    let mut quads = Vec::new();
    let mut meshes = Vec::new();
    let mut visited = Vec::new();
    value
        .sample_with_depth_keys(
            |_, definition| {
                visited.push(definition);
                (definition == 0).then_some(7)
            },
            &mut quads,
            &mut meshes,
        )
        .unwrap();
    assert_eq!(visited, [0]);
    assert_eq!(quads.len(), 3);
    assert_eq!(quads.iter().filter(|quad| quad.decal.is_some()).count(), 2);
    assert!(meshes.is_empty());

    // A missing ordinary key is still transactional, even alongside Decals.
    let before = quads.clone();
    assert!(
        value
            .sample_with_depth_keys(|_, _| None, &mut quads, &mut meshes)
            .is_err()
    );
    assert_eq!(quads, before);
}

#[test]
fn staged_model_and_polyline_share_update_then_draw_random_order() {
    check_model_and_polyline_shared_random(false);
}

#[test]
fn spline_model_and_polyline_share_constructor_then_submission_random_order() {
    check_model_and_polyline_shared_random(true);
}

fn check_model_and_polyline_shared_random(spline: bool) {
    fn words(value: &VfxPlayback) -> [u32; 4] {
        value
            .client_binder_random_state()
            .map(|state| state.words())
            .unwrap_or_else(|| value.state.as_ref().unwrap().client_random.borrow().state)
    }
    for mode in [0, 1, 2] {
        for (model_priority, polyline_priority) in [(0, 0), (3, 1), (1, 3), (257, 3), (3, 257)] {
            let mut file = mesh_fixture(ParticleType::Model);
            file.models.push(file.models[0].clone());
            let AvfxParticleData::Model {
                model_number_random_value,
                model_number_random_type,
                model_number_random_interval,
                model_indexes,
                ..
            } = &mut file.particles[0].data
            else {
                unreachable!()
            };
            *model_number_random_value = 5;
            *model_number_random_type = 0;
            *model_number_random_interval = 1;
            *model_indexes = vec![0, 1];

            let mut polyline = polyline_fixture().particles.remove(0);
            let AvfxParticleData::Polyline(data) = &mut polyline.data else {
                unreachable!()
            };
            data.point_distortion = curve(&[(0, 0.5)]);
            file.particles.push(polyline);
            let item = file.emitters[0].particle_items[0];
            file.emitters[0].particle_items.push(AvfxEmitterItem {
                target_index: 1,
                ..item
            });

            file.global.draw_order = mode;
            file.particles[0].draw_priority = model_priority;
            file.particles[1].draw_priority = polyline_priority;
            if spline {
                file.binders = spline_factory_file(1, 0, 0, 0, 0).binders;
                file.timelines[0].binder_index = 0;
            }
            let mut value = if spline {
                spline_playback(&file, &[])
            } else {
                playback(&file)
            };
            assert_eq!(value.fallback_reason(), None);
            if spline {
                // The owned Timeline dispatches its Items at the first Prepare.
                step(&mut value, 0.0);
            }
            let state = value.state.as_ref().unwrap();
            assert_eq!(state.model_number_state.borrow().len(), 1);
            let mut expected_random = ClientXorShift128 {
                state: words(&value),
            };
            if spline {
                // Four Spline constructor draws precede the Model birth draw.
                let mut birth = super::super::VfxClientRandomState::from_words([
                    123456792, 362436069, 521288629, 88675123,
                ]);
                for _ in 0..4 {
                    birth.next_u16();
                }
                let expected_base =
                    super::super::model_number_random_base_from_unit(5, 0, birth.next_u16());
                assert_eq!(words(&value), birth.words());
                assert_eq!(
                    state
                        .model_number_state
                        .borrow()
                        .values()
                        .next()
                        .unwrap()
                        .random_base,
                    expected_base
                );
            }

            let mut quads = Vec::new();
            let mut meshes = Vec::new();
            value
                .sample_with_depth_keys(
                    |_, definition| Some(if definition == 1 { 0 } else { u64::MAX }),
                    &mut quads,
                    &mut meshes,
                )
                .unwrap();
            let origin = quads[0].polyline.as_deref().unwrap().points()[0];
            expected_random.next_u16(); // Model first submission; Polyline initializes without RNG.
            step(&mut value, 1.0);
            let state = value.state.as_ref().unwrap();
            assert_eq!(
                words(&value),
                expected_random.state,
                "updates alone do not consume Polyline draw-time random values"
            );

            if mode == 2 {
                let before_quads = quads.clone();
                let before_meshes = meshes.clone();
                assert!(state.draw_history_pending.get());
                let mut visited = 0;
                let error = value
                    .sample_with_depth_keys(
                        |_, _| {
                            visited += 1;
                            (visited == 1).then_some(0)
                        },
                        &mut quads,
                        &mut meshes,
                    )
                    .unwrap_err();
                assert!(error.contains("missing Depth registration"));
                assert_eq!(visited, 2);
                assert_eq!(quads, before_quads);
                assert_eq!(meshes, before_meshes);
                assert!(state.draw_history_pending.get());
                assert_eq!(words(&value), expected_random.state);
            }

            let mut quads = Vec::new();
            let mut meshes = Vec::new();
            value
                .sample_with_depth_keys(
                    |_, definition| Some(if definition == 1 { 0 } else { u64::MAX }),
                    &mut quads,
                    &mut meshes,
                )
                .unwrap();
            assert_eq!((quads.len(), meshes.len()), (1, 1));
            let model_priority = i32::from(model_priority as i8);
            let polyline_priority = i32::from(polyline_priority as i8);
            assert_eq!(meshes[0].draw_priority, model_priority);
            assert_eq!(quads[0].draw_priority, polyline_priority);
            let model_first = model_priority < polyline_priority
                || (model_priority == polyline_priority && mode == 0);
            assert_eq!(meshes[0].draw_order, Some(u64::from(!model_first)));
            assert_eq!(quads[0].draw_order, Some(u64::from(model_first)));
            if model_first {
                expected_random.next_u16();
            }
            let expected_point = polyline::position_history_point_distortion(
                0.5,
                std::array::from_fn(|_| expected_random.next_u16()),
            );
            for axis in 0..3 {
                near(
                    quads[0].polyline.as_deref().unwrap().points()[0][axis],
                    origin[axis] + expected_point[axis],
                );
            }
            if !model_first {
                expected_random.next_u16();
            }
            assert_eq!(
                words(&value),
                expected_random.state,
                "MNRi consumes its bucket draw when the Model reaches submission"
            );
            value
                .sample_with_depth_keys(
                    |_, definition| Some(if definition == 1 { 0 } else { u64::MAX }),
                    &mut quads,
                    &mut meshes,
                )
                .unwrap();
            assert_eq!(words(&value), expected_random.state);
        }
    }
}

#[test]
fn staged_model_interval_advances_before_output_capacity_rejection() {
    let mut file = mesh_fixture(ParticleType::Model);
    let AvfxParticleData::Model {
        model_number_random_interval,
        ..
    } = &mut file.particles[0].data
    else {
        unreachable!()
    };
    *model_number_random_interval = 1;
    let mut runtime = VfxRuntime::new(&file);
    runtime.max_quads = 0;
    let mut value = VfxPlayback::new(runtime);
    let before = value.state.as_ref().unwrap().client_random.borrow().state;
    assert!(meshes(&value).is_empty());
    let state = value.state.as_ref().unwrap();
    assert_ne!(state.client_random.borrow().state, before);
    assert_ne!(
        state
            .model_number_state
            .borrow()
            .values()
            .next()
            .unwrap()
            .bucket,
        -1
    );

    let after_rejected_draw = state.client_random.borrow().state;
    value.runtime.max_quads = 1;
    assert_eq!(meshes(&value).len(), 1);
    assert_eq!(
        value.state.as_ref().unwrap().client_random.borrow().state,
        after_rejected_draw,
        "the accepted draw reuses the bucket selected before capacity rejection"
    );
}

#[test]
fn light_model_skips_missing_selectors_and_keeps_the_sibling_mesh() {
    let mut file = mesh_fixture(ParticleType::LightModel);
    file.particles.push(file.particles[0].clone());
    let sibling = AvfxEmitterItem {
        target_index: 1,
        ..file.emitters[0].particle_items[0]
    };
    file.emitters[0].particle_items.push(sibling);
    for model_index in [-1, 1, 128, 255, 256] {
        file.particles[0].data = AvfxParticleData::LightModel { model_index };
        let mut value = playback(&file);
        assert_eq!(value.fallback_reason(), None);
        for _ in 0..3 {
            let frame = meshes(&value);
            assert!(frame.iter().any(|mesh| mesh.particle_index == 1));
            assert_eq!(
                frame.iter().any(|mesh| mesh.particle_index == 0),
                model_index == 256
            );
            assert!(frame.iter().all(|mesh| mesh.model_index == 0));
            step(&mut value, 1.0);
        }
    }
}

#[test]
fn distortion_reads_draw_age_while_uv_keeps_its_callback_cache() {
    for kind in [
        ParticleType::Quad,
        ParticleType::Model,
        ParticleType::LightModel,
    ] {
        for null_update in [false, true] {
            let mut file = mesh_fixture(ParticleType::LightModel);
            file.particles[0].particle_type = Some(kind);
            if kind == ParticleType::Quad {
                file.particles[0].data = AvfxParticleData::None;
            } else if kind == ParticleType::Model {
                file.particles[0].data = mesh_fixture(kind).particles.remove(0).data;
            }
            let item = &mut file.emitters[0].particle_items[0];
            item.start_frame = 4;
            item.start_frame_null_update = null_update;
            file.particles[0].texture_distortion = Some(AvfxParticleDistortion {
                enabled: true,
                texture_index: 0,
                power: curve(&[(0, 0.0), (20, 2.0)]),
                ..Default::default()
            });
            let mut value = playback(&file);
            for (delta, uv_age, draw_age) in [
                (None, 0.0, 4.0),
                (Some(2.0), 4.0, 6.0),
                (Some(0.0), 6.0, 6.0),
            ] {
                if let Some(delta) = delta {
                    step(&mut value, delta);
                }
                let (power, uv) = if kind == ParticleType::Quad {
                    let quad = &quads(&value)[0];
                    (quad.distortion_power, quad.uvd_origin[0])
                } else {
                    let mesh = meshes(&value)[0];
                    (mesh.distortion_power, mesh.uvd_origin[0])
                };
                near(power, draw_age * 0.1);
                near(uv, uv_age);
            }
        }
    }
}

#[test]
fn finite_root_finishes_with_previous_matrix_and_keeps_particle_tails() {
    let mut file = fixture();
    file.timelines[0].items[0].end_time = 2;
    let item = file.emitters[0].particle_items[0];
    file.emitters[0].particle_items.push(AvfxEmitterItem {
        create_time: 2,
        ..item
    });
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 5.0,
        ..Default::default()
    };
    let mut value = playback(&file);
    step(&mut value, 2.0);
    assert_eq!(quads(&value).len(), 2);
    step(&mut value, 1.0);
    assert_eq!(quads(&value).len(), 3);
    assert!(quads(&value).iter().all(|quad| quad.position == [0.0; 3]));
    step(&mut value, 1.0);
    assert_eq!(quads(&value).len(), 3);
    step(&mut value, 6.0);
    assert!(quads(&value).is_empty());
}

#[test]
fn playback_quantizes_updates_and_rejects_invalid_input_without_mutation() {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 0.1)]);
    let mut value = playback(&file);
    for _ in 0..3 {
        value.advance(0.001).unwrap();
        assert_eq!(quads(&value).len(), 1);
    }
    for delta in [f32::NAN, f32::INFINITY, -0.1, 10_000_000.0] {
        assert!(value.advance(delta).is_err());
    }
    value.advance(0.001).unwrap();
    assert_eq!(quads(&value).len(), 2);
    near(value.clock.remainder, 0.02);
}

#[test]
fn unsupported_files_and_budget_exhaustion_render_complete_continuous_fallback() {
    let mut files = Vec::new();
    let mut file = fixture();
    file.timelines[0].loop_end = 10;
    file.timelines[0].binder_index = 0;
    files.push(file);
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    file.emitters[0].particle_items[0].create_count = 20_000;
    files.push(file);
    for file in files {
        let runtime = VfxRuntime::new(&file);
        let mut value = VfxPlayback::new(runtime.clone());
        assert!(value.fallback_reason().is_some());
        let mut expected = Vec::new();
        runtime.sample(2.0, &mut expected);
        let mut actual = Vec::new();
        value.sample_at(2.0, &mut actual, &mut Vec::new());
        assert_eq!(actual, expected);
    }
    let mut file = fixture();
    file.emitters[0].loop_end = 1;
    let runtime = VfxRuntime::new(&file);
    let mut value = playback(&file);
    value.advance(100_000.0).unwrap();
    assert!(value.fallback_reason().unwrap().contains("operation limit"));
    let mut expected = Vec::new();
    runtime.sample(100_000.0, &mut expected);
    assert_eq!(quads(&value), expected);
}

#[test]
fn swept_particle_collisions_retire_or_snap_at_the_native_segment_hit() {
    #[derive(Debug)]
    struct Surface;
    impl crate::VfxGroundRaycast for Surface {
        fn hit_segment(&self, start: [f32; 3], end: [f32; 3]) -> Option<crate::VfxGroundHit> {
            if start[1] <= 0.5 || end[1] > 0.5 {
                return None;
            }
            let fraction = (0.5 - start[1]) / (end[1] - start[1]);
            Some(crate::VfxGroundHit {
                position: std::array::from_fn(|i| (end[i] - start[i]) * fraction + start[i]),
                normal: [0., 1., 0.],
                fraction,
            })
        }
    }
    for (response, kind, start) in [
        (0, ParticleType::Quad, 0),
        (2, ParticleType::Quad, 0),
        (0, ParticleType::Quad, 2),
        (2, ParticleType::Windmill, 2),
    ] {
        let mut file = fixture();
        file.emitters[0].position = Default::default();
        file.emitters[0].create_interval = curve(&[(0, 1000.)]);
        file.particles[0].particle_type = Some(kind);
        file.emitters[0].particle_items[0].start_frame = start;
        file.emitters[0].particle_items[0].start_frame_null_update = start > 0;
        file.particles[0].collision_type = response;
        file.particles[0].position = crate::AvfxCurve3Axis {
            x: Some(curve(&[(0, 1.), (2, 3.)])),
            y: Some(curve(&[(0, 1.), (2, -1.)])),
            z: Some(curve(&[(0, 3.), (2, 7.)])),
            ..Default::default()
        };
        let runtime = VfxRuntime::new(&file)
            .with_binder_listener(crate::VfxBinderListener::Action {
                command_matrix: crate::VfxBinderMatrix::IDENTITY,
                caster_point: -1,
                target_points: vec![],
                collision: std::sync::Arc::new(Surface),
            })
            .unwrap();
        let mut value = VfxPlayback::new(runtime);
        for _ in 0..2 {
            assert_eq!(value.fallback_reason(), None);
            if start == 0 {
                step(&mut value, 0.);
            }
            assert_eq!(quads(&value)[0].position, [1., 1., 3.]);
            step(&mut value, 1.);
            if start == 0 {
                step(&mut value, 1.);
            }
            let output = quads(&value);
            if response == 0 {
                assert!(output.is_empty());
            } else {
                assert_eq!(output[0].position, [1.5, 0.5, 4.]);
                assert_eq!(quads(&value), output);
            }
            value.reset();
        }
    }
}

#[test]
fn prewarm_reflection_changes_the_next_birth_substep_and_replays() {
    #[derive(Debug, Default)]
    struct Wall(std::sync::Mutex<Vec<([f32; 3], [f32; 3])>>);
    impl crate::VfxGroundRaycast for Wall {
        fn hit_segment(&self, start: [f32; 3], end: [f32; 3]) -> Option<crate::VfxGroundHit> {
            self.0.lock().unwrap().push((start, end));
            let z = 0.075;
            (start[2] < z && z <= end[2]).then(|| crate::VfxGroundHit {
                position: [0., 0., z],
                normal: [0., 0., -1.],
                fraction: (z - start[2]) / (end[2] - start[2]),
            })
        }
    }
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 1000.)]);
    file.emitters[0].position = Default::default();
    file.emitters[0].emitter_type = Some(EmitterType::ConeModel);
    file.emitters[0].data = Some(AvfxEmitterData::ConeModel(particle_oracle_cone()));
    let item = &mut file.emitters[0].particle_items[0];
    item.start_frame = 3;
    item.start_frame_null_update = true;
    file.particles[0].particle_type = Some(ParticleType::Disc);
    file.particles[0].collision_type = 1;
    let wall = std::sync::Arc::new(Wall::default());
    let runtime = client_color_runtime(&file)
        .with_client_particle_constructor()
        .with_binder_listener(crate::VfxBinderListener::Action {
            command_matrix: crate::VfxBinderMatrix::IDENTITY,
            caster_point: -1,
            target_points: vec![],
            collision: wall.clone(),
        })
        .unwrap();
    let mut player = VfxPlayback::new(runtime);
    assert_eq!(player.fallback_reason(), None);
    let first = wall.0.lock().unwrap().clone();
    assert_eq!(first.len(), 3, "{first:?}");
    assert_eq!(first[1].0, [0., 0., 0.075]);
    assert!(first[1].1[2] < first[1].0[2]);
    assert_eq!(first[2].0, first[1].1);
    assert!(first[2].1[2] < first[2].0[2]);
    wall.0.lock().unwrap().clear();
    player.reset();
    assert_eq!(*wall.0.lock().unwrap(), first);
}

#[test]
fn reflected_particles_keep_native_injection_across_wall_and_slope_hits() {
    use super::super::{VfxClientColorCurveDefaults, VfxClientRandomState, VfxClientTrigMode};

    #[derive(Debug)]
    struct Plane([f32; 3]);
    impl crate::VfxGroundRaycast for Plane {
        fn hit_segment(&self, start: [f32; 3], end: [f32; 3]) -> Option<crate::VfxGroundHit> {
            let dot = |a: [f64; 3]| {
                a.into_iter()
                    .zip(self.0)
                    .map(|(v, n)| v * f64::from(n))
                    .sum::<f64>()
            };
            let start = start.map(f64::from);
            let delta = std::array::from_fn(|i| f64::from(end[i]) - start[i]);
            let approach = dot(delta);
            if approach >= 0.0 {
                return None;
            }
            let fraction = (dot([0.0, 0.0, f64::from(0.075_f32)]) - dot(start)) / approach;
            (0.0..=1.0)
                .contains(&fraction)
                .then(|| crate::VfxGroundHit {
                    position: std::array::from_fn(|i| (start[i] + fraction * delta[i]) as f32),
                    normal: self.0,
                    fraction: fraction as f32,
                })
        }
    }
    // Original 3e70c0/3e77a0 Numeric, 3e7e10 collision and 3cc330 previous
    // position, with a supplied one-sided plane and identity coordinates.
    for (normal, expected) in [
        (
            [0.0, 0.6, -0.8],
            [
                [0, 0, 1033476506],
                [0, 1037905691, 1035959534],
                [0, 1046294299, 1031664568],
                [0, 1049247089, 1027436710],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [0, 0, 1033476506],
                [0, 0, 1011666128],
                [0, 0, 3184315596],
                [0, 0, 3189768192],
            ],
        ),
    ] {
        let mut file = fixture();
        file.emitters[0].create_interval = curve(&[(0, 1000.)]);
        file.emitters[0].position = Default::default();
        file.emitters[0].emitter_type = Some(EmitterType::ConeModel);
        file.emitters[0].data = Some(AvfxEmitterData::ConeModel(particle_oracle_cone()));
        file.particles[0].collision_type = 1;
        let runtime = VfxRuntime::new(&file)
            .with_binder_listener(crate::VfxBinderListener::Action {
                command_matrix: crate::VfxBinderMatrix::IDENTITY,
                caster_point: -1,
                target_points: vec![],
                collision: std::sync::Arc::new(Plane(normal)),
            })
            .unwrap()
            .with_client_binder_random_state(
                VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                VfxClientTrigMode::Sse2,
            )
            .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                empty_random_type: 0,
                empty_rgba: [1.; 4],
            })
            .with_client_particle_constructor();
        let mut value = VfxPlayback::new(runtime);
        for _ in 0..2 {
            assert_eq!(value.fallback_reason(), None);
            assert_eq!(quads(&value)[0].position, [0.; 3]);
            for (delta, position) in [1., 1., 1., 0.5].into_iter().zip(expected) {
                step(&mut value, delta);
                let draw = quads(&value);
                assert_eq!(draw[0].position.map(f32::to_bits), position, "{normal:?}");
                assert_eq!(quads(&value), draw);
            }
            value.reset();
        }
    }
}

#[test]
fn staged_model_skin_and_collision_have_distinct_fallback_reasons() {
    let mut file = fixture();
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].data = AvfxParticleData::ModelSkin(Default::default());
    let mut value = VfxPlayback::new(VfxRuntime::new(&file));
    assert_eq!(value.fallback_reason(), None);
    value.advance(0.0).unwrap();
    assert_eq!(
        value.fallback_reason(),
        Some("Ptcl[0]: staged ModelSkin requires a compatible model surface target at instance 1")
    );

    file.particles[0].particle_type = Some(ParticleType::Quad);
    file.particles[0].collision_type = 0;
    assert_eq!(
        VfxPlayback::new(VfxRuntime::new(&file)).fallback_reason(),
        Some("Emit[0].ItPr[0]: particle collision requires a scene raycast")
    );
}

#[test]
fn material_resources_are_required_only_when_a_surface_numeric_callback_needs_them() {
    for (kind, data) in [
        (
            ParticleType::ModelSkin,
            AvfxParticleData::ModelSkin(crate::parser::AvfxParticleDataModelSkin {
                aura_target: 2,
                ..Default::default()
            }),
        ),
        (
            ParticleType::Dissolve,
            AvfxParticleData::Dissolve(crate::parser::AvfxParticleDataDissolve {
                dissolve_target: 2,
                ..Default::default()
            }),
        ),
    ] {
        let mut file = modelskin_host_file();
        file.particles[0].particle_type = Some(kind);
        file.particles[0].data = data;
        file.timelines[0].items[0].start_time = 12;

        let mut unknown = VfxPlayback::new(VfxRuntime::new(&file));
        for _ in 0..11 {
            step(&mut unknown, 1.0);
        }
        assert_eq!(unknown.fallback_reason(), None);
        for _ in 0..3 {
            unknown.advance(1.0 / crate::AVFX_FPS).unwrap();
        }
        assert!(unknown.fallback_reason().unwrap().contains("at instance"));

        let mut resolved = VfxPlayback::new(modelskin_host_runtime(&file, false));
        for _ in 0..15 {
            step(&mut resolved, 1.0);
        }
        assert_eq!(resolved.fallback_reason(), None);
        assert!(resolved.model_skin_instances().is_empty());
        assert_eq!(resolved.observed_dissolve_instances().count(), 0);
        resolved
            .set_model_skin_target_input(modelskin_host_input(1, true))
            .unwrap();
        resolved.advance(0.0).unwrap();
        assert!(resolved.fallback_reason().unwrap().contains("at instance"));

        file.emitters[0].particle_items[0].create_probability = 0;
        let mut rejected = VfxPlayback::new(VfxRuntime::new(&file));
        step(&mut rejected, 30.0);
        assert_eq!(rejected.fallback_reason(), None);
    }
}

#[test]
fn model_skin_requires_explicit_target_and_retains_live_instance_identity() {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].data = AvfxParticleData::ModelSkin(Default::default());
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 3.0,
        ..Default::default()
    };

    let mut unprepared = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[99]);
    assert_eq!(unprepared.fallback_reason(), None);
    unprepared.advance(0.0).unwrap();
    assert!(unprepared.fallback_reason().is_some());
    let mut missing_data = file.clone();
    missing_data.particles[0].data = AvfxParticleData::None;
    assert!(
        VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&missing_data), &[0])
            .fallback_reason()
            .is_some()
    );
    let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert!(value.fallback_reason().is_none());
    let initial = value.model_skin_instances();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].particle_index, 0);
    assert_eq!(initial[0].age, 0.0);
    assert_eq!(initial, value.model_skin_instances());
    let mut quads = Vec::new();
    let mut meshes = Vec::new();
    value.sample(&mut quads, &mut meshes);
    assert!(quads.is_empty() && meshes.is_empty());

    step(&mut value, 2.0);
    let active = value.model_skin_instances();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].instance_id, initial[0].instance_id);
    assert_eq!(active[0].total_age, 2.0);
    step(&mut value, 2.0);
    assert!(value.model_skin_instances().is_empty());
    value.update_to(0.0);
    assert_eq!(value.model_skin_instances().len(), 1);
}

#[test]
fn model_skin_history_preserves_first_binding_after_late_sample() {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].data = AvfxParticleData::ModelSkin(Default::default());
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 3.0,
        ..Default::default()
    };

    let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    let first = value.observed_model_skin_instances()[0];
    step(&mut value, 2.0);
    let last = value.observed_model_skin_instances()[0];
    assert_eq!(last.instance_id, first.instance_id);
    assert_eq!(last.total_age, 2.0);
    step(&mut value, 2.0);
    assert!(value.model_skin_instances().is_empty());
    assert_eq!(value.observed_model_skin_instances(), vec![last]);

    step(&mut value, 100.0);
    assert!(
        value
            .model_skin_instances()
            .iter()
            .any(|instance| instance.instance_id > first.instance_id)
    );
    assert_eq!(value.observed_model_skin_instances(), vec![last]);

    let mut late = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert!(late.update_to(4.0 / 30.0));
    assert!(late.model_skin_instances().is_empty());
    assert_eq!(
        late.observed_model_skin_instances()[0].instance_id,
        first.instance_id
    );
    late.update_to(0.0);
    assert_eq!(late.observed_model_skin_instances()[0].total_age, 0.0);
}

#[test]
fn model_skin_history_observes_loop_substeps_before_final_sample() {
    let mut file = fixture();
    file.timelines[0].loop_end = 10;
    file.timelines[0].items[0].start_time = 5;
    file.timelines[0].items[0].end_time = 6;
    file.emitters[0].create_interval = curve(&[(0, 1000.0)]);
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].data = AvfxParticleData::ModelSkin(Default::default());
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 1.0,
        ..Default::default()
    };

    let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert!(value.fallback_reason().is_none());
    assert!(value.observed_model_skin_instances().is_empty());
    assert!(value.update_to(20.0 / 30.0));
    assert!(value.fallback_reason().is_none());
    let observed = value.observed_model_skin_instances();
    assert_eq!(observed.len(), 1);
    assert!(value.model_skin_instances().is_empty());
}

#[test]
fn model_skin_fresnel_mode_three_uses_instance_linear_transform() {
    let mut file = fixture();
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].rotation.y = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.particles[0].scale.z = Some(curve(&[(0, 2.0)]));
    file.particles[0].data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 3,
        ..Default::default()
    });
    for mode in [3, 7] {
        let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data else {
            unreachable!()
        };
        data.fresnel_type = mode;
        let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
        assert_eq!(value.fallback_reason(), None);
        let instance = value.model_skin_instances()[0];
        for (actual, expected) in instance.aura_fresnel[..3].iter().zip([-1.0, 0.0, 0.0]) {
            near(*actual, expected);
        }
        assert_eq!(value.model_skin_instances()[0], instance);
    }

    if let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data {
        data.fresnel_type = 2;
    }
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(
        value.model_skin_instances()[0].aura_fresnel[..3],
        [0.0, -1.0, 0.0]
    );

    if let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data {
        data.fresnel_type = 3;
    }
    file.particles[0].rotation_direction_base = crate::parser::rotation_direction_base::NONE;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    for (actual, expected) in value.model_skin_instances()[0].aura_fresnel[..3]
        .iter()
        .zip([-1.0, 0.0, 0.0])
    {
        near(*actual, expected);
    }
    file.emitters[0].rotation.z = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.emitters[0].particle_items[0].parent_influence_coord = 2;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    for (actual, expected) in value.model_skin_instances()[0].aura_fresnel[..3]
        .iter()
        .zip([0.0, -1.0, 0.0])
    {
        near(*actual, expected);
    }
    if let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data {
        data.fresnel_type = 2;
    }
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(
        value.model_skin_instances()[0].aura_fresnel[..3],
        [0.0, -1.0, 0.0]
    );
    if let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data {
        data.fresnel_type = 3;
    }
    file.particles[0].rotation_direction_base =
        crate::parser::rotation_direction_base::SCREEN_BILLBOARD;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(
        value.model_skin_instances()[0]
            .aura_camera_facing
            .unwrap()
            .mode,
        crate::parser::rotation_direction_base::SCREEN_BILLBOARD
    );
    file.particles[0].rotation_direction_base =
        crate::parser::rotation_direction_base::TREE_BILLBOARD;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    assert!(
        value.model_skin_instances()[0]
            .aura_camera_facing
            .unwrap()
            .tree_old_linear
            .is_some()
    );
    file.particles[0].rotation_direction_base = 11;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(
        value.fallback_reason(),
        Some("Emit[0].ItPr[0]: staged ModelSkin FrsT=3 requires an unsupported RBDT facing basis")
    );
    assert!(value.model_skin_instances().is_empty());
}

#[test]
fn model_skin_move_basis_uses_parent_up_and_retries_parent_back() {
    let basis =
        model_skin_movement_basis([1.0, 0.0, 0.0], super::super::VFX_IDENTITY_BASIS).unwrap();
    assert_eq!(basis, [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]);

    let parent = [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]];
    let basis = model_skin_movement_basis([1.0, 0.0, 0.0], parent).unwrap();
    assert_eq!(basis, [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]);

    assert!(model_skin_movement_basis([0.0; 3], parent).is_none());
    assert!(model_skin_movement_basis([0.009, 0.0, 0.0], parent).is_none());
    assert!(model_skin_movement_basis([1.0, 0.0, 0.0], [[0.0; 3]; 3]).is_none());
}

#[test]
fn model_skin_axis_y_billboards_refresh_from_their_own_camera_input() {
    let mut file = fixture();
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].rotation.x = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.particles[0].scale.x = Some(curve(&[(0, 3.0)]));
    file.particles[0].scale.z = Some(curve(&[(0, 2.0)]));
    file.particles[0].data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 3,
        fresnel_rotation: AvfxCurve3Axis {
            y: Some(curve(&[(0, std::f32::consts::FRAC_PI_4)])),
            ..Default::default()
        },
        ..Default::default()
    });
    file.emitters[0].rotation.z = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.emitters[0].particle_items[0].parent_influence_coord = 2;

    let root = (13.0_f32).sqrt();
    let front = [-2.0 / root, -3.0 / root, 0.0];
    let side = [0.0, -3.0 / root, 2.0 / root];
    for mode in [
        crate::parser::rotation_direction_base::BILLBOARD_AXIS_Y,
        crate::parser::rotation_direction_base::CAMERA_BILLBOARD_AXIS_Y,
    ] {
        file.particles[0].rotation_direction_base = mode;
        let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
        assert_eq!(value.fallback_reason(), None);
        let instance = value.model_skin_instances()[0];
        let facing = instance.aura_camera_facing.unwrap();
        assert_eq!(facing.mode, mode);
        let sqrt_half = std::f32::consts::FRAC_1_SQRT_2;
        for (actual, expected) in
            facing
                .local_axis
                .into_iter()
                .zip([-2.0 * sqrt_half, -3.0 * sqrt_half, 0.0])
        {
            near(actual, expected);
        }
        let at =
            |offset: [f32; 3]| std::array::from_fn(|axis| facing.position[axis] + offset[axis]);
        let (first, second, unchanged, fallback) =
            if mode == crate::parser::rotation_direction_base::BILLBOARD_AXIS_Y {
                (
                    facing.direction_with_camera(at([0.0, 0.0, 5.0]), [0.0, 0.0, -1.0]),
                    facing.direction_with_camera(at([0.0, 0.0, 5.0]), [-1.0, 0.0, 0.0]),
                    facing.direction_with_camera(at([5.0, 3.0, 0.0]), [0.0, 0.0, -1.0]),
                    facing.direction_with_camera(at([5.0, 3.0, 0.0]), [0.005, 1.0, 0.0]),
                )
            } else {
                (
                    facing.direction_with_camera(at([0.0, 2.0, 5.0]), [1.0, 0.0, 0.0]),
                    facing.direction_with_camera(at([5.0, 2.0, 0.0]), [1.0, 0.0, 0.0]),
                    facing.direction_with_camera(at([0.0, 2.0, 5.0]), [0.0, 0.0, -1.0]),
                    facing.direction_with_camera(at([0.005, 2.0, 0.0]), [1.0, 0.0, 0.0]),
                )
            };
        for direction in [first.unwrap(), unchanged.unwrap(), fallback.unwrap()] {
            for (actual, expected) in direction.into_iter().zip(front) {
                near(actual, expected);
            }
        }
        for (actual, expected) in second.unwrap().into_iter().zip(side) {
            near(actual, expected);
        }
        assert_eq!(value.model_skin_instances()[0], instance);
    }

    file.emitters[0].rotation.z = None;
    file.particles[0].rotation.x = None;
    file.particles[0].rotation.y = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.particles[0].coord_compute_order = 2;
    if let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data {
        data.fresnel_rotation = Default::default();
    }
    for mode in [
        crate::parser::rotation_direction_base::BILLBOARD_AXIS_Y,
        crate::parser::rotation_direction_base::CAMERA_BILLBOARD_AXIS_Y,
    ] {
        file.particles[0].rotation_direction_base = mode;
        let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
        assert_eq!(value.fallback_reason(), None);
        let facing = value.model_skin_instances()[0].aura_camera_facing.unwrap();
        for (actual, expected) in facing.local_axis.into_iter().zip([-3.0, 0.0, 0.0]) {
            near(actual, expected);
        }
    }
}

#[test]
fn model_skin_camera_billboard_uses_camera_up_and_retries_a_near_zero_ray() {
    let mut file = fixture();
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].rotation_direction_base =
        crate::parser::rotation_direction_base::CAMERA_BILLBOARD;
    file.particles[0].rotation.x = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.particles[0].scale.x = Some(curve(&[(0, 3.0)]));
    file.particles[0].scale.z = Some(curve(&[(0, 2.0)]));
    file.particles[0].data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 3,
        fresnel_rotation: AvfxCurve3Axis {
            y: Some(curve(&[(0, std::f32::consts::FRAC_PI_4)])),
            ..Default::default()
        },
        ..Default::default()
    });
    file.emitters[0].rotation.z = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.emitters[0].particle_items[0].parent_influence_coord = 2;

    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    let instance = value.model_skin_instances()[0];
    let facing = instance.aura_camera_facing.unwrap();
    assert_eq!(
        facing.mode,
        crate::parser::rotation_direction_base::CAMERA_BILLBOARD
    );
    let half = std::f32::consts::FRAC_1_SQRT_2;
    for (actual, expected) in facing
        .local_axis
        .into_iter()
        .zip([-2.0 * half, -3.0 * half, 0.0])
    {
        near(actual, expected);
    }
    let at = |offset: [f32; 3]| std::array::from_fn(|axis| facing.position[axis] + offset[axis]);
    let pitched_view = [0.0, 0.6, 0.8];
    let root = (13.0_f32).sqrt();
    for (actual, expected) in facing
        .direction_with_camera(at([5.0, 0.0, 0.0]), pitched_view)
        .unwrap()
        .into_iter()
        .zip([0.0, -6.0 / (5.0 * root), 17.0 / (5.0 * root)])
    {
        near(actual, expected);
    }
    for ray in [[0.0, 0.0, 5.0], [0.005, 0.0, 0.0], [0.0; 3]] {
        for (actual, expected) in facing
            .direction_with_camera(at(ray), pitched_view)
            .unwrap()
            .into_iter()
            .zip([-2.0 / root, -3.0 / root, 0.0])
        {
            near(actual, expected);
        }
    }
    let near_pole = VfxModelSkinCameraFacing {
        local_axis: [0.0, 0.0, 2.0],
        ..facing
    };
    for (actual, expected) in near_pole
        .direction_with_camera(at([0.0, 0.05, -1.0]), [0.0, 0.999, 0.045])
        .unwrap()
        .into_iter()
        .zip([0.0, 0.0, 1.0])
    {
        near(actual, expected);
    }
    assert_eq!(
        near_pole.direction_with_camera(at([0.0; 3]), [0.0, 1.0, 0.0]),
        Some([0.0, 0.0, 1.0])
    );
    assert_eq!(value.model_skin_instances()[0], instance);
}

#[test]
fn model_skin_screen_billboard_uses_view_rotation_independent_of_camera_position() {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let facing = VfxModelSkinCameraFacing {
        mode: crate::parser::rotation_direction_base::SCREEN_BILLBOARD,
        position: [1.0, 2.0, 3.0],
        movement_direction: [0.0; 3],
        parent_y: [0.0; 3],
        parent_z: [0.0; 3],
        local_axis: [-2.0 * half, -3.0 * half, 0.0],
        tree_old_linear: None,
    };
    let root = (13.0_f32).sqrt();
    let front = facing.direction_with_camera([1.0, 2.0, 8.0], [0.0, 0.0, 1.0]);
    let moved = facing.direction_with_camera([-5.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    assert_eq!(front, moved);
    for (actual, expected) in front
        .unwrap()
        .into_iter()
        .zip([2.0 / root, -3.0 / root, 0.0])
    {
        near(actual, expected);
    }
    for (actual, expected) in facing
        .direction_with_camera([1.0, 2.0, 8.0], [0.0, 0.6, 0.8])
        .unwrap()
        .into_iter()
        .zip([2.0 / root, -12.0 / (5.0 * root), 9.0 / (5.0 * root)])
    {
        near(actual, expected);
    }
    for (actual, expected) in facing
        .direction_with_camera([1.0, 2.0, 8.0], [0.0, 1.0, 0.0])
        .unwrap()
        .into_iter()
        .zip([2.0 / root, 0.0, 3.0 / root])
    {
        near(actual, expected);
    }
}

#[test]
fn model_skin_camera_billboards_follow_camera_roll() {
    use crate::parser::rotation_direction_base as facing_mode;

    let facing = VfxModelSkinCameraFacing {
        mode: facing_mode::SCREEN_BILLBOARD,
        position: [0.0; 3],
        movement_direction: [0.0; 3],
        parent_y: [0.0; 3],
        parent_z: [0.0; 3],
        local_axis: [1.0, 0.0, 0.0],
        tree_old_linear: None,
    };
    assert_eq!(
        facing.direction_with_camera_up([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        Some([-1.0, 0.0, 0.0])
    );
    assert_eq!(
        facing.direction_with_camera_up([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]),
        Some([0.0, -1.0, 0.0])
    );

    let facing = VfxModelSkinCameraFacing {
        mode: facing_mode::CAMERA_BILLBOARD,
        local_axis: [0.0, 1.0, 0.0],
        ..facing
    };
    assert_eq!(
        facing.direction_with_camera_up([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        Some([0.0, 1.0, 0.0])
    );
    assert_eq!(
        facing.direction_with_camera_up([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]),
        Some([-1.0, 0.0, 0.0])
    );
    assert_eq!(
        facing.direction_with_camera_up([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]),
        None
    );
}

#[test]
fn model_skin_tree_billboard_replaces_old_axes_and_keeps_each_scale() {
    let facing = VfxModelSkinCameraFacing {
        mode: crate::parser::rotation_direction_base::TREE_BILLBOARD,
        position: [0.0, 2.0, 0.0],
        movement_direction: [0.0; 3],
        parent_y: [0.0; 3],
        parent_z: [0.0; 3],
        local_axis: [1.0, 1.0, 1.0],
        tree_old_linear: Some([[2.0, 0.0, 0.0], [0.0, 0.0, 3.0], [0.0, 4.0, 0.0]]),
    };
    let root = (29.0_f32).sqrt();
    for (actual, expected) in facing
        .direction_with_camera([0.0, 5.0, 0.0], [0.0; 3])
        .unwrap()
        .into_iter()
        .zip([-2.0 / root, 4.0 / root, 3.0 / root])
    {
        near(actual, expected);
    }
    assert_eq!(
        facing.direction_with_camera([0.0, 5.0, 0.0], [0.0, 0.0, 1.0]),
        facing.direction_with_camera([0.0, 5.0, 0.0], [0.0; 3])
    );
    assert_eq!(
        facing.direction_with_camera([0.0, 2.0, 0.0], [0.0; 3]),
        None
    );
    assert_eq!(
        facing.direction_with_camera([0.0, 2.0, 5.0], [0.0; 3]),
        None
    );
}

#[test]
fn model_skin_tree_billboard_caches_pre_facing_parent_rotation_and_scale() {
    let mut file = fixture();
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].rotation_direction_base =
        crate::parser::rotation_direction_base::TREE_BILLBOARD;
    file.particles[0].scale.x = Some(curve(&[(0, 2.0)]));
    file.particles[0].scale.y = Some(curve(&[(0, 3.0)]));
    file.particles[0].scale.z = Some(curve(&[(0, 4.0)]));
    file.particles[0].data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 3,
        ..Default::default()
    });
    file.emitters[0].rotation.z = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.emitters[0].particle_items[0].parent_influence_coord = 2;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    let facing = value.model_skin_instances()[0].aura_camera_facing.unwrap();
    let old = facing.tree_old_linear.unwrap();
    for (actual, expected) in old
        .into_iter()
        .flatten()
        .zip([0.0, 2.0, 0.0, -3.0, 0.0, 0.0, 0.0, 0.0, 4.0])
    {
        near(actual, expected);
    }
}

#[test]
fn model_skin_camera_move_basis_refreshes_without_advancing_playback() {
    let mut file = fixture();
    file.emitters[0].emitter_type = Some(EmitterType::Cone);
    file.emitters[0].data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        inner_size: curve(&[(0, 1.0)]),
        outer_size: curve(&[(0, 1.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        injection_angle: curve(&[(0, 0.0)]),
        ..Default::default()
    }));
    file.emitters[0].rotation.y = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].rotation_direction_base =
        crate::parser::rotation_direction_base::MOVE_DIRECTION_BILLBOARD;
    file.particles[0].rotation.x = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    file.particles[0].data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 7,
        ..Default::default()
    });

    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    let instance = value.model_skin_instances()[0];
    assert_eq!(instance.aura_fresnel[..3], [0.0, 0.0, -1.0]);
    let facing = instance.aura_camera_facing.unwrap();
    for (actual, expected) in facing.local_axis.into_iter().zip([0.0, 1.0, 0.0]) {
        near(actual, expected);
    }
    let camera =
        |offset: [f32; 3]| std::array::from_fn(|axis| facing.position[axis] + offset[axis]);
    for (actual, expected) in facing
        .direction_with_camera(camera([0.0, 0.0, 5.0]), [0.0, 0.0, 1.0])
        .unwrap()
        .into_iter()
        .zip([0.0, 0.0, 1.0])
    {
        near(actual, expected);
    }
    for (actual, expected) in facing
        .direction_with_camera(camera([0.0, 5.0, 0.0]), [0.0, 0.0, 1.0])
        .unwrap()
        .into_iter()
        .zip([0.0, 1.0, 0.0])
    {
        near(actual, expected);
    }
    // A camera ray parallel to movement falls back to the parent Y axis.
    for (actual, expected) in facing
        .direction_with_camera(camera([5.0, 0.0, 0.0]), [0.0, 0.0, 1.0])
        .unwrap()
        .into_iter()
        .zip([0.0, 1.0, 0.0])
    {
        near(actual, expected);
    }
    let retry = VfxModelSkinCameraFacing {
        parent_y: [1.0, 0.0, 0.0],
        ..facing
    };
    for (actual, expected) in retry
        .direction_with_camera(camera([5.0, 0.0, 0.0]), [0.0, 0.0, 1.0])
        .unwrap()
        .into_iter()
        .zip([0.0, 0.0, -1.0])
    {
        near(actual, expected);
    }
    assert_eq!(value.model_skin_instances()[0], instance);

    file.emitters[0].emitter_type = Some(EmitterType::Point);
    file.emitters[0].data = None;
    let zero = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(zero.fallback_reason(), None);
    assert!(zero.model_skin_instances().is_empty());
    assert!(zero.observed_model_skin_instances().is_empty());
}

#[test]
fn model_skin_fresnel_mode_three_uses_move_direction_facing() {
    let mut file = fixture();
    file.emitters[0].emitter_type = Some(EmitterType::Cone);
    file.emitters[0].data = Some(AvfxEmitterData::Cone(ConeEmitterData {
        inner_size: curve(&[(0, 1.0)]),
        outer_size: curve(&[(0, 1.0)]),
        injection_speed: curve(&[(0, 0.0)]),
        injection_angle: curve(&[(0, 0.0)]),
        ..Default::default()
    }));
    file.emitters[0].rotation.y = Some(curve(&[(0, std::f32::consts::FRAC_PI_2)]));
    let mut quads = Vec::new();
    VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert_eq!(quads.len(), 1);
    for (actual, expected) in quads[0].movement_direction.into_iter().zip([1.0, 0.0, 0.0]) {
        near(actual, expected);
    }

    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].rotation_direction_base =
        crate::parser::rotation_direction_base::MOVE_DIRECTION;
    file.particles[0].scale.x = Some(curve(&[(0, 2.0)]));
    file.particles[0].coord_compute_order = 2;
    let mut data = AvfxParticleDataModelSkin {
        fresnel_type: 3,
        ..Default::default()
    };
    data.fresnel_rotation.y = Some(curve(&[(0, std::f32::consts::FRAC_PI_4)]));
    file.particles[0].data = AvfxParticleData::ModelSkin(data);
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    let direction = value.model_skin_instances()[0].aura_fresnel;
    let length = 5.0_f32.sqrt();
    for (actual, expected) in direction[..3]
        .iter()
        .zip([-1.0 / length, 0.0, 2.0 / length])
    {
        near(*actual, expected);
    }

    file.emitters[0].emitter_type = Some(EmitterType::Point);
    file.emitters[0].data = None;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    assert!(value.model_skin_instances().is_empty());
    assert!(value.observed_model_skin_instances().is_empty());
}

#[test]
fn model_skin_fresnel_mode_three_normalizes_nonuniform_and_collapsed_axes() {
    let mut file = fixture();
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].scale.x = Some(curve(&[(0, 2.0)]));
    let mut data = AvfxParticleDataModelSkin {
        fresnel_type: 3,
        ..Default::default()
    };
    data.fresnel_rotation.y = Some(curve(&[(0, std::f32::consts::FRAC_PI_4)]));
    file.particles[0].data = AvfxParticleData::ModelSkin(data);

    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    let direction = value.model_skin_instances()[0].aura_fresnel;
    let length = 5.0_f32.sqrt();
    for (actual, expected) in direction[..3]
        .iter()
        .zip([-2.0 / length, 0.0, -1.0 / length])
    {
        near(*actual, expected);
    }

    file.particles[0].scale.x = Some(curve(&[(0, 0.0)]));
    file.particles[0].scale.z = Some(curve(&[(0, 0.0)]));
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(value.model_skin_instances()[0].aura_fresnel[..3], [0.0; 3]);

    file.particles[0].scale.x = Some(curve(&[(0, 1.0e20)]));
    file.particles[0].scale.z = Some(curve(&[(0, 1.0e20)]));
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    assert_eq!(value.model_skin_instances()[0].aura_fresnel[..3], [0.0; 3]);
}

#[test]
fn model_skin_instance_color_matches_staged_particle_color() {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.emitters[0].color.alpha = Some(curve(&[(0, 0.8), (10, 0.4)]));
    file.emitters[0].particle_items[0].parent_influence_color = 2;
    let mut aura_item = file.emitters[0].particle_items[0];
    aura_item.target_index = 1;
    file.emitters[0].particle_items.push(aura_item);
    file.particles[0].color.rgb = Some(AvfxCurve {
        keys: vec![AvfxCurveKey {
            time: 0,
            interpolation: 1,
            x: 0.3,
            y: 0.5,
            z: 0.7,
        }],
        ..Default::default()
    });
    file.particles[0].color.alpha = Some(curve(&[(0, 0.9), (10, 0.3)]));
    file.global.revised_color = [0.5, 1.25, 0.75];
    let mut aura = file.particles[0].clone();
    aura.particle_type = Some(ParticleType::ModelSkin);
    let begin = AvfxColorCurve {
        rgb: Some(AvfxCurve {
            keys: vec![AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: 0.2,
                y: 0.4,
                z: 0.6,
            }],
            ..Default::default()
        }),
        alpha: Some(curve(&[(0, 0.25), (10, 0.5)])),
        ..Default::default()
    };
    let end = AvfxColorCurve {
        rgb: Some(AvfxCurve {
            keys: vec![AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: 0.8,
                y: 0.6,
                z: 0.4,
            }],
            ..Default::default()
        }),
        alpha: Some(curve(&[(0, 0.75), (10, 0.5)])),
        ..Default::default()
    };
    aura.data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 1,
        color_begin: begin.clone(),
        color_end: end.clone(),
        ..Default::default()
    });
    file.particles.push(aura);

    let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[1]);
    assert_eq!(value.fallback_reason(), None);
    for frames in [0.0, 2.0, 4.0] {
        step(&mut value, frames);
        let instance = value.model_skin_instances()[0];
        let color = instance.color;
        let quad_color = quads(&value)[0].color;
        for (actual, expected) in color.into_iter().zip(quad_color) {
            near(actual, expected);
        }
        for axis in 0..3 {
            near(
                instance.aura_color_begin[axis],
                color[axis] * [0.2, 0.4, 0.6][axis],
            );
            near(
                instance.aura_color_end[axis],
                color[axis] * [0.8, 0.6, 0.4][axis],
            );
        }
        let ages = CurveAges {
            local: instance.curve_age,
            total: instance.curve_total_age,
        };
        near(
            instance.aura_color_begin[3],
            begin
                .alpha
                .as_ref()
                .unwrap()
                .value_at(ages.local, ages.total, 1.0),
        );
        near(
            instance.aura_color_end[3],
            end.alpha
                .as_ref()
                .unwrap()
                .value_at(ages.local, ages.total, 1.0),
        );
        assert_eq!(value.model_skin_instances()[0], instance);
    }
}

#[test]
fn model_skin_data_color_add_uses_total_age_after_loop_writeback() {
    let mut file = fixture();
    file.emitters[0].particle_items[0].create_time = 1;
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::ModelSkin);
    particle.loop_start = 1;
    particle.loop_end = 5;
    let mut alpha = curve(&[(0, 0.0), (4, 1.0)]);
    alpha.post_behavior = crate::parser::BEHAVIOR_ADD;
    particle.data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 1,
        color_begin: AvfxColorCurve {
            alpha: Some(alpha.clone()),
            ..Default::default()
        },
        sem: alpha.clone(),
        uv_point_density: AvfxCurve3Axis {
            x: Some(alpha.clone()),
            ..Default::default()
        },
        ..Default::default()
    });

    let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    assert_eq!(value.fallback_reason(), None);
    step(&mut value, 10.0);
    step(&mut value, 0.0);
    let instance = value.model_skin_instances()[0];
    assert!(instance.curve_total_age > instance.curve_age);
    let expected = alpha.value_at(instance.curve_age, instance.curve_total_age, 1.0);
    let local_only = alpha.value_at(instance.curve_age, instance.curve_age, 1.0);
    assert_ne!(expected, local_only);
    near(instance.aura_color_begin[3], expected);
    near(instance.aura_sem, expected);
    near(instance.aura_uv_point_density[0], expected);
    assert_eq!(instance.aura_uv_point_density[3], 1.0);
}

#[test]
fn model_skin_fresnel_uses_current_age_and_none_ignores_endpoint_curves() {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 20.0,
        ..Default::default()
    };
    file.particles[0].color.rgb = Some(AvfxCurve {
        keys: vec![AvfxCurveKey {
            time: 0,
            interpolation: 1,
            x: 0.2,
            y: 0.4,
            z: 0.6,
        }],
        ..Default::default()
    });
    file.particles[0].color.alpha = Some(curve(&[(0, 0.6)]));
    file.particles[0].data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 1,
        fresnel_curve: curve(&[(0, 2.0), (10, 4.0)]),
        color_begin: AvfxColorCurve {
            alpha: Some(curve(&[(0, 0.25), (10, 0.75)])),
            ..Default::default()
        },
        ..Default::default()
    });
    let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    step(&mut value, 2.0);
    let instance = value.model_skin_instances()[0];
    near(instance.age, 2.0);
    near(instance.curve_age, 0.0);
    near(instance.aura_fresnel[3], 2.4);
    near(instance.aura_color_begin[3], 0.25);
    assert_eq!(instance.aura_fresnel[..3], [0.0; 3]);

    let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.fresnel_type = 4;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    let instance = value.model_skin_instances()[0];
    assert_eq!(instance.aura_fresnel, [1.0; 4]);
    assert_eq!(instance.aura_color_begin, [0.2, 0.4, 0.6, 1.0]);
    assert_eq!(instance.aura_color_end, [0.2, 0.4, 0.6, 1.0]);

    let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.fresnel_type = 2;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    let instance = value.model_skin_instances()[0];
    assert_eq!(instance.aura_fresnel[..3], [0.0, -1.0, 0.0]);
    near(instance.aura_fresnel[3], 2.0);
}

#[test]
fn model_skin_prewarm_separates_property_cache_data_cache_and_draw_age() {
    for fresnel_type in [1, 2, 3] {
        for prewarm in [false, true] {
            let mut file = fixture();
            let item = &mut file.emitters[0].particle_items[0];
            item.create_time = 1;
            item.start_frame = 4;
            item.start_frame_null_update = prewarm;
            let particle = &mut file.particles[0];
            particle.particle_type = Some(ParticleType::ModelSkin);
            particle.rotation_direction_base = crate::parser::rotation_direction_base::NONE;
            particle.color.alpha = Some(curve(&[(0, 0.2), (10, 0.7)]));
            particle.gravity = curve(&[(0, 1.0)]);
            particle.data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
                fresnel_type,
                fresnel_rotation: AvfxCurve3Axis {
                    x: Some(curve(&[(0, 0.0), (10, 1.0)])),
                    ..Default::default()
                },
                aura_target: 2,
                color_begin: AvfxColorCurve {
                    alpha: Some(curve(&[(0, 0.4), (10, 0.9)])),
                    ..Default::default()
                },
                fresnel_curve: curve(&[(0, 0.0), (10, 10.0)]),
                sem: curve(&[(0, 0.0), (10, 10.0)]),
                eem: curve(&[(0, 0.0), (10, 20.0)]),
                uv_point_density: AvfxCurve3Axis {
                    x: Some(curve(&[(0, 0.0), (10, 30.0)])),
                    ..Default::default()
                },
                ..Default::default()
            });
            let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
            assert_eq!(value.fallback_reason(), None);
            let initial = value.model_skin_instances()[0];
            near(initial.color[3], if prewarm { 0.35 } else { 0.2 });
            near(initial.aura_color_begin[3], 0.4);
            near(initial.aura_fresnel[3], 4.0);
            if fresnel_type != 1 {
                let expected = if fresnel_type == 2 {
                    [0.0, -1.0, 0.0]
                } else {
                    [0.0, 0.0, -1.0]
                };
                for axis in 0..3 {
                    near(initial.aura_fresnel[axis], expected[axis]);
                }
            }
            near(initial.aura_sem, 4.0);
            near(initial.aura_eem, 8.0);
            near(initial.aura_uv_point_density[0], 12.0);
            let gravity = value
                .state
                .as_ref()
                .unwrap()
                .instances
                .particles(0)
                .next()
                .unwrap()
                .gravity_offset;
            near(gravity, if prewarm { 10.0 } else { 0.0 });
            step(&mut value, 1.0);
            let updated = value.model_skin_instances()[0];
            near(updated.color[3], 0.4);
            near(updated.aura_color_begin[3], 0.6);
            if fresnel_type != 1 {
                let (sin, cos) = 0.4_f32.sin_cos();
                let expected = if fresnel_type == 2 {
                    [0.0, -cos, -sin]
                } else {
                    [0.0, sin, -cos]
                };
                for axis in 0..3 {
                    near(updated.aura_fresnel[axis], expected[axis]);
                }
            }
            near(updated.aura_sem, 5.0);
            near(updated.aura_eem, 10.0);
            near(updated.aura_uv_point_density[0], 15.0);
        }
    }
}

#[test]
fn model_skin_misc_parameters_follow_data_curves_and_flags() {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 20.0,
        ..Default::default()
    };
    file.particles[0].data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 6,
        cm: 3,
        sem: curve(&[(0, 2.0), (10, 4.0)]),
        eem: curve(&[(0, -1.0)]),
        uv_point_density: AvfxCurve3Axis {
            x: Some(curve(&[(0, -2.0)])),
            y: Some(curve(&[(0, 0.0), (10, 4.0)])),
            ..Default::default()
        },
        ..Default::default()
    });
    let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    step(&mut value, 0.0);
    step(&mut value, 2.0);
    step(&mut value, 0.0);
    let instance = value.model_skin_instances()[0];
    near(instance.curve_age, 2.0);
    assert_eq!(instance.aura_fresnel_selector, 0.0);
    near(instance.aura_sem, 2.4);
    assert_eq!(instance.aura_eem, -1.0);
    assert_eq!(instance.aura_uv_point_density[0], 0.0);
    near(instance.aura_uv_point_density[1], 0.8);
    assert_eq!(instance.aura_uv_point_density[2..], [0.0, 1.0]);
    assert_eq!(instance.aura_color_mix, 1.0);

    let AvfxParticleData::ModelSkin(data) = &mut file.particles[0].data else {
        unreachable!()
    };
    data.fresnel_type = 4;
    data.cm = 2;
    data.uv_point_density.y = None;
    let value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    let instance = value.model_skin_instances()[0];
    assert_eq!(instance.aura_fresnel_selector, 1.0);
    assert_eq!(instance.aura_uv_point_density, [0.0; 4]);
    assert_eq!(instance.aura_color_mix, 0.0);
}

#[test]
fn model_skin_projection_and_texture_controls_use_current_dual_age() {
    let mut file = fixture();
    file.emitters[0].create_interval = curve(&[(0, 100.0)]);
    let particle = &mut file.particles[0];
    particle.particle_type = Some(ParticleType::ModelSkin);
    particle.draw_mode = 4;
    particle.life = AvfxLife {
        enabled: true,
        value: 20.0,
        ..Default::default()
    };
    particle.data = AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
        fresnel_type: 1,
        ..Default::default()
    });
    particle.uv_sets = vec![
        AvfxUvSet {
            scale: AvfxCurve2Axis {
                x: Some(curve(&[(0, 1.0), (10, 3.0)])),
                y: Some(curve(&[(0, 3.0)])),
                ..Default::default()
            },
            scroll: AvfxCurve2Axis {
                x: Some(curve(&[(0, 0.25)])),
                y: Some(curve(&[(0, -0.5)])),
                ..Default::default()
            },
            rotation: curve(&[(0, std::f32::consts::FRAC_PI_2)]),
            ..Default::default()
        },
        AvfxUvSet {
            scroll: AvfxCurve2Axis {
                x: Some(curve(&[(0, 0.75)])),
                ..Default::default()
            },
            ..Default::default()
        },
    ];
    particle.texture_color2 = Some(AvfxParticleTexture {
        enabled: true,
        uv_set_index: 0,
        color_to_alpha: true,
        calculate_color: 5,
        calculate_alpha: 3,
        ..Default::default()
    });
    particle.texture_color3 = Some(AvfxParticleTexture {
        enabled: true,
        uv_set_index: 1,
        calculate_color: 4,
        calculate_alpha: 2,
        ..Default::default()
    });
    particle.texture_distortion = Some(AvfxParticleDistortion {
        enabled: true,
        uv_set_index: 1,
        target_uv: [true, false, false, false],
        power: curve(&[(0, 2.0), (10, 4.0)]),
        ..Default::default()
    });

    let mut value = VfxPlayback::new_with_model_surfaces(VfxRuntime::new(&file), &[0]);
    step(&mut value, 2.0);
    let instance = value.model_skin_instances()[0];
    assert_eq!(instance.curve_age, 0.0);
    near(instance.aura_distortion_power, 2.4);
    let tc2 = instance.aura_texture_uv[0];
    near(tc2[0][0], 0.0);
    near(tc2[0][1], -3.0);
    near(tc2[0][2], 0.25);
    near(tc2[1][0], 1.4);
    near(tc2[1][1], 0.0);
    near(tc2[1][2], -0.5);
    assert_eq!(instance.aura_texture_uv[1], instance.aura_texture_uv[2]);
    assert_eq!(instance.aura_texture_uv[1][0], [1.0, 0.0, 0.75, 0.0]);
    assert_eq!(instance.aura_color_combine, [0.0; 4]);
    assert_eq!(instance.aura_material_combine, [0.0; 4]);
    assert_eq!(instance.aura_combine_extras, [1.0, 1.0, 1.0, 0.0]);
    assert_eq!(instance.aura_texture_controls, [1, 0, 2]);
    assert_eq!(instance.aura_tc2_alpha_enabled, 0.0);
    assert_eq!(instance.aura_tc2_color_enabled, 0.0);
}

#[test]
fn model_skin_combine_modes_have_distinct_min_and_none_cases() {
    for mode in 0..4 {
        let (coefficients, minimum) = aura_combine_mode(mode);
        assert_eq!(coefficients[mode as usize], 1.0);
        assert_eq!(coefficients.iter().sum::<f32>(), 1.0);
        assert_eq!(minimum, 0.0);
    }
    assert_eq!(aura_combine_mode(4), ([0.0; 4], 1.0));
    assert_eq!(aura_combine_mode(5), ([0.0; 4], 0.0));
    assert_eq!(aura_combine_mode(8), ([0.0; 4], 0.0));
}
