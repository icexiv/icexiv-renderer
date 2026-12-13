use super::*;

#[test]
fn retail_directional_light_and_both_quakes_change_the_character_frame() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("XIV_GAME_DIR")?);
    let mut game = SqPackResource::from_existing(&dir);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    character(&mut game, &mut scene, 1, 2)?;
    scene.draw(&view, 2., 0.)?;
    let instances: Vec<_> = scene
        .renderer
        .instances
        .values()
        .map(|s| &s.instance)
        .collect();
    let ctx = &mut scene.renderer.context;
    let streams = Arc::new(crate::render::model::document::ParticleStreams::default());
    let document = streams.register();
    let mut batch = ctx.create_vfx_particles(&[], &[]);
    let mut render = |batches: &[&crate::render::VfxParticles]| -> Result<Vec<u8>> {
        ctx.render_scene_with_vfx_batches(
            &instances,
            &view,
            &scene.renderer.depth.as_ref().unwrap().1,
            [96; 2],
            0.,
            0.2,
            2.,
            [0.; 2],
            Default::default(),
            batches,
            &[],
            &[],
        );
        Ok(test_support::read_texture_rgba(ctx, &texture, 96, 96)?)
    };
    let baseline = render(&[])?;
    let save = |name: &str, rgba: &[u8]| -> Result<()> {
        if let Some(path) = std::env::var_os("XIV_AVFX_CAPTURE") {
            image::save_buffer(
                Path::new(&path).join(format!("{name}.png")),
                rgba,
                96,
                96,
                image::ColorType::Rgba8,
            )?;
        }
        Ok(())
    };
    save("character", &baseline)?;
    for (name, ty, offset, index) in [
        ("parallel", 1, 16459904, 0),
        ("quake6", 6, 531586944, 1),
        ("quake9", 9, 153152256, 0),
    ] {
        let mut dat = File::open(dir.join("sqpack/ffxiv/080000.win32.dat0"))?;
        let mut source = AvfxFile::parse(&read_entry(Platform::Win32, &mut dat, offset)?)?;
        let warning = format!("Efct[{index}].Data:");
        ensure!(source.warnings.iter().all(|message| !message.starts_with(&warning)));
        let effect = source.effectors.remove(index);
        ensure!(effect.raw_effector_type == ty && effect.affect_game);
        // Drive the unmodified retail operator in isolation on one active timeline.
        let file = AvfxFile {
            effectors: vec![effect],
            timelines: vec![AvfxTimeline {
                binder_index: -1,
                items: vec![AvfxTimelineItem {
                    enabled: true,
                    start_time: 0,
                    end_time: 180,
                    binder_index: -1,
                    effector_index: 0,
                    emitter_index: -1,
                    platform: 0,
                    clip_index: -1,
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut playback = VfxPlayback::new(VfxRuntime::new(&file));
        let mut maximum = 0;
        for tick in [0, 1, 3, 6, 12, 24, 40] {
            playback.update_to(tick as f32 / 30.);
            batch.scene_effects.clear();
            batch.append_scene_effects(1, &document, &playback, [0.; 3]);
            ensure!(batch.scene_effects.len() == 1);
            let image = render(&[&batch])?;
            let changed = baseline
                .chunks_exact(4)
                .zip(image.chunks_exact(4))
                .filter(|(a, b)| a[..3] != b[..3])
                .count();
            if changed > maximum {
                maximum = changed;
                save(name, &image)?;
            }
        }
        eprintln!("{name}: {maximum} changed pixels");
        ensure!(maximum >= 20, "{name}: {maximum} changed pixels");
        ensure!(render(&[])? == baseline);
    }
    Ok(())
}

#[test]
fn retail_modelskin_fresnel_three_draws_both_authored_body_auras() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("XIV_GAME_DIR")?);
    let mut game = SqPackResource::from_existing(&dir);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    for (name, offset) in [("aura-one", 2919630592), ("aura-two", 2919718656)] {
        let mut dat = File::open(dir.join("sqpack/ffxiv/080000.win32.dat0"))?;
        let bytes = read_entry(Platform::Win32, &mut dat, offset)?;
        let file = AvfxFile::parse(&bytes)?;
        ensure!(file.particles[0].rotation_direction_base == 10);
        ensure!(
            matches!(&file.particles[0].data, AvfxParticleData::ModelSkin(d) if d.fresnel_type == 3)
        );
        scene.clear()?;
        character(&mut game, &mut scene, 1, 2)?;
        let host = BindTarget {
            origin: 0,
            kind: 0,
            id: -1,
        };
        let event = Event {
            chain: vec![Link {
                tmb: name.into(),
                actor: 0,
                track: 0,
                command: 1,
                actor_start: 0,
                track_start: 0,
                start: 0,
                duration: 180,
                ability_delay: 0,
                conditions: None,
            }],
            targets: [host; 2],
            avfx: "vfx/test/eff/aura.avfx".into(),
            color: [1.; 4],
            visibility: 0,
            scale: [1.; 3],
            position: [0.; 3],
            rotation_radians: [0.; 3],
        };
        let preview =
            serde_json::from_value(json!({"units_per_second":30,"enabled_tracks":[[name,0]],
            "bindings":[{"target":{"origin":0,"kind":0,"id":-1},"position":[0,0,0]}]}))?;
        let (player, assets) = ActionPlayer::load(vec![event], preview, |p| {
            if p.ends_with("aura.avfx") {
                Ok(bytes.clone())
            } else {
                Ok(game.read(p)?)
            }
        })?;
        scene.scene.play_action(scene.owner(), player, assets)?;
        scene
            .scene
            .bind_action_endpoint(scene.owner(), host, scene.owner(), None)?;
        let mut changed = 0;
        for tick in 0..90 {
            scene.draw(&view, 2., if tick == 0 { 0. } else { 1. / 30. })?;
            let batch = scene.batch_mut();
            if batch.active_auras().next().is_none() {
                continue;
            }
            let surfaces = std::mem::take(&mut batch.aura_resources[0]);
            let on = test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
            scene.draw(&view, 2., 0.)?;
            let off = test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
            scene.batch_mut().aura_resources[0] = surfaces;
            changed = off
                .chunks_exact(4)
                .zip(on.chunks_exact(4))
                .filter(|(a, b)| a[..3] != b[..3])
                .count();
            if changed >= 20 {
                if let Some(path) = std::env::var_os("XIV_AVFX_CAPTURE") {
                    for (mode, img) in [("on", &on), ("off", &off)] {
                        image::save_buffer(
                            Path::new(&path).join(format!("{name}-{mode}.png")),
                            img,
                            96,
                            96,
                            image::ColorType::Rgba8,
                        )?;
                    }
                }
                eprintln!("{name} frame {tick}: {changed} changed pixels");
                break;
            }
        }
        ensure!(
            changed >= 20,
            "{name}: {changed} changed pixels, {:?}",
            scene.notes()
        );
    }
    Ok(())
}

#[path = "contact.rs"]
mod contact;
