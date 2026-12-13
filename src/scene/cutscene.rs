//! CUTB timelines and their authored actors.
pub mod player;
pub mod binding;
use super::timeline::{ActionPlayer, BindTarget, Binding, Event, Link, Preview};
use crate::assets::resource::Resource;
use anyhow::{Context, Result, anyhow, ensure};
use icexiv_data::excel::{Exd, Exh, Value};
use icexiv_data::tmb::{Timeline, TimelineLimits};
use std::collections::BTreeMap;

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    let field = data
        .get(at..)
        .and_then(|s| s.first_chunk::<4>())
        .context("truncated CUTB field")?;
    Ok(u32::from_le_bytes(*field))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor {
    pub key: u32,
    pub kind: u32,
    pub base_id: u32,
}

#[derive(Debug)]
pub struct Effect {
    pub timeline: usize,
    pub actor: u16,
    pub track: u16,
    pub command: u16,
    /// Local time units in this CTTL, before the director selects the timeline.
    pub start: i32,
    pub owner: Actor,
    /// Serialized C049 actor key at +0x14, when it names a CTAL record.
    pub target: Option<Actor>,
    pub bind_points: [i16; 2],
    pub bind_modes: [u8; 2],
    pub initial_frame: u16,
    pub asset: String,
}

fn actors(data: &[u8]) -> Result<BTreeMap<u32, Actor>> {
    let base = u32_at(data, 8)? as usize;
    let n = u32_at(data, 12)? as usize;
    let table = data.get(base..).context("missing CTAL actor table")?;
    ensure!(n <= table.len() / 4, "truncated CTAL actor table");
    let mut actors = BTreeMap::new();
    for i in 0..n {
        let at = u32_at(table, i * 4)? as usize;
        let record = table.get(at..).context("invalid CTAL actor offset")?;
        let actor = Actor {
            key: u32_at(record, 4)?,
            kind: u32_at(record, 52)?,
            base_id: u32_at(record, 64)?,
        };
        ensure!(
            actors.insert(actor.key, actor).is_none(),
            "duplicate CTAL actor key"
        );
    }
    Ok(actors)
}

fn sections(data: &[u8]) -> Result<(BTreeMap<u32, Actor>, Vec<&[u8]>)> {
    ensure!(
        data.get(..4) == Some(b"CUTB") && u32_at(data, 4)? as usize == data.len(),
        "invalid CUTB envelope"
    );
    let n = u32_at(data, 8)? as usize;
    ensure!(
        n <= data.len().saturating_sub(12) / 16 && data.len() <= 64 << 20,
        "invalid CUTB size"
    );
    let mut at = 12;
    let mut actors_by_key = None;
    let mut timelines = Vec::new();
    let mut budget = 64usize << 20;
    for _ in 0..n {
        let head = data
            .get(at..)
            .and_then(|s| s.first_chunk::<16>())
            .context("truncated CUTB entry")?;
        ensure!(u32_at(head, 4)? == 16, "unsupported CUTB entry header");
        if matches!(&head[..4], b"CTAL" | b"CTTL") {
            let size = u32_at(head, 12)? as usize;
            let start = (at + 8)
                .checked_add(u32_at(head, 8)? as usize)
                .context("CUTB offset overflow")?;
            let section = data
                .get(start..)
                .and_then(|s| s.get(..size))
                .context("truncated CUTB section")?;
            budget = budget.checked_sub(size).context("CUTB section budget")?;
            if &head[..4] == b"CTAL" {
                ensure!(actors_by_key.is_none(), "duplicate CTAL");
                actors_by_key = Some(actors(section)?);
            } else {
                timelines.push(section);
            }
        }
        at += 16;
    }
    Ok((actors_by_key.unwrap_or_default(), timelines))
}

