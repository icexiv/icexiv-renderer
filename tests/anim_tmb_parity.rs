//! Retail pose, face, prop and timeline probes. Enable with gpu-tests and XIV_ALLOW_GPU_TESTS=1.
#![cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "../examples/support/snapshot_pixels.rs"]
mod snapshot_pixels;
#[path = "support/viewport.rs"]
mod viewport;
use anyhow::{Result, ensure};
use icexiv_data::tmb::{Timeline, TimelineLimits};
use icexiv_renderer::{
    animation::PapPose,
    assets::{
        Resource, SqPackResource, chara::assemble::CharacterCustomize, formats::tmb::decode_prop,
        loaders::DressedCharacterLoadRequest,
    },
    prelude::*,
    scene::{
        InstanceId,
        actor::ActorAssets,
        prop::PropAssets,
        timeline::{ActionPlayer, Link, Preview, clip_windows, prop_windows},
    },
};
use serde_json::{Value, json};
use viewport::Viewport;

fn retail(
    check: fn(
        &mut SqPackResource,
        &mut Viewport,
        InstanceId,
        &dyn Fn() -> Result<Vec<u8>>,
    ) -> Result<()>,
) -> Result<()> {
    if std::env::var("XIV_ALLOW_GPU_TESTS").as_deref() != Ok("1") {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || -> Result<()> {
            let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
            let inst = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::VULKAN,
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let adapter = pollster::block_on(inst.request_adapter(&Default::default()))?;
            eprintln!("{}", adapter.get_info().name);
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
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
            let mut p = Viewport {
                assets: Assets::new(),
                scene: Scene::new(),
                renderer: Renderer::new(device.clone(), queue.clone(), format, Default::default())?,
                target: &tex.create_view(&Default::default()),
                size: [256; 2],
            };
            let actor = ActorAssets::load(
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
            )?;
            let id = p.scene.spawn(&mut p.assets, EntitySpec::default(), actor)?;
            check(&mut game, &mut p, id, &|| {
                snapshot_pixels::read_pixels(&device, &queue, &tex, size)
            })
        })?
        .join()
        .expect("retail renderer thread panicked")
}

