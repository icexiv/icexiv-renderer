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

#[derive(Default)]
pub struct Script {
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
            if !matches!(&e.tag, b"C063" | b"C006" | b"C068" | b"C093" | b"C094") {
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
        result.sounds.sort_by_key(|e| e.frame);
        result.parameters.sort_by_key(|p| p.0);
        Ok(result)
    }

    pub(super) fn ended(&self, frame: f64) -> bool {
        self.sounds
            .last()
            .is_none_or(|event| event.frame as f64 <= frame)
            && self.parameters.iter().all(|(start, _, duration, _)| {
                *start as f64 + f64::from((*duration).max(0)) <= frame
            })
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
        self.script = script;
        self.sound_cursor = 0;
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
