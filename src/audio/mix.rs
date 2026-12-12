//! Deterministic offline rendering. One trigger renders a bounded stereo buffer.
//! The caller supplies the per-sound trigger ordinal for Cycle and GroupOrder.
use super::*;
use crate::assets::formats::scd::{Command, Parameter, Scd, Sound};
use glam::Vec3;

#[derive(Clone, Copy)]
pub struct Listener {
    pub position: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
}

#[derive(Clone, Copy)]
pub struct Spatial {
    pub gain: f32,
    pub pan: f32,
}
impl Default for Spatial {
    fn default() -> Self {
        Self { gain: 1., pan: 0. }
    }
}
impl Listener {
    /// Right-handed world. Inverse distance with a one-unit reference radius.
    pub fn locate(self, source: Vec3) -> Result<Spatial> {
        let delta = source - self.position;
        let right = self
            .forward
            .cross(self.up)
            .try_normalize()
            .context("invalid listener orientation")?;
        ensure!(delta.length().is_finite(), "invalid source distance");
        Ok(Spatial {
            gain: 1. / delta.length().max(1.),
            pan: delta.normalize_or_zero().dot(right).clamp(-1., 1.),
        })
    }
}

#[derive(Clone, Copy)]
pub struct Mix {
    pub sample_rate: u32,
    pub frames: usize,
    pub seed: u32,
    pub trigger: usize,
    pub spatial: Spatial,
}

struct Random(u32);
impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0
    }
    fn range(&mut self, lo: u32, hi: u32) -> u32 {
        let width = lo.abs_diff(hi) as u64 + 1;
        lo.min(hi) + ((self.next() as u64 * width) >> 32) as u32
    }
}

fn select(sound: &Sound, trigger: usize, rng: &mut Random) -> Result<Vec<usize>> {
    let routes = &sound.routes;
    ensure!(!routes.is_empty(), "empty SCD sound");
    let n = routes.len();
    let selected = match sound.kind {
        1 | 3 | 6 => (0..n).collect(),
        4 | 5 => vec![trigger % n],
        2 | 12 | 13 => {
            // Group entries sharing a group id are simultaneous layers.
            let mut groups = Vec::<(u16, u16, Vec<usize>)>::new();
            for (i, r) in routes.iter().enumerate() {
                let [limit, id] = r.selection.context("missing SCD selection")?;
                let group = if sound.kind == 2 { i as u16 } else { id };
                if let Some(entry) = groups.iter_mut().find(|e| e.0 == group) {
                    entry.2.push(i);
                } else {
                    groups.push((group, limit, vec![i]));
                }
            }
            let last = groups.last().unwrap().1;
            let index = if sound.kind == 13 {
                trigger % groups.len()
            } else if last == 0 {
                rng.range(0, groups.len() as u32 - 1) as usize
            } else {
                let roll = rng.range(1, last.into());
                groups.iter().position(|g| u32::from(g.1) >= roll).unwrap()
            };
            groups.swap_remove(index).2
        }
        k => bail!("unsupported SCD sound type {k}"),
    };
    Ok(selected)
}

#[derive(Clone, Copy)]
struct Ramp {
    from: f32,
    to: f32,
    start: usize,
    duration: usize,
}
impl Ramp {
    fn constant(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            start: 0,
            duration: 0,
        }
    }
    fn at(self, t: usize) -> f32 {
        let age = t.saturating_sub(self.start);
        if age >= self.duration {
            self.to
        } else {
            self.from + (self.to - self.from) * (age as f32 / self.duration as f32)
        }
    }
    fn set(&mut self, t: usize, to: f32, duration: usize) {
        *self = Self {
            from: self.at(t),
            to,
            start: t,
            duration,
        };
    }
}

struct Voice<'a> {
    audio: &'a DecodedAudio,
    phase: Option<f64>,
    looping: bool,
    controls: [Ramp; 3],
    variation: [f32; 3],
    gain: f32,
    release: usize,
    envelope: Ramp,
    stop: usize,
}