/// Read reachable C049 commands from the CUTB itself. Actor keys are scoped to the cut.
pub fn effects(data: &[u8]) -> Result<Vec<Effect>> {
    let (actors, timelines) = sections(data)?;
    let mut result = Vec::new();
    for (index, bytes) in timelines.into_iter().enumerate() {
        let sequence = Timeline::parse_sequence(bytes, TimelineLimits::default())?;
        let [tl] = sequence.as_slice() else {
            return Err(anyhow!("invalid CTTL timeline count"));
        };
        for link in tl.command_links(4 << 20, 1_000_000)? {
            let cmd = &tl.entries[link.command];
            if &cmd.tag != b"C049" {
                continue;
            }
            let read_actor = |key| actors.get(&key).copied().context("unknown CUTB actor");
            let owner = read_actor(u32_at(tl.entries[link.actor].payload, 8)?)?;
            let target = |at| -> Result<Option<Actor>> {
                let key = u32_at(cmd.payload, at)?;
                if key == u32::MAX {
                    Ok(None)
                } else {
                    read_actor(key).map(Some)
                }
            };
            let name_at = (cmd.offset + 8)
                .checked_add(u32_at(cmd.payload, 16)? as usize)
                .context("C049 name overflow")?;
            let name = bytes
                .get(name_at..)
                .context("invalid C049 resource offset")?;
            let end = name
                .iter()
                .take(1024)
                .position(|b| *b == 0)
                .context("unterminated C049 resource")?;
            let name = std::str::from_utf8(&name[..end])?;
            let actor = tl.actor(link.actor)?;
            let track = tl.track(link.track)?;
            let clock = u32_at(cmd.payload, 0)?;
            result.push(Effect {
                timeline: index,
                actor: actor.id,
                track: track.id,
                command: clock as u16,
                start: i32::from(actor.start)
                    + i32::from(track.start)
                    + i32::from((clock >> 16) as i16),
                owner,
                target: target(20)?,
                bind_points: [
                    u32_at(cmd.payload, 28)? as i16,
                    (u32_at(cmd.payload, 28)? >> 16) as i16,
                ],
                bind_modes: [cmd.payload[25], cmd.payload[26]],
                initial_frame: u32_at(cmd.payload, 32)? as u16,
                asset: name.to_owned(),
            });
        }
    }
    Ok(result)
}

impl Effect {
    /// Play an isolated occurrence on its existing scene entity for the requested
    /// number of 30 Hz frames. The enclosing director retains control of shot timing.
    pub fn preview_on_owner(
        &self,
        cut_path: &str,
        owner_entity: super::InstanceId,
        frames: u16,
        source: &mut impl Resource,
        scene: &mut super::Scene,
    ) -> Result<()> {
        ensure!(frames != 0, "empty C049 preview interval");
        ensure!(
            self.target.is_none(),
            "C049 requires another cutscene actor"
        );
        ensure!(
            self.initial_frame == 0 && self.bind_modes == [0; 2],
            "C049 requires actor binding modes or a startup offset"
        );
        let caster = BindTarget {
            origin: 1,
            kind: 0,
            id: self.bind_points[0],
        };
        let absent = BindTarget {
            origin: 0,
            kind: 0,
            id: self.bind_points[1],
        };
        let link = Link {
            tmb: cut_path.into(),
            actor: self.actor,
            track: self.track,
            command: self.command,
            actor_start: 0,
            track_start: 0,
            start: 0,
            duration: i32::from(frames),
            ability_delay: 0,
            conditions: None,
        };
        let event = Event {
            chain: vec![link],
            avfx: self.asset.clone(),
            targets: [caster, absent],
            scale: [1.; 3],
            rotation_radians: [0.; 3],
            position: [0.; 3],
            color: [1.; 4],
            visibility: 0,
        };
        let config = Preview {
            visual_commands: vec![],
            units_per_second: 30.,
            action_end: None,
            loop_range: None,
            bindings: [caster, absent]
                .into_iter()
                .map(|target| Binding {
                    target,
                    logical_position: None,
                    position: [0.; 3],
                    quaternion: [0., 0., 0., 1.],
                    scale: [1.; 3],
                    elements: vec![],
                })
                .collect(),
            enabled_tracks: vec![(cut_path.into(), self.track)],
            crossfade_clips: false,
            controllers: vec![],
            condition_inputs: None,
            command_frames: vec![],
            directional_goals: vec![],
            ground_triangles: vec![],
            simple_slot_captures: Default::default(),
        };
        let (mut player, assets) =
            ActionPlayer::load(vec![event], config, |p| Ok(source.read(p)?))?;
        player.omit_secondary_target();
        scene.play_action(owner_entity, player, assets)?;
        scene.bind_action_endpoint(owner_entity, caster, owner_entity, None)?;
        Ok(())
    }
}

fn row_fields<const N: usize>(
    source: &mut impl Resource,
    sheet: &str,
    id: u32,
    fields: [(usize, u16); N],
) -> Result<[u32; N]> {
    let header = Exh::parse(&source.read(&format!("exd/{sheet}.exh"))?)?;
    let page = header
        .page_for_row(id)
        .context("unknown cutscene Excel row")?;
    let suffix = header.languages().first().map_or("", |l| l.suffix());
    let bytes = source.read(&format!("exd/{sheet}_{}{suffix}.exd", page.start_id))?;
    let rows = Exd::parse(&bytes, &header)?;
    let row = rows.row(id)?.context("missing cutscene Excel row")?;
    let mut out = [0; N];
    for (dst, (field, offset)) in out.iter_mut().zip(fields) {
        ensure!(
            header
                .columns()
                .get(field)
                .is_some_and(|c| c.offset == offset),
            "unsupported {sheet} column layout"
        );
        *dst = match row.field(field)? {
            Value::UInt8(v) => u32::from(v),
            Value::UInt16(v) => u32::from(v),
            Value::UInt32(v) => v,
            _ => return Err(anyhow!("unsupported {sheet} column {field}")),
        }
    }
    Ok(out)
}

