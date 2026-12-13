//! C010 facial expressions sampled on the attached face rig at action time.
use super::partial::PartialClip;
use crate::assets::AsyncResource;
use crate::scene::{
    Entity,
    timeline::{ClipWindow, NamedClip, Preview, reachable_clip_windows},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

#[derive(Deserialize)]
pub struct FaceClip {
    pub sklb: String,
    pub pap: String,
    #[serde(rename = "sourceFrames")]
    pub source_frames: Option<[f32; 2]>,
    #[serde(default, rename = "neutralBlendFrames")]
    pub neutral_blend_frames: u8,
    #[serde(flatten)]
    pub clip: NamedClip,
}

impl FaceClip {
    fn source_time(&self, units: f64) -> (f64, f64) {
        let leaf = self
            .clip
            .chain
            .last()
            .expect("reachable window has a command");
        let start: i64 = self
            .clip
            .chain
            .iter()
            .map(|link| {
                i64::from(link.actor_start) + i64::from(link.track_start) + i64::from(link.start)
            })
            .sum();
        (start as f64 / units, f64::from(leaf.duration) / units)
    }
}

struct Window {
    command: ClipWindow,
    neutral_blend: f64,
    line: LineEnvelope,
    handoff: Option<f64>,
    clip: Arc<PartialClip>,
    // Start and duration before C002 clipping, in preview seconds.
    source: (f64, f64),
    frames: Option<[f32; 2]>,
}

impl Window {
    fn sample_time(&self, time: f64) -> f32 {
        let (start, duration) = self.source;
        if let Some([first, last]) = self.frames {
            let progress = ((time - start) / duration).clamp(0., 1.);
            let frame = f64::from(first) + (f64::from(last) - f64::from(first)) * progress;
            return (frame * f64::from(self.clip.frame_duration()))
                .clamp(0., f64::from(self.clip.duration())) as f32;
        }
        ((time - start) as f32).min(self.clip.duration())
    }
}

#[derive(Clone, Copy, Default)]
struct LineEnvelope {
    start: f64,
    attack: f64,
    end: f64,
    release: f64,
}

impl LineEnvelope {
    fn gain(self, time: f64) -> f32 {
        ease(time - self.start, self.attack) * ease(self.end - time, self.release)
    }
}

/// The preceding branch's end is fixed when the new control starts. Recomputing
/// it from whichever sibling is still live produces a jump in a three-way blend.
fn handoff_gain(start: f64, end: f64, previous_end: Option<f64>, time: f64) -> f32 {
    let Some(previous_end) = previous_end else {
        return 1.;
    };
    let elapsed = time - start;
    if end < previous_end {
        // Return to the continuing branch on exit from a contained window.
        ease(elapsed.min(end - time), (end - start) * 0.5)
    } else {
        ease(elapsed, previous_end - start)
    }
}

fn ease(elapsed: f64, duration: f64) -> f32 {
    if duration <= 0. {
        return 1.;
    }
    let u = (elapsed / duration).clamp(0., 1.);
    (u * u * (3. - 2. * u)) as f32
}

#[derive(Default)]
pub struct FaceLayer {
    windows: HashMap<String, BTreeMap<u16, Vec<Window>>>,
    loop_range: Option<[f64; 2]>,
    end: f64,
    pub(in crate::scene) warnings: Vec<String>,
}

impl FaceLayer {
    pub async fn load(
        entity: &Entity,
        clips: Vec<FaceClip>,
        preview: &Preview,
        source: &impl AsyncResource,
    ) -> Result<Self> {
        let (windows, warnings) = reachable_clip_windows(clips.iter().map(|c| &c.clip), preview)?;
        let mut cache = HashMap::new();
        let mut total = 0;
        let mut layer = Self {
            windows: HashMap::new(),
            loop_range: preview.loop_range,
            end: windows
                .iter()
                .map(|w| match preview.loop_range {
                    Some([lo, hi]) if w.start < hi && lo < w.end => f64::INFINITY,
                    Some([_, hi]) if w.start >= hi => 0.,
                    _ => w.end,
                })
                .fold(0., f64::max),
            warnings,
        };
        for window in windows {
            let occurrence = &clips[window.occurrence];
            let (path, pap) = (&occurrence.sklb, &occurrence.pap);
            ensure!(
                occurrence
                    .source_frames
                    .is_none_or(|range| range.iter().all(|f| f.is_finite())),
                "nonfinite facial C010 source frames"
            );
            let key = (path, pap, window.name.clone());
            let clip = if let Some(loaded) = cache.get(&key) {
                Arc::clone(loaded)
            } else {
                let (_, rig) = entity
                    .actor_partial_rigs()
                    .find(|(p, _)| *p == path)
                    .with_context(|| format!("actor has no attached facial skeleton {path}"))?;
                let bytes = source.read(pap).await?;
                total += bytes.len();
                ensure!(
                    total <= super::MAX_BUNDLE_BYTES && cache.len() < 64,
                    "face clip budget exceeded"
                );
                let loaded = Arc::new(PartialClip::load_face(path, rig, &bytes, &window.name)?);
                cache.insert(key, loaded.clone());
                loaded
            };
            layer
                .windows
                .entry(path.clone())
                .or_default()
                .entry(clip.motion_line())
                .or_default()
                .push(Window {
                    command: window,
                    neutral_blend: f64::from(occurrence.neutral_blend_frames)
                        / preview.units_per_second,
                    line: LineEnvelope::default(),
                    handoff: None,
                    clip,
                    source: occurrence.source_time(preview.units_per_second),
                    frames: occurrence.source_frames,
                });
        }
        for line in layer
            .windows
            .values_mut()
            .flat_map(|lines| lines.values_mut())
        {
            let mut rest = line.as_mut_slice();
            while let Some(first) = rest.first() {
                let start = first.command.start;
                let attack = first.neutral_blend;
                let mut end = first.command.end;
                let mut release = first.neutral_blend;
                let mut count = 1;
                for w in &rest[1..] {
                    if w.command.start >= end {
                        break;
                    }
                    if w.command.end >= end {
                        end = w.command.end;
                        release = w.neutral_blend;
                    }
                    count += 1;
                }
                let (run, next) = rest.split_at_mut(count);
                let mut previous_start = None;
                let mut previous_end = start;
                for w in run {
                    w.line = LineEnvelope {
                        start,
                        attack,
                        end,
                        release,
                    };
                    if previous_end > w.command.start && previous_start != Some(w.command.start) {
                        w.handoff = Some(previous_end);
                    }
                    previous_start = Some(w.command.start);
                    previous_end = previous_end.max(w.command.end);
                }
                rest = next;
            }
        }
        Ok(layer)
    }

    pub(in crate::scene) fn finished(&self, age: f64) -> bool {
        age >= self.end
    }

    pub(in crate::scene) fn active<'a>(
        &'a self,
        path: &str,
        mut t: f64,
    ) -> impl Iterator<Item = (&'a PartialClip, f32, f32)> + use<'a> {
        if let Some([start, end]) = self.loop_range
            && end > start
            && t >= end
        {
            t = start + (t - start) % (end - start);
        }
        self.windows.get(path).into_iter().flat_map(move |lines| {
            lines.values().flat_map(move |line| {
                let mut samples = Vec::new();
                for w in line
                    .iter()
                    .filter(|w| w.command.start <= t && t < w.command.end)
                {
                    samples.push((
                        w,
                        handoff_gain(w.command.start, w.command.end, w.handoff, t),
                    ));
                }
                // Each incoming control fades the entire preceding branch on this line.
                let mut remaining = 1.;
                for (_, gain) in samples.iter_mut().rev() {
                    let incoming = *gain;
                    *gain *= remaining;
                    remaining *= 1. - incoming;
                }
                samples.into_iter().filter_map(move |(w, gain)| {
                    let gain = gain * w.line.gain(t);
                    (gain > 0.).then(|| (w.clip.as_ref(), w.sample_time(t), gain))
                })
            })
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
pub(crate) fn retail_expression(
    game: &mut crate::assets::SqPackResource,
    race: &str,
    rig_id: &str,
    name: &str,
) -> Result<(crate::assets::ModelSkeleton, Vec<[f32; 16]>, [[f32; 2]; 6])> {
    use crate::assets::{Resource, load_skeleton_from_sklb_bytes};
    let path = format!("chara/human/{race}/skeleton/face/{rig_id}/skl_{race}{rig_id}.sklb");
    let sk = load_skeleton_from_sklb_bytes(&game.read(&path)?)?;
    let base = load_skeleton_from_sklb_bytes(&game.read(&format!(
        "chara/human/{race}/skeleton/base/b0001/skl_{race}b0001.sklb"
    ))?)?;
    let mut rig = super::partial::PartialRig::new(path.clone(), sk.clone(), &base, None, false)?;
    assert!(rig.wrinkle_weights().iter().flatten().all(|v| v.abs() < 1e-6));
    let bytes = game.read(&format!(
        "chara/human/{race}/animation/{rig_id}/nonresident/{name}.pap"
    ))?;
    let clip = PartialClip::load_face(&path, &sk, &bytes, &format!("cfxf_{name}"))?;
    rig.sample_action(std::iter::once((&clip, clip.duration(), 1.)))?;
    let matrices = (0..sk.bone_count())
        .map(|i| rig.skin_delta(i).to_cols_array())
        .collect();
    let weights = rig.wrinkle_weights();
    eprintln!("{race} {name} {weights:?}");
    Ok((sk, matrices, weights))
}
