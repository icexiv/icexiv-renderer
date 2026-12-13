//! Local CTTL clock. Branch selection belongs to the host.
use super::{Actor, sections, u32_at};
use crate::{
    assets::formats::tmb::{Operation, decode_command},
    scene::timeline::visual::sample_curve,
};
use anyhow::{Context, Result, ensure};
use icexiv_data::tmb::{Timeline, TimelineLimits};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub translation: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cue {
    Placement(Transform),
    Shot {
        name: String,
        curve: u32,
        near: f32,
        far: f32,
    },
    Clip {
        name: String,
        from: f32,
        to: f32,
    },
    Timeline(String),
    Dialogue {
        text_id: String,
    },
    Effect(String),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub actor: Actor,
    pub track: u16,
    pub id: u16,
    pub start: i32,
    /// Exclusive command end. A text trigger need not span the UI reading time.
    pub end: i32,
    pub cue: Cue,
}

#[derive(Debug, PartialEq)]
pub struct Camera {
    pub command: u16,
    pub position: [f32; 3],
    pub rotation_degrees: [f32; 3],
    pub lens: f32,
    pub near: f32,
    pub far: f32,
    /// Full channel identifiers include the node and parent of the camera rig.
    pub channels: BTreeMap<u32, f32>,
}

impl Camera {
    pub fn fov_radians(&self) -> f32 {
        2. * (7.001510_f32 / self.lens).atan()
    }
}

#[derive(Debug)]
pub struct Subtitle<'a> {
    pub text_id: &'a str,
    pub start: i32,
    pub end: i32,
}

#[derive(Debug, Default)]
pub struct Frame<'a> {
    pub time: f64,
    /// Preview estimate until the next text trigger or end of this CTTL.
    pub subtitle: Option<Subtitle<'a>>,
    pub camera: Option<Camera>,
    pub actors: BTreeMap<u32, Transform>,
    pub(super) placed_at: BTreeMap<u32, i32>,
    pub active: Vec<(&'a Event, f32)>,
    pub crossed: Vec<&'a Event>,
}

type Channels = BTreeMap<u32, Vec<[f32; 5]>>;
pub struct CutscenePlayer {
    events: Vec<Event>,
    curves: BTreeMap<u32, Channels>,
    duration_frames: u16,
    time: Option<f64>,
}

fn float(data: &[u8], at: usize) -> Result<f32> {
    let value = f32::from_bits(u32_at(data, at)?);
    ensure!(value.is_finite(), "non-finite CTTL value");
    Ok(value)
}

fn relative(bytes: &[u8], base: usize, offset: u32) -> Result<&[u8]> {
    bytes
        .get(base..)
        .and_then(|s| s.get(offset as usize..))
        .context("CTTL relative offset")
}

fn channels(bytes: &[u8], base: usize, p: &[u8], budget: &mut usize) -> Result<Channels> {
    let headers = relative(bytes, base + 4, u32_at(p, 4)?)?;
    let count = u32_at(p, 8)? as usize;
    ensure!(
        count <= 256 && count <= headers.len() / 16,
        "invalid TMFC channel count"
    );
    let mut out = Channels::new();
    for i in 0..count {
        let h = &headers[i * 16..];
        let tag = u32_at(h, 4)?;
        let keys = relative(h, 0, u32_at(h, 8)?)?;
        let n = u32_at(h, 12)? as usize;
        ensure!(n > 0 && n <= keys.len() / 24, "invalid TMFC keys");
        *budget = budget.checked_sub(n).context("camera key budget")?;
        let mut values = Vec::with_capacity(n);
        for k in keys[..24 * n].chunks_exact(24) {
            let mode = u32_at(k, 0)?;
            let time = float(k, 4)?;
            ensure!(
                mode <= 1 && values.last().is_none_or(|v: &[f32; 5]| v[0] <= time),
                "unsupported TMFC keys"
            );
            values.push([
                time,
                float(k, 12)?,
                float(k, 16)?,
                float(k, 20)?,
                mode as f32,
            ]);
        }
        ensure!(out.insert(tag, values).is_none(), "duplicate TMFC channel");
    }
    Ok(out)
}

