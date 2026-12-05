//! Variant 10 of m0029 has a single sphere Dissolve on ElementId 28.
use crate::viewport::Viewport;
use anyhow::{Result, ensure};
use icexiv_renderer::prelude::EntitySpec;
use icexiv_renderer::{
    assets::{
        Resource, SkeletonPose, SqPackResource,
        avfx::{ParticleType, VfxBinderMatrix},
    },
    scene::timeline::{ActionPlayer, DrawAssets},
};
use serde_json::json;

const DOCUMENT: &str = "chara/monster/m0029/obj/body/b0001/vfx/eff/vm0010.avfx";

fn action(
    game: &mut SqPackResource,
    origin: u8,
    anchor: [f32; 3],
    point: Option<VfxBinderMatrix>,
) -> Result<(ActionPlayer, DrawAssets)> {
    let target = |origin| json!({"origin":origin,"kind":0,"id":-1});
    let event = json!([{"avfx": DOCUMENT, "chain":[{"tmb":"controlled","actor":0,"track":0,"command":1,
        "actor_start":0,"track_start":0,"start":0,"duration":120,"ability_delay":0}],
        "targets":[target(origin),target(2)], "color":[1,1,1,1],"visibility":1,
        "scale":[1,1,1],"rotation_radians":[0,0,0],"position":[0,0,0]}]);
    let elements: Vec<_> = point
        .iter()
        .map(|p| json!({"id":28,"basis":p.basis,"position":p.position}))
        .collect();
    let config = json!({"units_per_second":30, "bindings":[
        {"target":target(1),"position":anchor,"elements":elements},
        {"target":target(2),"position":[0,0,0]}], "controllers":[{"occurrence":0,"manager_ready":false}]});
    ActionPlayer::load(
        serde_json::from_value(event)?,
        serde_json::from_value(config)?,
        |path| Ok(game.read(path)?),
    )
}

fn mask(active: &[u8], baseline: &[u8]) -> Vec<bool> {
    active
        .chunks_exact(4)
        .zip(baseline.chunks_exact(4))
        .map(|(a, b)| a != b)
        .collect()
}

