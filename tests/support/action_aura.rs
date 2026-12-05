//! ModelSkin-only AVFX on a real C012 owner. No billboard can contribute to these comparisons.
use crate::viewport::Viewport;
use anyhow::{Result, ensure};
use icexiv_renderer::prelude::{EntitySpec, InstanceId};
use icexiv_renderer::{
    assets::SqPackResource,
    scene::{
        prop::PropAssets,
        timeline::{ActionPlayer, DrawAssets},
    },
};
use serde_json::json;

fn block(name: &str, payload: &[u8]) -> Vec<u8> {
    let mut tag = [b' '; 4];
    tag[..name.len()].copy_from_slice(name.as_bytes());
    tag.reverse();
    let mut bytes = tag.to_vec();
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}

#[derive(Clone, Copy, Debug)]
enum Emission {
    Current,
    Target,
    Both,
}

fn document(mode: Emission) -> Vec<u8> {
    let field = |tag, value: i32| block(tag, &value.to_le_bytes());
    let curve = |tag, value: f32| {
        let mut key = [0; 16];
        key[2..4].copy_from_slice(&1u16.to_le_bytes());
        key[12..].copy_from_slice(&value.to_le_bytes());
        block(tag, &block("Keys", &key))
    };
    let item = |binder| {
        [
            field("bEna", 1),
            field("EdTm", -1),
            field("EmNo", 0),
            field("BdNo", binder),
        ]
        .concat()
    };
    let mut items = Vec::new();
    if matches!(mode, Emission::Current | Emission::Both) {
        items.extend(item(-1));
    }
    if matches!(mode, Emission::Target | Emission::Both) {
        items.extend(item(0));
    }
    let item = block("Item", &items);
    let binder = block(
        "Bind",
        &[
            field("BnVr", 0),
            block("Data", &curve("SpS", 1.)),
            field("Life", -1),
            block("PrpS", &[field("BPT", 1), field("BPTP", 0)].concat()),
        ]
        .concat(),
    );
    let child = block("ItPr", &[field("bEnb", 1), field("TgtB", 0)].concat());
    let emitter = block(
        "Emit",
        &[curve("CrC", 1.), curve("CrI", 1000.), child].concat(),
    );
    let surface = block(
        "Data",
        &[
            field("AuTT", 2),
            field("FrsT", 1),
            block("ColB", &curve("A", 1.)),
            block("ColE", &curve("A", 1.)),
        ]
        .concat(),
    );
    let color = block("TC2", &[field("bEna", 1), field("TxNo", 0)].concat());
    let particle = block(
        "Ptcl",
        &[
            field("PrVT", 14),
            field("Coll", -1),
            surface,
            color,
            block("UvSt", &[]),
        ]
        .concat(),
    );
    block(
        "AVFX",
        &[
            block(
                "Schd",
                &block("Item", &[field("bEna", 1), field("TlNo", 0)].concat()),
            ),
            block("TmLn", &item),
            if matches!(mode, Emission::Current) {
                Vec::new()
            } else {
                binder
            },
            emitter,
            particle,
            block("Tex", b"aura.atex\0"),
        ]
        .concat(),
    )
}

fn texture() -> Vec<u8> {
    let mut tex = vec![0; 80];
    tex[..4].copy_from_slice(&0x0080_0000u32.to_le_bytes());
    tex[4..8].copy_from_slice(&0x1450u32.to_le_bytes());
    for pos in [8, 10, 12, 14] {
        tex[pos..pos + 2].copy_from_slice(&1u16.to_le_bytes());
    }
    tex[28..32].copy_from_slice(&80u32.to_le_bytes());
    tex.extend_from_slice(&[0, 0, 255, 255]);
    tex
}

fn action(origin: usize, mode: Emission) -> Result<(ActionPlayer, DrawAssets)> {
    let events = json!([{"avfx":"action-aura.avfx","chain":[{"tmb":"test","actor":0,"track":0,"command":1,
            "actor_start":0,"track_start":0,"start":0,"duration":8,"ability_delay":0}],
            "targets":[{"origin":origin,"kind":0,"id":-1},{"origin":2,"kind":0,"id":-1}],
            "color":[1,1,1,1],"visibility":1,"scale":[1,1,1],"rotation_radians":[0,0,0],"position":[0,0,0]}]);
    let config = json!({"units_per_second":30, "bindings":[
            {"target":{"origin":1,"kind":0,"id":-1},"position":[0,0,0]},
            {"target":{"origin":2,"kind":0,"id":-1},"position":[0,0,0]}],
            "controllers":[{"occurrence":0,"manager_ready":false}]});
    ActionPlayer::load(
        serde_json::from_value(events)?,
        serde_json::from_value(config)?,
        |path| {
            Ok(match path {
                "action-aura.avfx" => document(mode),
                "aura.atex" => texture(),
                _ => anyhow::bail!("unexpected path {path}"),
            })
        },
    )
}

