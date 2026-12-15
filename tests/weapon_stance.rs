//! Real-SqPack integration tests for in-place cross-PAP actor clip switching,
//! intro -> loop automatic transitions, and weapon mesh attribute visibility.
//!
//! Run with:
//!   XIV_GAME_DIR=/path/to/ffxiv/game cargo test --test weapon_stance -- --ignored

use anyhow::{Context, Result};
use icexiv_renderer::animation::PapPose;
use icexiv_renderer::assets::storage::resource::{Resource, SqPackResource};
use icexiv_renderer::prelude::{Assets, EntityAssetSpec, EntityBundle, EntitySpec, Scene};
use icexiv_renderer::scene::standalone::StandaloneAnimation;

#[test]
#[ignore = "needs XIV_GAME_DIR"]
fn set_actor_clip_retargets_cross_pap_with_intro_and_toggles_weapon_attributes() -> Result<()> {
    let dir = std::env::var("XIV_GAME_DIR").context("XIV_GAME_DIR must be set")?;
    let mut game = SqPackResource::from_existing(&dir);
    let mut assets = Assets::new();
    let mut scene = Scene::new();

    // Au Ra Female (c1401): Race=6 (Au Ra), Gender=1 (Female), Tribe=11 (Raen).
    let mut customize = vec![0u8; 26];
    customize[0] = 6;
    customize[1] = 1;
    customize[4] = 11;
    customize[5] = 1;
    customize[6] = 1;
    let c1401_sklb_path = "chara/human/c1401/skeleton/base/b0001/skl_c1401b0001.sklb";
    let actor_spec = EntityAssetSpec::Actor {
        customize,
        equipment: Vec::new(),
        sklb: c1401_sklb_path.into(),
        pap: None,
        pose_sklb: None,
        record: None,
        appearance: None,
    };
    let actor_bundle = EntityBundle::load(&mut game, &actor_spec, None)?;
    let actor = scene.spawn(
        &mut assets,
        EntitySpec {
            name: Some("wearer".into()),
            ..Default::default()
        },
        actor_bundle,
    )?;

    // Attach #48190 Sage Nouliths (w2701b0010v02) with its weapon.pap.
    let sage_model_main = (2701u64 | (10u64 << 16) | (2u64 << 32)).to_string();
    let sage_spec = EntityAssetSpec::Weapon {
        model_main: sage_model_main,
        model_sub: None,
        stain_ids: None,
        item_id: Some(48190),
        model: None,
        resident: true,
        animation: None,
        hidden_attributes: Vec::new(),
    };
    let sage_anim = StandaloneAnimation {
        pap: "chara/weapon/w2701/animation/a0001/wp_common/resident/weapon.pap".into(),
        record: "cbnw_id0".into(),
    };
    let sage_bundle = EntityBundle::load(&mut game, &sage_spec, Some(&sage_anim))?;
    let sage_weapon = scene.spawn(
        &mut assets,
        EntitySpec {
            name: Some("item".into()),
            parent: Some(actor),
            anchor_bone: Some("j_buki_sebo_l".into()),
            ..Default::default()
        },
        sage_bundle,
    )?;

    // Also load a bow (w0601b0001v01) with initial hidden_attributes = ["atr_arrow"].
    let bow_model_main = (601u64 | (1u64 << 16) | (1u64 << 32)).to_string();
    let bow_spec = EntityAssetSpec::Weapon {
        model_main: bow_model_main,
        model_sub: None,
        stain_ids: None,
        item_id: None,
        model: None,
        resident: false,
        animation: None,
        hidden_attributes: vec!["atr_arrow".into()],
    };
    let bow_bundle = EntityBundle::load(&mut game, &bow_spec, None)?;
    let bow = scene.spawn(
        &mut assets,
        EntitySpec {
            name: Some("bow".into()),
            parent: Some(actor),
            anchor_bone: Some("j_buki_sebo_r".into()),
            ..Default::default()
        },
        bow_bundle,
    )?;

    // Verify bow hid atr_arrow submeshes on initial spawn (frame 0).
    let bow_model = assets.model(scene.entity(bow).unwrap().model)?;
    let arrow_indices: Vec<usize> = bow_model
        .meshes
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            m.submesh
                .as_ref()
                .is_some_and(|s| s.attribute_names.iter().any(|a| a == "atr_arrow"))
                .then_some(i)
        })
        .collect();
    assert!(
        !arrow_indices.is_empty(),
        "expected w0601b0001 to contain at least one atr_arrow submesh"
    );
    assert_eq!(
        scene.entity(bow).unwrap().prepared_options.hidden_mesh_indices,
        Some(arrow_indices.clone())
    );
    // Toggle atr_arrow visible -> hidden_mesh_indices becomes None; hide again -> restored.
    scene.set_attribute_visible(&assets, bow, "atr_arrow", true)?;
    assert_eq!(
        scene.entity(bow).unwrap().prepared_options.hidden_mesh_indices,
        None
    );
    scene.set_attribute_visible(&assets, bow, "atr_arrow", false)?;
    assert_eq!(
        scene.entity(bow).unwrap().prepared_options.hidden_mesh_indices,
        Some(arrow_indices)
    );

    let actor_model_id = scene.entity(actor).unwrap().model;
    let actor_skel_id = scene.entity(actor).unwrap().skeleton;
    let sage_residents_before = scene.resident_mounts(sage_weapon).map(|m| m.attachments.len());

    // 1) Hot-swap actor clip to c0101 bt_2ff_emp/resident/idle.pap (cbbm_id0) retargeted onto c1401.
    let c0101_sklb = game.read("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb")?;
    let idle_pap = game.read("chara/human/c0101/animation/a0001/bt_2ff_emp/resident/idle.pap")?;
    let idle_pose = PapPose::named(&c0101_sklb, idle_pap, b"cbbm_id0")?;
    scene.set_actor_clip(&assets, actor, idle_pose, None)?;
    assert_eq!(scene.entity(actor).unwrap().model, actor_model_id);
    assert_eq!(scene.entity(actor).unwrap().skeleton, actor_skel_id);
    assert_eq!(
        scene.resident_mounts(sage_weapon).map(|m| m.attachments.len()),
        sage_residents_before
    );
    scene.step_ticks(&assets, 10)?;

    // 2) Hot-swap actor clip to c0801 b_pose01_start -> b_pose01_loop retargeted onto c1401.
    let c0801_sklb = game.read("chara/human/c0801/skeleton/base/b0001/skl_c0801b0001.sklb")?;
    let start_pap =
        game.read("chara/human/c0801/animation/a0001/bt_2ff_emp/emote/b_pose01_start.pap")?;
    let loop_pap =
        game.read("chara/human/c0801/animation/a0001/bt_2ff_emp/emote/b_pose01_loop.pap")?;
    let intro_pose = PapPose::named(&c0801_sklb, start_pap, b"cbbm_pose01_1")?;
    let loop_pose = PapPose::named(&c0801_sklb, loop_pap, b"cbbm_pose01_2lp")?;
    let intro_duration = intro_pose.duration_seconds();
    assert!(intro_duration > 0.0);

    scene.set_actor_clip(&assets, actor, loop_pose, Some(intro_pose))?;
    assert!(scene.has_pending_loop(actor));
    assert_eq!(scene.entity(actor).unwrap().model, actor_model_id);

    // Step through intro until it finishes and hands off automatically to b_pose01_loop.
    let ticks_to_finish = (intro_duration * 60.0).ceil() as u32 + 2;
    scene.step_ticks(&assets, ticks_to_finish)?;
    assert!(!scene.has_pending_loop(actor));
    assert!(scene.take_transitioned_entities().contains(&actor));
    assert_eq!(scene.entity(actor).unwrap().model, actor_model_id);

    // 3) Weapon introRecord -> loop transition: cbbw_activ -> cbbw_id0.
    scene.select_motion_record_with_intro(
        &assets,
        sage_weapon,
        "cbbw_id0",
        Some("cbbw_activ"),
        None,
        false,
    )?;
    assert!(scene.has_pending_loop(sage_weapon));
    let activ_dur = {
        let state = scene.entity(sage_weapon).unwrap().animation.as_ref().unwrap();
        let clips = &assets.animations(state.binding.animations)?.animations;
        assert_eq!(clips[state.binding.record].name, "cbbw_activ");
        f64::from(clips[state.binding.record].duration_ms) / 1000.0
    };
    let weapon_ticks = (activ_dur * 60.0).ceil() as u32 + 2;
    scene.step_ticks(&assets, weapon_ticks)?;
    assert!(!scene.has_pending_loop(sage_weapon));
    assert!(scene.take_transitioned_entities().contains(&sage_weapon));
    let state = scene.entity(sage_weapon).unwrap().animation.as_ref().unwrap();
    let clips = &assets.animations(state.binding.animations)?.animations;
    assert_eq!(clips[state.binding.record].name, "cbbw_id0");
    assert!(state.binding.looping);

    Ok(())
}