impl Voice<'_> {
    fn add(&mut self, output: &mut [f32], start: usize, end: usize, mix: Mix) -> Result<()> {
        let Some(mut pos) = self.phase else {
            return Ok(());
        };
        let a = self.audio;
        let n = a.channels as usize;
        let frames = a.samples_f32.len() / n;
        let (lo, hi) = if self.looping {
            a.loop_start.zip(a.loop_end).unwrap_or((0, frames))
        } else {
            (0, frames)
        };
        ensure!(lo < hi && hi <= frames, "invalid playback range");
        for t in start..end.min(self.stop) {
            if pos >= hi as f64 {
                if !self.looping {
                    self.phase = None;
                    return Ok(());
                }
                pos = lo as f64 + (pos - lo as f64) % (hi - lo) as f64;
            }
            let i = pos as usize;
            let j = if i + 1 < hi {
                i + 1
            } else if self.looping {
                lo
            } else {
                i
            };
            let sample = |c: usize| {
                let x = a.samples_f32[i * n + c];
                x + (a.samples_f32[j * n + c] - x) * pos.fract() as f32
            };
            let volume = self.envelope.at(t)
                * self.gain
                * mix.spatial.gain
                * self.controls[0].at(t)
                * self.variation[0];
            let pan = (self.controls[2].at(t) + self.variation[2] + mix.spatial.pan).clamp(-1., 1.);
            let pitch = self.controls[1].at(t) * self.variation[1];
            ensure!(pitch.is_finite() && pitch > 0., "invalid playback rate");
            let (left, right) = if n == 2 {
                (
                    sample(0) * (1. - pan.max(0.)).sqrt(),
                    sample(1) * (1. + pan.min(0.)).sqrt(),
                )
            } else {
                let mono = (0..n).map(sample).sum::<f32>() / n as f32;
                (
                    mono * ((1. - pan) * 0.5).sqrt(),
                    mono * ((1. + pan) * 0.5).sqrt(),
                )
            };
            output[2 * t] += left * volume;
            output[2 * t + 1] += right * volume;
            pos += pitch as f64 * a.sample_rate as f64 / mix.sample_rate as f64;
        }
        self.phase = Some(pos);
        Ok(())
    }

    fn execute(
        &mut self,
        program: &[(u16, Command)],
        rng: &mut Random,
        mix: Mix,
        out: &mut [f32],
    ) -> Result<()> {
        use Command::*;
        let frames = |ms: u64| {
            ((ms.saturating_mul(mix.sample_rate.into())
                .saturating_add(500))
                / 1000)
                .min(usize::MAX as u64) as usize
        };
        let (mut ms, mut t, mut pc) = (0u64, 0, 0);
        let mut loops = Vec::new();
        while pc < program.len() && t < mix.frames {
            let cmd = program[pc].1;
            pc += 1;
            match cmd {
                Set(Parameter::FrontRear, ..)
                | Version(_)
                | ModulationOff(_)
                | Filter(_)
                | ChannelVolume
                | VolumeCurve => {}
                Set(p, value, time) => self.controls[p as usize].set(t, value, frames(time.into())),
                Random(p, lo, hi) => {
                    self.variation[p as usize] =
                        lo + (hi - lo) * (rng.next() as f64 / 4294967296.) as f32
                }
                Release(time) => self.release = frames(time.into()),
                KeyOn => {
                    self.phase = Some(0.);
                    self.envelope = Ramp::constant(1.);
                    self.stop = mix.frames;
                }
                CutOff => self.phase = None,
                KeyOff => {
                    self.envelope.set(t, 0., self.release);
                    self.stop = t.saturating_add(self.release);
                }
                Wait(time) | RandomWait(time, _) => {
                    let dt = if let RandomWait(_, upper) = cmd {
                        rng.range(time, upper)
                    } else {
                        time
                    };
                    ms = ms.saturating_add(dt.into());
                    let end = frames(ms).min(mix.frames);
                    self.add(out, t, end, mix)?;
                    t = end;
                }
                LoopStart(lo, hi) => {
                    let repeats = if lo == 0 && hi == 0 {
                        u32::MAX
                    } else {
                        rng.range(lo, hi).saturating_sub(1)
                    };
                    loops.push((pc, repeats, ms));
                }
                LoopEnd => {
                    let (back, count, previous) = loops.pop().context("unmatched LoopEnd")?;
                    if count > 0 {
                        ensure!(ms > previous, "zero-duration SCD loop");
                        loops.push((back, count - 1, ms));
                        pc = back;
                    }
                }
                InnerSound(bank, index) => bail!("inner SCD sound {bank}/{index}"),
                Unknown64(_) | Modulation(_) => bail!("unsupported SCD command {cmd:?}"),
                External(bank, index) => bail!("external SCD audio {bank}/{index}"),
                End => break,
            }
        }
        self.add(out, t, mix.frames, mix)
    }
}

