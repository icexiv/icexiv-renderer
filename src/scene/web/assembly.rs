//! Resolve prepared entity resources and install one CPU scene transaction.
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use super::resource::GroupResource;
use anyhow::{Context, Result, ensure};
use glam::Mat4;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::animation::PapPose;
use crate::assets::{AssetId, Assets, AsyncResource};
use crate::scene::protocol::*;
use crate::scene::standalone::StandaloneAnimation;
use crate::scene::{EntityBundle, EntitySpec, InstanceId, Scene, SceneError};

use super::FrameInput;

#[derive(Deserialize)]
pub(super) struct ScenePlan {
    #[serde(default)]
    pub(super) actions: Vec<super::commands::PlayAction>,
    instances: Vec<CompiledInstance>,
    territory: Option<u32>,
    environment: Option<SceneEnvironment>,
}

pub(super) struct ActionMeta {
    pub id: Option<String>,
    pub loop_range: Option<[f64; 2]>,
    pub end: Option<f64>,
    pub persistent_loop: bool,
}

struct ActorClips {
    /// Key of the PAP record sampled by this entity.
    record: String,
    clips: BTreeMap<String, PapPose>,
}

struct FollowRecords {
    records: BTreeMap<String, String>,
    fallback: String,
}

#[derive(Default)]
pub(super) struct ViewportScene {
    pub(super) assets: Assets,
    pub(super) scene: Scene,
    actor_clips: HashMap<InstanceId, Rc<RefCell<ActorClips>>>,
    follow: HashMap<InstanceId, FollowRecords>,
    pub(super) actions: HashMap<InstanceId, ActionMeta>,
    pub(super) stopping_actions: HashMap<InstanceId, Vec<(AssetId, Option<AssetId>)>>,
}

impl ViewportScene {
    pub(super) async fn build(plan: ScenePlan, read: &js_sys::Function) -> Result<Self> {
        ensure!(
            !plan.instances.is_empty() && plan.instances.len() <= MAX_SCENE_ENTITIES,
            "invalid compiled scene entity count"
        );
        let mut world = Self::default();
        if let Some(env) = plan.environment {
            world.scene.set_environment(env);
        }
        if let Some(id) = plan.territory {
            world
                .scene
                .set_territory_async(id, &GroupResource::new("", read))
                .await?;
        }
        for n in plan.instances {
            world.add_instance(n, read).await?;
        }
        world.scene.advance(&world.assets, 0.)?;
        Ok(world)
    }

    pub(super) fn id(&self, name: &str) -> Result<InstanceId> {
        Ok(self
            .scene
            .entity_by_name(name)
            .with_context(|| format!("unknown entity {name}"))?
            .id)
    }

