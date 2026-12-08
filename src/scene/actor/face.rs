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
    #[serde(flatten)]
    pub clip: NamedClip,
}

impl FaceClip {
    fn source_time(&self, units: f64) -> Option<([f32; 2], f64, f64)> {
        let frames = self.source_frames?;
        let leaf = self.clip.chain.last()?;
        let start: i64 = self
            .clip
            .chain
            .iter()
            .map(|link| {
                i64::from(link.actor_start) + i64::from(link.track_start) + i64::from(link.start)
            })
            .sum();
        Some((
            frames,
            start as f64 / units,
            f64::from(leaf.duration) / units,
        ))
    }
}

struct Window {
    command: ClipWindow,
    clip: Arc<PartialClip>,
    // Start and duration before C002 clipping, in preview seconds.
    source: Option<([f32; 2], f64, f64)>,
}

impl Window {
    fn sample_time(&self, time: f64) -> f32 {
        if let Some(([first, last], start, duration)) = self.source {
            let progress = ((time - start) / duration).clamp(0., 1.);
            let frame = f64::from(first) + (f64::from(last) - f64::from(first)) * progress;
            return (frame * f64::from(self.clip.frame_duration()))
                .clamp(0., f64::from(self.clip.duration())) as f32;
        }
        ((time - self.command.start) as f32).min(self.clip.duration())
    }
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
                    clip,
                    source: occurrence.source_time(preview.units_per_second),
                });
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
                let mut previous: Option<&ClipWindow> = None;
                for w in line
                    .iter()
                    .filter(|w| w.command.start <= t && t < w.command.end)
                {
                    let start = w.command.start;
                    let gain = match previous {
                        Some(outgoing) if outgoing.start < start => {
                            let u = ((t - start) / (outgoing.end - start)).clamp(0., 1.);
                            (u * u * (3. - 2. * u)) as f32
                        }
                        _ => 1.,
                    };
                    samples.push((w.clip.as_ref(), w.sample_time(t), gain));
                    previous = Some(&w.command);
                }
                // Each incoming control fades the entire preceding branch on this line.
                let mut remaining = 1.;
                for (_, _, gain) in samples.iter_mut().rev() {
                    let incoming = *gain;
                    *gain *= remaining;
                    remaining *= 1. - incoming;
                }
                samples.into_iter().filter(|(_, _, gain)| *gain > 0.)
            })
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
