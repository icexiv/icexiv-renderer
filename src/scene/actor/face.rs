//! C010 facial expressions sampled on the attached face rig at action time.
use super::partial::PartialClip;
use crate::assets::AsyncResource;
use crate::scene::{
    Entity,
    timeline::{ClipWindow, NamedClip, Preview, clip_windows},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc};

#[derive(Deserialize)]
pub struct FaceClip {
    pub sklb: String,
    pub pap: String,
    #[serde(flatten)]
    pub clip: NamedClip,
}

#[derive(Default)]
pub struct FaceLayer {
    windows: Vec<(ClipWindow, String, Arc<PartialClip>)>,
    loop_range: Option<[f64; 2]>,
}

impl FaceLayer {
    pub async fn load(
        entity: &Entity,
        clips: Vec<FaceClip>,
        preview: &Preview,
        source: &impl AsyncResource,
    ) -> Result<Self> {
        let (paths, clips): (Vec<_>, Vec<_>) =
            clips.into_iter().map(|c| ((c.sklb, c.pap), c.clip)).unzip();
        let (windows, warnings) = clip_windows(clips, preview)?;
        ensure!(warnings.is_empty(), "facial C010: {}", warnings.join(", "));
        ensure!(
            windows.windows(2).all(|p| p[0].end <= p[1].start),
            "overlapping facial C010 windows"
        );
        let mut cache = HashMap::new();
        let mut total = 0;
        let mut layer = Self {
            windows: Vec::new(),
            loop_range: preview.loop_range,
        };
        for window in windows {
            let (path, pap) = &paths[window.occurrence];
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
            layer.windows.push((window, path.clone(), clip));
        }
        Ok(layer)
    }

    pub(in crate::scene) fn active(&self, path: &str, mut t: f64) -> Option<(&PartialClip, f32)> {
        if let Some([start, end]) = self.loop_range
            && end > start
            && t >= end
        {
            t = start + (t - start) % (end - start);
        }
        self.windows.iter().find_map(|(w, rig, clip)| {
            (rig == path && w.start <= t && t < w.end)
                .then(|| (clip.as_ref(), ((t - w.start) as f32).min(clip.duration())))
        })
    }
}
