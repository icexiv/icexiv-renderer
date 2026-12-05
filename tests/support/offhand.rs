use crate::viewport::Viewport;
use anyhow::{Result, ensure};
use icexiv_renderer::assets::storage::resource::{self, Resource, SqPackResource};
use icexiv_renderer::prelude::{EntitySpec, InstanceId, MemoryResource};
use icexiv_renderer::scene::{
    prop::PropAssets,
    timeline::{ActionPlayer, Event, Preview},
};
use std::collections::BTreeMap;

pub fn check(
    player: &mut Viewport,
    game: &mut SqPackResource,
    actor: InstanceId,
    main: InstanceId,
    pixels: impl Fn() -> Result<Vec<u8>>,
) -> Result<()> {
    let frame = |p: &mut Viewport, dt, enabled| p.draw(0., 0., 3.2, dt, enabled);
    let diff = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| x != y)
            .count()
    };
    frame(player, 0., false)?;
    let alone = pixels()?;
    // Exercise the --owner manifest reader with the real w5081 secondary.
    #[derive(Clone)]
    struct Capture(SqPackResource, BTreeMap<String, Vec<u8>>);
    impl Resource for Capture {
        fn read(&mut self, path: &str) -> resource::Result<Vec<u8>> {
            let b = self.0.read(path)?;
            self.1.entry(path.into()).or_insert_with(|| b.clone());
            Ok(b)
        }
        fn exists(&mut self, path: &str) -> bool {
            self.0.exists(path)
        }
    }
    let mut capture = Capture(game.clone(), BTreeMap::new());
    let left_hand = || EntitySpec {
        parent: Some(actor),
        anchor_bone: Some("n_buki_l".into()),
        ..Default::default()
    };
    PropAssets::load(&mut capture, 4295037913, false)?;
    let mut captured = MemoryResource::new(capture.1.into_iter().collect());
    let secondary = PropAssets::load(&mut captured, 4295037913, false)?;
    let off = player
        .scene
        .add_weapon(&mut player.assets, left_hand(), secondary)?;
    frame(player, 0., false)?;
    let dual = pixels()?;
    player.scene.set_visible(off, false)?;
    frame(player, 0., false)?;
    let hidden = pixels()?;
    let visible = diff(&hidden, &dual);
    ensure!(visible > 8, "secondary draw absent: {visible}");
    player.scene.set_visible(off, true)?;
    let elements = |p: &Viewport, id| -> Result<_> {
        Ok(p.scene.entity(id).unwrap().bind_elements(&p.assets)?)
    };
    let pose = elements(player, off)?;
    ensure!(
        PropAssets::load(
            &mut MemoryResource::new(Default::default()),
            4295037913,
            true
        )
        .is_err()
    );
    ensure!(
        elements(player, off)? == pose,
        "failed replacement mutated live weapon"
    );
    frame(player, 0., false)?;
    ensure!(dual == pixels()?, "failed replacement changed frame");
    player.scene.remove_entity(off)?;
    frame(player, 0., false)?;
    ensure!(alone == pixels()?, "removal did not restore actor and main");

    // Both hands may refer to exactly the same logical MDL. Exercise visible
    // second resident and an independent real spell AVFX on top of both.
    let saw = PropAssets::load(game, 17180398476, true)?;
    let off = player
        .scene
        .add_weapon(&mut player.assets, left_hand(), saw)?;
    // A left-hand-only pose change must move this hand's ElementIds, not reroute
    // them to the other w5004 instance. Compare against the actual bone world delta.
    let rig = player
        .assets
        .skeleton(player.scene.entity(actor).unwrap().skeleton.unwrap())?
        .clone();
    let rest = rig.scaled_rest_pose();
    let left = rig.bone_index("n_buki_l").unwrap();
    let mut shifted = rest.clone();
    let mut local = shifted.transform(left).unwrap();
    local.translation[0] += 0.125;
    shifted.set_transform(left, local)?;
    player
        .scene
        .apply_actor_pose(&player.assets, actor, &rest)?;
    player.scene.advance(&player.assets, 0.)?;
    let before = elements(player, off)?;
    let placement = glam::Mat4::from_rotation_translation(
        glam::Quat::from_rotation_y(0.8),
        glam::vec3(0.4, 0.2, -0.6),
    );
    player.scene.set_transform(actor, placement)?;
    player
        .scene
        .apply_actor_pose(&player.assets, actor, &rest)?;
    player.scene.advance(&player.assets, 0.)?;
    for (x, y) in before.iter().zip(elements(player, off)?) {
        ensure!(
            placement
                .transform_point3(x.matrix.position.into())
                .distance(y.matrix.position.into())
                < 2e-5,
            "offhand escaped actor placement"
        );
    }
    player.scene.set_transform(actor, glam::Mat4::IDENTITY)?;
    player
        .scene
        .apply_actor_pose(&player.assets, actor, &shifted)?;
    let world_origin = |pose| {
        glam::Mat4::from_cols_array(&icexiv_renderer::assets::world_matrices(&rig, pose)[left])
            .w_axis
            .truncate()
    };
    let delta = world_origin(&shifted) - world_origin(&rest);
    ensure!(
        delta.length() > 0.05 && !before.is_empty(),
        "invalid left-hand fixture"
    );
    player.scene.advance(&player.assets, 0.)?;
    for (a, b) in before.iter().zip(elements(player, off)?) {
        ensure!(
            a.id == b.id
                && (glam::Vec3::from(b.matrix.position) - glam::Vec3::from(a.matrix.position))
                    .distance(delta)
                    < 1e-4,
            "ElementId {} did not follow the left-hand pose",
            a.id
        );
    }
    check_weapon_trails(player, game, actor, main, off, &pixels, &rest, &shifted)?;
    player
        .scene
        .apply_actor_pose(&player.assets, actor, &rest)?;
    let event: Event = serde_json::from_value(serde_json::json!({
        "chain":[{"tmb":"probe","actor":0,"track":0,"command":0,"actor_start":0,"track_start":0,"start":0,"duration":60,"ability_delay":0}],
        "avfx":"vfx/common/eff/cmcn_shoot1c.avfx","scale":[1,1,1],"rotation_radians":[0,0,0],"position":[0,0,0],"color":[1,1,1,1],"visibility":0,
        "targets":[{"origin":1,"kind":2,"id":-1},{"origin":2,"kind":0,"id":-1}]
    }))?;
    let config: Preview = serde_json::from_str(include_str!("../../examples/stone-preview.json"))?;
    let (action, draw) = ActionPlayer::load(vec![event], config, |p| Ok(game.read(p)?))?;
    player.scene.play_action(actor, action, draw)?;
    player.scene.bind_action_endpoint(
        actor,
        icexiv_renderer::scene::timeline::BindTarget {
            origin: 1,
            kind: 2,
            id: -1,
        },
        off,
        None,
    )?;
    let replay = |p: &mut Viewport| -> Result<Vec<u8>> {
        p.scene.reset();
        for _ in 0..4 {
            frame(p, 0.1, true)?;
        }
        ensure!(
            p.scene
                .action_mut(actor)
                .unwrap()
                .active_occurrences()
                .count()
                == 1,
            "spell not active"
        );
        pixels()
    };
    let full = replay(player)?;
    if let Some(dir) = std::env::var_os("OFFHAND_SNAPSHOT_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir)?;
        for (name, rgba) in [
            ("owner-hidden", &hidden),
            ("owner-visible", &dual),
            ("two-residents-action", &full),
        ] {
            let mut png = png::Encoder::new(
                std::fs::File::create(dir.join(format!("{name}.png")))?,
                256,
                256,
            );
            png.set_color(png::ColorType::Rgba);
            png.set_depth(png::BitDepth::Eight);
            png.write_header()?.write_image_data(rgba)?;
        }
    }
    let state = player.scene.random_state();
    ensure!(
        full == replay(player)? && state == player.scene.random_state(),
        "dual-weapon action replay diverged"
    );
    player.scene.replay_with_random_seed([1, 2, 3, 4]);
    ensure!(
        player.scene.random_state() == [1, 2, 3, 4],
        "scene seed not installed"
    );
    let alternate = replay(player)?;
    // Random draws need not change a visible fragment (e.g. occluded dust).
    // Verify the actual number of calls from two independent starting states.
    let mut original = icexiv_renderer::assets::avfx::VfxClientRandomState::from_words([
        123456789, 362436069, 521288629, 88675123,
    ]);
    let mut alt = icexiv_renderer::assets::avfx::VfxClientRandomState::from_words([1, 2, 3, 4]);
    let calls = (1..=1_000_000).find(|_| {
        original.next_u16();
        alt.next_u16();
        original.words() == state
    });
    ensure!(
        calls.is_some() && alt.words() == player.scene.random_state(),
        "scene RNG consumption diverged between seeds"
    );
    ensure!(
        alternate == replay(player)?,
        "alternate seed replay diverged"
    );
    player
        .scene
        .replay_with_random_seed([123456789, 362436069, 521288629, 88675123]);
    ensure!(
        full == replay(player)? && state == player.scene.random_state(),
        "seed restoration diverged"
    );
    ensure!(
        elements(player, off)?.iter().any(|p| p.id == 5),
        "saw ElementId missing"
    );
    let diag = player.scene.diagnostics();
    ensure!(
        !diag
            .iter()
            .any(|s| s.message.starts_with("offhand ") && s.message.contains("overflow")),
        "{diag:?}"
    );
    player.scene.stop_action(actor);
    ensure!(
        state == player.scene.random_state(),
        "disposing one document rewound the scene RNG"
    );
    frame(player, 0., true)?;
    let action_delta = diff(&full, &pixels()?);
    eprintln!(
        "offhand: secondary {visible} changed pixels; dual-saw action {action_delta}; replay identical; {} secondary ElementIds",
        pose.len()
    );
    ensure!(action_delta > 0, "spell did not affect HDR composite");
    player.scene.remove_entity(off)?;
    Ok(())
}