pub(super) fn check(
    game: &mut SqPackResource,
    player: &mut Viewport,
    pixels: impl Fn() -> Result<Vec<u8>>,
) -> Result<()> {
    let spec = |variant| -> Result<icexiv_renderer::scene::standalone::StandaloneSpec> {
        Ok(serde_json::from_value(json!({
            "kind":"chara", "modelId":29, "baseId":1, "variantId":variant
        }))?)
    };
    let frame =
        |player: &mut Viewport, ticks: u32| player.draw(0., 0.2, 3.2, f64::from(ticks) / 60., true);
    let monster = player.scene.spawn(
        &mut player.assets,
        EntitySpec::default(),
        spec(10)?.load(game, None)?,
    )?;
    let [mount] = player
        .scene
        .resident_mounts(monster)
        .unwrap()
        .attachments
        .as_slice()
    else {
        anyhow::bail!("m0029 variant 10 must load one resident");
    };
    let data = &mount.data;
    ensure!(
        data.avfx_path == DOCUMENT
            && data.file.particles.len() == 1
            && data.file.particles[0].particle_type == Some(ParticleType::Dissolve)
    );
    ensure!(data.textures.len() == 1 && data.textures[0].is_some());
    let skeleton = data.skeleton.as_ref().expect("m0029 SKLB");
    let elements = data
        .binder_targets_for_pose(&SkeletonPose::rest_pose(skeleton))
        .map_err(anyhow::Error::msg)?;
    let center = elements
        .iter()
        .find(|p| p.id == 28)
        .expect("Dissolve ElementId 28")
        .matrix;
    player.scene.reset();
    player.scene.set_resident_enabled(monster, false)?;
    frame(player, 0)?;
    let baseline = pixels()?;
    player.scene.set_resident_enabled(monster, true)?;
    let mut resident = Vec::new();
    for tick in (0..=60).step_by(6) {
        frame(player, if tick == 0 { 0 } else { 6 })?;
        resident.push(pixels()?);
    }
    let changed = |a: &[u8], b: &[u8]| mask(a, b).into_iter().filter(|p| *p).count();
    ensure!(
        changed(&resident[0], &baseline) > changed(&resident[8], &baseline)
            && changed(&resident[8], &baseline) > 16
            && resident[10] == baseline,
        "m0029 resident must shrink and expire: {:?}",
        player.scene.diagnostics().to_vec()
    );
    player.scene.set_resident_enabled(monster, false)?;

    // Use identical camera, pose, original AVFX and model-space ElementId at both entry points.
    let (program, assets) = action(game, 1, [0.; 3], Some(center))?;
    player.scene.reset();
    player.scene.play_action(monster, program, assets)?;
    for (index, expected) in resident.iter().take(9).enumerate() {
        frame(player, if index == 0 { 0 } else { 6 })?;
        ensure!(
            pixels()? == *expected,
            "resident and C012 differ at tick {}",
            index * 6
        );
    }
    // At tick 48 the surface is visibly affected. End the command while the external manager
    // holds the Document, then release it while the natural timeline is still active.
    player.scene.action_mut(monster).unwrap().end_commands();
    frame(player, 0)?;
    ensure!(
        pixels()? == resident[8],
        "detaching the C012 released its Dissolve early"
    );
    player
        .scene
        .action_mut(monster)
        .unwrap()
        .set_controller_input(serde_json::from_value(json!({
            "occurrence":0,"manager_ready":true
        }))?)?;
    frame(player, 1)?;
    ensure!(player.scene.action_mut(monster).unwrap().finished());
    ensure!(
        pixels()? == baseline,
        "released Dissolve affected the next frame"
    );
    player.scene.remove_entity(monster)?;

    // Two copies of the same mesh and material. Variant 1 has identical mesh attributes but
    // no resident. The bindings below obtain ElementId 28 directly from each entity's EID.
    let nodes = [("caster", -1.7), ("target", 1.7)];
    for (id, x) in nodes {
        player.scene.spawn(
            &mut player.assets,
            EntitySpec {
                name: Some(id.into()),
                transform: glam::Mat4::from_translation(glam::Vec3::X * x),
                ..Default::default()
            },
            spec(1)?.load(game, None)?,
        )?;
    }
    let caster = player.scene.entity_by_name("caster").unwrap().id;
    let target = player.scene.entity_by_name("target").unwrap().id;
    let mut masks = Vec::new();
    for origin in [1, 2] {
        let (program, assets) = action(game, origin, [0.; 3], None)?;
        player.scene.play_action(caster, program, assets)?;
        for (node, endpoint) in [(caster, 1), (target, 2)] {
            player.scene.bind_action_endpoint(
                caster,
                serde_json::from_value(json!({"origin":endpoint,"kind":0,"id":-1}))?,
                node,
                None,
            )?;
        }
        frame(player, 0)?;
        let on = pixels()?;
        let status = player.scene.diagnostics().to_vec();
        player.scene.stop_action(caster);
        frame(player, 0)?;
        let selected = mask(&on, &pixels()?);
        let n = selected.iter().filter(|&&p| p).count();
        ensure!(n > 16, "origin {origin} changed {n} pixels: {status:?}");
        // Reissue the effect on the selected instance with an independently posed EID and
        // no scene endpoint. A missing or double-translated graph ElementId changes the pixels.
        let (id, x) = nodes[usize::from(origin - 1)];
        let mut world_point = center;
        world_point.position[0] += x;
        let (program, assets) = action(game, 1, [x, 0., 0.], Some(world_point))?;
        let selected_id = player.scene.entity_by_name(id).unwrap().id;
        player.scene.play_action(selected_id, program, assets)?;
        frame(player, 0)?;
        ensure!(
            pixels()? == on,
            "scene endpoint and explicit EID differ for {id}"
        );
        player.scene.stop_action(selected_id);
        masks.push(selected);
    }
    ensure!(
        masks[0].iter().zip(&masks[1]).all(|(a, b)| !(*a && *b)),
        "Dissolve leaked between two instances of the same model"
    );
    player.scene.remove_entity(caster)?;
    player.scene.remove_entity(target)?;
    Ok(())
}

