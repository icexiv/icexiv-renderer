use super::*;
use crate::assets::resource::{Resource, SqPackResource};
use crate::render::test_support;
use crate::scene::timeline::{ActionPlayer, BindTarget, Event, Link, Preview};
use crate::scene::{EntitySpec, prop::PropAssets};
use anyhow::{Context, Result, ensure};
use icexiv_data::tmb::{Timeline, TimelineLimits};
use serde_json::json;

fn command(game: &mut SqPackResource, path: &str, id: u16) -> Result<Event> {
    let bytes = game.read(path)?;
    let sequence = Timeline::parse_sequence(&bytes, TimelineLimits::default())?;
    let timeline = &sequence[0];
    for link in timeline.command_links(4 << 20, 1_000_000)? {
        let Some(effect) = timeline.effect_command(link.command)? else {
            continue;
        };
        if effect.resource.id != id {
            continue;
        }
        let actor = timeline.actor(link.actor)?;
        let track = timeline.track(link.track)?;
        return Ok(Event {
            chain: vec![Link {
                tmb: path.to_owned(),
                actor: actor.id,
                track: track.id,
                command: id,
                actor_start: actor.start,
                track_start: track.start,
                start: effect.resource.start,
                duration: effect.resource.duration,
                ability_delay: actor.ability_delay,
                conditions: track.conditions().map(|c| {
                    c.map(|v| [v.operation, v.value, v.float_value.to_bits()])
                        .collect()
                }),
            }],
            avfx: std::str::from_utf8(effect.resource.name)?.to_owned(),
            targets: effect.targets.map(|b| BindTarget {
                origin: b.origin,
                kind: b.kind,
                id: b.id,
            }),
            scale: effect.scale,
            rotation_radians: effect.rotation_radians,
            position: effect.position,
            color: effect.color,
            visibility: effect.visibility,
        });
    }
    anyhow::bail!("missing C012 {id} in {path}")
}

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn retail_c012_surface_materials_on_the_authored_monster() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    let mut matched = 0;
    let mut visible = 0;
    for &(model, name, id) in &[
        (46, "mon_sp010", 8),
        (110, "mon_sp024", 10),
        (236, "hide/mon_sp002", 9),
        (296, "show/mon_sp002", 9),
        (459, "hide/mon_sp003", 9),
        (889, "show/mon_sp001", 14),
        (889, "show/mon_sp001", 16),
        (934, "mon_sp003", 9),
        (934, "mon_sp020", 8),
        (934, "mon_sp026", 8),
        (934, "mon_sp028", 11),
        (969, "mon_sp004", 14),
        (969, "show/mon_sp001", 17),
        (972, "show/mon_sp001", 18),
        (973, "mon_sp015", 10),
        (973, "show/mon_sp001", 9),
        (979, "hide/mon_sp002", 11),
        (981, "mon_sp016", 14),
    ] {
        let path = format!("chara/action/mon_sp/m{model:04}/{name}.tmb");
        let event = command(&mut game, &path, id)?;
        let asset = event.avfx.clone();
        let link = &event.chain[0];
        let start =
            (i32::from(link.actor_start) + i32::from(link.track_start) + i32::from(link.start))
                .max(0);
        let end = start + link.duration.max(1);
        let hosts = event
            .targets
            .map(|b| json!({"origin":b.origin,"kind":b.kind,"id":b.id}));
        let preview: Preview = serde_json::from_value(json!({
            "units_per_second":30,"enabled_tracks":[[path,link.track]],
            "bindings":hosts.iter().map(|host| json!({"target":host,"position":[0,0,0]})).collect::<Vec<_>>(),
        }))?;
        scene.clear()?;
        let spec: crate::scene::standalone::StandaloneSpec = serde_json::from_value(
            json!({"kind":"chara","modelId":model,"baseId":1,"variantId":1}),
        )?;
        let bundle = spec
            .load(&mut game, None)
            .with_context(|| format!("load m{model:04}"))?;
        scene
            .scene
            .spawn(&mut scene.assets, EntitySpec::default(), bundle)
            .with_context(|| format!("load m{model:04}"))?;
        scene.scene.set_resident_enabled(scene.owner(), false)?;
        let caster_targets = event.targets;
        let (player, assets) = ActionPlayer::load(vec![event], preview, |p| Ok(game.read(p)?))?;
        ensure!(
            assets.textures.iter().all(Option::is_some),
            "missing texture in {asset}"
        );
        scene.scene.play_action(scene.owner(), player, assets)?;
        for target in caster_targets.into_iter().filter(|t| t.origin == 1) {
            scene
                .scene
                .bind_action_endpoint(scene.owner(), target, scene.owner(), None)?;
        }
        let mut paths = std::collections::BTreeSet::new();
        let mut peak = [0, 0];
        let mut difference = 0;
        for tick in (0..=(end.min(start + 180) + 4)).step_by(2) {
            scene.draw(&view, 3.2, if tick == 0 { 0. } else { 2. / 30. })?;
            let batch = scene.batch();
            let a = batch.active_auras().count();
            let d = batch.active_dissolves().count();
            peak = [peak[0].max(a), peak[1].max(d)];
            paths.extend(batch.active_auras().map(|r| r.target_model_path.clone()));
            paths.extend(
                batch
                    .active_dissolves()
                    .map(|r| r.target_model_path.clone()),
            );
            if difference > 0 {
                break;
            }
            if a + d == 0 || difference > 0 || tick % 4 != 0 {
                continue;
            }
            let on = test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
            let batch = scene.batch_mut();
            let aura = std::mem::take(&mut batch.aura_resources[0]);
            let dissolve = std::mem::take(&mut batch.dissolve_resources[0]);
            scene.draw(&view, 3.2, 0.)?;
            let off = test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
            difference = on
                .chunks_exact(4)
                .zip(off.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            let batch = scene.batch_mut();
            batch.aura_resources[0] = aura;
            batch.dissolve_resources[0] = dissolve;
        }
        let notes: Vec<_> = scene
            .notes()
            .into_iter()
            .filter(|s| {
                s.contains("surface")
                    || s.contains("Dissolve")
                    || s.contains("ModelSkin")
                    || s.contains("fallback")
            })
            .collect();
        eprintln!(
            "surface {asset} m{model:04} slots={peak:?} pixels={difference} {paths:?} {notes:?}"
        );
        matched += usize::from(!paths.is_empty());
        visible += usize::from(difference > 0);
    }
    eprintln!("retail matches {matched}, visible {visible}");
    assert_eq!(matched, 18);
    assert!(visible >= 16);
    Ok(())
}