fn capture(name: &str, pixels: &[u8]) -> Result<()> {
    if let Some(dir) = std::env::var_os("TMB_CAPTURE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir)?;
        snapshot_pixels::save(&dir.join(format!("{name}.png")), 256, pixels)?;
    }
    Ok(())
}
fn difference(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
fn retail_idle_additive_and_body_blend_frames() -> Result<()> {
    retail(|game, p, id, pixels| {
        let sk = game.read("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb")?;
        let pap = game.read("chara/human/c0101/animation/a0001/bt_common/resident/idle.pap")?;
        let file = icexiv_data::pap::Pap::parse(&pap)?;
        let record = |name: &[u8]| file.records().position(|r| r.name == name).unwrap();
        let idle = record(b"cbnm_id0");
        let dmg = record(b"cbna_add_dmg_f");
        let mut base = PapPose::new(&sk, pap.clone(), idle)?;
        let mut full = PapPose::with_additive(&sk, pap.clone(), idle, pap.clone(), dmg, 1.)?;
        let names = p
            .assets
            .skeleton(p.scene.entity(id).unwrap().skeleton.unwrap())?
            .bone_names
            .clone();
        // Reference grip positions in model units for idle, damage and the 50% crossfade.
        for (frame, expected) in [
            (
                2,
                [
                    [-0.275707, 0.814801, 0.022904],
                    [-0.287540, 0.820960, 0.104208],
                    [-0.284572, 0.816937, 0.065560],
                ],
            ),
            (
                5,
                [
                    [-0.275660, 0.814965, 0.023842],
                    [-0.329824, 0.825246, 0.093991],
                    [-0.305661, 0.812445, 0.050966],
                ],
            ),
            (
                8,
                [
                    [-0.276090, 0.815134, 0.024580],
                    [-0.357173, 0.869131, -0.009094],
                    [-0.312765, 0.827437, 0.000824],
                ],
            ),
        ] {
            let t = f64::from(frame) / 30.;
            base.sample(t)?;
            full.sample(t)?;
            let mut states = Vec::new();
            for mode in ["idle", "additive", "blend"] {
                if mode == "blend" {
                    base.blend_current(&full, 0.5, None)?;
                }
                let pose = if mode == "additive" { &full } else { &base };
                let matrix = pose.bone_world(b"n_buki_r").unwrap();
                p.scene.set_actor_locals(
                    &p.assets,
                    id,
                    &pose.local_pose(names.iter().map(String::as_bytes))?,
                )?;
                p.draw(0.4, 0., 2.8, 0., false)?;
                let rgba = pixels()?;
                capture(&format!("pose-{frame}-{mode}"), &rgba)?;
                states.push((matrix, rgba));
            }
            for (a, b) in [(0, 1), (1, 2), (0, 2)] {
                ensure!(
                    !states[a].0.abs_diff_eq(states[b].0, 1e-4),
                    "bone did not move at frame {frame}"
                );
                ensure!(
                    difference(&states[a].1, &states[b].1) > 10,
                    "indistinguishable {a}/{b} at {frame}"
                );
            }
            for ((world, _), reference) in states.iter().zip(expected) {
                ensure!(
                    world
                        .w_axis
                        .truncate()
                        .abs_diff_eq(glam::Vec3::from(reference), 1e-4),
                    "unexpected grip at {frame}"
                );
            }
        }
        Ok(())
    })
}

#[test]
fn retail_prop_windows_hide_and_restore_meshes() -> Result<()> {
    retail(|game, p, id, pixels| {
        for (path, tag, lo, hi, model) in [
            (
                "chara/action/normal/decifer_start.tmb",
                *b"C198",
                10,
                34,
                1916,
            ),
            ("chara/action/rol_common/rol025.tmb", *b"C043", 1, 86, 694),
        ] {
            let raw = game.read(path)?;
            let timelines = Timeline::parse_sequence(&raw, TimelineLimits::default())?;
            let t = &timelines[0];
            let l = t
                .command_links(1 << 20, 1 << 20)?
                .into_iter()
                .find(|l| t.entries[l.command].tag == tag)
                .unwrap();
            let entry = t.entries[l.command];
            let prop = decode_prop(tag, entry.payload).unwrap();
            assert_eq!(prop.model, model);
            let actor = t.actor(l.actor)?;
            let track = t.track(l.track)?;
            let preview: Preview = serde_json::from_value(
                json!({"units_per_second":30,"bindings":[],"enabled_tracks":[[path,track.id]]}),
            )?;
            let chain = vec![Link {
                tmb: path.into(),
                actor: actor.id,
                track: track.id,
                actor_start: actor.start,
                track_start: track.start,
                command: prop.id,
                start: prop.start,
                duration: prop.duration,
                ability_delay: actor.ability_delay,
                conditions: track.conditions().map(|it| {
                    it.map(|c| [c.operation, c.value, c.float_value.to_bits()])
                        .collect()
                }),
            }];
            let window = prop_windows(vec![chain], &preview)?[0];
            assert_eq!(window, Some([lo as f64 / 30., hi as f64 / 30.]));
            let (action, draw) = ActionPlayer::load(vec![], preview, |_| unreachable!())?;
            p.scene.play_action(id, action, draw)?;
            let packed =
                u64::from(prop.variant) << 32 | u64::from(prop.body) << 16 | u64::from(prop.model);
            let bundle = PropAssets::load(game, packed, false)?;
            let child = p.scene.spawn(
                &mut p.assets,
                EntitySpec {
                    parent: Some(id),
                    window,
                    anchor_bone: Some("n_buki_r".into()),
                    ..Default::default()
                },
                bundle,
            )?;
            let mut states = Vec::new();
            for f in [lo - 1, lo, hi - 1, hi, lo] {
                p.scene.seek_action(&p.assets, id, f as f64 / 30.)?;
                assert_eq!(
                    p.scene.entity(child).unwrap().visible,
                    (lo..hi).contains(&f)
                );
                p.draw(0.4, 0., 2.8, 0., false)?;
                let rgba = pixels()?;
                capture(&format!("prop-{model}-{f}"), &rgba)?;
                states.push(rgba);
            }
            assert_eq!(states[0], states[3]);
            assert_eq!(states[1], states[2]);
            assert_eq!(states[1], states[4]);
            ensure!(
                difference(&states[0], &states[1]) > 8,
                "prop {model} invisible"
            );
            p.scene.remove_entity(child)?;
            p.scene.stop_action(id);
        }
        Ok(())
    })
}

#[test]
fn retail_stone_child_commands_and_clip_clock() -> Result<()> {
    retail(|game, p, id, pixels| {
        let m: Value = serde_json::from_str(include_str!("fixtures/tmb/stone.json"))?;
        let config: Preview = serde_json::from_str(include_str!("../examples/stone-preview.json"))?;
        let (windows, notes) = clip_windows(serde_json::from_value(m["clips"].clone())?, &config)?;
        assert!(notes.is_empty());
        assert_eq!(
            (windows[0].name.as_str(), windows[0].start, windows[0].end),
            ("cbbm_mgc_cnj_3b", 1. / 30., 46. / 30.)
        );
        let paths = [
            "chara/action/magic/cnj_white/stone.tmb",
            "chara/action/battle/magic_cnj_end.tmb",
            "chara/action/human_sp/c1801/human_sp001.tmb",
        ];
        for (path, expected) in paths.into_iter().zip([
            vec![(*b"C002", 11), (*b"C010", 12), (*b"C012", 13)],
            vec![(*b"C012", 5), (*b"C012", 6)],
            vec![(*b"C009", 12)],
        ]) {
            let bytes = game.read(path)?;
            let timelines = Timeline::parse_sequence(&bytes, TimelineLimits::default())?;
            let t = &timelines[0];
            let mut found = vec![];
            for l in t.command_links(1 << 20, 1 << 20)? {
                let e = t.entries[l.command];
                if expected.iter().any(|(tag, _)| tag == &e.tag) {
                    let r = t.command_resource(l.command)?.unwrap();
                    found.push((e.tag, r.id));
                    if e.tag == *b"C009" {
                        assert_eq!((r.name, r.duration), (b"cbbm_sp01".as_slice(), 60));
                    }
                }
            }
            assert_eq!(found, expected);
        }
        let mut events = m["effects"].as_array().unwrap().clone();
        events.truncate(2); // isolate both child hands from the parent's independently placed hit effect
        let (player, draw) =
            ActionPlayer::load(serde_json::from_value(json!(events))?, config, |path| {
                Ok(game.read(path)?)
            })?;
        p.scene.play_action(id, player, draw)?;
        let sk = game.read("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb")?;
        let pap = game.read("chara/human/c0101/animation/a0001/bt_common/resident/action.pap")?;
        let clip = windows.into_iter().next().unwrap();
        let mut pose = PapPose::named(&sk, pap, clip.name.as_bytes())?;
        let names = p
            .assets
            .skeleton(p.scene.entity(id).unwrap().skeleton.unwrap())?
            .bone_names
            .clone();
        p.scene.set_action_pose_sampler(id, move |t| {
            pose.sample((t - clip.start).clamp(0., clip.end - clip.start))
                .unwrap();
            Ok(pose.local_pose(names.iter().map(String::as_bytes)).unwrap())
        })?;
        let mut states = Vec::new();
        let mut bodies = Vec::new();
        for (index, f) in [1, 2, 12, 32, 12].into_iter().enumerate() {
            // Only a whole-scene reset owns the shared AVFX RNG.
            if index == 4 {
                p.scene.reset();
            }
            p.scene.seek_action(&p.assets, id, f as f64 / 30.)?;
            let active = p
                .scene
                .action(id)
                .unwrap()
                .active_occurrences()
                .collect::<Vec<_>>();
            assert_eq!(
                active,
                if (2..32).contains(&f) {
                    vec![0, 1]
                } else {
                    vec![]
                }
            );
            p.draw(0.4, 0., 2.8, 0., false)?;
            bodies.push(pixels()?);
            p.draw(0.4, 0., 2.8, 0., true)?;
            let rgba = pixels()?;
            capture(&format!("stone-{f}"), &rgba)?;
            states.push(rgba);
        }
        ensure!(
            states[0] == bodies[0] && states[3] == bodies[3],
            "child rendered outside its window"
        );
        ensure!(
            difference(&states[2], &bodies[2]) > 8,
            "child effects invisible"
        );
        ensure!(
            difference(&bodies[0], &bodies[2]) > 8,
            "body PAP never moved"
        );
        capture("stone-12-body", &bodies[2])?;
        ensure!(
            states[2] == states[4],
            "scene replay changed the child draw"
        );
        ensure!(difference(&states[0], &states[2]) > 8);
        Ok(())
    })
}

#[test]
fn retail_lipstick_line_priority_and_release_frames() -> Result<()> {
    use icexiv_renderer::assets::SyncResource;
    use icexiv_renderer::scene::actor::face::{FaceClip, FaceLayer};
    retail(|game, p, id, pixels| {
        let src = SyncResource::new(game.clone());
        let mut controls = Vec::new();
        for (lip, reverse) in [(false, false), (true, false), (true, true)] {
            let mut clips: Vec<FaceClip> =
                serde_json::from_str(include_str!("fixtures/face/lipstick.json"))?;
            if !lip {
                clips.retain(|c| !c.clip.name.starts_with("cfxl_"));
            }
            if reverse {
                clips.reverse();
            }
            let preview: Preview =
                serde_json::from_value(json!({"units_per_second":30,"bindings":[]}))?;
            let layer = pollster::block_on(FaceLayer::load(
                p.scene.entity(id).unwrap(),
                clips,
                &preview,
                &src,
            ))?;
            let (act, draw) = ActionPlayer::load(vec![], preview, |_| unreachable!())?;
            p.scene.play_action(id, act, draw)?;
            p.scene.set_action_face_layer(id, layer)?;
            let mut frames = Vec::new();
            for f in [151, 152, 155, 158, 160, 161, 152] {
                p.scene.seek_action(&p.assets, id, f as f64 / 30.)?;
                p.renderer.render(
                    p.target,
                    &p.scene,
                    &p.assets,
                    RenderFrame {
                        camera: Camera {
                            zoom: 1.15,
                            pan: [0.075, 0.60],
                            ..Default::default()
                        },
                        viewport: p.size,
                        options: Default::default(),
                    },
                )?;
                let rgba = pixels()?;
                if !reverse {
                    let mode = if lip { "lipstick" } else { "expression" };
                    capture(&format!("{mode}-{f}"), &rgba)?;
                }
                frames.push(rgba);
            }
            ensure!(frames[1] == frames[6], "face rewind");
            controls.push(frames);
        }
        for (i, f) in [151, 152, 155, 158, 160, 161].into_iter().enumerate() {
            ensure!(
                controls[1][i] == controls[2][i],
                "import order changed face at {f}"
            );
            let changed = difference(&controls[0][i], &controls[1][i]);
            ensure!(
                (changed > 0) == (f > 151 && f < 161),
                "mouth affected {changed} pixels at {f}"
            );
        }
        Ok(())
    })
}

#[test]
fn retail_facing_progress_turns_host_actor() -> Result<()> {
    retail(|game, p, id, pixels| {
        let bytes = game.read("chara/action/mon_sp/m0403/mon_sp048.tmb")?;
        let t = &Timeline::parse_sequence(&bytes, TimelineLimits::default())?[0];
        let c = t.entries.iter().find(|e| e.tag == *b"C178").unwrap();
        use icexiv_renderer::assets::formats::tmb::{Operation, decode_command};
        let cue = decode_command(c.tag, c.payload).unwrap().unwrap();
        assert_eq!(
            (cue.id, cue.duration, cue.operation),
            (
                22,
                15,
                Operation::FacingProgress {
                    curve_id: 25,
                    parameters: [0; 3]
                }
            )
        );
        let command: Value = serde_json::from_str(include_str!("fixtures/tmb/facing.json"))?;
        let preview = serde_json::from_value(
            json!({"units_per_second":30,"bindings":[],"visualCommands":[command]}),
        )?;
        let (player, _) = ActionPlayer::load(vec![], preview, |_| unreachable!())?;
        let mut states = Vec::new();
        for frame in [5, 9, 13, 9] {
            let yaw = player.facing_radians(frame as f64 / 30., 0., 1.5).unwrap();
            p.scene
                .set_transform(id, glam::Mat4::from_rotation_y(yaw))?;
            p.draw(0., 0., 2.8, 0., false)?;
            let rgba = pixels()?;
            capture(&format!("facing-{frame}"), &rgba)?;
            states.push(rgba);
        }
        ensure!(
            states[1] == states[3]
                && difference(&states[0], &states[1]) > 100
                && difference(&states[1], &states[2]) > 100
        );
        Ok(())
    })
}
