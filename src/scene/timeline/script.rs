//! Compact standalone actor scripts. Retain integer frames until dispatch.
use super::ActionPlayer;
use crate::{
    assets::formats::{
        scd::Scd,
        tmb::{self, ActorParameter},
    },
    audio::DecodedAudio,
};
use anyhow::{Context, Result, ensure};
use icexiv_data::tmb::{Timeline, TimelineLimits};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundEvent {
    pub actor: u16,
    pub track: u16,
    pub command: u16,
    pub frame: i64,
    pub path: String,
    pub sound_index: u32,
    pub position: u8,
    pub bind_id: u8,
    pub flags: u16,
    pub loop_duration: i32,
}

impl SoundEvent {
    /// Render the triggered sound with the host's listener gains and variation.
    pub fn mix(
        &self,
        source: &mut impl crate::assets::Resource,
        mix: crate::audio::mix::Mix,
    ) -> Result<DecodedAudio> {
        let bytes = source.read(&self.path)?;
        mix.render(&Scd::parse(&bytes)?, self.sound_index as usize)
    }

    /// A sound can have several routes. The host selects the variation or layer.
    pub fn decode(&self, bytes: &[u8], route: usize) -> Result<DecodedAudio> {
        Scd::parse(bytes)?
            .wave_for(self.sound_index as usize, route)?
            .decode()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActorFrame {
    pub rgba: [f32; 4],
    /// Raw C006 value. No unit or material slot is established by the corpus.
    pub c006: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostCommand {
    Weapon(tmb::WeaponState),
    ModelFlagOverride,
    Linked { reference: u32, parameter: u32 },
    Combat { parameter: Option<u32> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostCue {
    pub actor: u16,
    pub track: u16,
    pub command: u16,
    pub start: i64,
    pub end: i64,
    pub operation: HostCommand,
}

#[derive(Default)]
pub struct Script {
    cues: Vec<HostCue>,
    sounds: Vec<SoundEvent>,
    parameters: Vec<(i64, u16, i32, ActorParameter)>,
}

impl Script {
    /// Parse one compact TMLB. Only tracks with nonempty conditions require
    /// explicit activation. The host supplies any outer C002 start offset.
    pub fn parse(bytes: &[u8], origin: i64, enabled_tracks: &[u16]) -> Result<Self> {
        let timelines = Timeline::parse_sequence(bytes, TimelineLimits::default())?;
        ensure!(timelines.len() == 1, "expected one TMLB");
        let t = &timelines[0];
        let mut result = Self::default();
        for link in t.command_links(16 << 20, 4_000_000)? {
            let e = &t.entries[link.command];
            if !matches!(
                &e.tag,
                b"C043"
                    | b"C021"
                    | b"C215"
                    | b"C011"
                    | b"C063"
                    | b"C006"
                    | b"C068"
                    | b"C093"
                    | b"C094"
            ) {
                continue;
            }
            let actor = t.actor(link.actor)?;
            let track = t.track(link.track)?;
            if track.conditions().is_some_and(|c| c.len() != 0)
                && !enabled_tracks.contains(&track.id)
            {
                continue;
            }
            let p = e.payload;
            ensure!(p.len() >= 8, "short TMB actor command");
            let start = i16::from_le_bytes(p[2..4].try_into()?);
            let duration = i32::from_le_bytes(p[4..8].try_into()?);
            let frame = origin
                .checked_add(
                    i64::from(actor.start)
                        + i64::from(actor.ability_delay)
                        + i64::from(track.start)
                        + i64::from(start),
                )
                .context("TMB frame overflow")?;
            let operation = match &e.tag {
                b"C043" => Some(HostCommand::Weapon(
                    tmb::weapon_state(p).map_err(anyhow::Error::msg)?,
                )),
                b"C021" | b"C215" => match tmb::decode_command(e.tag, p)
                    .map_err(anyhow::Error::msg)?
                    .unwrap()
                    .operation
                {
                    tmb::Operation::LinkedCommand {
                        reference,
                        parameter,
                    } => Some(HostCommand::Linked {
                        reference,
                        parameter,
                    }),
                    tmb::Operation::ModelFlagOverride { .. } => {
                        Some(HostCommand::ModelFlagOverride)
                    }
                    _ => unreachable!(),
                },
                b"C011" => {
                    ensure!(p.len() == 12, "invalid C011");
                    Some(HostCommand::Combat { parameter: None })
                }
                b"C006" => {
                    ensure!(p.len() == 16, "invalid C006");
                    Some(HostCommand::Combat {
                        parameter: Some(u32::from_le_bytes(p[12..16].try_into()?)),
                    })
                }
                _ => None,
            };
            if let Some(operation) = operation {
                result.cues.push(HostCue {
                    actor: actor.id,
                    track: track.id,
                    command: u16::from_le_bytes(p[..2].try_into()?),
                    start: frame,
                    end: frame
                        .checked_add(i64::from(duration))
                        .context("host cue overflow")?,
                    operation,
                });
                if &e.tag != b"C006" {
                    continue;
                }
            }
            if &e.tag == b"C063" {
                let r = t
                    .command_resource(link.command)?
                    .context("missing C063 resource")?;
                let path = std::str::from_utf8(r.name)?.to_ascii_lowercase();
                ensure!(path.ends_with(".scd"), "invalid C063 resource");
                result.sounds.push(SoundEvent {
                    actor: actor.id,
                    track: track.id,
                    command: r.id,
                    frame,
                    path,
                    sound_index: u32::from_le_bytes(p[16..20].try_into()?),
                    position: p[20],
                    bind_id: p[21],
                    flags: u16::from_le_bytes(p[22..24].try_into()?),
                    loop_duration: duration,
                });
            } else {
                let entry = tmb::Entry {
                    tag: e.tag,
                    offset: e.offset,
                    payload: p,
                };
                if let Some(op) = tmb::actor_parameter(&entry, bytes, bytes.len() - t.tail.len())
                    .map_err(anyhow::Error::msg)?
                {
                    result.parameters.push((frame, actor.id, duration, op));
                }
            }
        }
        result.cues.sort_by_key(|c| c.start);
        result.sounds.sort_by_key(|e| e.frame);
        result.parameters.sort_by_key(|p| p.0);
        Ok(result)
    }

    pub(super) fn ended(&self, frame: f64) -> bool {
        self.cues.iter().all(|cue| cue.end as f64 <= frame)
            && self
                .sounds
                .last()
                .is_none_or(|event| event.frame as f64 <= frame)
            && self.parameters.iter().all(|(start, _, duration, _)| {
                *start as f64 + f64::from((*duration).max(0)) <= frame
            })
    }

    pub fn host_cues(&self) -> &[HostCue] {
        &self.cues
    }

    pub fn active_commands(
        &self,
        actor: u16,
        frame: i64,
    ) -> impl Iterator<Item = HostCommand> + '_ {
        self.cues
            .iter()
            .filter(move |c| c.actor == actor && (c.start..c.end).contains(&frame))
            .map(|c| c.operation)
    }

    /// CN 9066a0. C215 forces a true query result, otherwise the model
    /// row's byte at +0x1a supplies bit 3. The display consumer is unknown.
    pub fn model_query(&self, actor: u16, frame: i64, model_flags: Option<u8>) -> bool {
        self.active_commands(actor, frame)
            .any(|op| op == HostCommand::ModelFlagOverride)
            || model_flags.is_some_and(|value| value & 8 != 0)
    }

    pub fn sounds(&self) -> &[SoundEvent] {
        &self.sounds
    }

    /// Sample absolute frames, including after a seek. Endpoints hold.
    pub fn actor_frame(&self, actor: u16, slot: u32, frame: f64) -> ActorFrame {
        let mut state = ActorFrame {
            rgba: [1.; 4],
            c006: None,
        };
        let mut opacity = 1.;
        for &(start, id, duration, ref op) in &self.parameters {
            if start as f64 > frame {
                break;
            }
            if id != actor {
                continue;
            }
            let u = if duration > 0 {
                ((frame - start as f64) / f64::from(duration)).min(1.) as f32
            } else {
                1.
            };
            match *op {
                ActorParameter::Color { from, to } => {
                    state.rgba = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * u)
                }
                ActorParameter::Fade { from, to, mask } if mask & slot != 0 => {
                    opacity = (from + (to - from) * u).clamp(0., 1.)
                }
                ActorParameter::C006(v) => state.c006 = Some(v),
                _ => {}
            }
        }
        state.rgba[3] *= opacity;
        state
    }
}

impl ActionPlayer {
    /// Bind before advancing. Replacing a script restarts its event cursor.
    pub fn set_script(&mut self, script: Script) {
        self.script_actor = None;
        self.script = script;
        self.sound_cursor = 0;
    }

    /// Modulate the scene owner and its attachments by this TMAC's color and fade.
    pub fn set_actor_script(&mut self, script: Script, actor: u16) {
        self.set_script(script);
        self.script_actor = Some(actor);
    }

    /// Drain every crossed C063 once, including frame zero and skipped frames.
    pub fn visit_sounds(&mut self, mut visit: impl FnMut(&SoundEvent)) {
        if self.visuals_ended {
            return;
        }
        while let Some(event) = self.script.sounds.get(self.sound_cursor) {
            if event.frame as f64 / self.script_rate > self.time {
                break;
            }
            self.sound_cursor += 1;
            visit(event);
        }
    }

    pub fn script_frame(&self, actor: u16, slot: u32) -> Option<ActorFrame> {
        (!self.visuals_ended).then(|| {
            self.script
                .actor_frame(actor, slot, self.time * self.script_rate)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c063_reads_linked_delay_route_and_binding() {
        // Four entries, followed by three one-element ID lists and a name.
        let mut bytes = b"TMLB".to_vec();
        bytes.extend(124u32.to_le_bytes());
        bytes.extend(4u32.to_le_bytes());
        for (tag, words) in [
            (b"TMAL", &[92u32, 1][..]),
            (b"TMAC", &[1 | (2 << 16), 4, 0, 78, 1]),
            (b"TMTR", &[2 | (3 << 16), 52, 1, 0]),
            (b"C063", &[3 | (5 << 16), 1, 0, 30, 7, 0x01020a03]),
        ] {
            bytes.extend(tag);
            bytes.extend((8 + 4 * words.len() as u32).to_le_bytes());
            for word in words {
                bytes.extend(word.to_le_bytes());
            }
        }
        bytes.extend([1, 0, 2, 0, 3, 0]);
        bytes.extend(b"A.scd\0");
        let script = Script::parse(&bytes, 1, &[]).unwrap();
        let sound = &script.sounds()[0];
        assert_eq!(sound.frame, 15);
        assert_eq!(sound.path, "a.scd");
        assert_eq!(sound.sound_index, 7);
        assert_eq!((sound.position, sound.bind_id, sound.flags), (3, 10, 258));
        bytes[100..104].fill(255);
        assert!(Script::parse(&bytes, 0, &[]).is_err());
    }

    #[test]
    fn c063_dispatch_crosses_frames_once_and_resets() {
        let preview = serde_json::from_str(r#"{"units_per_second":30,"bindings":[]}"#).unwrap();
        let (mut player, _) = ActionPlayer::load(vec![], preview, |_| unreachable!()).unwrap();
        let mut script = Script::default();
        for frame in [0, 3, 3, 5] {
            script.sounds.push(SoundEvent {
                frame,
                actor: 1,
                track: 2,
                command: 6,
                path: "a.scd".into(),
                sound_index: 0,
                position: 1,
                bind_id: 0,
                flags: 0,
                loop_duration: 1,
            });
        }
        player.set_script(script);
        assert!(!player.finished());
        let mut frames = vec![];
        for t in [0., 0., 0.12, 0.12, 0.2] {
            player.advance_to(t).unwrap();
            player.visit_sounds(|s| frames.push(s.frame));
        }
        assert_eq!(frames, [0, 3, 3, 5]);
        assert!(player.finished());
        player.reset();
        player.visit_sounds(|e| frames.push(e.frame));
        assert_eq!(frames.last(), Some(&0));
        player.end_commands();
        player.advance_to(1.).unwrap();
        player.visit_sounds(|_| panic!("event after cancellation"));
    }
}

#[test]
fn host_commands_rebuild_windows_and_preserve_combat_markers() {
    use HostCommand::*;
    use tmb::WeaponState::*;
    for (tag, fields, expected) in [
        (b"C043", &[1u32, 0, 0][..], Weapon(Arrow(false))),
        (b"C043", &[2, 0, 0], Weapon(Arrow(true))),
        (b"C043", &[3, 0, 0], Weapon(HostItem)),
        (b"C043", &[5, 0, 0], Weapon(SlotTwo)),
        (b"C043", &[8, 66230, 1], Weapon(Inline((1 << 32) | 66230))),
        (
            b"C021",
            &[19, 1],
            Linked {
                reference: 19,
                parameter: 1,
            },
        ),
        (b"C215", &[0, 0], ModelFlagOverride),
        (
            b"C006",
            &[100],
            Combat {
                parameter: Some(100),
            },
        ),
        (b"C011", &[], Combat { parameter: None }),
    ] {
        let size = 106 + fields.len() as u32 * 4;
        let mut bytes = b"TMLB".to_vec();
        bytes.extend(size.to_le_bytes());
        bytes.extend(4u32.to_le_bytes());
        let words = [&[3u32, 10, 0][..], fields].concat();
        for (kind, values) in [
            (b"TMAL", &[size - 26, 1][..]),
            (b"TMAC", &[1, 0, 0, size - 40, 1]),
            (b"TMTR", &[2, size - 66, 1, 0]),
            (tag, &words),
        ] {
            bytes.extend(kind);
            bytes.extend((8 + values.len() as u32 * 4).to_le_bytes());
            for v in values {
                bytes.extend(v.to_le_bytes())
            }
        }
        bytes.extend([1, 0, 2, 0, 3, 0]);
        let script = Script::parse(&bytes, 2, &[]).unwrap();
        assert_eq!(script.active_commands(1, 12).next(), None);
        assert_eq!(script.active_commands(1, 2).next(), Some(expected));
        assert_eq!(script.active_commands(1, 1).next(), None);
    }
}

/// Wide layouts use floating-point time and 32-bit links, so never pass
/// them through the compact script's integer-frame sound cursor.
#[derive(Debug, PartialEq)]
pub struct LayoutSound {
    pub actor: u32,
    pub track: u32,
    pub command: tmb::ExtendedSoundStart,
}

pub fn layout_sounds(bytes: &[u8]) -> Result<Vec<LayoutSound>> {
    let t = tmb::parse_envelope(bytes).map_err(anyhow::Error::msg)?;
    t.validate_extended_layout().map_err(anyhow::Error::msg)?;
    let mut by_id = std::collections::BTreeMap::new();
    for (i, e) in t.entries.iter().enumerate() {
        if matches!(&e.tag, b"TMAC" | b"TMTR" | b"C056" | b"C013") {
            by_id.insert(u32::from_le_bytes(e.payload[8..12].try_into()?), i);
        }
    }
    let links = |i| t.extended_links(i).map_err(anyhow::Error::msg);
    let mut out = Vec::new();
    let mut budget = 1_000_000usize;
    for (i, _) in t
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.tag == *b"TMAL")
    {
        for actor in links(i)? {
            let tracks = links(by_id[&actor])?;
            budget = budget
                .checked_sub(tracks.len())
                .context("wide track budget")?;
            for track in tracks {
                let commands = links(by_id[&track])?;
                budget = budget
                    .checked_sub(commands.len())
                    .context("wide command budget")?;
                for id in commands {
                    if let Some(command) = t
                        .extended_sound_start(by_id[&id])
                        .map_err(anyhow::Error::msg)?
                    {
                        ensure!(
                            command.start.is_finite() && command.duration.is_finite(),
                            "invalid wide sound time"
                        );
                        out.push(LayoutSound {
                            actor,
                            track,
                            command,
                        });
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.command.start.total_cmp(&b.command.start));
    Ok(out)
}

#[test]
fn wide_sound_follows_actor_track_links() {
    // Reduce 32037725e639161b to the sound branch, actor 3 -> track 5 -> command 7.
    let mut data = b"TMLB".to_vec();
    for word in [252u32, 5, 5, 0, 0, 0, 0] {
        data.extend(word.to_le_bytes());
    }
    for (tag, words) in [
        (b"TMDH", &[0u32, 0, 1, 2, 0, 0x44340000, 1, 0, 0, 0][..]),
        (b"TMAL", &[0, 0, 144, 1, 0, 0]),
        (b"TMAC", &[0, 0, 3, 101, 0, 0, 0, 116, 1, 0]),
        (b"TMTR", &[0, 0, 5, 72, 1, 0]),
        (b"C056", &[0, 0, 7, 1, 0, 0x3f800000, 64, 0xfaa9, 0, 0]),
    ] {
        data.extend(tag);
        data.extend((8 + 4 * words.len() as u32).to_le_bytes());
        for word in words {
            data.extend(word.to_le_bytes());
        }
    }
    for id in [3u32, 5, 7] {
        data.extend(id.to_le_bytes());
    }
    let sounds = layout_sounds(&data).unwrap();
    assert_eq!(sounds.len(), 1);
    let s = &sounds[0];
    assert_eq!(
        (s.actor, s.track, s.command.id, s.command.binding_word),
        (3, 5, 7, 0xfaa9)
    );
    assert_eq!((s.command.start, s.command.duration), (0., 1.));
    data[248] = 6;
    assert!(layout_sounds(&data).is_err());
}

#[test]
fn model_query_override_preserves_model_bit_on_exit() {
    let mut script = Script::default();
    script.cues.push(HostCue {
        actor: 2,
        track: 3,
        command: 7,
        start: 5,
        end: 9,
        operation: HostCommand::ModelFlagOverride,
    });
    assert!(script.model_query(2, 5, None));
    assert!(!script.model_query(3, 5, None));
    assert!(!script.model_query(2, 9, Some(4)));
    assert!(script.model_query(2, 9, Some(8)));
    assert!(!script.model_query(2, 4, None));
}

#[test]
fn c043_latched_selectors_and_host_windows_seek() {
    use tmb::WeaponState::*;
    let mut script = Script::default();
    for (start, op) in [
        (1, Arrow(false)),
        (4, Arrow(true)),
        (6, HostItem),
        (8, SlotTwo),
        (11, Inline(77)),
    ] {
        script.cues.push(HostCue {
            actor: 2,
            track: 3,
            command: start as u16,
            start,
            end: start + 2,
            operation: HostCommand::Weapon(op),
        });
    }
    let sample = |t| script.weapon_frame(2, t, Some(42));
    assert_eq!(sample(1).arrow, Some(false));
    assert_eq!(sample(3).arrow, Some(true));
    assert_eq!(sample(6).arrow, Some(true));
    assert_eq!(sample(6).slot_two, Some(42));
    assert_eq!(script.weapon_frame(2, 6, None).slot_two, None);
    assert_eq!(sample(10).slot_two, Some(0));
    assert_eq!(sample(11).slot_two, Some(77));
    assert_eq!(sample(13).slot_two, Some(0));
    assert_eq!(sample(0), Default::default());
}
