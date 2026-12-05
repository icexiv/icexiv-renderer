//! Resolve prepared entity resources and install one CPU scene transaction.
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use anyhow::{Context, Result, ensure};
use glam::Mat4;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, JsValue};

use crate::animation::PapPose;
use crate::assets::{Assets, Resource, ResourceError};
use crate::scene::actor::{ActorAssets, ActorPiece, ActorRequest};
use crate::scene::prop::PropAssets;
use crate::scene::protocol::*;
use crate::scene::standalone::{StandaloneAnimation, StandaloneMotion, StandaloneSpec};
use crate::scene::{EntitySpec, InstanceId, Scene, SceneError};

use super::FrameInput;

/// A resource group can have a different origin even when logical paths coincide.
#[derive(Clone)]
pub(super) struct GroupResource {
    group: String,
    read: js_sys::Function,
}

impl GroupResource {
    pub(super) fn new(group: &str, read: &js_sys::Function) -> Self {
        Self {
            group: group.into(),
            read: read.clone(),
        }
    }

    fn request(&self, path: &str, exists: bool) -> Result<JsValue, ResourceError> {
        self.read
            .call3(
                &JsValue::UNDEFINED,
                &self.group.as_str().into(),
                &path.into(),
                &exists.into(),
            )
            .map_err(|e| ResourceError::Other(format!("{} / {path}: {e:?}", self.group)))
    }
}

impl Resource for GroupResource {
    fn read(&mut self, path: &str) -> Result<Vec<u8>, ResourceError> {
        let v = self.request(path, false)?;
        if v.is_null() || v.is_undefined() {
            return Err(ResourceError::FileNotFound {
                path: path.to_owned(),
            });
        }
        v.dyn_into::<js_sys::Uint8Array>()
            .map(|bytes| bytes.to_vec())
            .map_err(|_| ResourceError::Other(format!("expected resource bytes for {path}")))
    }

    fn exists(&mut self, path: &str) -> bool {
        self.request(path, true)
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }
}

#[derive(Deserialize)]
pub(super) struct ScenePlan {
    instances: Vec<CompiledInstance>,
    territory: Option<u32>,
    environment: Option<SceneEnvironment>,
}

pub(super) struct ActionMeta {
    pub id: Option<String>,
    pub loop_range: Option<[f64; 2]>,
    pub end: Option<f64>,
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
}

impl ViewportScene {
    pub(super) fn build(plan: ScenePlan, read: &js_sys::Function) -> Result<Self> {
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
                .set_territory(id, &mut GroupResource::new("", read))?;
        }
        for n in plan.instances {
            world.add_instance(n, read)?;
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

    fn add_instance(&mut self, n: CompiledInstance, read: &js_sys::Function) -> Result<()> {
        let name = n.id;
        let mut source = GroupResource::new(&name, read);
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
        match n.asset {
            EntityAssetSpec::Actor {
                customize,
                appearance,
                equipment,
                sklb,
                pap,
                pose_sklb,
                record,
            } => {
                let mut customize: [u8; 26] = customize
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("expected 26 ActorCustomize bytes"))?;
                match appearance {
                    Some(ActorAppearanceSpec::Hair {
                        feature,
                        color,
                        highlight,
                    }) => {
                        customize[6] = feature;
                        if let Some(color) = color {
                            customize[10] = color;
                        }
                        customize[7] = if highlight.is_some() { 0x80 } else { 0 };
                        customize[11] = highlight.unwrap_or(0);
                    }
                    Some(ActorAppearanceSpec::FacePaint {
                        feature,
                        color,
                        flip,
                    }) => {
                        customize[24] = (feature & 0x7f) | if flip { 0x80 } else { 0 };
                        customize[25] = color;
                    }
                    None => {}
                }
                let equipment = equipment
                    .into_iter()
                    .map(|p| ActorPiece {
                        model_main: p.model_main,
                        model_sub: p.model_sub,
                        item_id: p.item_id.unwrap_or(0),
                        equip_slot_category: p.equip_slot_category,
                        stain_ids: p.stain_ids.unwrap_or_default(),
                    })
                    .collect();
                let actor = ActorAssets::load(
                    &mut source,
                    &ActorRequest {
                        customize,
                        equipment,
                    }
                    .dressed()?,
                )?;
                let names = actor.skeleton.bone_names.clone();
                let rest = rest_locals(&actor.skeleton);
                let id = self.scene.add_actor(&mut self.assets, spec, actor)?;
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
                    let rig = source.read(&rig)?;
                    let pap = source.read(&pap)?;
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
            EntityAssetSpec::Weapon { main, resident, .. } => {
                self.add_weapon(spec, &mut source, &main, resident, motion_clip.as_ref())?;
            }
            EntityAssetSpec::Prop { main, .. } => {
                self.add_weapon(spec, &mut source, &main, true, motion_clip.as_ref())?;
            }
            EntityAssetSpec::Object {
                spec: object,
                animation,
                ..
            } => {
                let object: StandaloneSpec = serde_json::from_value(serde_json::to_value(object)?)?;
                let clip = motion_clip.or_else(|| {
                    animation.map(|a| StandaloneAnimation {
                        pap: a.pap,
                        record: a.record,
                    })
                });
                self.scene.add_object(
                    &mut self.assets,
                    spec,
                    &mut source,
                    &object,
                    clip.as_ref(),
                )?;
            }
            EntityAssetSpec::Mesh {
                model,
                materials,
                variant,
                sklb,
                animation,
            } => {
                let rig = motion
                    .clip
                    .and_then(|c| c.sklb)
                    .or(sklb)
                    .or_else(|| animation.as_ref().map(|a| a.sklb.clone()));
                let object = StandaloneSpec::Mesh {
                    model,
                    materials: materials.unwrap_or_default().into_iter().collect(),
                    variant: variant.unwrap_or(1),
                    sklb: rig,
                };
                let clip = motion_clip.or_else(|| {
                    animation.map(|a| StandaloneAnimation {
                        pap: a.pap,
                        record: record_name(&a.record),
                    })
                });
                self.scene.add_object(
                    &mut self.assets,
                    spec,
                    &mut source,
                    &object,
                    clip.as_ref(),
                )?;
            }
            EntityAssetSpec::Equipment { .. } => {
                anyhow::bail!("unresolved equipment in compiled scene")
            }
        }
        Ok(())
    }

    fn add_weapon(
        &mut self,
        mut spec: EntitySpec,
        source: &mut impl Resource,
        main: &str,
        resident: bool,
        clip: Option<&StandaloneAnimation>,
    ) -> Result<()> {
        let data = PropAssets::load(source, main.parse()?, resident)?;
        if let Some(clip) = clip {
            let skeleton = data.skeleton.as_ref().context("weapon motion needs SKLB")?;
            let motion = StandaloneMotion::load(skeleton, &source.read(&clip.pap)?, &clip.record)?;
            let rig = self.assets.intern_skeleton(skeleton.clone());
            spec.animation = Some(motion.into_binding(&mut self.assets, rig));
        }
        self.scene.add_weapon(&mut self.assets, spec, data)?;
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
        let mut changes = Vec::new();
        let mut chosen = HashMap::from([(self.id(entity)?, record.to_owned())]);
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
                *id != self.id(entity)?,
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
        if let Some(name) = &frame.entity {
            let id = self.id(name)?;
            let action = self.scene.action(id).context("entity has no action")?;
            return Ok(
                json!({"age":self.scene.action_age(id),"actionId":self.actions.get(&id).and_then(|a| a.id.as_deref()),"finished":action.finished(),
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