#[derive(Debug)]
pub struct NpcModel {
    pub model: crate::assets::CharaModelCharaRow,
    pub npc_equip: u32,
    /// Authored head and body model IDs with their variant in the high word.
    pub head_and_body: [u32; 2],
}

impl Actor {
    /// Resolve a CTAL event NPC through the installation's ENpcBase, ModelChara and NpcEquip.
    pub fn npc_model(&self, source: &mut impl Resource) -> Result<Option<NpcModel>> {
        if self.kind != 4 || self.base_id == 0 {
            return Ok(None);
        }
        let [model_chara, npc_equip] =
            row_fields(source, "enpcbase", self.base_id, [(35, 190), (63, 192)])?;
        let [kind, model, base, variant] = row_fields(
            source,
            "modelchara",
            model_chara,
            [(0, 16), (1, 12), (2, 17), (3, 18)],
        )?;
        let head_and_body = row_fields(source, "npcequip", npc_equip, [(6, 16), (11, 20)])?;
        Ok(Some(NpcModel {
            model: crate::assets::CharaModelCharaRow {
                id: model_chara,
                type_id: kind.try_into()?,
                model_id: model.try_into()?,
                base_id: base.try_into()?,
                variant_id: variant.try_into()?,
            },
            npc_equip,
            head_and_body,
        }))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::assets::resource::SqPackResource;

    #[test]
    #[ignore = "requires the retail SqPack installation"]
    fn retail_c049_tracks_resolve_their_authored_actors() -> Result<()> {
        let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
        let mut count = 0;
        let mut targets = 0;
        let mut prewarmed = 0;
        for (exp, family, stem, asset) in [
            (4, "wksqst", "wksqst00240", "wksqst00240_03a"),
            (5, "chrhdb", "chrhdb95240", "chrhdb95240_05a"),
            (5, "kinact", "kinact05190", "kinact05190_04a"),
            (5, "cntxbm", "cntxbm00330", "cntxbm00330_01a"),
            (5, "cntxbm", "cntxbm00530", "cntxbm00330_01a"),
            (5, "kingmi", "kingmi10110", "kingmi10110_18a"),
            (5, "kingmi", "kingmi10110", "kingmi10110_19a"),
            (5, "vvdnzq", "vvdnzq00030", "vvdnzq00030_03a"),
            (5, "kingmk", "kingmk10330", "kingmk10330_65a"),
            (5, "qstarc", "qstarc02060", "qstarc02060_04a"),
            (5, "chrhdb", "chrhdb92230", "chrhdb92230_01a"),
            (5, "kinact", "kinact05250", "kinact05250_37a"),
            (5, "kingml", "kingml10420", "kingml10420_02a"),
            (5, "dunxkt", "dunxkt6d820", "dunxkt6d820_01a"),
        ] {
            let path = format!("cut/ex{exp}/{family}/{stem}/{stem}.cutb");
            let parsed = effects(&game.read(&path)?).with_context(|| path.clone())?;
            let suffix = format!("/{asset}.avfx");
            let matches: Vec<_> = parsed
                .iter()
                .filter(|e| e.asset.ends_with(&suffix))
                .collect();
            let effect = matches.first().context("missing C049")?;
            count += matches.len();
            targets += matches.iter().filter(|e| e.target.is_some()).count();
            prewarmed += matches.iter().filter(|e| e.initial_frame != 0).count();
            if stem == "cntxbm00530" {
                assert_eq!(
                    (effect.timeline, effect.actor, effect.track, effect.command),
                    (5, 4, 17, 45)
                );
                assert_eq!(effect.target, None);
                assert_eq!(effect.bind_points, [-1, -1]);
                assert_eq!(effect.owner.base_id, 1050155);
                let model = effect.owner.npc_model(&mut game)?.unwrap();
                assert_eq!(
                    (
                        model.model.id,
                        model.model.type_id,
                        model.model.model_id,
                        model.model.base_id,
                        model.model.variant_id,
                        model.npc_equip
                    ),
                    (4886, 2, 1087, 2, 1, 3021)
                );
                assert_eq!(model.head_and_body, [0x10002; 2]);
            }
        }
        assert_eq!((count, targets, prewarmed), (23, 6, 1));
        Ok(())
    }
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "cutscene/gpu.rs"]
mod gpu;