struct Fixture {
    assets: Assets,
    scene: Scene,
    renderer: Renderer,
}

impl Fixture {
    fn owner(&self) -> InstanceId {
        self.scene.entities()[0].id
    }
    fn batch(&self) -> &crate::render::action::ActionGpuBatch {
        &self.renderer.action_batches[&self.owner()].2
    }
    fn batch_mut(&mut self) -> &mut crate::render::action::ActionGpuBatch {
        let owner = self.owner();
        &mut self.renderer.action_batches.get_mut(&owner).unwrap().2
    }
    fn notes(&self) -> Vec<String> {
        let mut notes: Vec<_> = self
            .scene
            .diagnostics()
            .iter()
            .map(|event| event.message.clone())
            .collect();
        if let Some(action) = self.scene.action(self.owner()) {
            notes.extend(action.diagnostics.iter().cloned());
        }
        notes.extend(
            self.renderer
                .diagnostics()
                .map(|event| event.message.clone()),
        );
        notes
    }
    fn draw(&mut self, view: &wgpu::TextureView, zoom: f32, delta: f64) -> Result<()> {
        let frame = RenderFrame {
            viewport: [96; 2],
            camera: Camera {
                yaw: 0.,
                pitch: 0.2,
                zoom,
                ..Default::default()
            },
            ..Default::default()
        };
        self.renderer
            .step_and_render(view, &mut self.scene, &self.assets, frame, delta)?;
        Ok(())
    }
    fn clear(&mut self) -> Result<()> {
        self.scene = Scene::new();
        self.assets.clear();
        self.renderer.clear_asset_cache();
        self.renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(())
    }
}

