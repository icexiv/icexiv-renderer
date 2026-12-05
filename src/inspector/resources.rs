use super::game::{Asset, Game, Rig};
use crate::animation::PapPose;
use crate::paths::material_paths;
use anyhow::{Context, Result, ensure};
use crate::assets::{ModelSkeleton, LoadedModel};
use icexiv_data::{havok, mdl::Mdl, pap::Pap, tmb::Timeline};
use crate::assets::resource::{self, Resource};
use std::{collections::HashMap, io, sync::Arc};

#[derive(Clone)]
struct ModelSource {
    game: Arc<Game>,
    model_path: String,
    mdl: Arc<Vec<u8>>,
}

impl Resource for ModelSource {
    fn read(&mut self, path: &str) -> resource::Result<Vec<u8>> {
        if path == self.model_path {
            return Ok(self.mdl.as_ref().clone());
        }
        let io_error =
            |e: anyhow::Error| resource::ResourceError::Io(io::Error::other(format!("{path}: {e:#}")));
        let entry = self.game.locate(path).map_err(io_error)?.ok_or_else(|| {
            resource::ResourceError::FileNotFound {
                path: path.to_owned(),
            }
        })?;
        self.game.read(&entry).map_err(io_error)
    }
    fn exists(&mut self, path: &str) -> bool {
        path == self.model_path || self.game.locate(path).is_ok_and(|e| e.is_some())
    }
}

pub struct Skeleton {
    pub path: String,
    pub bytes: Arc<Vec<u8>>,
    pub data: ModelSkeleton,
    pub rest_world: Vec<[f32; 16]>,
}

pub struct Model {
    pub asset: Asset,
    pub data: LoadedModel,
    pub rig: Option<Rig>,
    pub skeleton: Option<Arc<Skeleton>>,
    pub residents: Vec<Asset>,
    pub notes: Vec<String>,
}

impl Model {
    pub fn load(game: Arc<Game>, asset: Asset, variant: u16, sklb: Option<String>) -> Result<Self> {
        let mdl = Arc::new(game.read(&asset.entry)?);
        let path = asset
            .path
            .clone()
            .unwrap_or_else(|| format!("unnamed/model/{:x}.mdl", asset.entry.offset));
        let mut materials = HashMap::new();
        if let Ok(parsed) = Mdl::parse(&mdl) {
            for i in 0..parsed.material_count() {
                let reference = std::str::from_utf8(parsed.material(i)?)?;
                let absolute = reference.trim_start_matches('/');
                for candidate in std::iter::once(absolute.to_owned()).chain(material_paths(
                    &path,
                    reference,
                    Some(variant),
                )) {
                    if game.locate(&candidate)?.is_some() {
                        materials.insert(absolute.to_owned(), candidate);
                        break;
                    }
                }
            }
        }
        let mut source = ModelSource {
            game: game.clone(),
            model_path: path.clone(),
            mdl,
        };
        let mut data = crate::assets::load_exact_model(&mut source, path.clone(), materials, variant)?;
        ensure!(
            !data.meshes.is_empty(),
            "No supported meshes in {}",
            asset.label
        );
        data.bounds = crate::render::calculate_model_bounds(&data.meshes);
        let mut notes = Vec::new();
        for m in &data.materials {
            if m.path.is_none() {
                notes.push(format!("Unresolved material: {}", m.name));
            }
        }
        let rig = sklb
            .as_deref()
            .and_then(|p| {
                p.split("/skeleton/")
                    .next()?
                    .rsplit('/')
                    .next()
                    .and_then(Rig::from_model)
            })
            .or_else(|| {
                asset
                    .path
                    .as_deref()
                    .filter(|p| p.starts_with("chara/"))
                    .and_then(Rig::from_model)
            });
        let explicit_skeleton = sklb.is_some();
        let skeleton_path = sklb.or_else(|| rig.and_then(Rig::skeleton));
        let skeleton = if let Some(path) = skeleton_path {
            let load = || -> Result<Skeleton> {
                let bytes = Arc::new(game.read(&game.named(&path)?.entry)?);
                let data = crate::assets::load_skeleton_from_sklb_bytes(&bytes)?;
                let rest_world =
                    crate::assets::world_matrices(&data, &crate::assets::SkeletonPose::rest_pose(&data));
                Ok(Skeleton {
                    path: path.clone(),
                    bytes,
                    data,
                    rest_world,
                })
            };
            match load().with_context(|| format!("Skeleton {path}")) {
                Ok(skeleton) => Some(Arc::new(skeleton)),
                Err(e) if explicit_skeleton => return Err(e),
                Err(e) => {
                    notes.push(format!("{e:#}"));
                    None
                }
            }
        } else {
            None
        };
        let mut residents = Vec::new();
        for path in rig.into_iter().flat_map(Rig::resident_packages) {
            if let Some(entry) = game.locate(&path)? {
                residents.push(Asset {
                    entry,
                    label: path.clone(),
                    path: Some(path),
                });
            }
        }
        Ok(Self {
            asset,
            data,
            skeleton,
            rig,
            notes,
            residents,
        })
    }
}

