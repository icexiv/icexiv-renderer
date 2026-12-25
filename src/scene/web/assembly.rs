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

enum ActorPlayback {
    /// Multi-record PAP installed at scene build time (supports `follow_records`).
    Map(Rc<RefCell<ActorClips>>),
    /// Hot-swapped actor clip (optionally playing a one-shot intro before looping).
    HotSwapped {
        active_record: String,
        active_duration: f64,
        loop_record: String,
        loop_duration: f64,
    },
}

struct ActorRigMeta {
    sklb: String,
}

struct FollowRecords {
    records: BTreeMap<String, String>,
    fallback: String,
}

#[derive(Default)]
pub(super) struct ViewportScene {
    pub(super) assets: Assets,
    pub(super) scene: Scene,
    actor_rigs: HashMap<InstanceId, ActorRigMeta>,
    pub(super) actor_wardrobes: HashMap<InstanceId, crate::scene::actor::ActorWardrobe>,
    actor_clips: HashMap<InstanceId, ActorPlayback>,
    actor_clip_generations: HashMap<InstanceId, u64>,
    follow: HashMap<InstanceId, FollowRecords>,
    pub(super) actions: HashMap<InstanceId, ActionMeta>,
    pub(super) stopping_actions: HashMap<InstanceId, Vec<(AssetId, Option<AssetId>)>>,
}

impl ViewportScene {
    pub(super) async fn build(
        plan: ScenePlan,
        read: &js_sys::Function,
        cached_staining: Option<&crate::assets::StainingTemplates>,
    ) -> Result<Self> {
        ensure!(
            !plan.instances.is_empty() && plan.instances.len() <= MAX_SCENE_ENTITIES,
            "invalid compiled scene entity count"
        );
        let mut world = Self::default();
        if let Some(id) = plan.territory {
            world
                .scene
                .set_territory_async(id, &GroupResource::new("", read))
                .await?;
        }
        if let Some(env) = plan.environment {
            world.scene.set_environment_async(env, &GroupResource::new("",read)).await;
        }
        for n in plan.instances {
            world.add_instance(n, read, cached_staining).await?;
        }
        world.scene.advance(&world.assets, 0.)?;
        Ok(world)
    }

    pub(super) fn cached_staining_templates(&self) -> Option<&crate::assets::StainingTemplates> {
        self.actor_wardrobes
            .values()
            .find_map(crate::scene::actor::ActorWardrobe::staining_templates)
    }

    pub(super) fn id(&self, name: &str) -> Result<InstanceId> {
        Ok(self
            .scene
            .entity_by_name(name)
            .with_context(|| format!("unknown entity {name}"))?
            .id)
    }

    async fn add_instance(
        &mut self,
        mut n: CompiledInstance,
        read: &js_sys::Function,
        cached_staining: Option<&crate::assets::StainingTemplates>,
    ) -> Result<()> {
        let name = n.id;
        let source = GroupResource::new(&name, read);
        let parent = n.link.parent.as_deref().map(|p| self.id(p)).transpose()?;
        let motion = n.motion.unwrap_or_default();
        let spec = EntitySpec {
            optics: n.optics.unwrap_or_default(),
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
        let (bundle, mut actor_wardrobe) = if let EntityAssetSpec::Actor {
            ref customize,
            ref equipment,
            ref appearance,
            ..
        } = n.asset
        {
            let request =
                EntityBundle::dressed_actor_request(customize, equipment, appearance.as_ref())?;
            let (mut wardrobe, actor) =
                crate::scene::actor::ActorWardrobe::load_async(&source, &request).await?;
            if let Some(staining) = cached_staining {
                wardrobe.seed_staining_templates(staining.clone());
            }
            (EntityBundle::from(actor), Some(wardrobe))
        } else {
            (
                EntityBundle::load_async(&source, &n.asset, motion_clip.as_ref()).await?,
                None,
            )
        };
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
        if let Some(wardrobe) = actor_wardrobe.take() {
            self.actor_wardrobes.insert(id, wardrobe);
        }
        if let Some((names, rest, sklb, pap, pose_sklb, record)) = actor_rig_info {
            self.actor_rigs.insert(id, ActorRigMeta { sklb: sklb.clone() });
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
                self.actor_clips
                    .insert(id, ActorPlayback::Map(state.clone()));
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
                match actor {
                    ActorPlayback::Map(state) => {
                        let actor = state.borrow();
                        animations.insert(id, json!({"record":actor.record, "clips":actor.clips.iter()
                            .map(|(name,c)| json!({"name":name,"duration":c.duration_seconds()})).collect::<Vec<_>>() }));
                    }
                    ActorPlayback::HotSwapped {
                        active_record,
                        active_duration,
                        ..
                    } => {
                        animations.insert(
                            id,
                            json!({"record": active_record, "clips": [{"name": active_record, "duration": active_duration}]}),
                        );
                    }
                }
            }
        }
        Ok(json!({"animations":animations,"residents":self.residents()}))
    }

