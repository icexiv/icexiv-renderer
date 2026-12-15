use super::*;
use crate::parser::{
    AvfxCurve, AvfxCurveKey, AvfxEmitter, AvfxLife, AvfxParticle, EmitterType, ParticleType,
};

#[test]
#[ignore = "CPU: original property/Prepare cached-color trees versus production"]
fn compare_original_emitter_color_phases() {
    use crate::parser::{AvfxColorCurve, AvfxColorScaleRgb};
    use serde_json::json;
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: serde_json::Value = serde_json::from_slice(
        &std::fs::read(directory.join("emitter-color-client-probe.json")).unwrap(),
    )
    .unwrap();
    let bases = [
        [0.5, 0.75, 1.0, 0.5],
        [0.75, 0.5, 0.25, 0.75],
        [0.5, 1.0, 0.75, 0.5],
        [0.75, 0.5, 1.0, 0.75],
    ];
    let slopes = [
        [0.125, 0.0625, 0.0, 0.125],
        [0.0625, 0.0, 0.125, 0.0625],
        [0.0, 0.125, 0.0625, 0.0],
        [0.0625, 0.0, 0.0625, 0.0625],
    ];
    let channel = |index: usize, axis: usize| AvfxCurve {
        keys: vec![
            AvfxCurveKey {
                time: 0,
                z: bases[index][axis],
                interpolation: 1,
                x: 0.0,
                y: 0.0,
            },
            AvfxCurveKey {
                time: 16,
                z: bases[index][axis] + 16.0 * slopes[index][axis],
                interpolation: 1,
                x: 0.0,
                y: 0.0,
            },
        ],
        ..Default::default()
    };
    let color = |index| AvfxColorCurve {
        alpha: Some(channel(index, 3)),
        scale_rgb: Some(AvfxColorScaleRgb {
            r: Some(channel(index, 0)),
            g: Some(channel(index, 1)),
            b: Some(channel(index, 2)),
        }),
        ..Default::default()
    };
    let mut components = 0;
    let mut compare = |actual: [f32; 4], expected: &serde_json::Value| {
        for axis in 0..4 {
            assert_eq!(
                actual[axis].to_bits() as u64,
                expected[axis].as_u64().unwrap(),
                "axis={axis}, actual={actual:?}, expected={expected}"
            );
            components += 1;
        }
    };
    let cases = original["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 432);
    let mut inputs = 0;
    for case in cases {
        let mut file = fixture();
        file.emitters[0].particle_items.clear();
        file.emitters[0].create_interval = constant(1000.0);
        for _ in 1..3 {
            file.emitters.push(file.emitters[0].clone());
        }
        for index in 0..3 {
            file.emitters[index].color = color(index);
            if index < 2 {
                file.emitters[index].emitter_items.push(AvfxEmitterItem {
                    target_index: (index + 1) as i32,
                    parent_influence_color: case[if index == 0 {
                        "childMode"
                    } else {
                        "grandchildMode"
                    }]
                    .as_i64()
                    .unwrap() as i32,
                    ..item(1)
                });
            }
        }
        file.emitters[2].particle_items.push(AvfxEmitterItem {
            parent_influence_color: case["particleMode"].as_i64().unwrap() as i32,
            ..item(1)
        });
        file.particles[0].color = color(3);
        let mut state = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
        let check_emitters =
            |root: &Node,
             values: &serde_json::Value,
             compare: &mut dyn FnMut([f32; 4], &serde_json::Value)| {
                compare(root.color, &values[0]);
                compare(root.children[0].color, &values[1]);
                compare(root.children[0].children[0].color, &values[2]);
                compare(root.children[0].children[0].children[0].color, &values[3]);
            };
        check_emitters(
            state.roots[0].child.as_ref().unwrap(),
            &case["initial"],
            &mut compare,
        );
        for (step, original) in case["steps"].as_array().unwrap().iter().enumerate() {
            state.begin_input_update().unwrap();
            if case["retireRoot"].as_bool().unwrap() && step == 2 {
                // Controlled self retirement matches the probe's bit mask;
                // this is not recursive END or original finite-Life execution.
                state.roots[0].child.as_mut().unwrap().mark_dead();
            }
            let mut context = state.context(&file);
            context.phase = VfxTracePhase::Advance;
            let root = state.roots[0].child.as_mut().unwrap();
            let delta = f32::from_bits(original["delta"].as_u64().unwrap() as u32);
            root.advance(delta, false, &mut context, 0, None).unwrap();
            check_emitters(root, &original["afterTime"], &mut compare);
            context.phase = VfxTracePhase::Prepare;
            root.prepare(&mut context, 0).unwrap();
            root.prepare_particles(&mut context).unwrap();
            check_emitters(root, &original["afterPrepare"], &mut compare);
            let particle = state.particles(0).next().unwrap();
            let local = particle.color;
            let draw = particle.parent_color.map_or(local, |parent| {
                std::array::from_fn(|axis| parent[axis] * local[axis])
            });
            compare(draw, &original["drawColor"]);
            inputs += 1;
        }
    }
    let prewarm_cases = original["prewarmCases"].as_array().unwrap();
    assert_eq!(prewarm_cases.len(), 36);
    let mut prewarm_inputs = 0;
    for case in prewarm_cases {
        let mut file = fixture();
        file.emitters[0].particle_items.clear();
        file.emitters[0].create_interval = constant(1000.0);
        for _ in 1..3 {
            file.emitters.push(file.emitters[0].clone());
        }
        for index in 0..3 {
            file.emitters[index].color = color(index);
            if index < 2 {
                file.emitters[index].emitter_items.push(AvfxEmitterItem {
                    target_index: (index + 1) as i32,
                    ..item(1)
                });
            }
        }
        file.emitters[2].particle_items.push(AvfxEmitterItem {
            parent_influence_color: case["particleMode"].as_i64().unwrap() as i32,
            start_frame: case["prewarmFrames"].as_i64().unwrap() as i32,
            start_frame_null_update: true,
            ..item(1)
        });
        file.particles[0].color = color(3);
        if case["skin"].as_bool().unwrap() {
            file.particles[0].particle_type = Some(ParticleType::ModelSkin);
        }
        let mut state = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
        let mut check = |state: &Instances, original: &serde_json::Value| {
            let particle = state.particles(0).next().unwrap();
            compare(particle.color, &original["cached"]);
            let draw = particle.parent_color.map_or(particle.color, |parent| {
                std::array::from_fn(|axis| parent[axis] * particle.color[axis])
            });
            compare(draw, &original["drawColor"]);
        };
        check(&state, case);
        for original in case["steps"].as_array().unwrap() {
            state.begin_input_update().unwrap();
            let mut context = state.context(&file);
            let root = state.roots[0].child.as_mut().unwrap();
            let delta = f32::from_bits(original["delta"].as_u64().unwrap() as u32);
            root.advance(delta, false, &mut context, 0, None).unwrap();
            root.prepare(&mut context, 0).unwrap();
            root.prepare_particles(&mut context).unwrap();
            check(&state, original);
            prewarm_inputs += 1;
        }
    }
    std::fs::write(directory.join("emitter-color-comparison.json"),serde_json::to_vec_pretty(
        &json!({"cases":cases.len(),"inputs":inputs,"prewarmCases":prewarm_cases.len(),"prewarmInputs":prewarm_inputs,"finiteBitComparisons":components,"differences":0,
            "scope":"Original Common Time, null-update, Prepare and independent numeric passes versus production emitter and particle color caches. Actual Quad vtable/time/empty prewarm and ModelSkin prewarm/+130 execute. ModelSkin normal +f0 uses controlled Quad property dispatch and its +100 attachment provider is no-op; Quad +100 executes with registration/motion controlled. Curves, private transforms, constructor/snapshot/flag initialization, root self retirement and restore-after-draw boundary controlled. Cached base alpha is now retained; full numeric fade/KILL tree/deadline, global adjustments, shared RNG and GPU/client pixels not verified."}),
    ).unwrap()).unwrap();
}

#[test]
#[ignore = "CPU: original Common numeric tree versus production owned caches"]
fn compare_original_owned_numeric_trees() {
    use crate::parser::{AvfxColorCurve, AvfxColorScaleRgb};
    use serde_json::json;
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: serde_json::Value = serde_json::from_slice(
        &std::fs::read(directory.join("owned-numeric-client-probe.json")).unwrap(),
    )
    .unwrap();
    let bases = [
        [0.5, 0.75, 1.0, 0.5],
        [0.75, 0.5, 0.25, 0.75],
        [0.5, 1.0, 0.75, 0.5],
        [0.75, 0.5, 1.0, 0.75],
    ];
    let slopes = [
        [0.125, 0.0625, 0.0, 0.125],
        [0.0625, 0.0, 0.125, 0.0625],
        [0.0, 0.125, 0.0625, 0.0],
        [0.0625, 0.0, 0.0625, 0.0625],
    ];
    let channel = |index: usize, axis: usize| AvfxCurve {
        keys: vec![
            AvfxCurveKey {
                time: 0,
                z: bases[index][axis],
                interpolation: 1,
                x: 0.0,
                y: 0.0,
            },
            AvfxCurveKey {
                time: 16,
                z: bases[index][axis] + 16.0 * slopes[index][axis],
                interpolation: 1,
                x: 0.0,
                y: 0.0,
            },
        ],
        ..Default::default()
    };
    let color = |index| AvfxColorCurve {
        alpha: Some(channel(index, 3)),
        scale_rgb: Some(AvfxColorScaleRgb {
            r: Some(channel(index, 0)),
            g: Some(channel(index, 1)),
            b: Some(channel(index, 2)),
        }),
        ..Default::default()
    };
    fn find(node: &Node, id: u64) -> Option<&Node> {
        if node.id == id {
            return Some(node);
        }
        node.children.iter().find_map(|child| find(child, id))
    }
    let mut finite = 0;
    let mut nan = 0;
    let mut inputs = 0;
    let mut float = |actual: f32, expected: &serde_json::Value| {
        let bits = expected.as_u64().unwrap() as u32;
        if f32::from_bits(bits).is_nan() {
            assert!(actual.is_nan());
            nan += 1;
        } else {
            assert_eq!(
                actual.to_bits(),
                bits,
                "actual={actual},expected={expected}"
            );
            finite += 1;
        }
    };
    let cases = original["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 192);
    for (case_index, case) in cases.iter().enumerate() {
        let mut file = fixture();
        file.emitters[0].particle_items.clear();
        file.emitters[0].create_interval = constant(1000.0);
        for _ in 1..3 {
            file.emitters.push(file.emitters[0].clone());
        }
        let pic = case["parentColorMode"].as_i64().unwrap() as i32;
        for index in 0..3 {
            file.emitters[index].color = color(index);
            if index < 2 {
                file.emitters[index].emitter_items.push(AvfxEmitterItem {
                    target_index: (index + 1) as i32,
                    parent_influence_color: pic,
                    ..item(1)
                });
            }
        }
        file.emitters[2].particle_items.push(AvfxEmitterItem {
            parent_influence_color: pic,
            ..item(1)
        });
        file.emitters[0].particle_items.push(AvfxEmitterItem {
            parent_influence_color: 1,
            ..item(2)
        });
        file.particles[0].color = color(3);
        let mut state = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
        let compare =
            |root: &Node,
             values: &serde_json::Value,
             float: &mut dyn FnMut(f32, &serde_json::Value)| {
                for (index, value) in values.as_array().unwrap().iter().enumerate() {
                    let node = find(root, index as u64);
                    assert_eq!(
                        node.is_some(),
                        value["registered"].as_bool().unwrap(),
                        "case={case_index}, node={index}, values={values}"
                    );
                    let Some(node) = node else { continue };
                    assert_eq!(
                        node.common_flags & 0x7f3c0000,
                        value["flags"].as_u64().unwrap() as u32,
                        "case={case_index}, index={index}, id={}, values={values}",
                        node.id
                    );
                    float(node.numeric.fade.duration, &value["duration"]);
                    float(node.numeric.fade.age, &value["fadeAge"]);
                    float(node.delta, &value["delta"]);
                    float(node.age, &value["age"]);
                    float(node.total_age, &value["totalAge"]);
                    for axis in 0..4 {
                        float(node.color[axis], &value["color"][axis]);
                    }
                    assert_eq!(node.numeric.alpha.to_bits(), node.color[3].to_bits());
                    if index == 4 {
                        for axis in 0..4 {
                            float(
                                node.initial_parent_color[axis],
                                &value["birthParentColor"][axis],
                            );
                        }
                    }
                }
            };
        for (step_index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            state.begin_input_update().unwrap();
            let delta = f32::from_bits(step["delta"].as_u64().unwrap() as u32);
            let input_end = state.elapsed_frames + delta;
            let mut operations = OPERATION_LIMIT;
            state
                .update_with_budget_custom_prepare(&file, delta, &mut operations, |p| {
                    if step_index == 0 {
                        p.configure_root_fade(
                            0,
                            case["duration"].as_i64().unwrap() as i32,
                            case["mode"].as_u64().unwrap() as u32,
                            case["flag"].as_bool().unwrap(),
                        )?;
                        if !case["selfEnabled"].as_bool().unwrap() {
                            p.roots[0].child.as_mut().unwrap().common_flags &= !0x0400_0000;
                        }
                    }
                    p.prepare_root(0, input_end)?;
                    compare(
                        p.roots[0].child.as_ref().unwrap(),
                        &step["beforeNumeric"],
                        &mut float,
                    );
                    Ok(())
                })
                .unwrap();
            let root = state.roots[0].child.as_ref().unwrap();
            compare(root, &step["afterNumeric"], &mut float);
            assert_eq!(
                root.emitter.as_ref().unwrap().counters[0][0] != 0,
                step["bornOnce"].as_bool().unwrap()
            );
            assert!(
                step["retireCallbacks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|x| x.as_u64().unwrap() <= 1)
            );
            inputs += 1;
        }
    }
    std::fs::write(directory.join("owned-numeric-comparison.json"),serde_json::to_vec_pretty(&json!({
        "cases":cases.len(),"inputs":inputs,"finiteBitComparisons":finite,"nanClassifications":nan,"differences":0,
        "scope":"Original Common Time/Prepare/+78, recursive fade and forced Attach versus actual production Node emitter/particle caches, flags, fade/instance clocks, pre-zero birth snapshots and same-pass terminal creation/next-Time collection. Actual Quad properties/numeric and original Emitter numeric no-op execute; UV/motion/registration/private transforms/curve readers, constructors/+08 and emitter +10 terminal factory controlled. Global +18 disabled. Playback Clip/Scheduler/Binder ownership, KILL deadline and pixels not verified."
    })).unwrap()).unwrap();
}

fn constant(value: f32) -> AvfxCurve {
    AvfxCurve {
        keys: vec![AvfxCurveKey {
            time: 0,
            interpolation: 1,
            z: value,
            x: 0.0,
            y: 0.0,
        }],
        ..Default::default()
    }
}

fn item(trigger: i32) -> AvfxEmitterItem {
    AvfxEmitterItem {
        enabled: true,
        target_index: 0,
        create_time: trigger,
        create_count: 1,
        create_probability: 100,
        parameter_link: -1,
        ..Default::default()
    }
}

fn emitter() -> AvfxEmitter {
    AvfxEmitter {
        emitter_type: Some(EmitterType::Point),
        effector_index: -1,
        create_count: constant(1.0),
        create_interval: constant(2.0),
        particle_items: vec![item(0)],
        ..Default::default()
    }
}

fn fixture() -> AvfxFile {
    AvfxFile {
        emitters: vec![emitter()],
        particles: vec![AvfxParticle {
            particle_type: Some(ParticleType::Quad),
            collision_type: -1,
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn owned_numeric_pass_fades_real_caches_and_visits_live_descendants() {
    for self_enabled in [true, false] {
        let mut file = fixture();
        file.emitters[0].create_interval = constant(1000.0);
        file.emitters[0].color.alpha = Some(constant(0.8));
        file.emitters[0].particle_items[0].create_time = 1;
        file.emitters[0].particle_items[0].parent_influence_color = 2;
        file.particles[0].color.alpha = Some(constant(0.6));
        let mut state = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
        let mut operations = OPERATION_LIMIT;
        state
            .update_with_budget_custom_prepare(&file, 2.0, &mut operations, |p| {
                p.configure_root_fade(0, 4, 2, false)?;
                if !self_enabled {
                    p.roots[0].child.as_mut().unwrap().common_flags &= !0x0400_0000;
                }
                p.prepare_root(0, 2.0)
            })
            .unwrap();
        let root = state.roots[0].child.as_ref().unwrap();
        assert_eq!(root.color[3], if self_enabled { 0.4 } else { 0.8 });
        assert_eq!(root.numeric.fade.age, if self_enabled { 2.0 } else { 0.0 });
        let particle = state.particles(0).next().unwrap();
        assert_eq!(particle.color[3], 0.3);
        assert_eq!(
            particle.color[3] * particle.parent_color.unwrap()[3],
            if self_enabled { 0.3 * 0.4 } else { 0.3 * 0.8 }
        );
        state.update(&file, 0.0).unwrap();
        let root = state.roots[0].child.as_ref().unwrap();
        assert_eq!(root.color[3], if self_enabled { 0.4 } else { 0.8 });
        assert_eq!(state.particles(0).next().unwrap().color[3], 0.3);
    }
}

#[test]
fn numeric_retirement_birth_captures_pre_zero_alpha_and_joins_same_pass() {
    let mut file = fixture();
    file.emitters[0].create_interval = constant(1000.0);
    file.emitters[0].color.alpha = Some(constant(0.8));
    file.emitters[0].particle_items[0].create_time = 1;
    file.emitters[0].particle_items.push(AvfxEmitterItem {
        parent_influence_color: 1,
        ..item(2)
    });
    let mut state = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
    let mut operations = OPERATION_LIMIT;
    state
        .update_with_budget_custom_prepare(&file, 4.0, &mut operations, |p| {
            p.configure_root_fade(0, 4, 2, false)?;
            p.prepare_root(0, 4.0)
        })
        .unwrap();
    let root = state.roots[0].child.as_ref().unwrap();
    assert!(!root.dead, "equality does not retire");
    assert_eq!(root.color[3], 0.0);
    state.update(&file, 0.25).unwrap();
    let root = state.roots[0].child.as_ref().unwrap();
    assert!(root.dead);
    assert_eq!(root.color[3], 0.0);
    assert_eq!(root.children.len(), 2, "+10 birth is still registered");
    let born = &root.children[1];
    assert_eq!(born.initial_parent_color[3], 0.8, "+10 precedes zero write");
    assert_eq!(born.numeric.fade.age, 4.25, "copies current parent fade");
    assert_eq!(born.color[3], 0.0);
    assert!(born.dead, "new child joins this numeric traversal");
    assert_eq!(state.particles(0).count(), 0);
    state.update(&file, 0.0).unwrap();
    assert!(state.roots[0].child.as_ref().unwrap().children.is_empty());
}

#[test]
fn late_attachment_inherits_self_after_initializing_its_grandchildren() {
    let mut file = fixture();
    file.emitters[0].create_interval = constant(1000.0);
    let mut child = file.emitters[0].clone();
    child.particle_items[0].create_time = 1;
    file.emitters.push(child);
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items.push(AvfxEmitterItem {
        target_index: 1,
        generate_delay: 1,
        ..item(1)
    });
    let mut state = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
    let mut operations = OPERATION_LIMIT;
    state
        .update_with_budget_custom_prepare(&file, 1.0, &mut operations, |p| {
            p.configure_root_fade(0, 4, 2, false)?;
            p.prepare_root(0, 1.0)
        })
        .unwrap();
    let root = state.roots[0].child.as_ref().unwrap();
    assert_eq!(root.numeric.fade.age, 1.0);
    let child = root
        .children
        .iter()
        .find(|child| child.emitter.is_some())
        .unwrap();
    assert_eq!(child.numeric.fade.duration, 4.0);
    assert_eq!(
        child.numeric.fade.age, 0.0,
        "birth does not borrow elapsed Time"
    );
    assert_eq!(child.common_flags & 0x4038_0000, 0x4010_0000);
    let grandchild = &child.children[0];
    assert_eq!(grandchild.common_flags & 0x4038_0000, 0);
    assert_eq!(
        grandchild.numeric.fade,
        super::super::VfxCommonFadeState::default()
    );
    state.update(&file, 1.0).unwrap();
    let root = state.roots[0].child.as_ref().unwrap();
    let child = root
        .children
        .iter()
        .find(|child| child.emitter.is_some())
        .unwrap();
    assert_eq!(child.numeric.fade.age, 1.0);
    assert_eq!(child.children[0].numeric.fade.age, 0.0);
}

#[test]
fn always_gravity_draws_follow_callbacks_not_elapsed_frame_ages() {
    for particle in [false, true] {
        for mode in [1, 3, 4, 5] {
            let mut file = fixture();
            file.emitters[0].particle_items[0].create_time = 1;
            let random = AvfxCurve {
                random_type: mode,
                ..constant(100.0)
            };
            if particle {
                file.particles[0].gravity_random = random;
            } else {
                file.emitters[0].gravity_random = random;
            }
            let mut short = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
            let mut long = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
            let motion = |instances: &Instances| {
                let root = instances.roots[0].child.as_ref().unwrap();
                let node = if particle { &root.children[0] } else { root };
                (node.gravity_velocity, node.gravity_offset)
            };
            for _ in 0..2 {
                short.update(&file, 1.0).unwrap();
                long.update(&file, 2.0).unwrap();
                let (short_velocity, short_offset) = motion(&short);
                let (long_velocity, long_offset) = motion(&long);
                assert_eq!(
                    long_velocity,
                    short_velocity * 2.0,
                    "particle={particle}, mode={mode}"
                );
                assert_eq!(
                    long_offset,
                    short_offset * 4.0,
                    "particle={particle}, mode={mode}"
                );
            }
        }
    }
}

fn trace(file: &AvfxFile, frames: &[f32]) -> VfxCreationTrace {
    VfxRuntime::new(file)
        .trace_emitter_updates(
            0,
            -1.0,
            &frames.iter().map(|frame| frame / 30.0).collect::<Vec<_>>(),
        )
        .unwrap()
}

fn births(trace: &VfxCreationTrace) -> Vec<(usize, u64, f32)> {
    trace
        .events
        .iter()
        .filter(|event| {
            event.action == VfxTraceAction::Create && event.target == VfxTraceTarget::Particle
        })
        .map(|event| (event.update, event.parent_instance, event.emitter_age))
        .collect()
}

#[test]
fn long_updates_emit_once_and_preserve_negative_overshoot() {
    let file = fixture();
    assert_eq!(births(&trace(&file, &[10.0])), [(0, 0, 0.0), (1, 0, 10.0)]);
    assert_eq!(births(&trace(&file, &[2.0; 5])).len(), 6);
    assert_eq!(
        births(&trace(&file, &[2.5, 1.5, 0.5])),
        [(0, 0, 0.0), (1, 0, 2.5), (2, 0, 4.0)]
    );
    // A nonpositive countdown recovers once without subtracting delta;
    // a subsequent zero update with a positive countdown does nothing.
    assert_eq!(
        births(&trace(&file, &[10.0, 0.0, 0.0])),
        [(0, 0, 0.0), (1, 0, 10.0), (2, 0, 10.0)]
    );
}

#[test]
fn periodic_creation_recovers_when_the_curve_becomes_positive() {
    let mut file = fixture();
    file.emitters[0].create_interval = AvfxCurve {
        keys: vec![
            AvfxCurveKey {
                time: 0,
                interpolation: 2,
                z: -1.0,
                x: 0.0,
                y: 0.0,
            },
            AvfxCurveKey {
                time: 3,
                interpolation: 2,
                z: 2.0,
                x: 0.0,
                y: 0.0,
            },
        ],
        ..Default::default()
    };
    assert_eq!(
        births(&trace(&file, &[2.0, 1.0, 2.0])),
        [(0, 0, 0.0), (2, 0, 3.0), (3, 0, 5.0)]
    );
}

#[test]
fn staged_interval_randomness_changes_countdown_and_resamples_always() {
    let mut file = fixture();
    file.emitters[0].create_interval = constant(10.0);
    file.emitters[0].create_interval_random = constant(3.0);
    file.emitters[0].create_interval_random.random_type = 4;
    let mut instances = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
    let first = instances.roots[0]
        .child
        .as_ref()
        .unwrap()
        .emitter
        .as_ref()
        .unwrap()
        .countdown;
    assert!((10.0..13.0).contains(&first), "first interval={first}");
    instances.update(&file, first).unwrap();
    let second = instances.roots[0]
        .child
        .as_ref()
        .unwrap()
        .emitter
        .as_ref()
        .unwrap()
        .countdown;
    assert!((10.0..13.0).contains(&second), "second interval={second}");
    assert_ne!(second, first);
    let same_age_first = instances.roots[0]
        .child
        .as_mut()
        .unwrap()
        .creation_interval(&file);
    let same_age_second = instances.roots[0]
        .child
        .as_mut()
        .unwrap()
        .creation_interval(&file);
    assert_ne!(same_age_first, same_age_second);

    file.emitters[0].create_interval_random.random_type = 1;
    let mut instances = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
    let first = instances.roots[0]
        .child
        .as_ref()
        .unwrap()
        .emitter
        .as_ref()
        .unwrap()
        .countdown;
    instances.update(&file, first).unwrap();
    assert_eq!(
        instances.roots[0]
            .child
            .as_ref()
            .unwrap()
            .emitter
            .as_ref()
            .unwrap()
            .countdown,
        first
    );
}

#[test]
fn staged_interval_randomness_can_restart_a_nonpositive_countdown() {
    let mut file = fixture();
    file.emitters[0].create_interval = AvfxCurve {
        keys: vec![
            AvfxCurveKey {
                time: 0,
                interpolation: AvfxCurveKey::INTERPOLATION_STEP,
                z: -2.0,
                x: 0.0,
                y: 0.0,
            },
            AvfxCurveKey {
                time: 3,
                interpolation: AvfxCurveKey::INTERPOLATION_STEP,
                z: 0.0,
                x: 0.0,
                y: 0.0,
            },
        ],
        ..Default::default()
    };
    file.emitters[0].create_interval_random = constant(2.0);
    file.emitters[0].create_interval_random.random_type = 4;
    let mut instances = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
    assert_eq!(instances.roots[0].child.as_ref().unwrap().children.len(), 1);
    assert!(
        instances.roots[0]
            .child
            .as_ref()
            .unwrap()
            .emitter
            .as_ref()
            .unwrap()
            .countdown
            <= 0.0
    );
    instances.update(&file, 3.0).unwrap();
    assert_eq!(instances.roots[0].child.as_ref().unwrap().children.len(), 2);
}

#[test]
fn staged_first_random_creation_count_is_stable_across_batches() {
    let mut file = fixture();
    file.emitters[0].create_interval = constant(2.0);
    file.emitters[0].create_count = constant(1.0);
    file.emitters[0].create_count_random = constant(100.0);
    file.emitters[0].create_count_random.random_type = 1;
    let mut instances = Instances::new(&file, &[(0, -1.0, 0.0)]).unwrap();
    let first = instances.roots[0].child.as_ref().unwrap().children.len();
    assert!(first > 1);
    instances.update(&file, 2.0).unwrap();
    let second = instances.roots[0].child.as_ref().unwrap().children.len() - first;
    instances.update(&file, 2.0).unwrap();
    let third = instances.roots[0].child.as_ref().unwrap().children.len() - first - second;
    assert_eq!((first, second, third), (first, first, first));
}

#[test]
fn periodic_interval_relatched_after_loop_uses_accumulated_age_for_add() {
    let mut file = fixture();
    file.emitters[0].loop_start = 0;
    file.emitters[0].loop_end = 2;
    file.emitters[0].create_interval = AvfxCurve {
        post_behavior: crate::parser::BEHAVIOR_ADD,
        keys: vec![
            AvfxCurveKey {
                time: 0,
                interpolation: AvfxCurveKey::INTERPOLATION_LINEAR,
                z: 2.0,
                x: 0.0,
                y: 0.0,
            },
            AvfxCurveKey {
                time: 2,
                interpolation: AvfxCurveKey::INTERPOLATION_LINEAR,
                z: 4.0,
                x: 0.0,
                y: 0.0,
            },
        ],
        ..Default::default()
    };
    let actual = trace(&file, &[2.0, 2.0, 2.0]);
    assert_eq!(actual.root_age, 0.0);
    assert_eq!(births(&actual), [(0, 0, 0.0), (1, 0, 0.0), (3, 0, 0.0)]);
}

#[test]
fn delayed_helpers_use_callback_count_and_batch_thresholds() {
    for by_one in [false, true] {
        let mut file = fixture();
        file.emitters[0].particle_items[0] = AvfxEmitterItem {
            create_count: 3,
            generate_delay: 2,
            generate_delay_by_one: by_one,
            ..item(1)
        };
        let actual = births(&trace(&file, &[10.0, 0.0, 0.0]));
        let expected = if by_one {
            vec![(1, 0, 10.0), (2, 0, 10.0), (3, 0, 10.0)]
        } else {
            vec![(1, 0, 10.0); 3]
        };
        assert_eq!(actual, expected);
        if !by_one {
            assert_eq!(births(&trace(&file, &[1.0, 1.0])), [(2, 0, 2.0); 3]);
        }
    }
}

#[test]
fn helpers_occupy_capacity_before_initial_batches_and_until_retirement() {
    let mut file = fixture();
    let emitter = &mut file.emitters[0];
    emitter.child_limit = 1;
    emitter.create_interval = constant(1.0);
    emitter.particle_items.push(AvfxEmitterItem {
        generate_delay: 1,
        ..item(1)
    });
    let result = trace(&file, &[1.0, 1.0]);
    assert_eq!(births(&result), [(2, 0, 2.0)]);
    let rejected: Vec<_> = result
        .events
        .iter()
        .filter(|event| event.action == VfxTraceAction::CapacityRejected)
        .map(|event| (event.update, event.item_index, event.injection_ordinal))
        .collect();
    assert_eq!(
        rejected,
        [(0, 0, Some(0)), (1, 0, Some(1)), (1, 1, Some(0))]
    );
    assert_eq!(
        result
            .events
            .iter()
            .find(|event| event.action == VfxTraceAction::Retire)
            .unwrap()
            .update,
        2
    );
}

#[test]
fn normal_update_retires_previously_dead_children_before_creating() {
    let mut file = fixture();
    file.emitters[0].child_limit = 1;
    file.emitters[0].create_interval = constant(1.0);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 0.0,
        ..Default::default()
    };
    let result = trace(&file, &[1.0, 1.0, 1.0]);
    assert_eq!(births(&result), [(0, 0, 0.0), (2, 0, 2.0)]);
    let rejected: Vec<_> = result
        .events
        .iter()
        .filter(|event| event.action == VfxTraceAction::CapacityRejected)
        .map(|event| (event.update, event.injection_ordinal))
        .collect();
    assert_eq!(rejected, [(1, Some(1)), (3, Some(3))]);
    assert_eq!((result.retained_instances, result.live_particles), (1, 0));
}

#[test]
fn dead_emitters_keep_their_capacity_slot_until_the_last_child_is_retired() {
    let mut file = fixture();
    let mut child = emitter();
    child.life = AvfxLife {
        enabled: true,
        value: 0.0,
        ..Default::default()
    };
    child.particle_items[0].create_time = 1;
    file.emitters.push(child);
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items = vec![AvfxEmitterItem {
        target_index: 1,
        ..item(0)
    }];
    file.emitters[0].create_interval = constant(1.0);
    file.emitters[0].child_limit = 1;
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 1.0,
        ..Default::default()
    };
    let result = trace(&file, &[1.0; 4]);
    let updates: Vec<_> = result
        .events
        .iter()
        .filter(|event| {
            event.target == VfxTraceTarget::Emitter && event.action == VfxTraceAction::Create
        })
        .map(|event| event.update)
        .collect();
    assert_eq!(updates, [0, 4]);
    assert_eq!(result.live_particles, 1);
}

#[test]
fn prewarm_ages_helpers_without_creating_and_does_not_inherit_parent_rate() {
    let mut file = fixture();
    let mut child = emitter();
    child.life = AvfxLife {
        enabled: true,
        value: 10.0,
        ..Default::default()
    };
    child.particle_items[0] = AvfxEmitterItem {
        create_count: 3,
        generate_delay: 2,
        generate_delay_by_one: true,
        ..item(1)
    };
    file.emitters.push(child);
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items = vec![AvfxEmitterItem {
        target_index: 1,
        start_frame: 3,
        start_frame_null_update: true,
        override_life: true,
        override_life_value: 20,
        ..item(1)
    }];
    let result = trace(&file, &[0.0, 0.0, 1.0]);
    assert_eq!(births(&result), [(1, 1, 1.5), (2, 1, 1.5), (3, 1, 2.0)]);
    assert!(
        result
            .events
            .iter()
            .filter(|event| event.phase == VfxTracePhase::NullUpdate)
            .all(|event| event.target != VfxTraceTarget::Particle)
    );
}

#[test]
fn null_creation_reads_old_age_and_retires_newly_dead_children_immediately() {
    let mut file = fixture();
    let mut child = emitter();
    child.create_interval = constant(1.0);
    child.child_limit = 1;
    file.emitters.push(child);
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items = vec![AvfxEmitterItem {
        target_index: 1,
        start_frame: 3,
        start_frame_null_update: true,
        ..item(1)
    }];
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 0.0,
        ..Default::default()
    };
    let result = trace(&file, &[]);
    assert_eq!(births(&result), [(0, 1, 0.0), (0, 1, 1.0), (0, 1, 2.0)]);
    assert_eq!(result.live_particles, 0);
    assert_eq!(result.retained_instances, 1);
}

#[test]
fn preparation_visits_newly_appended_emitters_and_their_zero_age_helpers() {
    let mut file = fixture();
    let mut child = emitter();
    child.particle_items[0] = AvfxEmitterItem {
        create_count: 2,
        generate_delay: 5,
        generate_delay_by_one: true,
        ..item(1)
    };
    file.emitters.push(child);
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items = vec![AvfxEmitterItem {
        target_index: 1,
        ..item(0)
    }];
    let result = trace(&file, &[2.0]);
    assert_eq!(births(&result), [(1, 1, 2.0), (1, 3, 0.0)]);
}

#[test]
fn framework_fractional_frames_are_retained_across_input_updates() {
    let result = VfxRuntime::new(&fixture())
        .trace_emitter_updates(0, -1.0, &[0.001; 4])
        .unwrap();
    assert_eq!(result.update_frames, [0.0, 0.0, 0.0, 0.1]);
    assert!((result.remainder_frames - 0.02).abs() < 1e-7);
    // MULSS can round the tenths upward before truncation. DIVSS then
    // exceeds the input by one ULP, leaving a valid negative remainder.
    let result = VfxRuntime::new(&fixture())
        .trace_emitter_updates(0, -1.0, &[0.13, 0.0])
        .unwrap();
    assert_eq!(result.update_frames, [3.9, 0.0]);
    assert_eq!(result.remainder_frames, -f32::EPSILON * 2.0);
    let result = VfxRuntime::new(&fixture())
        .trace_emitter_updates(0, -1.0, &[60_731.3])
        .unwrap();
    assert_eq!(result.update_frames, [1_821_938.875]);
}

#[test]
fn signed_injection_counter_wraps_even_when_capacity_rejects_creation() {
    let mut file = fixture();
    file.emitters[0].child_limit = 1;
    file.emitters[0].particle_items[0] = AvfxEmitterItem {
        create_count: 32_769,
        ..item(1)
    };
    let result = trace(&file, &[]);
    assert_eq!(
        result.events.last().unwrap().injection_ordinal,
        Some(i16::MIN)
    );
    assert_eq!(result.live_particles, 1);
}

#[test]
fn probability_draws_are_repeatable_and_counter_starts_after_acceptance() {
    let mut file = fixture();
    file.emitters[0].particle_items[0] = AvfxEmitterItem {
        create_count: 100,
        create_probability: 50,
        ..item(1)
    };
    let first = trace(&file, &[]);
    let second = trace(&file, &[]);
    let event_shape = |trace: &VfxCreationTrace| {
        trace
            .events
            .iter()
            .map(|event| {
                (
                    event.action,
                    event.target,
                    event.item_index,
                    event.injection_ordinal,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(event_shape(&first), event_shape(&second));
    let created: Vec<_> = first
        .events
        .iter()
        .filter(|event| {
            event.action == VfxTraceAction::Create && event.target == VfxTraceTarget::Particle
        })
        .collect();
    assert!((1..100).contains(&created.len()));
    assert_eq!(
        created.first().and_then(|event| event.injection_ordinal),
        Some(0)
    );
    assert_eq!(
        created.last().and_then(|event| event.injection_ordinal),
        Some((created.len() - 1) as i16)
    );
}

#[test]
fn loops_are_applied_before_the_strict_lifetime_check() {
    let mut file = fixture();
    file.emitters[0].loop_end = 2;
    file.emitters[0].create_interval = constant(1.0);
    let runtime = VfxRuntime::new(&file);
    assert_eq!(
        births(
            &runtime
                .trace_emitter_updates(0, 1.0, &[3.0 / 30.0])
                .unwrap()
        ),
        [(0, 0, 0.0), (1, 0, 1.0)]
    );
    assert_eq!(
        births(
            &runtime
                .trace_emitter_updates(0, 1.0, &[1.5 / 30.0])
                .unwrap()
        ),
        [(0, 0, 0.0)]
    );
}

#[test]
fn finish_creation_reads_the_previous_age_and_advances_new_children() {
    let mut file = fixture();
    file.emitters[0].particle_items[0] = item(2);
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 0.0,
        ..Default::default()
    };
    let result = VfxRuntime::new(&file)
        .trace_emitter_updates(0, 10.0, &[9.0 / 30.0, 2.0 / 30.0])
        .unwrap();
    assert_eq!(births(&result), [(2, 0, 9.0)]);
    assert_eq!((result.root_age, result.root_finished), (10.0, true));
    assert_eq!((result.live_particles, result.retained_instances), (0, 1));
    let creation = result
        .events
        .iter()
        .find(|event| event.action == VfxTraceAction::Create)
        .unwrap();
    assert_eq!(creation.phase, VfxTracePhase::Advance);
    file.emitters[0].particle_items[0].generate_delay = 2;
    file.emitters[0].particle_items[0].create_count = 3;
    assert!(
        births(
            &VfxRuntime::new(&file)
                .trace_emitter_updates(0, 10.0, &[1.0])
                .unwrap()
        )
        .is_empty()
    );
}

#[test]
#[ignore = "CPU: run scripts/probe-end-tree.py against the exact installed client first"]
fn compare_original_end_tree_and_collection() {
    use serde_json::json;
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let probe: serde_json::Value = serde_json::from_slice(
        &std::fs::read(directory.join("end-tree-client-probe.json")).unwrap(),
    )
    .unwrap();
    let cases = probe["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 6);
    let mut comparisons = Vec::new();
    for case in cases {
        let count = case["appendCount"].as_i64().unwrap() as i32;
        let already_dead = case["rootInitiallyRetired"].as_bool().unwrap();
        let mut file = fixture();
        file.emitters[0].create_interval = constant(100.0);
        file.emitters.push(file.emitters[0].clone());
        file.emitters[0].emitter_items.push(AvfxEmitterItem {
            target_index: 1,
            create_count: count,
            ..item(2)
        });
        let mut state = Instances::new_with_roots(
            &file,
            &[RootInitialization {
                color_seed: None,
                definition: 0,
                life: 100.0,
                start_delay: 0.0,
                binder: true,
                child_age: Some(0.0),
            }],
        )
        .unwrap();
        let mut operations = OPERATION_LIMIT;
        state
            .update_with_budget_custom_prepare(&file, 3.0, &mut operations, |p| {
                if already_dead {
                    p.roots[0].child.as_mut().unwrap().mark_dead();
                }
                p.end_root(0)?;
                p.end_root(0)
            })
            .unwrap();
        fn collect(node: &Node, values: &mut Vec<(bool, f32, f32)>) {
            values.push((node.dead, node.age, node.total_age));
            for child in &node.children {
                collect(child, values);
            }
        }
        let mut values = Vec::new();
        collect(state.roots[0].child.as_ref().unwrap(), &mut values);
        let expected = case["nodes"].as_array().unwrap();
        assert_eq!(values.len(), expected.len());
        for ((dead, age, total), original) in values.iter().zip(expected) {
            assert_eq!(*dead, original["flags"].as_u64().unwrap() & 0x40000 != 0);
            assert_eq!(
                age.to_bits(),
                (original["age"].as_f64().unwrap() as f32).to_bits()
            );
            assert_eq!(
                total.to_bits(),
                (original["totalAge"].as_f64().unwrap() as f32).to_bits()
            );
        }
        assert_eq!(
            state.retained as u64,
            case["retainedAfterEnd"].as_u64().unwrap()
        );
        assert_eq!(state.next_instance, state.retained as u64);
        let mut retained = Vec::new();
        for original in case["retainedAfterTime"].as_array().unwrap() {
            state
                .update_with_budget_custom_prepare(&file, 0.0, &mut operations, |_| Ok(()))
                .unwrap();
            assert_eq!(state.retained as u64, original.as_u64().unwrap());
            retained.push(state.retained);
        }
        comparisons.push(json!({"initiallyRetired":already_dead,"appendCount":count,
            "states":values,"retainedAfterTime":retained,"differences":0}));
    }
    std::fs::write(directory.join("end-tree-comparison.json"), serde_json::to_vec_pretty(
        &json!({"cases":comparisons,"differences":0,
            "scope":"Six original END tree/Time fixtures versus actual production RootPreparation, immediate emitter/particle creation and deferred collection. Original emitter +10/constructor/destructor effects controlled, ages/retired state/retained counts compared. Original ordinary rejection is characterized separately. No GPU, live host or rejected-factory constructor/TLS side effects."}),
    ).unwrap()).unwrap();
}

#[test]
fn end_recurses_into_callback_births_once_and_defers_nested_collection() {
    let mut file = fixture();
    file.emitters[0].create_interval = constant(100.0);
    let mut child = file.emitters[0].clone();
    child.emitter_items.clear();
    file.emitters.push(child);
    file.emitters[0].emitter_items.push(AvfxEmitterItem {
        target_index: 1,
        ..item(2)
    });
    let mut state = Instances::new_with_roots(
        &file,
        &[RootInitialization {
            color_seed: None,
            definition: 0,
            life: 100.0,
            start_delay: 0.0,
            binder: true,
            child_age: Some(0.0),
        }],
    )
    .unwrap();
    let mut operations = OPERATION_LIMIT;
    state
        .update_with_budget_custom_prepare(&file, 3.0, &mut operations, |p| {
            p.end_root(0)?;
            // Repeated END still traverses, without rerunning +10 creation.
            p.end_root(0)
        })
        .unwrap();
    let root = state.roots[0].child.as_ref().unwrap();
    assert_eq!(root.age, 3.0);
    assert!(root.dead);
    assert_eq!(root.children.len(), 2);
    assert!(root.children.iter().all(|child| child.dead));
    assert_eq!(root.children[0].age, 3.0);
    let new_emitter = &root.children[1];
    assert_eq!(new_emitter.age, 0.0);
    assert_eq!(new_emitter.children.len(), 1);
    assert!(new_emitter.children[0].dead);
    assert_eq!(new_emitter.children[0].age, 0.0);
    assert_eq!((state.retained, state.next_instance), (4, 4));
    for expected in [2, 1, 0] {
        state
            .update_with_budget_custom_prepare(&file, 0.0, &mut operations, |_| Ok(()))
            .unwrap();
        assert_eq!(state.retained, expected);
    }
}

#[test]
fn retired_emitter_does_not_retain_unlinked_termination_helpers() {
    for kind in 0..2 {
        for by_one in [false, true] {
            let mut file = fixture();
            file.emitters.push(file.emitters[0].clone());
            file.emitters[1].particle_items.clear();
            let delayed = AvfxEmitterItem {
                target_index: if kind == 0 { 0 } else { 1 },
                create_time: 2,
                create_count: 3,
                generate_delay: 2,
                generate_delay_by_one: by_one,
                ..item(2)
            };
            file.emitters[0].particle_items.clear();
            if kind == 0 {
                file.emitters[0].particle_items.push(delayed);
            } else {
                file.emitters[0].emitter_items.push(delayed);
            }
            let result = VfxRuntime::new(&file)
                .trace_emitter_updates(0, 2.0, &[3.0 / 30.0, 2.0 / 30.0, 2.0 / 30.0])
                .unwrap();
            assert!(result.root_finished);
            assert_eq!(
                result.retained_instances, 0,
                "retired parent rejects helper"
            );
            assert_eq!(result.live_particles, 0);
            assert!(births(&result).is_empty());
        }
    }
}

#[test]
fn delayed_finish_attachment_is_rejected_before_any_helper_time() {
    let mut file = fixture();
    file.emitters[0].particle_items[0] = AvfxEmitterItem {
        create_time: 2,
        create_count: 3,
        generate_delay: 2,
        generate_delay_by_one: false,
        ..item(2)
    };
    let result = VfxRuntime::new(&file)
        .trace_emitter_updates(0, 2.0, &[3.0 / 30.0, 2.0 / 30.0, 2.0 / 30.0])
        .unwrap();
    assert!(births(&result).is_empty());
    assert_eq!(
        result
            .events
            .iter()
            .filter(|event| event.target == VfxTraceTarget::Helper)
            .map(|event| (event.action, event.update))
            .collect::<Vec<_>>(),
        [
            (VfxTraceAction::Create, 1),
            (VfxTraceAction::AttachmentRejected, 1),
        ]
    );
}

#[test]
fn delayed_finish_by_one_also_rejects_retired_parent_attachment() {
    let mut file = fixture();
    file.emitters[0].particle_items[0] = AvfxEmitterItem {
        create_time: 2,
        create_count: 3,
        generate_delay: 2,
        generate_delay_by_one: true,
        ..item(2)
    };
    let result = VfxRuntime::new(&file)
        .trace_emitter_updates(0, 2.0, &[3.0 / 30.0; 4])
        .unwrap();
    assert!(births(&result).is_empty());
    assert_eq!(result.retained_instances, 0);
}

#[test]
fn particle_prewarm_reports_death_before_later_retirement() {
    let mut file = fixture();
    file.emitters[0].particle_items[0] = AvfxEmitterItem {
        start_frame: 1,
        start_frame_null_update: true,
        ..item(1)
    };
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 0.0,
        ..Default::default()
    };
    let result = trace(&file, &[0.0]);
    assert_eq!(
        result
            .events
            .iter()
            .map(|event| (event.action, event.phase))
            .collect::<Vec<_>>(),
        [
            (VfxTraceAction::Create, VfxTracePhase::Initialize),
            (VfxTraceAction::Finish, VfxTracePhase::NullUpdate),
            (VfxTraceAction::Retire, VfxTracePhase::Advance),
        ]
    );
}

#[test]
fn delayed_parameter_helper_stays_on_its_source_and_calls_the_emitter_without_a_link() {
    let mut file = fixture();
    file.emitters[0].particle_items[0] = AvfxEmitterItem {
        parameter_link: 1,
        generate_delay: 3,
        ..item(1)
    };
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 1.,
        ..Default::default()
    };
    file.particles.push(file.particles[0].clone());
    let mut instances = Instances::new(&file, &[(0, -1., 0.)]).unwrap();
    for age in 0..=6 {
        let root = instances.roots[0].child.as_ref().unwrap();
        let source = &root.children[0];
        assert_eq!(source.kind, VfxTraceTarget::ParameterLink);
        assert!(!source.dead);
        assert_eq!(
            std::sync::Arc::strong_count(source.parameter_link.as_ref().unwrap()),
            1
        );
        if age < 3 {
            assert_eq!(root.children.len(), 1);
            assert_eq!(source.children.len(), 1);
            assert_eq!(source.children[0].kind, VfxTraceTarget::Helper);
        } else if age == 3 {
            assert!(source.children[0].dead);
            assert_eq!(root.children[1].kind, VfxTraceTarget::Particle);
            assert!(root.children[1].parameter_link.is_none());
        } else if age == 6 {
            assert_eq!(root.children.len(), 1);
            assert!(source.children.is_empty());
        }
        instances.update(&file, 1.).unwrap();
    }
}

#[test]
fn single_delayed_finish_items_skip_the_link_and_both_child_factories() {
    let mut file = fixture();
    file.emitters.push(AvfxEmitter { particle_items: Vec::new(), ..emitter() });
    let finish = AvfxEmitterItem { parameter_link: 0, generate_delay: 2, ..item(2) };
    file.emitters[0].particle_items = vec![finish.clone()];
    file.emitters[0].emitter_items = vec![AvfxEmitterItem { target_index: 1, ..finish }];
    let result = VfxRuntime::new(&file).trace_emitter_updates(0, 2., &[1. / 30.; 6]).unwrap();
    assert!(result.root_finished);
    assert!(result.events.is_empty());
    assert_eq!(result.retained_instances, 0);
}

#[test]
fn delayed_linked_emitter_calls_its_factory_once_at_the_delay_boundary() {
    let mut file = fixture();
    let child = AvfxEmitter { particle_items: Vec::new(), ..emitter() };
    file.emitters.push(child);
    file.emitters[0].particle_items.clear();
    file.emitters[0].emitter_items.push(AvfxEmitterItem {
        parameter_link: 0,
        target_index: 1,
        generate_delay: 3,
        ..item(1)
    });
    validate(&file, 0, &mut [false; 2], 0).unwrap();
    for _ in 0..2 {
        let mut instances = Instances::new(&file, &[(0, -1., 0.)]).unwrap();
        for frame in 0..=4 {
            let root = instances.roots[0].child.as_ref().unwrap();
            assert_eq!(root.children[0].kind, VfxTraceTarget::ParameterLink);
            let children: Vec<_> = root.children.iter()
                .filter(|child| child.kind == VfxTraceTarget::Emitter).collect();
            assert_eq!(children.len(), usize::from(frame >= 3));
            if let Some(child) = children.first() {
                assert_eq!(child.definition, 1);
                assert!(child.parameter_link.is_none());
            }
            instances.update(&file, 1.).unwrap();
        }
    }
}

#[test]
fn parameter_link_occupies_one_slot_per_batch_until_the_last_recipient_is_destroyed() {
    let mut file = fixture();
    file.emitters[0].particle_items[0] = AvfxEmitterItem {
        create_count: 4,
        parameter_link: 1,
        ..item(1)
    };
    file.particles[0].life = AvfxLife {
        enabled: true,
        value: 1.,
        ..Default::default()
    };
    let mut linked = file.particles[0].clone();
    linked.scale.x = Some(constant(3.));
    linked.color.alpha = Some(constant(0.25));
    file.particles.push(linked);
    let mut instances = Instances::new(&file, &[(0, -1., 0.)]).unwrap();
    {
        let root = instances.roots[0].child.as_ref().unwrap();
        assert_eq!(root.children.len(), 5);
        let owner = &root.children[0];
        assert_eq!(owner.kind, VfxTraceTarget::ParameterLink);
        assert_eq!(owner.clock.life, -1.);
        let cache = owner.parameter_link.as_ref().unwrap();
        assert_eq!(cache.lock().unwrap().xyz, [[0.; 3]; 3]);
        assert_eq!(cache.lock().unwrap().color, [1.; 4]);
        for recipient in &root.children[1..] {
            assert_eq!(recipient.kind, VfxTraceTarget::Particle);
            assert!(std::sync::Arc::ptr_eq(
                recipient.parameter_link.as_ref().unwrap(),
                cache
            ));
        }
    }
    instances.update(&file, 1.).unwrap();
    let recipients: Vec<_> = instances.particles(0).collect();
    assert_eq!(recipients.len(), 4);
    for recipient in recipients {
        let values = recipient.parameter_values.unwrap();
        assert_eq!(values.xyz[0], [3., 1., 1.]);
        assert_eq!(recipient.color[3], 0.25);
    }
    instances.update(&file, 1.).unwrap();
    instances.update(&file, 1.).unwrap();
    let root = instances.roots[0].child.as_ref().unwrap();
    assert_eq!(root.children.len(), 1);
    assert!(root.children[0].dead);
    instances.update(&file, 1.).unwrap();
    assert!(
        instances.roots[0]
            .child
            .as_ref()
            .unwrap()
            .children
            .is_empty()
    );

    file.emitters[0].child_limit = 1;
    let trace = trace(&file, &[]);
    assert_eq!(trace.live_particles, 0);
    assert_eq!(
        trace
            .events
            .iter()
            .filter(|e| e.action == VfxTraceAction::CapacityRejected)
            .count(),
        4
    );
    assert_eq!(trace.events[0].target, VfxTraceTarget::ParameterLink);
    assert_eq!(trace.events[0].target_index, 1);
}

#[test]
fn unsupported_inputs_and_exhausted_budgets_never_return_successful_traces() {
    let mut file = fixture();
    let runtime = VfxRuntime::new(&file);
    for delta in [f32::NAN, f32::INFINITY, -0.1, 10_000_000.0] {
        assert!(runtime.trace_emitter_updates(0, -1.0, &[delta]).is_err());
    }
    assert!(runtime.trace_emitter_updates(100, -1.0, &[]).is_err());
    file.particles[0].collision_type = 0;
    assert!(
        VfxRuntime::new(&file)
            .trace_emitter_updates(0, -1.0, &[])
            .unwrap_err()
            .contains("particle collision requires a scene raycast")
    );
    file.particles[0].collision_type = -1;
    file.particles[0].particle_type = Some(ParticleType::ModelSkin);
    assert!(
        VfxRuntime::new(&file)
            .trace_emitter_updates(0, -1.0, &[])
            .unwrap_err()
            .contains("ModelSkin requires a compatible model surface target")
    );
    file.particles[0].particle_type = Some(ParticleType::Quad);
    file.emitters[0].particle_items[0].parameter_link = file.particles.len() as i32;
    assert!(
        VfxRuntime::new(&file)
            .trace_emitter_updates(0, -1.0, &[])
            .unwrap_err()
            .contains("PrLk")
    );
    file.emitters[0].particle_items[0].parameter_link = -1;
    file.emitters[0].create_count_random = constant(1.0);
    assert!(
        VfxRuntime::new(&file)
            .trace_emitter_updates(0, -1.0, &[])
            .unwrap_err()
            .contains("CrCR")
    );
    file.emitters[0].create_count_random = constant(0.0);
    file.emitters[0].loop_end = 1;
    assert!(
        VfxRuntime::new(&file)
            .trace_emitter_updates(0, -1.0, &[100_000.0])
            .unwrap_err()
            .contains("operation limit")
    );
}