pub struct Event {
    pub actor: u16,
    pub track: u16,
    pub tick: i32,
    pub duration: i32,
    pub tag: String,
    pub name: String,
    pub detail: String,
}

fn events(t: &Timeline<'_>) -> Result<Vec<Event>> {
    let mut events = Vec::new();
    for link in t.command_links(4 << 20, 1_000_000)? {
        let actor = t.actor(link.actor)?;
        let track = t.track(link.track)?;
        let entry = &t.entries[link.command];
        let tag = String::from_utf8_lossy(&entry.tag).into_owned();
        let r = t.command_resource(link.command)?;
        let start = i16::from_le_bytes(
            entry
                .payload
                .get(2..4)
                .context("Missing command time")?
                .try_into()?,
        );
        let id = u16::from_le_bytes(entry.payload[..2].try_into()?);
        // C198 encodes a prop window separately from the named resource commands.
        let prop = (entry.tag == *b"C198" && entry.payload.len() == 32).then_some(entry.payload);
        let duration = r
            .map(|r| r.duration)
            .or_else(|| prop.map(|p| i32::from_le_bytes(p[4..8].try_into().unwrap())))
            .unwrap_or(0);
        let name = r
            .map(|r| String::from_utf8_lossy(r.name).into_owned())
            .or_else(|| {
                prop.map(|p| {
                    let u16_at = |i| u16::from_le_bytes([p[i], p[i + 1]]);
                    format!(
                        "Weapon {} · body {} · variant {} · slot {}",
                        u16_at(24),
                        u16_at(26),
                        u16_at(28),
                        p[20]
                    )
                })
            })
            .unwrap_or_default();
        let conditions = track
            .conditions()
            .map(|c| c.collect::<Vec<_>>())
            .unwrap_or_default();
        let timing = if r.is_some() || prop.is_some() {
            format!("Duration {duration} units")
        } else {
            "Command marker (duration not decoded)".into()
        };
        let detail = format!(
            "{tag} #{id} · Actor {} +{} · Track {} +{} · Command {start}\n{timing} · Ability delay {}\nConditions: {conditions:?}",
            actor.id, actor.start, track.id, track.start, actor.ability_delay
        );
        events.push(Event {
            actor: actor.id,
            track: track.id,
            tick: i32::from(actor.start) + i32::from(track.start) + i32::from(start),
            duration,
            tag,
            name,
            detail,
        });
    }
    Ok(events)
}

pub struct Record {
    pub name: String,
    pub additive: bool,
    pub tracks: Vec<i64>,
    pub clock: ClipClock,
    pub events: Vec<Event>,
    pub note: Option<String>,
}

#[derive(Clone, Copy, Default)]
pub struct ClipClock {
    pub duration: f64,
    pub frames: usize,
    pub frame_step: f64,
}