impl CutscenePlayer {
    /// Select a CTTL by section order. Conditional tracks are opt-in by TMTR id.
    pub fn parse(data: &[u8], index: usize, enabled: &[u16]) -> Result<Self> {
        let (actors, sections) = sections(data)?;
        let bytes = *sections.get(index).context("missing CTTL")?;
        let timelines = Timeline::parse_sequence(bytes, TimelineLimits::default())?;
        ensure!(timelines.len() == 1, "expected one CTTL timeline");
        let t = &timelines[0];
        let header = t
            .entries
            .first()
            .filter(|e| e.tag == *b"TMDH")
            .context("missing TMDH")?;
        let duration_frames = u32_at(header.payload, 4)? as u16;
        let mut events = Vec::new();
        let mut curves = BTreeMap::new();
        let mut budget = 1_000_000;
        let mut refs = BTreeMap::new();
        for e in &t.entries {
            if e.tag == *b"TMFC" {
                ensure!(
                    refs.insert(u32_at(e.payload, 0)? & 65535, e).is_none(),
                    "duplicate TMFC"
                );
            }
        }
        for link in t.command_links(4 << 20, 100_000)? {
            let e = &t.entries[link.command];
            let p = e.payload;
            let track = t.track(link.track)?;
            if track.conditions().is_some_and(|c| c.len() > 0) && !enabled.contains(&track.id) {
                continue;
            }
            let name = |at| -> Result<String> {
                let s = relative(bytes, e.offset + 8, u32_at(p, at)?)?;
                let n = s
                    .iter()
                    .take(1024)
                    .position(|&b| b == 0)
                    .context("unterminated CTTL name")?;
                Ok(std::str::from_utf8(&s[..n])?.to_owned())
            };
            let cue = match &e.tag {
                b"C018" => {
                    let cmd = decode_command(e.tag, p)
                        .map_err(anyhow::Error::msg)?
                        .unwrap();
                    let Operation::LayoutTransform {
                        translation,
                        rotation,
                        scale,
                    } = cmd.operation
                    else {
                        unreachable!()
                    };
                    ensure!(
                        translation
                            .iter()
                            .chain(&rotation)
                            .chain(&scale)
                            .all(|v| v.is_finite()),
                        "invalid C018"
                    );
                    Cue::Placement(Transform {
                        translation,
                        rotation,
                        scale,
                    })
                }
                b"C004" => {
                    ensure!(matches!(p.len(), 96 | 136), "unknown C004");
                    let curve = u32_at(p, 12)?;
                    if let std::collections::btree_map::Entry::Vacant(slot) = curves.entry(curve) {
                        let fc = refs.get(&curve).context("missing camera TMFC")?;
                        slot.insert(channels(bytes, fc.offset + 8, fc.payload, &mut budget)?);
                    }
                    Cue::Shot {
                        name: name(16)?,
                        curve,
                        near: float(p, 20)?,
                        far: float(p, 24)?,
                    }
                }
                b"C010" => Cue::Clip {
                    name: name(24)?,
                    from: float(p, 16)?,
                    to: float(p, 20)?,
                },
                b"C002" => Cue::Timeline(name(16)?),
                b"C048" => Cue::Dialogue { text_id: name(36)? },
                b"C049" => Cue::Effect(name(16)?),
                _ => continue,
            };
            let actor = *actors
                .get(&u32_at(t.entries[link.actor].payload, 8)?)
                .context("unknown CTTL actor")?;
            let clock = u32_at(p, 0)?;
            let start = i32::from(t.actor(link.actor)?.start)
                + i32::from(track.start)
                + i32::from((clock >> 16) as i16);
            let end = start
                .checked_add(i32::try_from(u32_at(p, 4)?)?)
                .context("CTTL end overflow")?;
            events.push(Event {
                actor,
                track: track.id,
                id: clock as u16,
                start,
                end,
                cue,
            });
        }
        events.sort_by_key(|e| e.start);
        Ok(Self {
            events,
            curves,
            duration_frames,
            time: None,
        })
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }
    pub fn duration_frames(&self) -> u16 {
        self.duration_frames
    }