fn avfx_child<'a>(
    mut data: &'a mut [u8],
    tag: &[u8; 4],
    mut ordinal: usize,
) -> Result<&'a mut [u8]> {
    while data.len() >= 8 {
        let (header, rest) = data.split_at_mut(8);
        let len = u32::from_le_bytes(header[4..].try_into()?) as usize;
        ensure!(len.next_multiple_of(4) <= rest.len(), "invalid AVFX block");
        let (content, next) = rest.split_at_mut(len.next_multiple_of(4));
        if &header[..4] == tag {
            if ordinal == 0 {
                return Ok(&mut content[..len]);
            }
            ordinal -= 1;
        }
        data = next;
    }
    anyhow::bail!("missing AVFX field {tag:?}");
}

#[derive(Copy, Clone, Debug)]
enum MaterialControl {
    Original,
    AuraColor,
    DissolveThreshold,
}

fn control_material(
    data: &mut [u8],
    control: MaterialControl,
    aura: usize,
    dissolve: usize,
) -> Result<()> {
    let root = avfx_child(data, b"XFVA", 0)?;
    match control {
        MaterialControl::Original => (),
        MaterialControl::AuraColor => {
            let particle = avfx_child(root, b"lctP", aura)?;
            ensure!(avfx_child(particle, b"TVrP", 0)? == 14u32.to_le_bytes());
            let aura = avfx_child(particle, b"ataD", 0)?;
            for tag in [b"BloC", b"EloC"] {
                let curve = avfx_child(avfx_child(aura, tag, 0)?, b"BGR\0", 0)?;
                let keys = avfx_child(curve, b"syeK", 0)?;
                ensure!(!keys.is_empty() && keys.len() % 16 == 0);
                for key in keys.chunks_exact_mut(16) {
                    for (channel, value) in key[4..].chunks_exact_mut(4).zip([0.0f32, 3., 0.]) {
                        channel.copy_from_slice(&value.to_le_bytes());
                    }
                }
            }
        }
        MaterialControl::DissolveThreshold => {
            let particle = avfx_child(root, b"lctP", dissolve)?;
            ensure!(avfx_child(particle, b"TVrP", 0)? == 15u32.to_le_bytes());
            let dissolve = avfx_child(particle, b"ataD", 0)?;
            if avfx_child(dissolve, b"TSB\0", 0)? != 0u32.to_le_bytes() {
                // Spatial shapes derive their threshold from the surface position.
                let reverse = avfx_child(dissolve, b"veRb", 0)?;
                let old = u32::from_le_bytes(reverse[..].try_into()?);
                reverse.copy_from_slice(&u32::from(old == 0).to_le_bytes());
                return Ok(());
            }
            let curve = avfx_child(dissolve, b"RorE", 0)?;
            let keys = avfx_child(curve, b"syeK", 0)?;
            ensure!(!keys.is_empty() && keys.len() % 16 == 0);
            for key in keys.chunks_exact_mut(16) {
                key[4..].fill(0);
            }
        }
    }
    Ok(())
}

/// Original monster AVFX cover untextured Aura, equal-sized maps and different
/// authored extents. Each control changes only one material effect's parameters.
pub(super) fn combined(
    game: &mut SqPackResource,
    player: &mut Viewport,
    pixels: &dyn Fn() -> Result<Vec<u8>>,
) -> Result<Vec<Vec<u8>>> {
    let mut frames = Vec::new();
    for (model, path, aura, dissolve, ticks) in [
        (
            969,
            "vfx/monster/m0969/eff/m0969hide_sp01_c0k2.avfx",
            0,
            1,
            &[12, 18, 24][..],
        ),
        (
            1003,
            "vfx/monster/m1003/eff/m1003_show_sp01c0k1.avfx",
            14,
            0,
            &[0, 6, 12, 18, 24][..],
        ),
        (
            386,
            "vfx/monster/m0386/eff/m0386_hide_sp02c0k1.avfx",
            7,
            3,
            &[192u32, 198, 210][..],
        ),
        (
            177,
            "vfx/monster/m0177/eff/m0177_hide_sp08c0k1.avfx",
            1,
            0,
            &[30u32, 36, 42, 54, 60, 72, 90, 120][..],
        ),
    ] {
        frames.extend(combined_frames(
            game, player, pixels, model, path, aura, dissolve, ticks,
        )?);
    }
    Ok(frames)
}

