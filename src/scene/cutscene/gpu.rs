#[path = "../../../examples/support/snapshot_pixels.rs"]
mod snapshot_pixels;
use super::player::CutscenePlayer;
use crate::{
    assets::{chara::assemble::CharacterCustomize, loaders::DressedCharacterLoadRequest},
    prelude::*,
    scene::{actor::ActorAssets, prop::PropAssets, timeline::script::Script},
};
use anyhow::Result;
use glam::{Mat4, Vec3};

fn compare(name: &str, frames: &[Vec<u8>]) -> Result<()> {
    if let Some(dir) = std::env::var_os("TMB_CAPTURE_DIR") {
        for (i, rgba) in frames.iter().enumerate() {
            snapshot_pixels::save(
                &std::path::Path::new(&dir).join(format!("{name}-{i}.png")),
                256,
                rgba,
            )?;
        }
    }
    for pair in frames.windows(2) {
        let n = pair[0]
            .chunks_exact(4)
            .zip(pair[1].chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        eprintln!("{name} {n} pixels");
        assert!(n > 10);
    }
    Ok(())
}

#[test]
fn retail_cutscene_shots_placements_and_arrow() -> Result<()> {
    gpu(false)
}

#[test]
fn retail_npc_pap_weapons_and_spatial_audio() -> Result<()> {
    gpu(true)
}

fn gpu(bound: bool) -> Result<()> {
    if std::env::var("XIV_ALLOW_GPU_TESTS").as_deref() != Ok("1") {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || run(bound))?
        .join()
        .unwrap()
}
fn run(bound: bool) -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let inst = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(inst.request_adapter(&Default::default()))?;
    eprintln!("{}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let size = wgpu::Extent3d {
        width: 256,
        height: 256,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    let view = tex.create_view(&Default::default());
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let mut draw = |scene: &mut Scene, assets: &Assets, camera: Camera| -> Result<Vec<u8>> {
        renderer.step_and_render(
            &view,
            scene,
            assets,
            RenderFrame {
                camera,
                viewport: [256; 2],
                ..Default::default()
            },
            0.,
        )?;
        snapshot_pixels::read_pixels(&device, &queue, &tex, size)
    };
    if bound {
        return bound_samples(&mut game, &mut draw);
    }
    let mut load_actor = || {
        ActorAssets::load(
            &mut game,
            &DressedCharacterLoadRequest::new(
                CharacterCustomize {
                    race: 1,
                    tribe: 1,
                    age: 1,
                    head: 1,
                    hair: 1,
                    height: 50,
                    ..Default::default()
                },
                "timeline",
            ),
        )
    };
    let id = scene.spawn(&mut assets, EntitySpec::default(), load_actor()?)?;
    let reference = scene.spawn(&mut assets, EntitySpec::default(), load_actor()?)?;
    scene.set_transform(reference, Mat4::from_translation(Vec3::X * -0.9))?;
    scene.set_visible(reference, false)?;
    // Use a fixed studio host and reduce the authored camera to orbit controls.
    // A second, stationary actor makes displacement observable despite orbit auto-centering.
    for (stem, index, cut, movement) in [
        ("clsarm60010", 8, 120., 130.),
        ("clsgld60010", 6, 100., 145.),
    ] {
        let raw = game.read(&format!("cut/ex1/{}/{stem}/{stem}.cutb", &stem[..6]))?;
        let mut player = CutscenePlayer::parse(&raw, index, &[])?;
        let mut frames = Vec::new();
        for f in [cut - 1., cut] {
            let shot = player.seek(f)?.camera.unwrap();
            frames.push(draw(
                &mut scene,
                &assets,
                Camera {
                    yaw: shot.rotation_degrees[1].to_radians(),
                    pitch: shot.rotation_degrees[0].to_radians().sin(),
                    zoom: 8. * shot.fov_radians(),
                    ..Default::default()
                },
            )?);
        }
        compare(stem, &frames)?;
        let key = 0xff000008;
        let a = player.seek(movement - 1.)?.actors[&key];
        let b = player.seek(movement)?.actors[&key];
        let origin = Vec3::from(a.translation);
        let scale = (Vec3::from(b.translation) - origin).length().max(1.);
        scene.set_visible(reference, true)?;
        let mut poses = Vec::new();
        for pose in [a, b, a] {
            let offset = (Vec3::from(pose.translation) - origin) / scale;
            scene.set_transform(
                id,
                Mat4::from_translation(offset) * Mat4::from_rotation_y(pose.rotation[1]),
            )?;
            poses.push(draw(
                &mut scene,
                &assets,
                Camera {
                    zoom: 3.5,
                    ..Default::default()
                },
            )?);
        }
        assert_eq!(poses[0], poses[2]);
        compare(&format!("{stem}-reference-move"), &poses)?;
        scene.set_transform(id, Mat4::IDENTITY)?;
        scene.set_visible(reference, false)?;
    }
    let script = Script::parse(&game.read("chara/action/rol_common/rol023.tmb")?, 0, &[])?;
    let mut frames = Vec::new();
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let bow = scene.spawn(
        &mut assets,
        EntitySpec::default(),
        PropAssets::load(&mut game, 601 | (1 << 16) | (1 << 32), false)?,
    )?;
    for f in [12, 13, 18] {
        let state = script.weapon_frame(2, f, None);
        assert_eq!(state.arrow.unwrap_or(true), f != 13);
        state.apply_arrow(&mut scene, &assets, bow, true)?;
        frames.push(draw(
            &mut scene,
            &assets,
            Camera {
                yaw: 0.7,
                zoom: 3.,
                ..Default::default()
            },
        )?);
    }
    assert_eq!(frames[0], frames[2]);
    compare("arrow", &frames)
}

fn entry(pack: &str, key: u64) -> Result<Vec<u8>> {
    use icexiv_data::sqpack::index::{Index, IndexHash, IndexKind};
    let root = std::path::PathBuf::from(std::env::var("XIV_GAME_DIR")?).join("sqpack");
    let b = std::fs::read(root.join(format!("{pack}.win32.index")))?;
    let i = Index::parse(&b, IndexKind::Index)?;
    let loc = i
        .entries()
        .find(|e| {
            e.hash
                == IndexHash::Index {
                    directory: (key >> 32) as u32,
                    filename: key as u32,
                }
        })
        .and_then(|e| e.location())
        .ok_or_else(|| anyhow::anyhow!("missing {key:x}"))?;
    let mut f = std::fs::File::open(root.join(format!("{pack}.win32.dat{}", loc.dat)))?;
    Ok(crate::assets::sqpack::read_entry(
        crate::assets::Platform::Win32,
        &mut f,
        loc.offset,
    )?)
}
fn bound_samples(
    game: &mut SqPackResource,
    draw: &mut impl FnMut(&mut Scene, &Assets, Camera) -> Result<Vec<u8>>,
) -> Result<()> {
    use super::player::Cue;
    for (stem, index, pack, key, cut, movement, a, b) in [
        (
            "clsarm60010",
            8,
            "ffxiv/040000",
            0x18abb7a643a8e3fe,
            120,
            130,
            2,
            9,
        ),
        (
            "clsgld60010",
            6,
            "ex1/030100",
            0xfb997c635c193537,
            145,
            145,
            151,
            177,
        ),
    ] {
        let raw = game.read(&format!("cut/ex1/{}/{stem}/{stem}.cutb", &stem[..6]))?;
        let mut p = CutscenePlayer::parse(&raw, index, &[])?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        let e = p
            .events()
            .iter()
            .find(|e| e.actor.key == 0xff000008 && matches!(e.cue, Cue::Clip { .. }))
            .unwrap();
        let request = e.actor.dressed_npc(game)?;
        eprintln!("{} {:?} {}", stem, e, request.customize.race_code());
        let mut binding = p.bind_actor(
            game,
            &mut scene,
            &mut assets,
            e.actor,
            e.track,
            &request,
            |_, _| entry(pack, key),
        )?;
        for (label, times) in [
            ("action", [a, b, a]),
            ("cut", [cut - 1, cut, cut - 1]),
            ("move", [movement - 1, movement, movement - 1]),
        ] {
            let mut frames = Vec::new();
            let mut origin = None;
            for f in times {
                let frame = p.seek(f as f64)?;
                let m = binding.apply(&frame, &mut scene, &assets)?;
                let shot = frame.camera.unwrap();
                eprintln!("{stem} {label} {f} {:?}", m.w_axis);
                let dx = m.w_axis.x - *origin.get_or_insert(m.w_axis.x);
                if label == "move" && f == movement {
                    assert!(dx.abs() > 0.1);
                }
                if index == 8 && label == "action" && f == b {
                    assert!((1.1..1.2).contains(&dx));
                }
                let camera = if label == "cut" {
                    Camera {
                        yaw: shot.rotation_degrees[1].to_radians(),
                        pitch: shot.rotation_degrees[0].to_radians().sin(),
                        zoom: 3. + shot.fov_radians(),
                        ..Default::default()
                    }
                } else {
                    Camera {
                        yaw: 0.75,
                        zoom: 3.,
                        pan: [
                            if label == "move" {
                                -dx.clamp(-1., 1.) * 0.35
                            } else {
                                0.
                            },
                            0.,
                        ],
                        ..Default::default()
                    }
                };
                frames.push(draw(&mut scene, &assets, camera)?);
            }
            assert!(frames[0] == frames[2], "seek mismatch");
            compare(&format!("{stem}-{label}"), &frames[..2])?;
        }

        if index == 8 {
            scene.clear_actor_pose(binding.entity)?;
            scene.set_transform(binding.entity, Mat4::IDENTITY)?;
            weapon_samples(game, draw, &mut scene, &mut assets, binding.entity)?;
            audio_samples(game, draw, &mut scene, &assets, binding.entity, &mut p)?;
        }
    }
    Ok(())
}
fn weapon_samples(
    game: &mut SqPackResource,
    draw: &mut impl FnMut(&mut Scene, &Assets, Camera) -> Result<Vec<u8>>,
    scene: &mut Scene,
    assets: &mut Assets,
    id: InstanceId,
) -> Result<()> {
    use crate::scene::timeline::weapon::{Anchor, SlotModel, host_item_model};
    let bread = host_item_model(game, 4697)?.unwrap();
    assert_eq!(bread, 4295042733);
    assert_eq!(host_item_model(game, 1004697)?, Some(bread));
    let camera = Camera {
        yaw: 0.6,
        zoom: 2.8,
        ..Default::default()
    };
    let packed = |w: u64, b: u64| w | (b << 16) | (1 << 32);
    let inline = game.read("chara/action/rol_common/rol025.tmb")?;
    let t = icexiv_data::tmb::Timeline::parse_sequence(&inline, Default::default())?;
    let link = t[0]
        .command_links(1 << 20, 1 << 20)?
        .into_iter()
        .find(|l| t[0].entries[l.command].tag == *b"C043")
        .unwrap();
    let script = Script::parse(&inline, 0, &[t[0].track(link.track)?.id])?;
    let actor = t[0].actor(link.actor)?.id;
    let model = script.weapon_frame(actor, 1, None).slot_two.unwrap();
    assert_eq!(model as u16, 694);
    let child = scene.spawn(
        assets,
        EntitySpec {
            parent: Some(id),
            ..Default::default()
        },
        PropAssets::load(game, model, false)?,
    )?;
    let mut frames = Vec::new();
    for time in [0, 1, 86] {
        let state = script.weapon_frame(actor, time, None);
        assert_eq!(state.slot_two, (time == 1).then_some(model));
        state.apply_slot(
            scene,
            assets,
            SlotModel {
                child,
                model,
                initially_equipped: false,
                equipped: Some(Anchor::MainHand),
                stowed: None,
            },
        )?;
        frames.push(draw(scene, assets, camera)?);
    }
    assert!(frames[0] == frames[2]);
    compare("c043-8", &frames[..2])?;
    scene.remove_entity(child)?;
    for (kind, key, f, model) in [
        (2, 0x3ac5fe9f86307d30, 1, packed(601, 1)),
        (3, 0xd1aedb6d1f40f278, 15, bread),
        (5, 0xd1aedb6dd812edf8, 91, packed(101, 7)),
    ] {
        let script = Script::parse(&entry("ffxiv/040000", key)?, 0, &[7])?;
        let item = scene.spawn(
            assets,
            EntitySpec {
                parent: Some(id),
                anchor_bone: Some(Anchor::MainHand.bone().into()),
                ..Default::default()
            },
            PropAssets::load(game, model, false)?,
        )?;
        let mut frames = Vec::new();
        for time in [f - 1, f, if kind == 3 { 60 } else { f + 1 }, f - 1] {
            let state = script.weapon_frame(2, time, Some(model));
            match kind {
                2 => {
                    assert_eq!(state.arrow, if time >= f { Some(true) } else { None });
                    state.apply_arrow(scene, assets, item, false)?;
                }
                3 => {
                    assert_eq!(state.slot_two, (time == 15).then_some(model));
                    state.apply_slot(
                        scene,
                        assets,
                        SlotModel {
                            child: item,
                            model,
                            initially_equipped: false,
                            equipped: Some(Anchor::OffHand),
                            stowed: None,
                        },
                    )?;
                }
                _ => {
                    assert_eq!(state.slot_two, (time >= f).then_some(0));
                    state.apply_slot(
                        scene,
                        assets,
                        SlotModel {
                            child: item,
                            model,
                            initially_equipped: true,
                            equipped: Some(Anchor::OffHand),
                            stowed: None,
                        },
                    )?;
                }
            }
            frames.push(draw(scene, assets, camera)?);
        }
        assert!(frames[0] == frames[3]);
        assert!(frames[2] == frames[if kind == 3 { 0 } else { 1 }]);
        compare(&format!("c043-{kind}"), &frames[..2])?;
        if kind == 5 {
            let mut poses = Vec::new();
            for a in [
                Anchor::OffHand,
                Anchor::BackLeft,
                Anchor::BackRight,
                Anchor::HipLeft,
                Anchor::HipRight,
                Anchor::MainHand,
            ] {
                a.attach(scene, assets, item)?;
                poses.push(draw(scene, assets, camera)?);
            }
            compare("anchors", &poses)?;
            // Host policy: holster the left model when the slot is cleared.
            let right = scene.spawn(
                assets,
                EntitySpec {
                    parent: Some(id),
                    anchor_bone: Some(Anchor::MainHand.bone().into()),
                    ..Default::default()
                },
                PropAssets::load(game, packed(201, 1), false)?,
            )?;
            scene.set_visible(item, false)?;
            for (name, model) in [("shield-back", model), ("dual-back", packed(201, 1))] {
                let left = scene.spawn(
                    assets,
                    EntitySpec {
                        parent: Some(id),
                        ..Default::default()
                    },
                    PropAssets::load(game, model, false)?,
                )?;
                let mut pair = Vec::new();
                for time in [90, 91, 90] {
                    script.weapon_frame(2, time, None).apply_slot(
                        scene,
                        assets,
                        SlotModel {
                            child: left,
                            model,
                            initially_equipped: true,
                            equipped: Some(Anchor::OffHand),
                            stowed: Some(Anchor::BackLeft),
                        },
                    )?;
                    pair.push(draw(scene, assets, camera)?);
                }
                assert!(pair[0] == pair[2]);
                compare(name, &pair[..2])?;
                scene.remove_entity(left)?;
            }
            scene.remove_entity(right)?;
        }
        scene.remove_entity(item)?;
    }
    Ok(())
}

fn audio_samples(
    game: &mut SqPackResource,
    draw: &mut impl FnMut(&mut Scene, &Assets, Camera) -> Result<Vec<u8>>,
    scene: &mut Scene,
    assets: &Assets,
    id: InstanceId,
    p: &mut CutscenePlayer,
) -> Result<()> {
    use crate::{
        audio::mix::{Listener, Mix},
        scene::timeline::ActionPlayer,
    };
    for (name, key, actor, trigger, change) in [
        ("c068", 0x16771230e63393e9, 3, 21, 30),
        ("c093", 0xd6226f99b7539106, 2, 1, 50),
        ("c094", 0x171788b69cf3c089, 2, 2, 10),
    ] {
        let script = Script::parse(&entry("ffxiv/040000", key)?, 0, &[])?;
        let preview = serde_json::from_str(r#"{"units_per_second":30,"bindings":[]}"#)?;
        let (mut player, draw_assets) = ActionPlayer::load(vec![], preview, |_| unreachable!())?;
        player.set_actor_script(script, actor);
        scene.play_action(id, player, draw_assets)?;
        let mut frames = Vec::new();
        for t in [0, trigger, change, change + 1] {
            scene.seek_action(assets, id, t as f64 / 30.)?;
            let player = scene.action_mut(id).unwrap();
            let mut fired = Vec::new();
            player.visit_sounds(|e| fired.push(e.clone()));
            assert_eq!(fired.len(), usize::from(t == trigger));
            // Align the authored camera cut to the last two test frames.
            let shot = p
                .seek(if t <= change { 119. } else { 120. })?
                .camera
                .unwrap();
            let yaw = shot.rotation_degrees[1].to_radians();
            let camera = Camera {
                yaw,
                pitch: shot.rotation_degrees[0].to_radians().sin(),
                zoom: 3. + shot.fov_radians(),
                ..Default::default()
            };
            if let Some(event) = fired.first() {
                assert_eq!(event.frame, i64::from(trigger));
                let listener = Listener {
                    position: shot.position.into(),
                    forward: glam::Quat::from_rotation_y(yaw) * Vec3::NEG_Z,
                    up: Vec3::Y,
                };
                let spatial = listener.locate(Vec3::ZERO)?;

                let mix = Mix {
                    sample_rate: 48000,
                    frames: 48000,
                    seed: 1,
                    trigger: 0,
                    spatial,
                };
                let audio = event.mix(game, mix)?;
                assert_eq!((audio.channels, audio.samples_f32.len()), (2, 96000));
                let mut peak = [0f32; 2];
                for pair in audio.samples_f32.chunks_exact(2) {
                    for i in 0..2 {
                        assert!(pair[i].is_finite());
                        peak[i] = peak[i].max(pair[i].abs());
                    }
                }
                eprintln!(
                    "{name} {} frame {} peak {peak:?} pan {}",
                    event.path, event.frame, spatial.pan
                );
                assert!(peak.iter().all(|x| *x > 0.) && peak[0] != peak[1]);
            }
            if t == change {
                let rgba = player.script_frame(actor, 1).unwrap().rgba;
                assert_ne!(rgba, [1.; 4]);
                if name == "c094" {
                    assert_eq!(rgba[3], 0.);
                }
            }
            if t != trigger {
                frames.push(draw(scene, assets, camera)?);
            }
        }
        if name == "c094" {
            assert!(
                frames[1]
                    .chunks_exact(4)
                    .all(|pixel| pixel == &frames[1][..4])
            );
        }
        compare(name, &frames[..2])?;
        if name != "c094" {
            compare(&format!("{name}-cut"), &frames[1..])?;
        }
        scene.stop_action(id);
    }
    Ok(())
}