    pub(super) async fn set_actor_equipment_slot(
        &mut self,
        entity: &str,
        slot: u32,
        piece: Option<EquipmentPieceSpec>,
        read: &js_sys::Function,
    ) -> Result<Value> {
        ensure!(
            crate::assets::equipment_slot_info(slot).is_some(),
            "unsupported dressed-actor slot {slot}"
        );
        let id = self.id(entity)?;
        let dressed_piece = match piece {
            Some(p) => Some(crate::assets::DressedEquipmentPiece {
                model_main: p.model_main.parse().context("invalid packed modelMain")?,
                model_sub: p
                    .model_sub
                    .as_deref()
                    .unwrap_or("0")
                    .parse()
                    .context("invalid packed modelSub")?,
                item_id: p.item_id.unwrap_or(0),
                item_name: String::new(),
                equip_slot_category: slot,
                stain_ids: p.stain_ids.unwrap_or_default(),
            }),
            None => None,
        };
        let source = GroupResource::new(entity, read);
        let wardrobe = self
            .actor_wardrobes
            .get_mut(&id)
            .with_context(|| format!("entity {entity} is not a dressed actor"))?;
        let actor_assets = wardrobe.set_slot_async(&source, slot, dressed_piece).await?;
        source.confirm().await?;
        let head_slot_changed = slot == crate::assets::model::EQUIP_SLOT_CATEGORY_HEAD;
        self.scene
            .replace_actor_equipment(&mut self.assets, id, actor_assets, head_slot_changed)?;
        self.scene.advance(&self.assets, 0.)?;
        let visor_supported = self
            .scene
            .entity(id)
            .and_then(|e| e.visor_state())
            .is_some();
        Ok(json!({
            "entity": entity,
            "slot": slot,
            "visorSupported": visor_supported,
            "residents": self.residents(),
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn set_actor_clip(
        &mut self,
        entity: &str,
        pap: &str,
        pose_sklb: Option<&str>,
        record: Option<RecordSelector>,
        intro: Option<ActorClipSource>,
        generation: Option<u64>,
        read: &js_sys::Function,
    ) -> Result<Value> {
        let id = self.id(entity)?;
        let base_sklb = self
            .actor_rigs
            .get(&id)
            .map(|meta| meta.sklb.clone())
            .with_context(|| format!("entity {entity} is not an actor"))?;

        if let Some(seq) = generation {
            let current = self.actor_clip_generations.entry(id).or_insert(0);
            if seq <= *current {
                return Ok(json!({"applied": false}));
            }
            *current = seq;
        }

        let loop_sklb_path = pose_sklb.unwrap_or(&base_sklb).to_owned();
        let loop_pap_path = pap.to_owned();
        let intro_paths = intro.as_ref().map(|src| {
            (
                src.pose_sklb.as_deref().unwrap_or(&base_sklb).to_owned(),
                src.pap.clone(),
            )
        });

        let mut unique_paths: Vec<String> = Vec::new();
        let mut push_unique = |path: &str| {
            if !unique_paths.iter().any(|p| p == path) {
                unique_paths.push(path.to_owned());
            }
        };
        push_unique(&loop_sklb_path);
        push_unique(&loop_pap_path);
        if let Some((ref intro_sklb, ref intro_pap)) = intro_paths {
            push_unique(intro_sklb);
            push_unique(intro_pap);
        }

        let source = GroupResource::new(entity, read);
        let requests: Vec<_> = unique_paths
            .iter()
            .map(|p| crate::assets::AssetRequest::required(p.as_str()))
            .collect();
        let responses = source.read_batch(&requests).await;
        let mut files: HashMap<String, Vec<u8>> = HashMap::with_capacity(unique_paths.len());
        for (path, resp) in unique_paths.into_iter().zip(responses) {
            match resp {
                Ok(crate::assets::AssetResponse::Found(bytes)) => {
                    files.insert(path, bytes);
                }
                Ok(crate::assets::AssetResponse::NotFound) => {
                    anyhow::bail!("missing resource: {path}");
                }
                Err(crate::assets::ResourceError::Cancelled { .. }) => {
                    return Ok(json!({"applied": false}));
                }
                Err(err) => return Err(err.into()),
            }
        }
        match source.confirm().await {
            Ok(()) => {}
            Err(crate::assets::ResourceError::Cancelled { .. }) => {
                return Ok(json!({"applied": false}));
            }
            Err(err) => return Err(err.into()),
        }

        if let Some(seq) = generation
            && self.actor_clip_generations.get(&id).copied().unwrap_or(0) > seq
        {
            return Ok(json!({"applied": false}));
        }
        if self.scene.entity(id).is_none() {
            return Ok(json!({"applied": false}));
        }

        let loop_sklb_bytes = &files[&loop_sklb_path];
        let loop_pap_bytes = files[&loop_pap_path].clone();
        let (loop_name, loop_pose) = crate::scene::runtime::motion::load_actor_pap_clip(
            loop_sklb_bytes,
            loop_pap_bytes,
            record.as_ref(),
        )?;
        let loop_duration = loop_pose.duration_seconds();

        let (intro_meta, intro_pose) = if let (Some(src), Some((intro_sklb_path, intro_pap_path))) =
            (intro.as_ref(), intro_paths.as_ref())
        {
            let intro_sklb_bytes = &files[intro_sklb_path];
            let intro_pap_bytes = files[intro_pap_path].clone();
            let (intro_name, intro_pose) = crate::scene::runtime::motion::load_actor_pap_clip(
                intro_sklb_bytes,
                intro_pap_bytes,
                src.record.as_ref(),
            )?;
            let intro_duration = intro_pose.duration_seconds();
            (Some((intro_name, intro_duration)), Some(intro_pose))
        } else {
            (None, None)
        };

        self.scene
            .set_actor_clip(&self.assets, id, loop_pose, intro_pose)?;

        self.follow.remove(&id);
        let (active_record, active_duration, has_intro) = match intro_meta {
            Some((name, dur)) => (name, dur, true),
            None => (loop_name.clone(), loop_duration, false),
        };
        let playback = json!({
            "record": active_record,
            "clips": [{"name": active_record, "duration": active_duration}],
        });
        self.actor_clips.insert(
            id,
            ActorPlayback::HotSwapped {
                active_record,
                active_duration,
                loop_record: loop_name.clone(),
                loop_duration,
            },
        );
        Ok(json!({
            "applied": true,
            "playback": playback,
            "loopRecord": loop_name,
            "loopDuration": loop_duration,
            "hasIntro": has_intro,
        }))
    }

    pub(super) fn select_animation(
        &mut self,
        entity: &str,
        record: &str,
        intro_record: Option<&str>,
    ) -> Result<Value> {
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
                let duration = match self.actor_clips.get(&e.id) {
                    Some(ActorPlayback::Map(actor)) => Some(
                        actor
                            .borrow()
                            .clips
                            .get(record)
                            .with_context(|| format!("no actor record {record}"))?
                            .duration_seconds(),
                    ),
                    Some(ActorPlayback::HotSwapped {
                        active_record,
                        active_duration,
                        ..
                    }) => {
                        ensure!(
                            active_record == record,
                            "no actor record {record}"
                        );
                        Some(*active_duration)
                    }
                    None => None,
                };
                changes.push((e.id, e.name.clone(), record.clone(), duration));
            }
        }
        let mut reported = Vec::with_capacity(changes.len());
        for (id, entity_name, name, duration) in &changes {
            let intro = (*id == root).then_some(intro_record).flatten();
            self.scene.select_motion_record_with_intro(
                &self.assets,
                *id,
                name,
                intro,
                *duration,
                *id != root,
            )?;
            if let Some(ActorPlayback::Map(actor)) = self.actor_clips.get(id) {
                actor.borrow_mut().record = name.clone();
            }
            let active_name = match (intro, self.scene.entity(*id).and_then(|e| e.animation.as_ref())) {
                (Some(intro_name), Some(_)) => intro_name.to_owned(),
                _ => name.clone(),
            };
            reported.push((entity_name.clone(), active_name));
        }
        Ok(json!(reported))
    }

    fn collect_transitions(&mut self) -> Result<Vec<Value>> {
        let transitioned = self.scene.take_transitioned_entities();
        if transitioned.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(transitioned.len());
        for id in transitioned {
            let Some(entity) = self.scene.entity(id) else {
                continue;
            };
            let Some(name) = entity.name.clone() else {
                continue;
            };
            if let Some(state) = &entity.animation {
                let clips = &self.assets.animations(state.binding.animations)?.animations;
                if let Some(clip) = clips.get(state.binding.record) {
                    out.push(json!({
                        "entity": name,
                        "record": clip.name,
                    }));
                }
            } else if let Some(ActorPlayback::HotSwapped {
                active_record,
                active_duration,
                loop_record,
                loop_duration,
            }) = self.actor_clips.get_mut(&id)
            {
                *active_record = loop_record.clone();
                *active_duration = *loop_duration;
                out.push(json!({
                    "entity": name,
                    "playback": {
                        "record": active_record,
                        "clips": [{"name": active_record, "duration": active_duration}],
                    },
                }));
            }
        }
        Ok(out)
    }

    pub(super) fn wrap_actions(&mut self, frame: &FrameInput) -> Result<()> {
        if frame.dt <= 0. {
            return Ok(());
        }
        let wraps: Vec<_> = self
            .actions
            .iter()
            .filter_map(|(&id, meta)| {
                if meta.persistent_loop {
                    return None;
                }
                let range = meta.loop_range.or_else(|| {
                    meta.end
                        .filter(|end| frame.playing && *end > 0.)
                        .map(|end| [0., end])
                })?;
                Some((id, range))
            })
            .collect();
        for (id, range) in wraps {
            self.scene.wrap_action(&self.assets, id, range)?;
        }
        Ok(())
    }

    pub(super) fn finish_frame(&mut self, frame: &FrameInput) -> Result<Value> {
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
        let transitions = self.collect_transitions()?;
        let mut out = if let Some(name) = &frame.entity {
            let id = self.id(name)?;
            let action = self.scene.action(id).context("entity has no action")?;
            json!({
                "age": self.scene.action_age(id),
                "actionId": self.actions.get(&id).and_then(|a| a.id.as_deref()),
                "finished": self.scene.action_finished(id),
                "count": action.diagnostics.len(),
                "warnings": action.diagnostics.get(frame.since..).unwrap_or_default(),
            })
        } else if let Some(name) = &frame.transport {
            json!({"standaloneTime": self.scene.entity(self.id(name)?).unwrap().clock})
        } else {
            json!({})
        };
        if self.scene.entities().iter().any(|e| e.visor_state().is_some_and(|v| v.transitioning)) {
            out["visorAnimating"] = json!(true);
        }
        if !transitions.is_empty() {
            out["transitions"] = json!(transitions);
        }
        Ok(out)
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