pub(super) fn check(
    game: &mut SqPackResource,
    player: &mut Viewport,
    owner: InstanceId,
    pixels: impl Fn() -> Result<Vec<u8>>,
) -> Result<()> {
    let mut draw = |origin: usize| -> Result<()> {
        let (action, assets) = action(origin, Emission::Current)?;
        player.scene.reset();
        player.scene.set_resident_enabled(owner, false)?;
        player.scene.play_action(owner, action, assets)?;
        let frame = |p: &mut Viewport, delta| p.draw(0.65, 0.35, 3.2, delta, true);
        frame(player, 0.)?;
        frame(player, 0.1)?;
        let live = pixels()?;
        let status = player.scene.action(owner).unwrap().diagnostics.clone();
        player
            .scene
            .action_mut(owner)
            .unwrap()
            .set_occurrence_enabled(0, false);
        frame(player, 0.)?;
        let hidden = pixels()?;
        let changed = live
            .chunks_exact(4)
            .zip(hidden.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        if origin == 2 {
            ensure!(
                changed == 0 && status.iter().any(|n| n.contains("no loaded Aura target")),
                "world-only target affected {changed} pixels: {status:?}"
            );
            return Ok(());
        }
        ensure!(
            changed > 16,
            "C012 ModelSkin changed {changed} pixels: {status:?}"
        );
        player
            .scene
            .action_mut(owner)
            .unwrap()
            .set_occurrence_enabled(0, true);
        frame(player, 0.)?;
        ensure!(
            pixels()? == live,
            "reenabling the occurrence must restore its surface"
        );
        player.scene.action_mut(owner).unwrap().end_commands();
        frame(player, 0.)?;
        ensure!(pixels()? == live, "detached manager still owns the Aura");
        let ready = serde_json::from_value(json!({"occurrence":0,"manager_ready":true}))?;
        player
            .scene
            .action_mut(owner)
            .unwrap()
            .set_controller_input(ready)?;
        frame(player, 1. / 60.)?;
        ensure!(
            player.scene.action_mut(owner).unwrap().finished(),
            "manager retained released Document"
        );
        let released = pixels()?;
        player.scene.stop_action(owner);
        frame(player, 0.)?;
        ensure!(
            pixels()? == released,
            "released Aura remained on the surface"
        );
        Ok(())
    };
    draw(1)?;
    draw(2)?;

    // Both instances load the same MDL. The target endpoint must only affect the
    // selected instance even when the caster has an identical surface path.
    player.scene.stop_action(owner);
    player.scene.set_visible(owner, false)?;
    for (id, x) in [("caster", -0.8), ("target", 0.8)] {
        let weapon = PropAssets::load(game, 17180398476, false)?;
        let node = player.scene.add_weapon(
            &mut player.assets,
            EntitySpec {
                name: Some(id.into()),
                transform: glam::Mat4::from_translation(glam::Vec3::X * x),
                ..Default::default()
            },
            weapon,
        )?;
        player.scene.set_resident_enabled(node, false)?;
    }
    let caster = player.scene.entity_by_name("caster").unwrap().id;
    let target = player.scene.entity_by_name("target").unwrap().id;
    let mut masks = Vec::new();
    for (origin, mode) in [
        (1, Emission::Current),
        (2, Emission::Current),
        (1, Emission::Target),
        (1, Emission::Both),
    ] {
        let (action, assets) = action(origin, mode)?;
        player.scene.play_action(caster, action, assets)?;
        if origin == 2 || !matches!(mode, Emission::Current) {
            player.scene.bind_action_endpoint(
                caster,
                serde_json::from_value(json!({"origin":2,"kind":0,"id":-1}))?,
                target,
                None,
            )?;
        }
        let frame = |p: &mut Viewport, dt| p.draw(0., 0.35, 3.2, dt, true);
        frame(player, 0.)?;
        frame(player, 0.1)?;
        let active = pixels()?;
        let diagnostics = player.scene.diagnostics().to_vec();
        player.scene.stop_action(caster);
        frame(player, 0.)?;
        let baseline = pixels()?;
        let mask: Vec<bool> = active
            .chunks_exact(4)
            .zip(baseline.chunks_exact(4))
            .map(|(on, off)| on != off)
            .collect();
        ensure!(
            mask.iter().filter(|&&on| on).count() > 16,
            "missing entity Aura for origin {origin} ({mode:?}): {diagnostics:?}"
        );
        masks.push(mask);
    }
    ensure!(
        masks[0].iter().zip(&masks[1]).all(|(a, b)| !(*a && *b)),
        "Aura was applied to both identical model instances"
    );
    ensure!(
        masks[2] == masks[1],
        "a target-bound Point emitter did not select the ordered target"
    );
    ensure!(
        masks[3]
            .iter()
            .enumerate()
            .all(|(i, b)| *b == (masks[0][i] || masks[1][i])),
        "one definition must retain independent Aura uniforms for the caster and target on the same frame"
    );
    player.scene.remove_entity(caster)?;
    player.scene.remove_entity(target)?;
    Ok(())
}