/// The dagger action binds separate histories to two instances of the same w5004 model.
fn check_weapon_trails(
    player: &mut Viewport,
    game: &mut SqPackResource,
    actor: InstanceId,
    main: InstanceId,
    off: InstanceId,
    pixels: &impl Fn() -> Result<Vec<u8>>,
    rest: &icexiv_renderer::assets::SkeletonPose,
    shifted: &icexiv_renderer::assets::SkeletonPose,
) -> Result<()> {
    use icexiv_renderer::assets::avfx::{AvfxFile, AvfxParticleData};
    let path = "vfx/action/ab_dgr036/eff/ab_dgr036c4v.avfx";
    let file = AvfxFile::parse(&game.read(path)?)?;
    let event = serde_json::json!({
        "chain":[{"tmb":"weapon-trails","actor":0,"track":0,"command":0,"actor_start":0,"track_start":0,"start":0,"duration":90,"ability_delay":0}],
        "avfx":path,"targets":[{"origin":1,"kind":1,"id":-1},{"origin":2,"kind":0,"id":-1}],
        "color":[1,1,1,1],"visibility":0,"scale":[1,1,1],"rotation_radians":[0,0,0],"position":[0,0,0]
    });
    let preview: Preview = serde_json::from_str(include_str!("../../examples/stone-preview.json"))?;
    let (action, assets) =
        ActionPlayer::load(vec![serde_json::from_value(event)?], preview, |p| {
            Ok(game.read(p)?)
        })?;
    ensure!(assets.textures.len() == 1 && assets.textures[0].is_some());
    player.scene.reset();
    for hand in [main, off] {
        player.scene.set_resident_enabled(hand, false)?;
    }
    player.scene.apply_actor_pose(&player.assets, actor, rest)?;
    player.scene.play_action(actor, action, assets)?;
    player.scene.bind_action_endpoint(
        actor,
        icexiv_renderer::scene::timeline::BindTarget {
            origin: 1,
            kind: 1,
            id: -1,
        },
        main,
        None,
    )?;
    let frame = |p: &mut Viewport, dt| p.draw(0.45, 0.18, 3.2, dt, true);
    let heads = |p: &mut Viewport| -> Result<[Option<[[f32; 3]; 2]>; 2]> {
        let mut hands = [None; 2];
        for quad in p.scene.action_mut(actor).unwrap().sample().0 {
            let AvfxParticleData::Polyline(data) = &file.particles[quad.particle_index].data else {
                continue;
            };
            if let Some(line) = quad.polyline
                && let Some([first, last]) = line.weapon_edges
            {
                hands[data.bind_weapon_type as usize] = Some([first[0], last[0]]);
            }
        }
        Ok(hands)
    };
    let mut initial = [None; 2];
    for _ in 0..60 {
        frame(player, 1. / 60.)?;
        initial = heads(player)?;
        if initial.iter().all(Option::is_some) {
            break;
        }
    }
    let [Some(main_edges), Some(off_edges)] = initial else {
        anyhow::bail!(
            "dagger trail hands {initial:?}, {:?}",
            player.scene.diagnostics()
        )
    };
    ensure!(
        main_edges != off_edges,
        "two w5004 instances produced identical weapon trails"
    );
    player
        .scene
        .apply_actor_pose(&player.assets, actor, shifted)?;
    frame(player, 1. / 60.)?;
    let [Some(main_after), Some(off_after)] = heads(player)? else {
        anyhow::bail!("posed trail lost a hand")
    };
    ensure!(
        main_after == main_edges && off_after != off_edges,
        "left-hand pose moved the wrong trail"
    );
    let elements = player
        .scene
        .entity(off)
        .unwrap()
        .bind_elements(&player.assets)?;
    for (actual, id) in off_after.into_iter().zip([3, 5]) {
        let expected = elements
            .iter()
            .find(|e| e.id == id)
            .unwrap()
            .matrix
            .position;
        ensure!(
            glam::Vec3::from(actual).distance(expected.into()) < 2e-5,
            "left trail did not follow ElementId {id}"
        );
    }
    // Sweep through the bright part of the authored 12-frame particle.
    // A single translation at birth can still have zero alpha and area.
    let left = player
        .assets
        .skeleton(player.scene.entity(actor).unwrap().skeleton.unwrap())?
        .bone_index("n_buki_l")
        .unwrap();
    let mut pose = rest.clone();
    for tick in 1..=12 {
        let fraction = tick as f32 / 12.;
        let mut bone = rest.transform(left).unwrap();
        bone.translation[0] += 0.125 + fraction * 0.55;
        bone.translation[1] += (fraction * std::f32::consts::PI).sin() * 0.3;
        pose.set_transform(left, bone)?;
        player
            .scene
            .apply_actor_pose(&player.assets, actor, &pose)?;
        frame(player, 1. / 60.)?;
        if tick == 6 || tick == 12 {
            let shown = pixels()?;
            player
                .scene
                .action_mut(actor)
                .unwrap()
                .set_occurrence_enabled(0, false);
            frame(player, 0.)?;
            let hidden = pixels()?;
            let changed = shown
                .chunks_exact(4)
                .zip(hidden.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            if tick == 6 {
                ensure!(changed > 0, "moving left-hand trail produced no pixels");
                eprintln!("dual weapon action: {changed} changed pixels from the left-hand sweep");
            } else {
                ensure!(changed == 0, "faded trail still changed {changed} pixels");
            }
            player
                .scene
                .action_mut(actor)
                .unwrap()
                .set_occurrence_enabled(0, true);
        }
    }
    player.scene.stop_action(actor);
    for hand in [main, off] {
        player.scene.set_resident_enabled(hand, true)?;
    }
    Ok(())
}
