//! Scene-owned authored reflection maps. Layout metadata survives moving the anchor,
//! while only the current pair of TEX payloads stays live.
use super::probes::{layouts, volume_weight};
use crate::assets::{AsyncResource, formats::lvb::Shape};
use glam::{Mat4, Vec3};
use icexiv_data::tex::{Format, Layout, Tex};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

pub const STUDIO_PROBE: &str = "chara/common/texture/offscreen_reflection.tex";
pub(crate) const LEVELS: u32 = 8;
pub(crate) const MAX_PROBE_CUBES: usize = 16;
pub(crate) const MAX_PROBE_VOLUMES: usize = 64;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ProbeVolumeEntry {
    pub inverse: Mat4,
    pub shape: Shape,
    pub fade: f32,
    pub layer: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EnvProbeMode {
    #[default]
    Procedural,
    RetailStudio,
    WorldProbe,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EnvProbeSettings {
    pub mode: EnvProbeMode,
    pub probe_specular_intensity: f32,
    /// Linear multiplier on the sampled radiance, independent of the output curve.
    pub probe_exposure_scale: f32,
    /// Radians around the positive world Y axis.
    pub probe_rotation_y: f32,
    pub probe_mip_bias: f32,
    /// Additive offset AmbientParam[5].y applied after probe radiance gain (default 0.0).
    pub probe_ambient_bias: f32,
    /// Blend AmbientParam[5].z between 3pi/4 * amb1-modulated probe (0.0) and direct replace (1.0).
    pub probe_replace_blend: f32,
    /// None uses normalized volume weights.
    pub probe_blend: Option<f32>,
    /// Scene anchor for WorldProbe in game world units.
    pub position: [f32; 3],
    /// Override the scene territory's layout for a preview.
    pub lvb: Option<String>,
    /// Primary and optional secondary game paths for Custom.
    pub paths: [Option<String>; 2],
}

impl Default for EnvProbeSettings {
    fn default() -> Self {
        Self {
            mode: EnvProbeMode::Procedural,
            probe_specular_intensity: 1.,
            probe_exposure_scale: 1.,
            probe_rotation_y: 0.,
            probe_mip_bias: 0.,
            probe_ambient_bias: 0.,
            probe_replace_blend: 1.,
            probe_blend: None,
            position: [0.; 3],
            lvb: None,
            paths: [None, None],
        }
    }
}

impl EnvProbeSettings {
    pub(crate) fn same_route(&self, other: &Self) -> bool {
        self.mode == other.mode
            && match self.mode {
                EnvProbeMode::WorldProbe => {
                    self.lvb == other.lvb && self.position == other.position
                }
                EnvProbeMode::Custom => self.paths == other.paths,
                _ => true,
            }
    }
}

struct Volume {
    inverse: Mat4,
    shape: Shape,
    fade: f32,
}

struct Candidate {
    path: String,
    center: Vec3,
    volumes: Vec<Volume>,
}

async fn candidates(source: &impl AsyncResource, path: &str) -> anyhow::Result<Vec<Candidate>> {
    crate::paths::validate_game_path(path)?;
    let data = source.read(path).await?;
    let mut result = Vec::new();
    for (parent, layout) in layouts(source, path, &data).await? {
        let mut locations = BTreeMap::new();
        for (&id, (tex, point)) in &layout.reflections {
            locations.insert(
                id,
                Candidate {
                    path: tex.clone(),
                    center: parent.transform_point3(*point),
                    volumes: vec![],
                },
            );
        }
        for volume in &layout.volumes {
            let Some(location) = locations.get_mut(&volume.location) else {
                continue;
            };
            let world = parent * volume.transform;
            let inverse = world.inverse();
            if !inverse.is_finite() {
                continue;
            }
            let shortest = world
                .x_axis
                .length()
                .min(world.y_axis.length())
                .min(world.z_axis.length());
            location.volumes.push(Volume {
                inverse,
                shape: volume.shape,
                fade: (volume.range * 0.01 / shortest).clamp(0.01, 1.),
            });
        }
        result.extend(locations.into_values());
    }
    Ok(result)
}

// Use the strongest EnvSet per location. Uncovered space is shared by nearby
// EnvLocations (including outdoor locations with no local EnvSet).
fn select(candidates: &[Candidate], point: Vec3) -> ([Option<String>; 2], f32) {
    let mut weights = BTreeMap::<&str, (f32, f32)>::new();
    for item in candidates {
        let weight = item
            .volumes
            .iter()
            .map(|v| volume_weight(v.inverse, v.shape, Vec3::ONE, v.fade, point))
            .fold(0., f32::max);
        let near = 1. / (1. + item.center.distance_squared(point));
        let entry = weights.entry(&item.path).or_default();
        entry.0 = entry.0.max(weight);
        entry.1 = entry.1.max(near);
    }
    let uncovered = (1. - weights.values().map(|v| v.0).sum::<f32>()).max(0.);
    let total = weights
        .values()
        .map(|v| v.1)
        .sum::<f32>()
        .max(f32::MIN_POSITIVE);
    let mut ranked: Vec<_> = weights
        .into_iter()
        .map(|(path, (w, n))| (path, w + uncovered * n / total, n))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.2.total_cmp(&a.2)));
    let paths = std::array::from_fn(|i| ranked.get(i).map(|v| v.0.to_owned()));
    let blend = if let [(_, a, _), (_, b, _), ..] = ranked.as_slice() {
        b / (a + b).max(f32::MIN_POSITIVE)
    } else {
        0.
    };
    (paths, blend)
}