fn scene_target() -> Result<(Fixture, wgpu::Texture)> {
    test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    eprintln!("retail GPU adapter: {:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        required_features: adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC,
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let texture = test_support::create_target_texture(&device, 96, 96, format);
    let scene = Fixture {
        assets: Assets::new(),
        scene: Scene::new(),
        renderer: Renderer::new(device, queue, format, Default::default())?,
    };
    Ok((scene, texture))
}

fn character(game: &mut SqPackResource, scene: &mut Fixture, race: u8, tribe: u8) -> Result<()> {
    let request = crate::assets::DressedCharacterLoadRequest::new(
        crate::assets::CharacterCustomize {
            race,
            tribe,
            gender: 0,
            age: 1,
            height: 50,
            head: 1,
            hair: 1,
            ..Default::default()
        },
        "actor",
    );
    let actor = crate::scene::actor::ActorAssets::load(game, &request)?;
    let id = scene
        .scene
        .spawn(&mut scene.assets, EntitySpec::default(), actor)?;
    scene.scene.set_resident_enabled(id, false)?;
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn retail_dragoon_c198_and_human_main_hand_use_their_respective_surface_slots() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    for (path, id, is_prop) in [
        ("chara/action/ability/2sp_dragoon/abl026.tmb", 21, true),
        ("chara/action/human_sp/c0501/human_sp024.tmb", 13, false),
    ] {
        scene.clear()?;
        character(
            &mut game,
            &mut scene,
            if is_prop { 1 } else { 2 },
            if is_prop { 1 } else { 3 },
        )?;
        let event = command(&mut game, path, id)?;
        let link = &event.chain[0];
        let targets = event
            .targets
            .map(|t| json!({"origin":t.origin,"kind":t.kind,"id":t.id}));
        let preview = serde_json::from_value(json!({
            "units_per_second":30,"enabled_tracks":[[path,link.track]],
            "bindings":targets.iter().map(|t| json!({"target":t,"position":[0,0,0]})).collect::<Vec<_>>()
        }))?;
        let (packed, child, model_id) = if is_prop {
            let raw = game.read(path)?;
            let sequence = Timeline::parse_sequence(&raw, TimelineLimits::default())?;
            let t = &sequence[0];
            let prop_link = t
                .command_links(4 << 20, 1_000_000)?
                .into_iter()
                .find(|l| t.entries[l.command].tag == *b"C198")
                .context("C198")?;
            let p = t.entries[prop_link.command].payload;
            let origin = i32::from(t.actor(prop_link.actor)?.start)
                + i32::from(t.track(prop_link.track)?.start);
            let slot = p[20];
            let packed = u64::from_le_bytes(p[24..32].try_into()?);
            assert_eq!(slot, 0);
            assert_eq!(packed, 1934 | (1 << 16) | (1 << 32));
            let start = i16::from_le_bytes(p[2..4].try_into()?);
            let duration = i32::from_le_bytes(p[4..8].try_into()?);
            assert_eq!((start, duration), (18, 62));
            let window = [
                f64::from(origin + i32::from(start)) / 30.,
                f64::from(origin + i32::from(start) + duration) / 30.,
            ];
            (
                packed,
                EntitySpec {
                    parent: Some(scene.owner()),
                    anchor_bone: Some("n_buki_r".into()),
                    summon_id: Some(slot),
                    window: Some(window),
                    ..Default::default()
                },
                1934,
            )
        } else {
            // This humanoid TMB chooses the main hand but does not specify an equipped model.
            (
                17180398476u64,
                EntitySpec {
                    parent: Some(scene.owner()),
                    anchor_bone: Some("n_buki_r".into()),
                    ..Default::default()
                },
                5004,
            )
        };
        let weapon = scene.scene.spawn(
            &mut scene.assets,
            child,
            PropAssets::load(&mut game, packed, true)?,
        )?;
        scene.scene.set_resident_enabled(weapon, false)?;
        let (program, draw) = ActionPlayer::load(vec![event], preview, |p| Ok(game.read(p)?))?;
        scene.scene.play_action(scene.owner(), program, draw)?;
        let mut observed = false;
        for tick in 0..200 {
            scene.draw(&view, 3.2, if tick == 0 { 0. } else { 1. / 30. })?;
            let batch = scene.batch();
            let paths: Vec<_> = if is_prop {
                batch
                    .active_dissolves()
                    .map(|x| x.target_model_path.as_str())
                    .collect()
            } else {
                batch
                    .active_auras()
                    .map(|x| x.target_model_path.as_str())
                    .collect()
            };
            if paths.is_empty() {
                continue;
            }
            ensure!(
                paths
                    .iter()
                    .all(|s| s.contains(&format!("/w{model_id:04}/"))),
                "{path}: {paths:?}"
            );
            eprintln!("{path} C012 {id} tick {tick} surfaces {paths:?}");
            observed = true;
            break;
        }
        ensure!(observed, "{path}: {:?}", scene.notes());
    }
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn retail_dragoon_dissolve_tracks_replaced_and_absent_summon_slots() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    character(&mut game, &mut scene, 1, 1)?;
    let path = "chara/action/ability/2sp_dragoon/abl026.tmb";
    let event = command(&mut game, path, 21)?;
    let preview = serde_json::from_value(json!({
        "units_per_second": 30,
        "enabled_tracks": [[path, event.chain[0].track]],
        "bindings": event.targets.map(|b| json!({"target": {"origin": b.origin, "kind": b.kind, "id": b.id}, "position": [0,0,0]}))
    }))?;
    let original = 1934 | (1 << 16) | (1 << 32);
    for (id, slot, packed, first, end) in [
        ("one", 0, original, 50, 58),
        ("two", 0, 17180398476, 60, 68),
        ("other-slot", 1, original, 40, 75),
    ] {
        let spec = EntitySpec {
            name: Some(id.into()),
            parent: Some(scene.owner()),
            anchor_bone: Some("n_buki_r".into()),
            summon_id: Some(slot),
            window: Some([f64::from(first) / 30., f64::from(end) / 30.]),
            ..Default::default()
        };
        let weapon = scene.scene.spawn(
            &mut scene.assets,
            spec,
            PropAssets::load(&mut game, packed, true)?,
        )?;
        scene.scene.set_resident_enabled(weapon, false)?;
    }
    let (program, draw) = ActionPlayer::load(vec![event], preview, |p| Ok(game.read(p)?))?;
    scene.scene.play_action(scene.owner(), program, draw)?;
    let mut seen = [0; 2];
    for tick in 0..75 {
        scene.draw(&view, 3.2, if tick == 0 { 0. } else { 1. / 30. })?;
        let batch = scene.batch();
        let paths: Vec<_> = batch
            .active_dissolves()
            .map(|r| &r.target_model_path)
            .collect();
        let expected = match tick {
            50..58 => Some((0, "/w1934/")),
            60..68 => Some((1, "/w5004/")),
            _ => None,
        };
        match expected {
            Some((i, name)) => {
                ensure!(
                    paths.iter().all(|p| p.contains(name)),
                    "frame {tick}: {paths:?}"
                );
                seen[i] += usize::from(!paths.is_empty());
            }
            None => ensure!(paths.is_empty(), "frame {tick}: unexpected {paths:?}"),
        }
    }
    ensure!(seen == [8, 8], "registered frames {seen:?}");
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum BlurControl {
    Authored,
    ClearFlags,
    NoEffector,
}

fn replace_field(data: &mut [u8], tag: [u8; 4], old: i32, new: i32) -> Result<()> {
    let field = [tag, 4i32.to_le_bytes(), old.to_le_bytes()].concat();
    let offsets: Vec<_> = data
        .windows(field.len())
        .enumerate()
        .filter_map(|(i, x)| (x == field).then_some(i + 8))
        .collect();
    ensure!(
        offsets.len() == 1,
        "expected one {tag:?}={old}, found {offsets:?}"
    );
    let i = offsets[0];
    data[i..i + 4].copy_from_slice(&new.to_le_bytes());
    Ok(())
}

fn radial_action_frames(
    game: &mut SqPackResource,
    tmb: &str,
    command_id: u16,
    model: Option<u16>,
    control: BlurControl,
) -> Result<Vec<Vec<u8>>> {
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    if let Some(model) = model {
        let spec: crate::scene::standalone::StandaloneSpec = serde_json::from_value(
            json!({"kind":"chara","modelId":model,"baseId":1,"variantId":1}),
        )?;
        scene
            .scene
            .spawn(&mut scene.assets, EntitySpec::default(), spec.load(game, None)?)?;
        scene.scene.set_resident_enabled(scene.owner(), false)?;
    } else {
        character(game, &mut scene, 1, 2)?;
    }
    let event = command(game, tmb, command_id)?;
    let link = &event.chain[0];
    let start = i32::from(link.actor_start) + i32::from(link.track_start) + i32::from(link.start);
    let hosts = event
        .targets
        .map(|b| json!({"origin": b.origin, "kind": b.kind, "id": b.id}));
    let caster_targets = event.targets;
    let preview = serde_json::from_value(json!({
        "units_per_second":30, "enabled_tracks":[[tmb, link.track]],
        "bindings": hosts.map(|t| json!({"target":t, "position":[0,0,0]}))
    }))?;
    let path = event.avfx.clone();
    let (player, assets) = ActionPlayer::load(vec![event], preview, |p| {
        let mut data = game.read(p)?;
        if p == path {
            match control {
                BlurControl::Authored => {}
                BlurControl::ClearFlags => {
                    replace_field(&mut data, *b"VOAb", 1, 0)?;
                    replace_field(&mut data, *b"mGAb", 1, 0)?;
                }
                BlurControl::NoEffector => replace_field(&mut data, *b"oNfE", 0, -1)?,
            }
        }
        Ok(data)
    })?;
    ensure!(
        assets.textures.iter().all(Option::is_some),
        "missing {path} texture"
    );
    scene.scene.play_action(scene.owner(), player, assets)?;
    for target in caster_targets.into_iter().filter(|t| t.origin == 1) {
        scene
            .scene
            .bind_action_endpoint(scene.owner(), target, scene.owner(), None)?;
    }
    let mut output = Vec::new();
    let mut params = Vec::new();
    let zoom = 2.0;
    scene.draw(&view, zoom, 0.)?;
    scene
        .scene
        .seek_action(&scene.assets, scene.owner(), f64::from(start - 1) / 30.)?;
    for _ in start..=(start + 10) {
        scene.draw(&view, zoom, 1. / 30.)?;
        let batches = &scene.batch().batch;
        for (_, _, e) in &batches.as_ref().unwrap().scene_effects {
            if let crate::assets::VfxSceneEffectKind::RadialBlur {
                length,
                strength,
                mask,
            } = e.kind
            {
                ensure!(
                    mask.gradation == 1. && mask.inner_radius == 0.09 && mask.outer_radius == 2.
                );
                ensure!(e.fade_distances == Some([35., 50.]));
                params.push([length, strength]);
            }
        }
        output.push(test_support::read_texture_rgba(
            &scene.renderer.context,
            &texture,
            96,
            96,
        )?);
    }
    let notes = scene.notes();
    ensure!(
        !notes
            .iter()
            .any(|n| n.contains("staged playback") || n.contains("probe excludes")),
        "{path}: {notes:?}"
    );
    if matches!(control, BlurControl::NoEffector) {
        ensure!(params.is_empty(), "unexpected radial packet");
    } else {
        eprintln!("{tmb} {control:?}: {params:?}");
        // Age two in the original callback. The AVFX key data is the same for both actions.
        ensure!(
            params
                .iter()
                .any(|v| (v[0] - 0.36666664).abs() < 1e-5 && (v[1] - 0.23333333).abs() < 1e-5),
            "{path}: {params:?}"
        );
    }
    Ok(output)
}

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn retail_radial_blur_uses_the_same_scene_filter_for_both_routing_flags() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    for (tmb, id, model) in [
        ("chara/action/mon_sp/m0327/mon_sp020.tmb", 6, Some(327)),
        ("chara/action/human_sp/c0301/human_sp015.tmb", 10, None),
    ] {
        let original = radial_action_frames(&mut game, tmb, id, model, BlurControl::Authored)?;
        let flags = radial_action_frames(&mut game, tmb, id, model, BlurControl::ClearFlags)?;
        let disabled = radial_action_frames(&mut game, tmb, id, model, BlurControl::NoEffector)?;
        ensure!(original == flags, "{tmb}: flags changed the output");
        let differences = original
            .iter()
            .zip(disabled)
            .map(|(a, b)| {
                a.chunks_exact(4)
                    .zip(b.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count()
            })
            .collect::<Vec<_>>();
        eprintln!("{tmb}: {differences:?}");
        ensure!(
            differences.iter().filter(|&&n| n > 0).count() >= 2,
            "{tmb} radial filter produced no visible contribution"
        );
    }
    Ok(())
}

fn play_original_c012(
    scene: &mut Fixture,
    game: &mut SqPackResource,
    tmb: &str,
    id: u16,
) -> Result<(String, i32, i32)> {
    let event = command(game, tmb, id)?;
    let path = event.avfx.clone();
    let link = &event.chain[0];
    let start = i32::from(link.actor_start) + i32::from(link.track_start) + i32::from(link.start);
    let duration = link.duration;
    let hosts = event
        .targets
        .map(|b| json!({"origin":b.origin,"kind":b.kind,"id":b.id}));
    let caster_targets = event.targets;
    let preview = serde_json::from_value(json!({
        "units_per_second":30, "enabled_tracks":[[tmb,link.track]],
        "bindings":hosts.map(|target| json!({"target":target,"position":[0,0,0]}))
    }))?;
    let (player, assets) = ActionPlayer::load(vec![event], preview, |p| Ok(game.read(p)?))?;
    ensure!(
        assets.textures.iter().all(Option::is_some),
        "missing texture in {path}"
    );
    scene.scene.play_action(scene.owner(), player, assets)?;
    for target in caster_targets.into_iter().filter(|t| t.origin == 1) {
        scene
            .scene
            .bind_action_endpoint(scene.owner(), target, scene.owner(), None)?;
    }
    Ok((path, start, duration))
}

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn retail_c012_zero_radius_cylinders_keep_descendant_vr_playing() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    for (tmb, id, model) in [
        ("chara/action/mon_sp/m0528/mon_sp018.tmb", 8, Some(528)),
        ("chara/action/mon_sp/m0982/mon_sp006.tmb", 10, Some(982)),
        ("chara/action/mon_sp/m0982/mon_sp005.tmb", 10, Some(982)),
        ("chara/action/mon_sp/m0058/mon_sp061.tmb", 10, Some(58)),
        ("chara/action/human_sp/c0101/human_sp172.tmb", 9, None),
    ] {
        scene.clear()?;
        if let Some(model) = model {
            let spec: crate::scene::standalone::StandaloneSpec = serde_json::from_value(
                json!({"kind":"chara","modelId":model,"baseId":1,"variantId":1}),
            )?;
            scene.scene.spawn(
                &mut scene.assets,
                EntitySpec::default(),
                spec.load(&mut game, None)?,
            )?;
            scene.scene.set_resident_enabled(scene.owner(), false)?;
        } else {
            character(&mut game, &mut scene, 1, 1)?;
        }
        scene.draw(&view, 3.2, 0.)?;
        let background =
            test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
        let (path, start, _) = play_original_c012(&mut scene, &mut game, tmb, id)?;
        scene
            .scene
            .seek_action(&scene.assets, scene.owner(), f64::from(start - 1) / 30.)?;
        let mut peak = [0, 0];
        let mut changed_pixels = 0;
        for frame in 0..=30 {
            scene.draw(&view, 3.2, 1. / 30.)?;
            let (quads, meshes) = scene.scene.action(scene.owner()).unwrap().sample();
            ensure!(
                quads
                    .iter()
                    .map(|q| q.position)
                    .chain(meshes.iter().map(|m| m.position))
                    .flatten()
                    .all(f32::is_finite),
                "{path} at frame {frame}"
            );
            peak = [peak[0].max(quads.len()), peak[1].max(meshes.len())];
            if frame % 5 == 0 {
                let pixels =
                    test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
                changed_pixels = changed_pixels.max(
                    pixels
                        .chunks_exact(4)
                        .zip(background.chunks_exact(4))
                        .filter(|(a, b)| a != b)
                        .count(),
                );
            }
        }
        let notes = scene.notes();
        ensure!(
            !notes
                .iter()
                .any(|n| n.contains("staged") || n.contains("probe excludes")),
            "{path}: {notes:?}"
        );
        eprintln!("{path} peak quads/meshes {peak:?}, max changed pixels {changed_pixels}");
        ensure!(peak[0] > 0 && peak[1] > 0 && changed_pixels > 0, "{path}");
    }
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn retail_c012_m0101_shows_early_geometry_before_missing_smpl_inputs() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    for (tmb, id) in [
        ("chara/action/mon_sp/m0101/mon_sp001.tmb", 12),
        ("chara/action/mon_sp/m0101/mon_sp002.tmb", 8),
        ("chara/action/mon_sp/m0101/mon_sp003.tmb", 9),
    ] {
        scene.clear()?;
        let spec: crate::scene::standalone::StandaloneSpec = serde_json::from_value(
            json!({"kind":"chara","modelId":101,"baseId":1,"variantId":1}),
        )?;
        scene.scene.spawn(
            &mut scene.assets,
            EntitySpec::default(),
            spec.load(&mut game, None)?,
        )?;
        scene.scene.set_resident_enabled(scene.owner(), false)?;
        scene.draw(&view, 3.2, 0.)?;
        let background =
            test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
        let (path, start, duration) = play_original_c012(&mut scene, &mut game, tmb, id)?;
        scene.draw(&view, 3.2, 0.)?;
        let mut changed = 0;
        let mut peaks = [0, 0];
        for age in [5, 10, 15, 20, 25] {
            scene
                .scene
                .seek_action(&scene.assets, scene.owner(), f64::from(start + age) / 30.)?;
            scene.draw(&view, 3.2, 0.)?;
            let (quads, meshes) = scene.scene.action(scene.owner()).unwrap().sample();
            peaks = [peaks[0].max(quads.len()), peaks[1].max(meshes.len())];
            ensure!(
                quads
                    .iter()
                    .map(|q| q.position)
                    .chain(meshes.iter().map(|m| m.position))
                    .flatten()
                    .all(f32::is_finite),
                "nonfinite geometry in {path}"
            );
            let pixels =
                test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
            changed = changed.max(
                pixels
                    .chunks_exact(4)
                    .zip(background.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count(),
            );
        }
        let gap = |n: &String| n.contains("retained slot") && n.contains("at instance");
        ensure!(
            !scene.notes().iter().any(gap),
            "premature slot diagnostic in {path}"
        );
        ensure!(
            peaks[0] > 0 && peaks[1] > 0 && changed > 0,
            "{path}: {peaks:?}, {changed}"
        );
        scene.scene.seek_action(
            &scene.assets,
            scene.owner(),
            f64::from(start + duration + 150) / 30.,
        )?;
        let final_notes = scene.notes();
        let missing = final_notes.iter().filter(|n| gap(n)).collect::<Vec<_>>();
        if id == 12 {
            ensure!(
                missing.len() == 1
                    && missing[0].contains("Ptcl[7]")
                    && missing[0].contains("at instance 71"),
                "{tmb}: {final_notes:?}"
            );
        } else {
            ensure!(missing.is_empty(), "{tmb}: {final_notes:?}");
        }
        eprintln!(
            "{path} duration={duration} peak={peaks:?} changed={changed} final gaps={missing:?}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires the retail SqPack installation and a GPU"]
fn retail_cutscene_c049_on_authored_monsters_and_demihumans() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    for (exp, family, stem, command) in [
        (5, "cntxbm", "cntxbm00530", 45),
        (5, "cntxbm", "cntxbm00330", 39),
        (5, "chrhdb", "chrhdb95240", 116),
        (5, "qstarc", "qstarc02060", 248),
        (5, "kingml", "kingml10420", 114),
        (4, "wksqst", "wksqst00240", 110),
    ] {
        let path = format!("cut/ex{exp}/{family}/{stem}/{stem}.cutb");
        let effects = crate::scene::cutscene::effects(&game.read(&path)?)?;
        let effect = effects
            .iter()
            .find(|e| e.command == command && e.asset.contains(&format!("vfx/cut/{family}/")))
            .context("missing C049")?;
        ensure!(effect.target.is_none() && effect.bind_points == [-1, -1]);
        let npc = effect
            .owner
            .npc_model(&mut game)?
            .context("no authored NPC")?;
        let model = npc
            .model
            .packed_model()
            .context("no renderable fixed model")?;
        if stem == "cntxbm00530" {
            assert_eq!(
                npc.head_and_body,
                [u32::from(model.base_id) | (u32::from(model.variant_id) << 16); 2]
            );
        }

        scene.clear()?;
        let spec: crate::scene::standalone::StandaloneSpec = serde_json::from_value(
            json!({"kind":"chara","isDemihuman":npc.model.type_id==2,
                "modelId":model.model_id,"baseId":model.base_id,"variantId":model.variant_id}),
        )?;
        scene.scene.spawn(
            &mut scene.assets,
            EntitySpec::default(),
            spec.load(&mut game, None)?,
        )?;
        scene.scene.set_resident_enabled(scene.owner(), false)?;
        effect.preview_on_owner(&path, scene.owner(), 300, &mut game, &mut scene.scene)?;
        let mut paths = std::collections::BTreeSet::new();
        let mut pixels = 0;
        for tick in 0..300 {
            scene.draw(&view, 3.2, if tick == 0 { 0. } else { 1. / 30. })?;
            let batch = scene.batch_mut();
            paths.extend(batch.active_auras().map(|a| a.target_model_path.clone()));
            paths.extend(
                batch
                    .active_dissolves()
                    .map(|d| d.target_model_path.clone()),
            );
            if (batch.active_auras().next().is_none() && batch.active_dissolves().next().is_none())
                || tick % 4 != 0
            {
                continue;
            }
            let aura = std::mem::take(&mut batch.aura_resources[0]);
            let dissolve = std::mem::take(&mut batch.dissolve_resources[0]);
            let on = test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
            scene.draw(&view, 3.2, 0.)?;
            let off = test_support::read_texture_rgba(&scene.renderer.context, &texture, 96, 96)?;
            pixels = on
                .chunks_exact(4)
                .zip(off.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            let batch = scene.batch_mut();
            batch.aura_resources[0] = aura;
            batch.dissolve_resources[0] = dissolve;
            if pixels > 0 {
                break;
            }
        }
        let mut materials = std::collections::BTreeSet::new();
        for path in &paths {
            let bytes = game.read(path)?;
            let mdl = icexiv_data::mdl::Mdl::parse(&bytes)?;
            for i in 0..mdl.material_count() {
                let name = std::str::from_utf8(mdl.material(i)?)?;
                for candidate in crate::assets::chara_material_candidate_paths(model, path, name, None) {
                    if game.read(&candidate).is_ok() {
                        materials.insert(candidate);
                        break;
                    }
                }
            }
        }
        eprintln!(
            "C049 {stem} #{command} NPC {} models={paths:?} materials={materials:?} pixels={pixels} {:?}",
            npc.model.id,
            scene.notes()
        );
        ensure!(!materials.is_empty(), "no registered {stem} material");
        if stem == "cntxbm00530" {
            ensure!(
                paths.len() == 2
                    && paths
                        .iter()
                        .all(|p| p.contains("/d1087/obj/equipment/e0002/"))
            );
            ensure!(pixels > 0, "no C049 Aura pixels");
        }
    }
    Ok(())
}

mod screen_slots;
mod weapon_trail;
