use super::*;
use crate::assets::{
    Assets, ModelSkeleton, Resource, SqPackResource, SyncResource, load_skeleton_from_sklb_bytes,
};
use crate::scene::{
    EntitySpec, Scene,
    actor::{ActorAssets, partial},
    timeline::ActionPlayer,
};
use glam::{Mat4, Quat, Vec3};
use icexiv_data::pap::Pap;
use std::collections::BTreeSet;

const HOOK: &str = include_str!("../../../../tests/fixtures/face/hooking.json");
const COOKIE: &str = include_str!("../../../../tests/fixtures/face/cookie.json");
const WHISPER: &str = include_str!("../../../../tests/fixtures/face/whisper.json");

/// Independent reference from the raw Havok binding and block sampler. These retail
/// legacy additive samples rotate/translate the parent-local frame and scale its axes.
fn raw_delta(
    bytes: &[u8],
    name: &str,
    frame: f64,
    weight: f32,
    bones: usize,
) -> Result<Vec<(Mat4, Mat4)>> {
    let pap = Pap::parse(bytes)?;
    let record = pap.records().find(|r| r.name == name.as_bytes()).unwrap();
    let binding = pap.binding(record.havok_index)?;
    assert_eq!(binding.blend_hint, 1);
    let animation = pap
        .tagfile
        .as_ref()
        .unwrap()
        .spline_animation(binding.animation_object_id, Default::default())?;
    let values = animation.sample(
        frame * f64::from(animation.frame_duration_seconds) * 1000.,
        8 << 20,
        8 << 20,
    )?;
    let mut delta = vec![(Mat4::IDENTITY, Mat4::IDENTITY); bones];
    for (v, &i) in values.iter().zip(binding.transform_track_to_bone) {
        if i >= 0 {
            let mut q = Quat::from_array(v.rotation).normalize();
            if q.w < 0. {
                q = -q;
            }
            delta[i as usize] = (
                Mat4::from_rotation_translation(
                    (Quat::IDENTITY * (1. - weight) + q * weight).normalize(),
                    Vec3::from_slice(&v.translation) * weight,
                ),
                Mat4::from_scale(Vec3::ONE * (1. - weight) + Vec3::from_slice(&v.scale) * weight),
            );
        }
    }
    Ok(delta)
}

fn worlds(sk: &ModelSkeleton, local: &[Mat4]) -> Vec<Mat4> {
    (0..sk.bone_count())
        .map(|i| {
            let mut j = i;
            let mut m = local[j];
            while let Ok(parent) = usize::try_from(sk.parent_indices[j]) {
                m = local[parent] * m;
                j = parent;
            }
            m
        })
        .collect()
}