pub(crate) struct ProbeMap {
    pub path: String,
    pub bytes: Vec<u8>,
}

impl ProbeMap {
    async fn load(source: &impl AsyncResource, path: String) -> Option<Arc<Self>> {
        crate::paths::validate_game_path(&path).ok()?;
        if !path.ends_with(".tex") {
            return None;
        }
        let bytes = source.read_optional(&path).await.ok()??;
        let tex = Tex::parse(&bytes).ok()?;
        if tex.layout() != Layout::Cube
            || tex.format() != Format::Bc7
            || tex.width() != 256
            || tex.height() != 256
            || tex.mip_count() < LEVELS as usize
            || tex
                .mips()
                .take(LEVELS as usize)
                .enumerate()
                .any(|(level, m)| {
                    let side = 256usize >> level;
                    m.image_count() != 6 || m.data().len() != side.div_ceil(4).pow(2) * 16 * 6
                })
        {
            return None;
        }
        Some(Arc::new(Self { path, bytes }))
    }
}

#[derive(Default)]
pub(crate) struct ProbeState {
    world: Option<(Option<u32>, Option<String>, Vec<Candidate>)>,
    cache: std::collections::HashMap<String, Arc<ProbeMap>>,
    pub maps: Option<[Arc<ProbeMap>; 2]>,
    pub blend: f32,
    pub volume_maps: Vec<Arc<ProbeMap>>,
    pub volumes: Vec<ProbeVolumeEntry>,
}