impl Mix {
    /// Interleaved stereo f32, unclipped. The requested length bounds infinite loops.
    pub fn render(self, scd: &Scd<'_>, sound_index: usize) -> Result<DecodedAudio> {
        ensure!(
            self.sample_rate > 0 && self.frames > 0,
            "invalid output format"
        );
        let sound = scd.sounds.get(sound_index).context("missing SCD sound")?;
        let mut rng = Random(self.seed);
        let mut samples = Vec::new();
        let len = self.frames.checked_mul(2).context("mix size overflow")?;
        samples.try_reserve_exact(len)?;
        samples.resize(len, 0.);
        for i in select(sound, self.trigger, &mut rng)? {
            let wave = scd.wave_for(sound_index, i)?;
            let program = scd.tracks[sound.routes[i].track as usize].commands()?;
            let audio = wave.decode()?;
            let mut voice = Voice {
                audio: &audio,
                phase: None,
                looping: sound.attributes & 1 != 0 || audio.loop_start.is_some(),
                controls: [Ramp::constant(1.), Ramp::constant(1.), Ramp::constant(0.)],
                variation: [1., 1., 0.],
                gain: sound.volume,
                release: 0,
                envelope: Ramp::constant(1.),
                stop: self.frames,
            };
            voice.execute(&program, &mut rng, self, &mut samples)?;
        }
        ensure!(samples.iter().all(|s| s.is_finite()), "nonfinite mix");
        Ok(DecodedAudio {
            sample_rate: self.sample_rate,
            channels: 2,
            samples_f32: samples,
            loop_start: None,
            loop_end: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::formats::scd::{Route, Track};

    fn sound(kind: u8) -> Sound {
        Sound {
            kind,
            bus: 0,
            priority: 0,
            attributes: 0,
            volume: 1.,
            local_number: 0,
            routes: (0..3)
                .map(|i| Route {
                    wave: i,
                    track: i,
                    selection: Some([[20, 0], [20, 0], [100, 1]][i as usize]),
                })
                .collect(),
        }
    }

    #[test]
    fn scd_seed_cycle_group_selection() -> Result<()> {
        assert_eq!(select(&sound(1), 0, &mut Random(0))?, [0, 1, 2]);
        assert_eq!(select(&sound(4), 5, &mut Random(0))?, [2]);
        assert_eq!(select(&sound(13), 0, &mut Random(0))?, [0, 1]);
        assert_eq!(select(&sound(13), 1, &mut Random(0))?, [2]);
        for kind in [2, 12] {
            assert_eq!(select(&sound(kind), 0, &mut Random(42))?, [2]);
            assert_eq!(
                select(&sound(kind), 0, &mut Random(42))?,
                select(&sound(kind), 1, &mut Random(42))?
            );
        }
        Ok(())
    }

    #[test]
    fn scd_spatial_listener_rotation_and_distance() -> Result<()> {
        let l = Listener {
            position: Vec3::Y,
            forward: Vec3::NEG_Z,
            up: Vec3::Y,
        };
        let source = Vec3::Y + Vec3::X * 4.;
        let p = l.locate(source)?;
        assert_eq!((p.gain, p.pan), (0.25, 1.));
        assert_eq!(
            Listener {
                forward: Vec3::Z,
                ..l
            }
            .locate(source)?
            .pan,
            -1.
        );
        assert_eq!(l.locate(l.position)?.pan, 0.);
        assert!(
            Listener {
                forward: Vec3::Y,
                ..l
            }
            .locate(source)
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn scd_track_delay_pitch_ramp_and_loop() -> Result<()> {
        let mut program = vec![];
        for (op, words) in [
            (3u16, vec![2]),
            (1, vec![0, 0]),
            (1, vec![1f32.to_bits(), 2]),
            (2, vec![0.5f32.to_bits(), 0]),
            (7, vec![]),
            (3, vec![6]),
            (5, vec![2]),
            (12, vec![]),
            (0, vec![]),
        ] {
            program.extend(op.to_le_bytes());
            for w in words {
                program.extend(w.to_le_bytes());
            }
        }
        let track = Track {
            first_opcode: 3,
            program: &program,
        };
        for len in 0..program.len() {
            assert!(
                Track {
                    program: &program[..len],
                    ..track
                }
                .commands()
                .is_err()
            );
        }
        let wave = Wave {
            channels: 1,
            sample_rate: 1000,
            codec: 1,
            loop_offsets: [1, 2],
            flags: 0,
            markers: None,
            format: &[],
            data: &[0, 0, 0, 32, 0, 64],
        };
        let mut s = sound(1);
        s.routes.truncate(1);
        let scd = Scd {
            number: 0,
            sounds: vec![s],
            tracks: vec![track],
            waves: vec![wave],
        };
        let mix = Mix {
            sample_rate: 1000,
            frames: 11,
            seed: 1,
            trigger: 0,
            spatial: Spatial { gain: 1., pan: 1. },
        };
        let pcm = mix.render(&scd, 0)?.samples_f32;
        let right: Vec<_> = pcm
            .chunks_exact(2)
            .map(|x| {
                assert_eq!(x[0], 0.);
                x[1]
            })
            .collect();
        assert_eq!(
            right,
            [
                0., 0., 0., 0.0625, 0.25, 0.375, 0.5, 0.375, 0.25, 0.1875, 0.
            ]
        );
        Ok(())
    }
}