    async fn add_instance(&mut self, mut n: CompiledInstance, read: &js_sys::Function) -> Result<()> {
        let name = n.id;
        let source = GroupResource::new(&name, read);
        let parent = n.link.parent.as_deref().map(|p| self.id(p)).transpose()?;
        let motion = n.motion.unwrap_or_default();
        let spec = EntitySpec {
            name: Some(name.clone()),
            parent,
            anchor_bone: n.link.anchor,
            transform: n
                .link
                .transform
                .as_ref()
                .map(Mat4::from_cols_array)
                .unwrap_or(Mat4::IDENTITY),
            rigid_anchor: n.link.rigid_anchor,
            motion: motion.clone(),
            ..Default::default()
        };
        let motion_clip = motion.clip.as_ref().map(|c| StandaloneAnimation {
            pap: c.pap.clone(),
            record: c.record.clone(),
        });
        if let EntityAssetSpec::Mesh { sklb, .. } = &mut n.asset
            && let Some(clip_sklb) = motion.clip.as_ref().and_then(|c| c.sklb.clone())
        {
            *sklb = Some(clip_sklb);
        }
        let bundle = EntityBundle::load_async(&source, &n.asset, motion_clip.as_ref()).await?;
        let actor_rig_info = if let EntityAssetSpec::Actor {
            sklb,
            pap,
            pose_sklb,
            record,
            ..
        } = n.asset
        {
            let skeleton = bundle.skeleton.as_ref().context("actor has no skeleton")?;
            let names = skeleton.bone_names.clone();
            let rest = rest_locals(skeleton);
            Some((names, rest, sklb, pap, pose_sklb, record))
        } else {
            None
        };
        let id = self.scene.spawn(&mut self.assets, spec, bundle)?;
        if let Some((names, rest, sklb, pap, pose_sklb, record)) = actor_rig_info {
            let (pap, record, rig) = if let Some(clip) = motion.clip {
                (
                    Some(clip.pap),
                    RecordSelector::Name(clip.record),
                    clip.sklb.unwrap_or(sklb),
                )
            } else {
                (
                    pap,
                    record.unwrap_or(RecordSelector::Index(0)),
                    pose_sklb.unwrap_or(sklb),
                )
            };
            if let Some(pap) = pap {
                let rig = source.read(&rig).await?;
                let pap = source.read(&pap).await?;
                let name = record_name(&record);
                let base = match record {
                    RecordSelector::Name(s) => PapPose::named(&rig, pap.clone(), s.as_bytes())?,
                    RecordSelector::Index(i) => PapPose::new(&rig, pap.clone(), i)?,
                };
                let duration = base.duration_seconds();
                let mut clips = BTreeMap::from([(name.clone(), base)]);
                if let Some(records) = motion.follow_records {
                    let fallback = motion.fallback_record.unwrap_or_else(|| name.clone());
                    for key in records.values().chain(std::iter::once(&fallback)) {
                        if !clips.contains_key(key) {
                            clips.insert(
                                key.clone(),
                                PapPose::named(&rig, pap.clone(), key.as_bytes())?,
                            );
                        }
                    }
                    self.follow.insert(id, FollowRecords { records, fallback });
                }
                let state = Rc::new(RefCell::new(ActorClips {
                    record: name,
                    clips,
                }));
                self.actor_clips.insert(id, state.clone());
                self.scene
                    .set_actor_sampler(id, Some(duration), move |time| {
                        let mut state = state.borrow_mut();
                        let ActorClips { record, clips } = &mut *state;
                        let clip = clips.get_mut(record).expect("selected actor clip");
                        clip.sample(time.min(clip.duration_seconds()))
                            .and_then(|_| {
                                clip.retargeted_local_pose(
                                    names.iter().map(String::as_bytes),
                                    &rest,
                                )
                            })
                            .map_err(|e| SceneError::Actor {
                                reason: e.to_string(),
                            })
                    })?;
            }
        }
        Ok(())
    }

    pub(super) fn rig(&self, entity: &str) -> Result<Value> {
        let id = self.id(entity)?;
        let rig = self.assets.skeleton(
            self.scene
                .entity(id)
                .unwrap()
                .skeleton
                .context("entity has no skeleton")?,
        )?;
        Ok(json!({"names": rig.bone_names, "restLocals": rest_locals(rig)}))
    }

    pub(super) fn residents(&self) -> Value {
        let rows: Vec<_> = self.scene.entities().iter().filter_map(|e| {
            let count = self.scene.resident_mounts(e.id)?.attachments.len();
            (count > 0).then(|| json!({"entity":e.name,"count":count,"enabled":self.scene.resident_enabled(e.id)}))
        }).collect();
        json!(rows)
    }

    pub(super) fn snapshot(&self) -> Result<Value> {
        let mut animations = BTreeMap::new();
        for entity in self.scene.entities() {
            let Some(id) = &entity.name else { continue };
            if let Some(state) = &entity.animation {
                let clips = &self.assets.animations(state.binding.animations)?.animations;
                animations.insert(id, json!({"record":clips[state.binding.record].name,
                    "clips":clips.iter().filter(|c| c.duration_ms > 0. && c.duration_ms.is_finite())
                        .map(|c| json!({"name":c.name,"duration":f64::from(c.duration_ms)/1000.})).collect::<Vec<_>>() }));
            } else if let Some(actor) = self.actor_clips.get(&entity.id) {
                let actor = actor.borrow();
                animations.insert(id, json!({"record":actor.record, "clips":actor.clips.iter()
                    .map(|(name,c)| json!({"name":name,"duration":c.duration_seconds()})).collect::<Vec<_>>() }));
            }
        }
        Ok(json!({"animations":animations,"residents":self.residents()}))
    }

