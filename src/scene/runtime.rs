//! CPU-only scene runtime.
//!
//! A scene owns entities, transforms, bone/origin attachments, animation state,
//! environment settings, diagnostics, and its clock. It never owns a `wgpu`
//! resource and can be constructed or advanced without a renderer.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::Mat4;
use serde::{Deserialize, Serialize};

use crate::assets::formats::havok::{
    animation::sample_animation_pose,
    skeleton::{ModelSkeleton, SkeletonPose, world_matrices},
};
use crate::assets::model::PreparedModelOptions;
use crate::assets::{AssetId, Assets};
use crate::diagnostics::DiagnosticEvent;

use super::SceneClock;
use super::error::SceneError;
use super::protocol::SceneEnvironment;

static NEXT_SCENE_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SceneId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InstanceId(pub u64);

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationBinding {
    pub animations: AssetId,
    pub record: usize,
    pub offset: f64,
    pub looping: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationState {
    pub binding: AnimationBinding,
    pub time: f64,
}

#[derive(Clone, Debug)]
pub struct EntitySpec {
    pub name: Option<String>,
    pub model: AssetId,
    pub parent: Option<InstanceId>,
    /// Optional parent bone name for skeletal attachment (`childWorld = parentBoneWorld * transform`).
    pub anchor_bone: Option<String>,
    /// When `true`, strips scale from the parent bone frame before multiplying `transform`.
    pub rigid_anchor: bool,
    pub transform: Mat4,
    pub prepared_options: PreparedModelOptions,
    pub skeleton: Option<AssetId>,
    pub animation: Option<AnimationBinding>,
}

impl Default for EntitySpec {
    fn default() -> Self {
        Self {
            name: None,
            model: AssetId::from_key("invalid-default-model"),
            parent: None,
            anchor_bone: None,
            rigid_anchor: false,
            transform: Mat4::IDENTITY,
            prepared_options: PreparedModelOptions::default(),
            skeleton: None,
            animation: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entity {
    pub id: InstanceId,
    pub name: Option<String>,
    pub model: AssetId,
    pub parent: Option<InstanceId>,
    pub anchor_bone: Option<String>,
    pub rigid_anchor: bool,
    pub local_transform: Mat4,
    pub world_transform: Mat4,
    pub visible: bool,
    pub prepared_options: PreparedModelOptions,
    pub skeleton: Option<AssetId>,
    pub animation: Option<AnimationState>,
    pub pose: Option<SkeletonPose>,
    pub pose_revision: u64,
}

/// CPU scene state. The renderer borrows this value and resolves asset IDs into
/// cached GPU resources; scene construction never depends on a renderer.
#[derive(Debug)]
pub struct Scene {
    id: SceneId,
    clock: SceneClock,
    paused: bool,
    environment: SceneEnvironment,
    entities: Vec<Entity>,
    indices: HashMap<InstanceId, usize>,
    names: HashMap<String, InstanceId>,
    diagnostics: Vec<DiagnosticEvent>,
    next_instance: u64,
    revision: u64,
}

impl Scene {
    pub fn new() -> Self {
        Self::with_id(SceneId(NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed)))
    }

    pub fn with_id(id: SceneId) -> Self {
        Self {
            id,
            clock: SceneClock::default(),
            paused: false,
            environment: SceneEnvironment::default(),
            entities: Vec::new(),
            indices: HashMap::new(),
            names: HashMap::new(),
            diagnostics: Vec::new(),
            next_instance: 1,
            revision: 0,
        }
    }

    pub fn id(&self) -> SceneId {
        self.id
    }

    pub fn clock(&self) -> &SceneClock {
        &self.clock
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn play(&mut self) {
        self.paused = false;
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    pub fn environment(&self) -> &SceneEnvironment {
        &self.environment
    }

    pub fn set_environment(&mut self, environment: SceneEnvironment) {
        self.environment = environment;
        self.revision += 1;
    }

    pub fn diagnostics(&self) -> &[DiagnosticEvent] {
        &self.diagnostics
    }

    pub fn push_diagnostic(&mut self, event: DiagnosticEvent) {
        self.diagnostics.push(event);
    }

    pub fn clear_diagnostics(&mut self) {
        self.diagnostics.clear();
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn entities(&self) -> &[Entity] {
        &self.entities
    }

    pub fn entity(&self, id: InstanceId) -> Option<&Entity> {
        self.indices
            .get(&id)
            .and_then(|&index| self.entities.get(index))
    }

    pub fn entity_by_name(&self, name: &str) -> Option<&Entity> {
        let id = *self.names.get(name)?;
        self.entity(id)
    }

    pub fn entity_mut(&mut self, id: InstanceId) -> Option<&mut Entity> {
        let index = *self.indices.get(&id)?;
        self.revision += 1;
        self.entities.get_mut(index)
    }

    pub fn add_entity(&mut self, spec: EntitySpec) -> Result<InstanceId, SceneError> {
        if !spec.transform.is_finite() || spec.transform.determinant().abs() <= 1e-8 {
            return Err(SceneError::InvalidTransform);
        }
        if spec.animation.is_some() && spec.skeleton.is_none() {
            return Err(SceneError::MissingSkeletonForAnimation);
        }
        if let Some(parent) = spec.parent
            && !self.indices.contains_key(&parent)
        {
            return Err(SceneError::InvalidParentOrder);
        }
        if spec.anchor_bone.is_some() && spec.parent.is_none() {
            return Err(SceneError::InvalidAttachment {
                parent: String::new(),
                child: spec.name.clone().unwrap_or_default(),
                reason: "anchor_bone requires a parent entity".to_owned(),
            });
        }
        if let Some(name) = &spec.name
            && (name.is_empty() || self.names.contains_key(name))
        {
            return Err(SceneError::InvalidEntityId { id: name.clone() });
        }

        let id = InstanceId(self.next_instance);
        self.next_instance += 1;
        self.indices.insert(id, self.entities.len());
        if let Some(name) = &spec.name {
            self.names.insert(name.clone(), id);
        }
        self.entities.push(Entity {
            id,
            name: spec.name,
            model: spec.model,
            parent: spec.parent,
            anchor_bone: spec.anchor_bone,
            rigid_anchor: spec.rigid_anchor,
            local_transform: spec.transform,
            world_transform: spec.transform,
            visible: true,
            prepared_options: spec.prepared_options,
            skeleton: spec.skeleton,
            animation: spec
                .animation
                .map(|binding| AnimationState { binding, time: 0. }),
            pose: None,
            pose_revision: 0,
        });
        self.revision += 1;
        Ok(id)
    }

    /// Remove an entity and all descendants attached to it.
    pub fn remove_entity(&mut self, id: InstanceId) -> Result<(), SceneError> {
        if !self.indices.contains_key(&id) {
            return Err(SceneError::UnknownEntity {
                id: id.0.to_string(),
            });
        }
        let mut removed = std::collections::HashSet::new();
        removed.insert(id);
        for entity in &self.entities {
            if let Some(parent) = entity.parent
                && removed.contains(&parent)
            {
                removed.insert(entity.id);
            }
        }
        self.entities.retain(|entity| !removed.contains(&entity.id));
        self.rebuild_indices();
        self.revision += 1;
        Ok(())
    }

    pub fn set_transform(&mut self, id: InstanceId, transform: Mat4) -> Result<(), SceneError> {
        if !transform.is_finite() || transform.determinant().abs() <= 1e-8 {
            return Err(SceneError::InvalidTransform);
        }
        let entity = self
            .entity_mut(id)
            .ok_or_else(|| SceneError::UnknownEntity {
                id: id.0.to_string(),
            })?;
        entity.local_transform = transform;
        Ok(())
    }

    pub fn set_visible(&mut self, id: InstanceId, visible: bool) -> Result<(), SceneError> {
        let entity = self
            .entity_mut(id)
            .ok_or_else(|| SceneError::UnknownEntity {
                id: id.0.to_string(),
            })?;
        entity.visible = visible;
        Ok(())
    }

    pub fn set_animation(
        &mut self,
        id: InstanceId,
        animation: Option<AnimationBinding>,
    ) -> Result<(), SceneError> {
        let entity = self
            .entity_mut(id)
            .ok_or_else(|| SceneError::UnknownEntity {
                id: id.0.to_string(),
            })?;
        if animation.is_some() && entity.skeleton.is_none() {
            return Err(SceneError::MissingSkeletonForAnimation);
        }
        entity.animation = animation.map(|binding| AnimationState { binding, time: 0. });
        Ok(())
    }

    /// Advance the fixed-step CPU runtime, sample animations, and evaluate world transforms
    /// (including bone attachments). No GPU object is touched here.
    pub fn advance(&mut self, assets: &Assets, delta: f64) -> Result<(), SceneError> {
        if !delta.is_finite() {
            return Err(SceneError::InvalidDelta);
        }
        if !self.paused {
            self.clock.advance_material(delta);
            self.clock.push_delta(delta);
            while self.clock.has_step() {
                self.clock.next_step(true);
            }
        }
        self.sample_animations(assets)?;
        self.update_world_transforms(assets)?;
        self.revision += 1;
        Ok(())
    }

    /// Step the fixed 60 Hz simulation clock by an exact tick count even when paused.
    pub fn step_ticks(&mut self, assets: &Assets, ticks: u32) -> Result<(), SceneError> {
        let step_seconds = 1.0 / 60.0;
        for _ in 0..ticks {
            self.clock.advance_material(step_seconds);
            self.clock.push_delta(step_seconds);
            self.clock.next_step(true);
        }
        self.sample_animations(assets)?;
        self.update_world_transforms(assets)?;
        self.revision += 1;
        Ok(())
    }

    fn rebuild_indices(&mut self) {
        self.indices.clear();
        self.names.clear();
        for (index, entity) in self.entities.iter().enumerate() {
            self.indices.insert(entity.id, index);
            if let Some(name) = &entity.name {
                self.names.insert(name.clone(), entity.id);
            }
        }
    }

    fn update_world_transforms(&mut self, assets: &Assets) -> Result<(), SceneError> {
        for index in 0..self.entities.len() {
            let world = match self.entities[index].parent {
                Some(parent) => {
                    let parent_index = self.indices[&parent];
                    let parent_world = self.entities[parent_index].world_transform;
                    let anchor_matrix = if let Some(bone_name) =
                        self.entities[index].anchor_bone.as_deref()
                    {
                        let parent_entity = &self.entities[parent_index];
                        let skeleton_id =
                            parent_entity
                                .skeleton
                                .ok_or_else(|| SceneError::MissingAnchorBone {
                                    entity: parent_entity
                                        .name
                                        .clone()
                                        .unwrap_or_else(|| parent_entity.id.0.to_string()),
                                    bone: bone_name.to_owned(),
                                })?;
                        let skeleton = assets.skeleton(skeleton_id)?;
                        let bone_idx = skeleton.bone_index(bone_name).ok_or_else(|| {
                            SceneError::MissingAnchorBone {
                                entity: parent_entity
                                    .name
                                    .clone()
                                    .unwrap_or_else(|| parent_entity.id.0.to_string()),
                                bone: bone_name.to_owned(),
                            }
                        })?;
                        let fallback_pose;
                        let pose = match parent_entity.pose.as_ref() {
                            Some(pose) => pose,
                            None => {
                                fallback_pose = SkeletonPose::rest_pose(skeleton);
                                &fallback_pose
                            }
                        };
                        let bone_mats = world_matrices(skeleton, pose);
                        let m = Mat4::from_cols_array(&bone_mats[bone_idx]);
                        if self.entities[index].rigid_anchor {
                            let (_, r, t) = m.to_scale_rotation_translation();
                            if !r.is_finite() || r.length_squared() <= 1e-8 {
                                return Err(SceneError::InvalidTransform);
                            }
                            Mat4::from_rotation_translation(r.normalize(), t)
                        } else {
                            m
                        }
                    } else {
                        Mat4::IDENTITY
                    };
                    parent_world * anchor_matrix * self.entities[index].local_transform
                }
                None => self.entities[index].local_transform,
            };
            self.entities[index].world_transform = world;
        }
        Ok(())
    }

    fn sample_animations(&mut self, assets: &Assets) -> Result<(), SceneError> {
        let host_seconds = self.clock.host_tick as f64 / 60.;
        for index in 0..self.entities.len() {
            let skeleton_id = self.entities[index].skeleton;
            if skeleton_id.is_none() {
                continue;
            }
            if let Some(state) = &mut self.entities[index].animation {
                state.time = host_seconds;
            }
            let skeleton_id = skeleton_id.unwrap();
            let skeleton: &ModelSkeleton = assets.skeleton(skeleton_id)?;
            let pose = if let Some(state) = self.entities[index].animation.as_ref() {
                let animations = assets.animations(state.binding.animations)?;
                let clip = animations
                    .animations
                    .get(state.binding.record)
                    .ok_or_else(|| SceneError::InvalidAnimation {
                        record: state.binding.record,
                        reason: "animation record is absent".to_owned(),
                    })?;
                let duration = f64::from(clip.duration_ms) / 1000.;
                if !duration.is_finite() || duration <= 0. {
                    return Err(SceneError::InvalidAnimation {
                        record: state.binding.record,
                        reason: "invalid animation duration".to_owned(),
                    });
                }
                let local = if state.binding.looping {
                    (state.time + state.binding.offset).rem_euclid(duration)
                } else {
                    (state.time + state.binding.offset).clamp(0., duration)
                };
                sample_animation_pose(
                    animations,
                    state.binding.record,
                    (local * 1000.) as f32,
                    skeleton,
                )
            } else {
                SkeletonPose::rest_pose(skeleton)
            };
            let entity = &mut self.entities[index];
            if entity.pose.as_ref() != Some(&pose) {
                entity.pose = Some(pose);
                entity.pose_revision += 1;
            }
        }
        Ok(())
    }
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::formats::havok::skeleton::BoneTransform;

    #[test]
    fn scene_ids_are_unique_without_a_renderer() {
        assert_ne!(Scene::new().id(), Scene::new().id());
    }

    #[test]
    fn parent_must_precede_child() {
        let mut scene = Scene::new();
        let parent = scene
            .add_entity(EntitySpec {
                name: Some("parent".into()),
                ..Default::default()
            })
            .unwrap();
        let child = scene
            .add_entity(EntitySpec {
                name: Some("child".into()),
                parent: Some(parent),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(scene.entity(child).unwrap().parent, Some(parent));
        assert_eq!(scene.entity_by_name("parent").unwrap().id, parent);
        scene.remove_entity(parent).unwrap();
        assert!(scene.entities().is_empty());
    }

    #[test]
    fn skeleton_pose_and_bone_attachment_evaluate_without_a_renderer() {
        let mut assets = Assets::default();
        let skeleton_id = AssetId::from_key("test-skeleton");
        assets.insert_skeleton(
            skeleton_id,
            ModelSkeleton {
                bone_names: vec!["root".into(), "n_buki_r".into()],
                parent_indices: vec![-1, 0],
                rest_pose: vec![
                    BoneTransform::IDENTITY,
                    BoneTransform {
                        translation: [1.0, 2.0, 3.0],
                        rotation: [0.0, 0.0, 0.0, 1.0],
                        scale: [2.0, 2.0, 2.0],
                    },
                ],
                body_scaling: None,
            },
        );
        let mut scene = Scene::new();
        let actor = scene
            .add_entity(EntitySpec {
                name: Some("actor".into()),
                skeleton: Some(skeleton_id),
                ..Default::default()
            })
            .unwrap();
        let sword = scene
            .add_entity(EntitySpec {
                name: Some("sword".into()),
                parent: Some(actor),
                anchor_bone: Some("n_buki_r".into()),
                rigid_anchor: true,
                ..Default::default()
            })
            .unwrap();
        scene.advance(&assets, 0.).unwrap();
        let actor_entity = scene.entity(actor).unwrap();
        assert_eq!(actor_entity.pose.as_ref().unwrap().bone_count(), 2);
        assert_eq!(actor_entity.pose_revision, 1);

        let sword_world = scene.entity(sword).unwrap().world_transform;
        let (scale, _, translation) = sword_world.to_scale_rotation_translation();
        assert!((translation - glam::Vec3::new(1.0, 2.0, 3.0)).length() < 1e-5);
        assert!((scale - glam::Vec3::ONE).length() < 1e-5);
    }
}
