//! Deterministic offline rendering. One trigger renders a bounded stereo buffer.
//! The caller supplies the per-sound trigger ordinal for Cycle and GroupOrder.
use super::dsp::{Biquad, Pass};
use super::*;
use crate::assets::formats::scd::{Command, Parameter, Scd, Sound};
use glam::Vec3;
use std::collections::BTreeMap;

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

struct Random(u32, Option<[u32; 4]>);
impl Random {
    // Win32 0x14099e5d0, called by the sound chooser with (0,100).
    // Track parameter variation has its own deterministic preview stream.
    fn selection(&mut self, total: u32) -> u32 {
        if let Some([x, y, z, w]) = self.1 {
            let t = x ^ (x << 11);
            let next = w ^ (w >> 19) ^ t ^ (t >> 8);
            self.1 = Some([y, z, w, next]);
            ((next & 65535) * total) >> 16
        } else {
            self.range(0, total - 1)
        }
    }
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0
    }
    fn range(&mut self, lo: u32, hi: u32) -> u32 {
        let width = lo.abs_diff(hi) as u64 + 1;
        lo.min(hi) + ((self.next() as u64 * width) >> 32) as u32
    }
}

fn select(
    sound: &Sound,
    trigger: usize,
    rng: &mut Random,
    previous: Option<usize>,
) -> Result<Vec<usize>> {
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
            let index = if sound.kind == 13 {
                trigger % groups.len()
            } else {
                let uniform = groups.iter().all(|g| g.1 == 0);
                let mut weights = Vec::new();
                let mut last = 0;
                for (_, limit, _) in &groups {
                    ensure!(*limit >= last, "decreasing random thresholds");
                    weights.push(if uniform { 1 } else { u32::from(*limit - last) });
                    last = *limit;
                }
                let mut roll = rng.selection(weights.iter().sum());
                let chosen = weights
                    .iter()
                    .position(|&weight| {
                        if roll < weight {
                            return true;
                        }
                        roll -= weight;
                        false
                    })
                    .context("invalid route weights")?;
                // 0x141e8fb4a..0x141e8fbb2 compares the previous track,
                // falling back to the first largest positive threshold delta.
                let track = |i: usize| routes[groups[i].2[0]].track;
                if previous.is_some_and(|i| groups[chosen].2.contains(&i)) {
                    let mut best = chosen;
                    let mut max = 0;
                    for (i, &weight) in weights.iter().enumerate() {
                        if track(i) != track(chosen) && weight > max {
                            best = i;
                            max = weight;
                        }
                    }
                    best
                } else {
                    chosen
                }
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

struct Voice {
    audio: Option<DecodedAudio>,
    filter: Option<Biquad>,
    phase: Option<f64>,
    looping: bool,
    controls: [Ramp; 3],
    variation: [f32; 3],
    gain: f32,
    release: usize,
    envelope: Ramp,
    stop: usize,
}

impl Voice {
    fn add(&mut self, output: &mut [f32], start: usize, end: usize, mix: Mix) -> Result<()> {
        let Some(mut pos) = self.phase else {
            return Ok(());
        };
        let a = self.audio.as_ref().context("missing SCD wave at key-on")?;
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
            let [left, right] = if let Some(filter) = &mut self.filter {
                filter.process([left, right])
            } else {
                [left, right]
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
        playback: &mut Playback,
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
        let mut steps = 0;
        while pc < program.len() && t < mix.frames {
            steps += 1;
            ensure!(steps <= 4_000_000, "track instruction budget exceeded");
            let cmd = program[pc].1;
            pc += 1;
            match cmd {
                Set(Parameter::FrontRear, ..)
                | Version(_)
                | ModulationOff(_)
                | ChannelVolume
                | VolumeCurve => {}
                Filter {
                    kind,
                    cutoff,
                    resonance,
                    gain,
                } => {
                    // Win32 dispatch 0x141e877e1 reads an integer and three floats.
                    // Mode and frequency calibration are preview assumptions.
                    self.filter = if playback.router.bypass_filters || kind == 0 {
                        None
                    } else {
                        let pass = match kind {
                            1 => Pass::Low,
                            2 => Pass::High,
                            3 => Pass::Band,
                            _ => bail!("unsupported filter mode {kind}"),
                        };
                        Some(Biquad::new(pass, cutoff, resonance.recip(), gain)?)
                    };
                }
                Set(p, value, time) => self.controls[p as usize].set(t, value, frames(time.into())),
                Random(p, lo, hi) => {
                    self.variation[p as usize] =
                        lo + (hi - lo) * (playback.rng.next() as f64 / 4294967296.) as f32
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
                        playback.rng.range(time, upper)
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
                        playback.rng.range(lo, hi).saturating_sub(1)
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
                InnerSound(bank, index) => {
                    let nested = Mix {
                        frames: mix.frames - t,
                        spatial: Spatial::default(),
                        ..mix
                    };
                    self.audio = Some(playback.render(nested, bank, index.into())?);
                    self.phase = Some(0.);
                    self.envelope = Ramp::constant(1.);
                    self.stop = mix.frames;
                    self.looping = false;
                }
                Unknown64(_) | Modulation(_) => bail!("unsupported SCD command {cmd:?}"),
                External(bank, index) => {
                    let wave = playback
                        .router
                        .bank(bank)?
                        .waves
                        .get(usize::try_from(index).context("external wave list unsupported")?)
                        .context("missing external wave")?;
                    self.audio = Some(wave.decode()?);
                    self.phase = None;
                }
                End => break,
            }
        }
        self.add(out, t, mix.frames, mix)
    }
}

impl Mix {
    /// Interleaved stereo f32, unclipped. The requested length bounds infinite loops.
    pub fn render(self, scd: &Scd<'_>, sound_index: usize) -> Result<DecodedAudio> {
        Router::new([scd])?.render(self, scd.number, sound_index)
    }
}

/// Banks are keyed by the SCD header number. Keep this router between triggers
/// to exclude the previous random group without consuming extra random draws.
pub struct Router<'a> {
    banks: BTreeMap<u16, &'a Scd<'a>>,
    pub(super) previous: BTreeMap<(u16, usize), usize>,
    /// Optional four-word Win32 selection state, advanced on successful triggers.
    pub selection_state: Option<[u32; 4]>,
    pub no_repeat: bool,
    pub bypass_filters: bool,
    pub bus_gains: BTreeMap<u8, f32>,
}
impl<'a> Router<'a> {
    pub fn new(banks: impl IntoIterator<Item = &'a Scd<'a>>) -> Result<Self> {
        let mut map = BTreeMap::new();
        for bank in banks {
            ensure!(
                map.insert(bank.number, bank).is_none(),
                "ambiguous SCD bank"
            );
        }
        Ok(Self {
            banks: map,
            previous: Default::default(),
            selection_state: None,
            no_repeat: true,
            bypass_filters: false,
            bus_gains: Default::default(),
        })
    }
    fn bank(&self, number: u16) -> Result<&'a Scd<'a>> {
        self.banks
            .get(&number)
            .copied()
            .with_context(|| format!("missing SCD bank {number}"))
    }
    pub fn render(&mut self, mix: Mix, bank: u16, index: usize) -> Result<DecodedAudio> {
        ensure!(
            mix.sample_rate > 0 && mix.frames > 0,
            "invalid output format"
        );
        let state = self.selection_state;
        let mut playback = Playback {
            router: self,
            rng: Random(mix.seed, state),
            stack: vec![],
            pending: BTreeMap::new(),
            remaining: 1024,
        };
        let result = playback.render(mix, bank, index)?;
        playback.router.selection_state = playback.rng.1;
        playback.router.previous.extend(playback.pending);
        Ok(result)
    }
}
struct Playback<'a, 'b> {
    router: &'b mut Router<'a>,
    rng: Random,
    stack: Vec<(u16, usize)>,
    pending: BTreeMap<(u16, usize), usize>,
    remaining: usize,
}
impl Playback<'_, '_> {
    fn render(&mut self, mix: Mix, bank: u16, sound_index: usize) -> Result<DecodedAudio> {
        let key = (bank, sound_index);
        ensure!(
            self.stack.len() < 16 && !self.stack.contains(&key),
            "recursive SCD sound"
        );
        self.remaining = self
            .remaining
            .checked_sub(1)
            .context("nested SCD work limit")?;
        self.stack.push(key);
        let scd = self.router.bank(bank)?;
        let sound = scd.sounds.get(sound_index).context("missing SCD sound")?;
        let previous = if self.router.no_repeat {
            self.pending
                .get(&key)
                .or_else(|| self.router.previous.get(&key))
                .copied()
        } else {
            None
        };
        let selected = select(sound, mix.trigger, &mut self.rng, previous)?;
        if matches!(sound.kind, 2 | 12) {
            self.pending.insert(key, selected[0]);
        }
        let mut samples = Vec::new();
        let len = mix.frames.checked_mul(2).context("mix size overflow")?;
        samples.try_reserve_exact(len)?;
        samples.resize(len, 0.);
        for i in selected {
            let route = sound.routes[i];
            let program = scd
                .tracks
                .get(route.track as usize)
                .context("missing track")?
                .commands()?;
            let audio = if route.wave == 0x4fff {
                None
            } else {
                Some(scd.wave_for(sound_index, i)?.decode()?)
            };
            let mut voice = Voice {
                filter: None,
                phase: None,
                looping: sound.attributes & 1 != 0
                    || audio.as_ref().is_some_and(|a| a.loop_start.is_some()),
                audio,
                controls: [Ramp::constant(1.), Ramp::constant(1.), Ramp::constant(0.)],
                variation: [1., 1., 0.],
                gain: sound.volume * self.router.bus_gains.get(&sound.bus).copied().unwrap_or(1.),
                release: 0,
                envelope: Ramp::constant(1.),
                stop: mix.frames,
            };
            voice.execute(&program, self, mix, &mut samples)?;
        }
        ensure!(samples.iter().all(|s| s.is_finite()), "nonfinite mix");
        self.stack.pop();
        Ok(DecodedAudio {
            sample_rate: mix.sample_rate,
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
        assert_eq!(select(&sound(1), 0, &mut Random(0, None), None)?, [0, 1, 2]);
        assert_eq!(select(&sound(4), 5, &mut Random(0, None), None)?, [2]);
        assert_eq!(select(&sound(13), 0, &mut Random(0, None), None)?, [0, 1]);
        assert_eq!(select(&sound(13), 1, &mut Random(0, None), None)?, [2]);
        for kind in [2, 12] {
            assert_eq!(select(&sound(kind), 0, &mut Random(42, None), None)?, [2]);
            assert_eq!(
                select(&sound(kind), 0, &mut Random(42, None), None)?,
                select(&sound(kind), 1, &mut Random(42, None), None)?
            );
        }
        Ok(())
    }

    #[test]
    fn scd_weighted_no_repeat_excludes_entire_layer_group() -> Result<()> {
        let s = sound(12);
        let mut rng = Random(123, None);
        let n = (0..10000)
            .filter(|_| select(&s, 0, &mut rng, None).unwrap() == [0, 1])
            .count();
        assert!((1850..2150).contains(&n));
        assert_eq!(select(&s, 0, &mut rng, Some(1))?, [2]);
        assert_eq!(select(&s, 0, &mut rng, Some(2))?, [0, 1]);
        Ok(())
    }

    #[test]
    fn scd_client_selection_replaces_repeat_with_largest_delta() -> Result<()> {
        let mut s = sound(12);
        for (i, r) in s.routes.iter_mut().enumerate() {
            r.selection = Some([[10, 45, 100][i], i as u16]);
        }
        let mut rng = Random(0, Some([1, 2, 3, 4]));
        assert_eq!(select(&s, 0, &mut rng, Some(0))?, [2]);
        assert_eq!(rng.1, Some([2, 3, 4, 2061]));
        Ok(())
    }

    #[test]
    fn scd_cross_bank_nested_timing_and_cycles() -> Result<()> {
        fn bank(number: u16, program: &[u8]) -> Scd<'_> {
            let mut s = sound(1);
            s.routes.truncate(1);
            s.routes[0].wave = 0x4fff;
            Scd {
                number,
                sounds: vec![s],
                tracks: vec![Track {
                    program,
                    first_opcode: program[0].into(),
                }],
                waves: vec![],
            }
        }
        let root = bank(1, &[3, 0, 1, 0, 0, 0, 60, 0, 2, 0, 0, 0, 0, 0]);
        let child = bank(2, &[15, 0, 3, 0, 0, 0, 7, 0, 0, 0]);
        let mut external = bank(3, &[0, 0]);
        external.waves.push(Wave {
            channels: 1,
            sample_rate: 1000,
            codec: 1,
            loop_offsets: [0, 0],
            flags: 0,
            markers: None,
            format: &[],
            data: &[0, 64],
        });
        let mix = Mix {
            frames: 3,
            sample_rate: 1000,
            seed: 0,
            trigger: 0,
            spatial: Default::default(),
        };
        let mut router = Router::new([&root, &child, &external])?;
        router.bus_gains.insert(0, 0.5);
        let pcm = router.render(mix, 1, 0)?.samples_f32;
        assert_eq!(pcm[..2], [0., 0.]);
        assert!((pcm[2] - 0.125 * 0.5_f32.sqrt()).abs() < 1e-6);
        assert_eq!(pcm[2], pcm[3]);
        assert_eq!(pcm[4..], [0., 0.]);
        let cycle = bank(2, &[60, 0, 1, 0, 0, 0, 0, 0]);
        assert!(
            Router::new([&root, &cycle])?
                .render(mix, 1, 0)
                .unwrap_err()
                .to_string()
                .contains("recursive")
        );
        assert!(mix.render(&root, 0).is_err());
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