    pub(super) fn select_animation(&mut self, entity: &str, record: &str) -> Result<Value> {
        let root = self.id(entity)?;
        let mut changes = Vec::new();
        let mut chosen = HashMap::from([(root, record.to_owned())]);
        // A mount's record and the rider's corresponding PAP must agree at the same tick.
        for e in self.scene.entities() {
            if let Some(follow) = self.follow.get(&e.id)
                && let Some(parent_record) = e.parent.and_then(|p| chosen.get(&p))
            {
                chosen.insert(
                    e.id,
                    follow
                        .records
                        .get(parent_record)
                        .unwrap_or(&follow.fallback)
                        .clone(),
                );
            }
            if let Some(record) = chosen.get(&e.id) {
                let duration = if let Some(actor) = self.actor_clips.get(&e.id) {
                    Some(
                        actor
                            .borrow()
                            .clips
                            .get(record)
                            .with_context(|| format!("no actor record {record}"))?
                            .duration_seconds(),
                    )
                } else {
                    None
                };
                changes.push((e.id, e.name.clone(), record.clone(), duration));
            }
        }
        for (id, _, name, duration) in &changes {
            self.scene.select_motion_record(
                &self.assets,
                *id,
                name,
                *duration,
                *id != root,
            )?;
            if let Some(actor) = self.actor_clips.get(id) {
                actor.borrow_mut().record = name.clone();
            }
        }
        Ok(json!(
            changes
                .into_iter()
                .map(|(_, id, name, _)| (id, name))
                .collect::<Vec<_>>()
        ))
    }

    pub(super) fn finish_frame(&mut self, frame: &FrameInput) -> Result<Value> {
        if frame.dt > 0. {
            for (&id, meta) in &self.actions {
                // Persistent Documents keep a monotonic age across skeletal
                // wraps. Rewinding the Scene here would reset their particles.
                if meta.persistent_loop {
                    continue;
                }
                let range = meta.loop_range.or_else(|| {
                    meta.end
                        .filter(|end| frame.playing && *end > 0.)
                        .map(|end| [0., end])
                });
                if let Some([start, end]) = range
                    && self.scene.action_age(id).is_some_and(|age| age >= end)
                {
                    self.scene.seek_action(&self.assets, id, start)?;
                }
            }
        }
        let stopped: Vec<_> = self
            .stopping_actions
            .keys()
            .copied()
            .filter(|id| self.scene.action(*id).is_none())
            .collect();
        for id in stopped {
            if let Some(assets) = self.stopping_actions.remove(&id) {
                self.release_prop_assets(assets);
            }
            self.actions.remove(&id);
        }
        if let Some(name) = &frame.entity {
            let id = self.id(name)?;
            let action = self.scene.action(id).context("entity has no action")?;
            return Ok(
                json!({"age":self.scene.action_age(id),"actionId":self.actions.get(&id).and_then(|a| a.id.as_deref()),"finished":self.scene.action_finished(id),
                "count":action.diagnostics.len(),"warnings":action.diagnostics.get(frame.since..).unwrap_or_default()}),
            );
        }
        if let Some(name) = &frame.transport {
            return Ok(json!({"standaloneTime":self.scene.entity(self.id(name)?).unwrap().clock}));
        }
        Ok(json!({}))
    }
}

fn record_name(record: &RecordSelector) -> String {
    match record {
        RecordSelector::Name(s) => s.clone(),
        RecordSelector::Index(i) => i.to_string(),
    }
}

pub(super) fn rest_locals(rig: &crate::assets::ModelSkeleton) -> Vec<f32> {
    rig.rest_pose
        .iter()
        .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale))
        .collect()
}