fn combined_frames(
    game: &mut SqPackResource,
    player: &mut Viewport,
    pixels: &dyn Fn() -> Result<Vec<u8>>,
    model: u32,
    path: &str,
    aura: usize,
    dissolve: usize,
    ticks: &[u32],
) -> Result<Vec<Vec<u8>>> {
    let target = json!({"origin":1,"kind":0,"id":-1});
    let events = json!([{"avfx":path,"chain":[{"tmb":"controlled","actor":0,"track":0,"command":1,
        "actor_start":0,"track_start":0,"start":0,"duration":180,"ability_delay":0}],
        "targets":[target,{"origin":2,"kind":0,"id":-1}],"color":[1,1,1,1],"visibility":1,
        "scale":[1,1,1],"rotation_radians":[0,0,0],"position":[0,0,0]}]);
    let config = json!({"units_per_second":30,"bindings":[{"target":target,"position":[0,0,0]},{"target":{"origin":2,"kind":0,"id":-1},"position":[0,0,0]}]});
    let spec: icexiv_renderer::scene::standalone::StandaloneSpec =
        serde_json::from_value(json!({"kind":"chara","modelId":model,"baseId":1,"variantId":1}))?;
    let monster = player.scene.spawn(
        &mut player.assets,
        EntitySpec::default(),
        spec.load(game, None)?,
    )?;
    player.scene.set_resident_enabled(monster, false)?;
    let mut render = |control: MaterialControl| -> Result<Vec<Vec<u8>>> {
        player
            .scene
            .replay_with_random_seed([123456789, 362436069, 521288629, 88675123]);
        let (program, assets) = ActionPlayer::load(
            serde_json::from_value(events.clone())?,
            serde_json::from_value(config.clone())?,
            |asset| {
                let mut data = game.read(asset)?;
                if asset == path {
                    control_material(&mut data, control, aura, dissolve)?;
                }
                Ok(data)
            },
        )?;
        player.scene.play_action(monster, program, assets)?;
        player.scene.bind_action_endpoint(
            monster,
            serde_json::from_value(target.clone())?,
            monster,
            None,
        )?;
        let mut frames = Vec::new();
        for tick in (0..=*ticks.last().unwrap()).step_by(6) {
            player.draw(0., 0.2, 3.2, if tick == 0 { 0. } else { 6. / 60. }, true)?;
            if tick == ticks[0] && matches!(control, MaterialControl::Original) {
                let notes: Vec<_> = player.scene.action(monster).unwrap().diagnostics.iter()
                    .map(String::as_str).chain(player.renderer.diagnostics().map(|e| e.message.as_str())).collect();
                ensure!(
                    !notes.iter().any(|s| s.contains("Aura texture array:")
                        || s.contains("no compatible Aura surface")
                        || s.contains("staged ModelSkin requires")),
                    "{notes:?}"
                );
            }
            if ticks.contains(&tick) {
                frames.push(pixels()?);
            }
        }
        player.scene.stop_action(monster);
        Ok(frames)
    };
    let both = render(MaterialControl::Original)?;
    ensure!(
        both == render(MaterialControl::Original)?,
        "m{model:04} replay did not reproduce its original frames"
    );
    let mut overlap = vec![true; both.len()];
    for control in [
        MaterialControl::AuraColor,
        MaterialControl::DissolveThreshold,
    ] {
        let single = render(control)?;
        let changes: Vec<_> = both
            .iter()
            .zip(single)
            .map(|(a, b)| mask(a, &b).into_iter().filter(|v| *v).count())
            .collect();
        eprintln!("m{model:04} control={control:?} changes={changes:?}");
        for (flag, n) in overlap.iter_mut().zip(&changes) {
            *flag &= *n > 16;
        }
        ensure!(
            changes.iter().any(|n| *n > 16),
            "m{model:04} {control:?} produced only {changes:?} changed pixels"
        );
    }
    ensure!(
        overlap.iter().any(|v| *v),
        "m{model:04} must exhibit both material effects in the same frame"
    );
    player.scene.remove_entity(monster)?;
    player.renderer.clear_asset_cache();
    player.assets.clear();
    Ok(both)
}
