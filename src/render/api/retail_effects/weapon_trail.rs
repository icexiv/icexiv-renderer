use super::*;

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn retail_static_ribbon_uses_the_standalone_weapon_endpoints() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    let weapon: crate::scene::standalone::StandaloneSpec = serde_json::from_value(json!({
        "kind":"weapon", "modelMain":"17180398476", "resident":false
    }))?;
    let owner = scene.scene.spawn(
        &mut scene.assets,
        EntitySpec::default(),
        weapon.load(&mut game, None)?,
    )?;
    let path = "vfx/monster/d1016/eff/d1016sp_07c0t.avfx";
    let caster = BindTarget {
        origin: 1,
        kind: 0,
        id: -1,
    };
    let target = BindTarget {
        origin: 2,
        ..caster
    };
    let event = Event {
        chain: vec![Link {
            tmb: "trail".into(),
            actor: 0,
            track: 0,
            command: 1,
            actor_start: 0,
            track_start: 0,
            start: 0,
            duration: 120,
            ability_delay: 0,
            conditions: None,
        }],
        avfx: path.into(),
        targets: [caster, target],
        scale: [1.; 3],
        rotation_radians: [0.; 3],
        position: [0.; 3],
        color: [1.; 4],
        visibility: 0,
    };
    let preview = serde_json::from_value(json!({"units_per_second":30,"bindings":[
        {"target":{"origin":1,"kind":0,"id":-1},"position":[0,0,0]},
        {"target":{"origin":2,"kind":0,"id":-1},"position":[0,0,0]}
    ]}))?;
    let (player, assets) = ActionPlayer::load(vec![event], preview, |p| Ok(game.read(p)?))?;
    ensure!(assets.textures.iter().all(Option::is_some));
    scene.scene.play_action(owner, player, assets)?;
    scene
        .scene
        .bind_action_endpoint(owner, caster, owner, None)?;
    scene
        .scene
        .bind_action_endpoint(owner, target, owner, None)?;
    for frame in 0..=7 {
        scene.draw(&view, 1.4, if frame == 0 { 0. } else { 1. / 30. })?;
    }
    let (quads, _) = scene.scene.action(owner).unwrap().sample();
    let ribbons: Vec<_> = quads.iter().filter_map(|q| q.polyline.as_deref()).collect();
    let elements = scene
        .scene
        .entity(owner)
        .unwrap()
        .bind_elements(&scene.assets)?;
    let endpoint = |id| {
        elements
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .matrix
            .position
    };
    ensure!(ribbons.len() == 4);
    for ribbon in ribbons {
        let points = ribbon.points();
        for (actual, expected) in [
            (points.first().unwrap(), endpoint(3)),
            (points.last().unwrap(), endpoint(5)),
        ] {
            ensure!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 1e-5),
                "ribbon endpoint {actual:?} vs {expected:?}"
            );
        }
    }
    let image = test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
    if let Some(dir) = std::env::var_os("XIV_SCREEN_SLOT_CAPTURE") {
        image::save_buffer(
            std::path::Path::new(&dir).join("polyline.png"),
            &image,
            96,
            96,
            image::ColorType::Rgba8,
        )?;
    }
    Ok(())
}