impl ProbeState {
    pub async fn resolve(
        &mut self,
        settings: &EnvProbeSettings,
        territory: Option<u32>,
        weather_lvb: Option<&str>,
        source: &impl AsyncResource,
    ) {
        let (mut paths, mut blend) = match settings.mode {
            EnvProbeMode::Procedural => {
                *self = Self::default();
                return;
            }
            EnvProbeMode::RetailStudio => ([Some(STUDIO_PROBE.into()), None], 0.),
            EnvProbeMode::Custom => (settings.paths.clone(), 0.),
            EnvProbeMode::WorldProbe => {
                let override_path = settings.lvb.as_deref().or(weather_lvb);
                if !self
                    .world
                    .as_ref()
                    .is_some_and(|(id, lvb, _)| *id == territory && lvb.as_deref() == override_path)
                {
                    let path = match (override_path, territory) {
                        (Some(path), _) => Some(path.to_owned()),
                        (_, Some(id)) => crate::scene::territory::lvb_path(source, id).await.ok(),
                        _ => None,
                    };
                    self.world = match path {
                        Some(path) => candidates(source, &path)
                            .await
                            .ok()
                            .map(|list| (territory, override_path.map(str::to_owned), list)),
                        None => None,
                    };
                }
                let Some((_, _, list)) = &self.world else {
                    self.maps = None;
                    self.volume_maps.clear();
                    self.volumes.clear();
                    return;
                };
                select(list, settings.position.into())
            }
        };
        // Keep layer identities stable while two overlapping weights cross.
        if settings.mode == EnvProbeMode::WorldProbe
            && let Some([a, b]) = &self.maps
            && paths[1].as_ref() == Some(&a.path)
            && paths[0].as_ref() == Some(&b.path)
        {
            paths.swap(0, 1);
            blend = 1. - blend;
        }
        let mut loaded: Vec<Arc<ProbeMap>> = Vec::new();
        for path in paths.into_iter().flatten() {
            if loaded.first().is_some_and(|m| m.path == path) {
                continue;
            }
            let existing = self
                .cache
                .get(&path)
                .cloned()
                .or_else(|| self.maps.iter().flatten().find(|map| map.path == path).cloned());
            if let Some(map) = existing {
                self.cache.insert(map.path.clone(), map.clone());
                loaded.push(map);
            } else if let Some(map) = ProbeMap::load(source, path).await {
                self.cache.insert(map.path.clone(), map.clone());
                loaded.push(map);
            }
        }
        self.blend = blend;
        self.maps = match loaded.as_slice() {
            [a, b] => Some([a.clone(), b.clone()]),
            [a] => Some([a.clone(), a.clone()]),
            _ => None,
        };
        self.volume_maps.clear();
        self.volumes.clear();
        if settings.mode == EnvProbeMode::WorldProbe
            && let Some([a, b]) = &self.maps
            && let Some((_, _, list)) = &self.world
        {
            let anchor = Vec3::from(settings.position);
            // Layer 0 and 1 preserve the anchor fallback pair so uncovered space
            // and origin-centered previews stay consistent with the anchor selection.
            let mut path_to_layer = BTreeMap::<String, u32>::new();
            let mut volume_maps = Vec::with_capacity(MAX_PROBE_CUBES);
            path_to_layer.insert(a.path.clone(), 0);
            volume_maps.push(a.clone());
            if b.path != a.path {
                path_to_layer.insert(b.path.clone(), 1);
                volume_maps.push(b.clone());
            } else {
                // Keep layer 1 populated with a duplicate so the 2-layer fallback always
                // has a valid layer 1 when there are >= 2 cubes.
                volume_maps.push(a.clone());
            }

            // Rank candidate paths with local volumes by proximity to the scene anchor.
            let mut ranked_paths: Vec<(&str, f32)> = list
                .iter()
                .filter(|c| !c.volumes.is_empty())
                .map(|c| (c.path.as_str(), c.center.distance_squared(anchor)))
                .collect();
            ranked_paths.sort_by(|x, y| x.1.total_cmp(&y.1).then_with(|| x.0.cmp(y.0)));
            for (path, _) in ranked_paths {
                if volume_maps.len() >= MAX_PROBE_CUBES {
                    break;
                }
                if path_to_layer.contains_key(path) {
                    continue;
                }
                let map = if let Some(cached) = self.cache.get(path) {
                    Some(cached.clone())
                } else {
                    ProbeMap::load(source, path.to_owned()).await.inspect(|m| {
                        self.cache.insert(m.path.clone(), m.clone());
                    })
                };
                if let Some(map) = map {
                    let layer = volume_maps.len() as u32;
                    path_to_layer.insert(map.path.clone(), layer);
                    volume_maps.push(map);
                }
            }

            // Gather up to MAX_PROBE_VOLUMES local EnvLocation volumes sorted by proximity.
            let mut entries: Vec<(f32, ProbeVolumeEntry)> = Vec::new();
            for candidate in list {
                let Some(&layer) = path_to_layer.get(&candidate.path) else {
                    continue;
                };
                for v in &candidate.volumes {
                    let dist_sq = candidate.center.distance_squared(anchor);
                    entries.push((
                        dist_sq,
                        ProbeVolumeEntry {
                            inverse: v.inverse,
                            shape: v.shape,
                            fade: v.fade,
                            layer,
                        },
                    ));
                }
            }
            if !entries.is_empty() {
                entries.sort_by(|x, y| x.0.total_cmp(&y.0).then_with(|| x.1.layer.cmp(&y.1.layer)));
                entries.truncate(MAX_PROBE_VOLUMES);
                self.volume_maps = volume_maps;
                self.volumes = entries.into_iter().map(|(_, e)| e).collect();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Resource;

    #[test]
    fn missing_corrupt_and_unsupported_textures_fall_back() {
        let mut scene = crate::scene::Scene::new();
        let mut environment = crate::scene::SceneEnvironment::default();
        environment.probe.mode = EnvProbeMode::Custom;
        let source = crate::assets::MemoryResource::new(std::collections::HashMap::from([(
            "corrupt.tex".to_string(),
            vec![0; 80],
        )]))
        .into_async();
        for path in ["missing.tex", "corrupt.tex", "../invalid.tex", "other.png"] {
            environment.probe.paths = [Some(path.into()), None];
            futures_executor::block_on(scene.set_environment_async(environment.clone(), &source));
            assert!(scene.probes.maps.is_none());
        }
    }

    #[test]
    fn overlap_weights_and_nearest_outdoor_locations() {
        let location = |id: &str, x: f32| Candidate {
            path: id.into(),
            center: Vec3::X * x,
            volumes: vec![Volume {
                inverse: Mat4::from_translation(-Vec3::X * x),
                shape: Shape::Box,
                fade: 1.,
            }],
        };
        let map = [location("b", 0.5), location("a", -0.5), location("c", 20.)];
        let (paths, blend) = select(&map, Vec3::ZERO);
        assert_eq!(paths, [Some("a".into()), Some("b".into())]);
        assert_eq!(blend, 0.5);
        let mut last = 0.;
        for i in -50..=50 {
            let (paths, blend) = select(&map, Vec3::X * i as f32 / 100.);
            let b = if paths[0].as_deref() == Some("b") {
                1. - blend
            } else {
                blend
            };
            assert!(b >= last && b - last < 0.02);
            last = b;
        }
        assert_eq!(last, 1.);
        assert_eq!(select(&map, Vec3::X * 18.).0[0].as_deref(), Some("c"));
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    #[test]
    fn retail_reflection_locations() -> anyhow::Result<()> {
        use crate::assets::{SqPackResource, SyncResource};
        let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
        let source = SyncResource::new(&mut game);
        let mut paths = std::collections::BTreeSet::new();
        for (area, count) in [
            ("ffxiv/sea_s1/twn/s1t1", 13),
            ("ffxiv/wil_w1/twn/w1t1", 2),
            ("ffxiv/fst_f1/twn/f1t1", 2),
            ("ffxiv/sea_s1/hou/s1h1", 4),
            ("ex5/01_xkt_x6/twn/x6t1", 22),
            ("ex5/02_ykt_y6/twn/y6t1", 23),
        ] {
            let code = area.rsplit('/').next().unwrap();
            let lvb = format!("bg/{area}/level/{code}.lvb");
            let list = pollster::block_on(candidates(&source, &lvb))?;
            let mut local = std::collections::BTreeSet::new();
            for entry in &list {
                if !entry.path.starts_with(&format!("bg/{area}/level/envl/")) {
                    continue;
                }
                if local.insert(&entry.path) {
                    eprintln!(
                        "LOCATION {code} {} volumes={} center={:?}",
                        entry.path,
                        entry.volumes.len(),
                        entry.center
                    );
                    assert!(
                        pollster::block_on(ProbeMap::load(&source, entry.path.clone())).is_some()
                    );
                    paths.insert(entry.path.clone());
                }
            }
            assert_eq!(local.len(), count, "{code}");
        }
        assert_eq!(paths.len(), 66);
        let mut settings = EnvProbeSettings {
            mode: EnvProbeMode::WorldProbe,
            position: [-106.9312, 10.31473, 50.88303],
            ..Default::default()
        };
        let mut state = ProbeState::default();
        pollster::block_on(state.resolve(&settings, Some(128), None, &source));
        let first = state.maps.as_ref().unwrap()[0].clone();
        assert!(first.path.ends_with("evl2366334.tex"));
        settings.probe_rotation_y = 1.;
        pollster::block_on(state.resolve(&settings, Some(128), None, &source));
        assert!(Arc::ptr_eq(&first, &state.maps.as_ref().unwrap()[0]));
        let lvb = "bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb";
        let weather = pollster::block_on(super::super::WorldEnvironment::from_lvb_async(
            &source, lvb, 0, 0, 1,
        ))?;
        let mut scene = crate::scene::Scene::new();
        scene.play_weather(Arc::new(weather), 43200.)?;
        let before = scene.weather();
        let env = crate::scene::SceneEnvironment {
            probe: settings,
            ..Default::default()
        };
        pollster::block_on(scene.set_environment_async(env, &source));
        assert_eq!(scene.probes.maps.as_ref().unwrap()[0].path, first.path);
        assert_eq!(scene.weather(), before);
        Ok(())
    }
}