#[test]
#[ignore = "requires XIV_GAME_DIR with c0101 game assets"]
fn retail_additive_windows_match_raw_pap_joint_matrices() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let sklb = "chara/human/c0101/skeleton/face/f0002/skl_c0101f0002.sklb";
    let sk = load_skeleton_from_sklb_bytes(&game.read(sklb)?)?;
    let base = load_skeleton_from_sklb_bytes(
        &game.read("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb")?,
    )?;
    let rig = partial::PartialRig::new(sklb.into(), sk.clone(), &base, None, false)?;
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let id = scene.spawn(
        &mut assets,
        EntitySpec::default(),
        ActorAssets {
            visor: None,
            race_id: None,
            model: crate::scene::empty_model_data(),
            skeleton: base,
            physics: Default::default(),
            partials: vec![rig],
            options: Default::default(),
            damage_bounds: Default::default(),
            bind_points: vec![],
            vfx_mounts: Default::default(),
            equipment_material_ranges: vec![],
            texture_ids: None,
        },
    )?;
    let keys: Vec<_> = (0..sk.bone_count())
        .map(|i| partial::key(sklb, i))
        .collect();
    let rest: Vec<_> = sk
        .rest_pose
        .iter()
        .map(|r| {
            Mat4::from_scale_rotation_translation(
                r.scale.into(),
                Quat::from_array(r.rotation).normalize(),
                r.translation.into(),
            )
        })
        .collect();
    let bind = worlds(&sk, &rest);
    for (json, starts, durations, last, same_line, frames) in [
        (
            HOOK,
            [10, 35],
            [32, 25],
            [1., 1.],
            true,
            &[9, 10, 34, 35, 38, 41, 42, 59, 60, 38][..],
        ),
        (
            WHISPER,
            [0, 8],
            [16, 16],
            [10., 10.],
            true,
            &[0, 7, 8, 10, 12, 15, 16, 23, 24, 12][..],
        ),
        (
            COOKIE,
            [341, 369],
            [439, 11],
            [1., 10.],
            false,
            &[368, 369, 374, 379, 380, 779, 780, 374][..],
        ),
    ] {
        let clips: Vec<FaceClip> = serde_json::from_str(json)?;
        let records = clips
            .iter()
            .map(|c| Ok((c.clip.name.clone(), game.read(&c.pap)?)))
            .collect::<Result<Vec<_>>>()?;
        let preview: Preview = serde_json::from_str(r#"{"units_per_second":30,"bindings":[]}"#)?;
        let layer = pollster::block_on(FaceLayer::load(
            scene.entity(id).unwrap(),
            clips,
            &preview,
            &SyncResource::new(game.clone()),
        ))?;
        let (action, draws) =
            ActionPlayer::load(vec![], preview, |_| anyhow::bail!("unexpected VFX"))?;
        scene.play_action(id, action, draws)?;
        scene.set_action_face_layer(id, layer)?;
        for &frame in frames {
            scene.seek_action(&assets, id, f64::from(frame) / 30.)?;
            assert_eq!(
                scene.action_finished(id),
                Some(frame >= (starts[0] + durations[0]).max(starts[1] + durations[1]))
            );
            let mut local = rest.clone();
            let mut moved = [BTreeSet::new(), BTreeSet::new()];
            for (i, (name, bytes)) in records.iter().enumerate() {
                let age = frame - starts[i];
                if !(0..durations[i]).contains(&age) {
                    continue;
                }
                let source_frame = f64::from(age) * last[i] / f64::from(durations[i]);
                let overlap = starts[0] + durations[0] - starts[1];
                let u = (f64::from(frame - starts[1]) / f64::from(overlap)).clamp(0., 1.);
                let incoming = (3. * u.powi(2) - 2. * u.powi(3)) as f32;
                let weight = if !same_line {
                    1.
                } else if i == 0 {
                    1. - incoming
                } else {
                    incoming
                };
                // Line 17 uses group 21 (five frames), line 19 group 35 (three).
                let edge = if name.starts_with("cfxl_") { 3. } else { 5. };
                let (lo, hi) = if same_line {
                    (starts[0], starts[1] + durations[1])
                } else {
                    (starts[i], starts[i] + durations[i])
                };
                let neutral = |frames: i32| {
                    let u = (frames as f32 / edge).clamp(0., 1.);
                    3. * u * u - 2. * u * u * u
                };
                let weight = weight * neutral(frame - lo) * neutral(hi - frame);
                let delta = raw_delta(bytes, name, source_frame, weight, local.len())?;
                for (j, (rigid, scale)) in delta.into_iter().enumerate() {
                    local[j] = rigid * local[j] * scale;
                    if !(rigid * scale).abs_diff_eq(Mat4::IDENTITY, 1e-5) {
                        moved[i].insert(sk.bone_names[j].as_str());
                    }
                }
            }
            let actual = scene
                .entity(id)
                .unwrap()
                .actor_joint_matrices(&keys)
                .unwrap();
            for (i, world) in worlds(&sk, &local).into_iter().enumerate() {
                let expected = world * bind[i].inverse();
                let got = Mat4::from_cols_array(&actual[i]);
                assert!(
                    got.abs_diff_eq(expected, 5e-5),
                    "{} frame {frame} {}: {got} vs {expected}",
                    records[0].0,
                    sk.bone_names[i]
                );
            }
            let jaw = Mat4::from_cols_array(&actual[sk.bone_index("j_f_ago").unwrap()]);
            let brow = Mat4::from_cols_array(&actual[sk.bone_index("j_f_mayu_l").unwrap()]);
            eprintln!(
                "{} frame {frame}, jaw displacement {:?}, jaw basis Y {:?}, left brow displacement {:?}",
                records[0].0,
                jaw.w_axis.truncate(),
                jaw.y_axis.truncate(),
                brow.w_axis.truncate()
            );
            if frame == 38 {
                assert!(moved[0].contains("j_f_ago") && !moved[1].contains("j_f_ago"));
                assert!(moved[1].contains("j_f_dago") && !moved[0].contains("j_f_dago"));
                assert!(moved.iter().all(|set| set.contains("j_f_mayu_l")));
                eprintln!(
                    "{} face bones, {} flash only, {} salute only, {} shared",
                    sk.bone_count(),
                    moved[0].difference(&moved[1]).count(),
                    moved[1].difference(&moved[0]).count(),
                    moved[0].intersection(&moved[1]).count()
                );
            }
        }
    }
    // Deliberately combine two retail motion lines and clip the lip through a C002.
    // At frame 14 its authored age is 10, even though the parent opened at 12.
    let mut hook: Vec<serde_json::Value> = serde_json::from_str(HOOK)?;
    let mut whisper: Vec<serde_json::Value> = serde_json::from_str(WHISPER)?;
    let flash = hook.remove(0);
    let mut lip = whisper.remove(0);
    let mut parent = lip["chain"][0].clone();
    parent["start"] = 12.into();
    parent["duration"] = 8.into();
    lip["chain"][0]["start"] = (-8).into();
    lip["chain"].as_array_mut().unwrap().insert(0, parent);
    let mut disabled = flash.clone();
    disabled["pap"] = "unused.pap".into();
    disabled["chain"][0]["conditions"] = serde_json::json!([[1, 5, 0]]);
    let preview: Preview =
        serde_json::from_str(r#"{"units_per_second":30,"bindings":[],"loopRange":[0,1]}"#)?;
    let clips = serde_json::from_value(serde_json::json!([lip, disabled, flash]))?;
    let layer = pollster::block_on(FaceLayer::load(
        scene.entity(id).unwrap(),
        clips,
        &preview,
        &SyncResource::new(game.clone()),
    ))?;
    let (action, draws) = ActionPlayer::load(vec![], preview, |_| anyhow::bail!("unexpected VFX"))?;
    scene.play_action(id, action, draws)?;
    scene.set_action_face_layer(id, layer)?;
    scene.reset();
    assert!(
        scene
            .action(id)
            .unwrap()
            .diagnostics
            .iter()
            .any(|note| note.contains("not activated"))
    );
    let mut local = rest.clone();
    for (value, at, weight) in [
        (&flash, 4. / 32., 0.896),
        (&lip, 10. * 10. / 16., 20. / 27.),
    ] {
        let bytes = game.read(value["pap"].as_str().unwrap())?;
        let delta = raw_delta(
            &bytes,
            value["name"].as_str().unwrap(),
            at,
            weight,
            local.len(),
        )?;
        for (m, (rigid, scale)) in local.iter_mut().zip(delta) {
            *m = rigid * *m * scale;
        }
    }
    for frame in [14, 44, 74, 14] {
        scene.seek_action(&assets, id, f64::from(frame) / 30.)?;
        assert_eq!(scene.action_finished(id), Some(false));
        let actual = scene
            .entity(id)
            .unwrap()
            .actor_joint_matrices(&keys)
            .unwrap();
        for ((world, bind), got) in worlds(&sk, &local).into_iter().zip(&bind).zip(&actual) {
            assert!(Mat4::from_cols_array(got).abs_diff_eq(world * bind.inverse(), 5e-5));
        }
    }
    Ok(())
}

#[test]
fn nested_control_returns_to_parent_and_ordered_handoff_keeps_its_clock() {
    let gain = |frame| handoff_gain(10., 20., Some(40.), frame);
    assert_eq!(
        [gain(10.), gain(12.5), gain(15.), gain(17.5), gain(20.)],
        [0., 0.5, 1., 0.5, 0.]
    );
    // A third control starts on frame 15 and outlives both earlier controls.
    // Dropping the short control at 20 must leave this ramp uninterrupted.
    let newer = |frame| handoff_gain(15., 55., Some(40.), frame);
    assert!((newer(20.) - 0.104).abs() < 1e-6);
    assert!(newer(19.999) < newer(20.) && newer(20.) < newer(20.001));
    assert_eq!(newer(40.), 1.);
}