    /// Rebuild held placements and active windows without firing historical triggers.
    pub fn seek(&mut self, frame: f64) -> Result<Frame<'_>> {
        ensure!(frame.is_finite(), "invalid CTTL frame");
        self.time = Some(frame);
        Ok(self.sample(frame, None))
    }
    /// Advance by fractional timeline frames. The host controls playback speed.
    pub fn advance(&mut self, frames: f64) -> Result<Frame<'_>> {
        let previous = self.time.unwrap_or(f64::NEG_INFINITY);
        let frame = self.time.unwrap_or(0.) + frames;
        ensure!(frames >= 0. && frame.is_finite(), "invalid CTTL delta");
        self.time = Some(frame);
        Ok(self.sample(frame, Some(previous)))
    }
    fn sample(&self, frame: f64, previous: Option<f64>) -> Frame<'_> {
        let mut out = Frame {
            time: frame,
            ..Default::default()
        };
        if frame < f64::from(self.duration_frames) {
            let mut dialogue = self
                .events
                .iter()
                .filter_map(|e| match &e.cue {
                    Cue::Dialogue { text_id } => Some((e.start, text_id.as_str())),
                    _ => None,
                })
                .peekable();
            while let Some((start, text_id)) =
                dialogue.next_if(|(start, _)| f64::from(*start) <= frame)
            {
                let end = dialogue
                    .peek()
                    .map_or(i32::from(self.duration_frames), |d| {
                        d.0.min(i32::from(self.duration_frames))
                    });
                out.subtitle = Some(Subtitle {
                    text_id,
                    start,
                    end,
                });
            }
        }
        for e in self
            .events
            .iter()
            .take_while(|e| f64::from(e.start) <= frame)
        {
            if previous.is_some_and(|p| p < f64::from(e.start)) {
                out.crossed.push(e)
            }
            if let Cue::Placement(pose) = e.cue {
                out.actors.insert(e.actor.key, pose);
                out.placed_at.insert(e.actor.key, e.start);
            }
            if frame >= f64::from(e.end) {
                continue;
            }
            let local = (frame - f64::from(e.start)) as f32;
            out.active.push((e, local));
            if let Cue::Shot {
                curve, near, far, ..
            } = e.cue
            {
                let channels: BTreeMap<_, _> = self.curves[&curve]
                    .iter()
                    .map(|(&id, keys)| (id, sample_curve(keys, local)))
                    .collect();
                let vector = |base: u32| -> Option<[f32; 3]> {
                    Some([
                        *channels.get(&base)?,
                        *channels.get(&(base + 1))?,
                        *channels.get(&(base + 2))?,
                    ])
                };
                out.camera = match (
                    vector(0xff010840),
                    vector(0xff010843),
                    channels.get(&0xffff0974),
                ) {
                    (Some(position), Some(rotation_degrees), Some(&lens)) => Some(Camera {
                        command: e.id,
                        position,
                        rotation_degrees,
                        lens,
                        near,
                        far,
                        channels,
                    }),
                    _ => None,
                }
            }
        }
        out
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::assets::{Resource, SqPackResource};
    #[test]
    fn retail_camera_cuts_and_dialogue_seek() -> Result<()> {
        let Ok(root) = std::env::var("XIV_GAME_DIR") else {
            return Ok(());
        };
        let mut game = SqPackResource::from_existing(root);
        for (stem, index, cut, movement) in [
            ("clsarm60010", 8, 120., 130.),
            ("clsgld60010", 6, 100., 145.),
        ] {
            let raw = game.read(&format!("cut/ex1/{}/{stem}/{stem}.cutb", &stem[..6]))?;
            let mut player = CutscenePlayer::parse(&raw, index, &[])?;
            if index == 8 {
                let mid = player.seek(60.)?.camera.unwrap();
                assert!((mid.position[0] - 5.260387).abs() < 1e-5);
                assert!((mid.fov_radians() - 0.394874).abs() < 1e-4);
                assert!(player.seek(158.)?.active.iter().any(|(e,_)| matches!(&e.cue,Cue::Dialogue{text_id} if text_id=="TEXT_CLSARM600_02042_BLANSTYR_000_159") && e.end==159));
            }
            let before = player.seek(cut - 1.)?.camera.unwrap();
            let after = player.seek(cut)?.camera.unwrap();
            assert_ne!(before.command, after.command);
            assert_ne!(before.position, after.position);
            assert_eq!(player.seek(cut - 1.)?.camera.unwrap(), before);
            let a = player.seek(movement - 1.)?.actors;
            let b = player.seek(movement)?.actors;
            assert_ne!(a[&0xff000008].translation, b[&0xff000008].translation);
            assert_eq!(player.duration_frames(), if index == 8 { 310 } else { 225 });
            let first_text = if index == 8 { 158. } else { 30. };
            let next = if index == 8 { 270 } else { 65 };
            assert!(player.seek(first_text - 0.5)?.subtitle.is_none());
            let held = player.seek(first_text + 2.)?.subtitle.unwrap();
            assert_eq!((held.start, held.end), (first_text as i32, next));
            assert_eq!(player.seek(next as f64)?.subtitle.unwrap().start, next);
            assert!(
                player
                    .seek(player.duration_frames() as f64)?
                    .subtitle
                    .is_none()
            );
            player.seek(0.)?;
            assert!(
                !player
                    .advance(first_text - 0.5)?
                    .crossed
                    .iter()
                    .any(|e| matches!(e.cue, Cue::Dialogue { .. }))
            );

            assert!(
                player.advance(1.)?.crossed.iter().any(
                    |e| matches!(&e.cue,Cue::Dialogue{text_id} if text_id.starts_with("TEXT_"))
                )
            );
            assert!(player.advance(0.)?.crossed.is_empty());
        }
        Ok(())
    }
}