impl ClipClock {
    fn from_animation(animation: &havok::Object<'_>) -> Self {
        let seconds = |name: &[u8]| match animation.field(name) {
            Some(havok::Value::Real(v)) if v.is_finite() && *v >= 0. => f64::from(*v),
            _ => 0.,
        };
        Self {
            duration: seconds(b"duration"),
            frames: match animation.field(b"numFrames") {
                Some(havok::Value::Integer(n)) => usize::try_from(*n).unwrap_or(0),
                _ => 0,
            },
            frame_step: seconds(b"frameDuration"),
        }
    }
}

pub struct BoneCurve {
    pub name: String,
    pub values: Vec<[f32; 10]>,
}

#[derive(Default)]
pub struct PoseCurves {
    pub seconds: Vec<f64>,
    pub bones: Vec<BoneCurve>,
}

pub struct Package {
    pub asset: Asset,
    pub records: Vec<Record>,
    bytes: Vec<u8>,
}

impl Package {
    pub fn load(game: &Game, asset: Asset) -> Result<Self> {
        let bytes = game.read(&asset.entry)?;
        let pap = Pap::parse_with_limits(
            &bytes,
            havok::Limits {
                max_values: 8 << 20,
                ..Default::default()
            },
        )?;
        let timelines = pap.timelines(Default::default());
        let mut records = Vec::new();
        for (i, record) in pap.records().enumerate() {
            let binding = pap.binding(record.havok_index)?;
            let clock = pap
                .tagfile
                .as_ref()
                .and_then(|g| g.object(binding.animation_object_id).ok().flatten())
                .map(ClipClock::from_animation)
                .unwrap_or_default();
            let track_data = match &timelines {
                Ok(t) => t
                    .get(i)
                    .map(events)
                    .transpose()
                    .map(Option::unwrap_or_default),
                Err(e) => Err(anyhow::anyhow!("{e}")),
            };
            let (events, note) = match track_data {
                Ok(rows) => (rows, None),
                Err(e) => (vec![], Some(format!("TMB: {e:#}"))),
            };
            records.push(Record {
                name: String::from_utf8_lossy(record.name).into_owned(),
                additive: binding.blend_hint == 1,
                tracks: binding.transform_track_to_bone.to_vec(),
                clock,
                events,
                note,
            });
        }
        ensure!(!records.is_empty(), "PAP has no animation records");
        Ok(Self {
            asset,
            records,
            bytes,
        })
    }

    pub fn pose(&self, skeleton: &Skeleton, index: usize) -> Result<(PapPose, PoseCurves)> {
        let mut pose = PapPose::new(&skeleton.bytes, self.bytes.clone(), index)?;
        let record = &self.records[index];
        let mut curves = PoseCurves::default();
        for &track in &record.tracks {
            if let Some(name) = usize::try_from(track)
                .ok()
                .and_then(|i| skeleton.data.bone_names.get(i))
                && pose.bone_world(name.as_bytes()).is_some()
            {
                curves.bones.push(BoneCurve {
                    name: name.clone(),
                    values: vec![],
                });
            }
        }
        // The curve overview uses actual source frames. Seeking still evaluates the full spline.
        let frames = pose.frame_count();
        let samples = frames
            .min(192)
            .min((32768 / curves.bones.len().max(1)).max(2));
        for i in 0..samples {
            let t = if i + 1 == samples {
                pose.duration_seconds()
            } else {
                let frame = (i as f64 * (frames - 1) as f64 / (samples - 1) as f64).round();
                (frame * record.clock.frame_step).min(pose.duration_seconds())
            };
            pose.sample(t)?;
            curves.seconds.push(t);
            let values = pose.local_pose(curves.bones.iter().map(|b| b.name.as_bytes()))?;
            for (bone, value) in curves.bones.iter_mut().zip(values.chunks_exact(10)) {
                bone.values.push(value.try_into()?);
            }
        }
        pose.sample(0.)?;
        Ok((pose, curves))
    }
}
