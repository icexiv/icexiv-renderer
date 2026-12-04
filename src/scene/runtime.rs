//! CPU-only scene runtime.
//!
//! A scene owns entities, transforms, animation state and its clock. It never
//! owns a `wgpu` resource and can be constructed or advanced without a renderer.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Result, ensure};
use glam::Mat4;
use serde::{Deserialize, Serialize};

use crate::assets::{
    AssetId, Assets, ModelSkeleton, PreparedModelOptions, SkeletonPose, sample_animation_pose,
};

use super::SceneClock;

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
    pub model: AssetId,
    pub parent: Option<InstanceId>,
    pub transform: Mat4,
    pub prepared_options: PreparedModelOptions,
    pub skeleton: Option<AssetId>,
    pub animation: Option<AnimationBinding>,
}

impl Default for EntitySpec {
    fn default() -> Self {
        Self {
            model: AssetId::from_key("invalid-default-model"),
            parent: None,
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
    pub model: AssetId,
    pub parent: Option<InstanceId>,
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
    entities: Vec<Entity>,
    indices: HashMap<InstanceId, usize>,
    next_instance: u64,
    revision: u64,
}

impl Scene {
    pub fn new() -> Self {
        Self {
            id: SceneId(NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed)),
            clock: SceneClock::default(),
            entities: Vec::new(),
            indices: HashMap::new(),
            next_instance: 1,
            revision: 0,
        }
    }

    pub fn with_id(id: SceneId) -> Self {
        Self {
            id,
            clock: SceneClock::default(),
            entities: Vec::new(),
            indices: HashMap::new(),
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

    pub fn entity_mut(&mut self, id: InstanceId) -> Option<&mut Entity> {
        let index = *self.indices.get(&id)?;
        self.revision += 1;
        self.entities.get_mut(index)
    }

    pub fn add_entity(&mut self, spec: EntitySpec) -> Result<InstanceId> {
        ensure!(
            spec.transform.is_finite() && spec.transform.determinant().abs() > 1e-8,
            "invalid entity transform"
        );
        ensure!(
            spec.animation.is_none() || spec.skeleton.is_some(),
            "animated entities require a skeleton asset"
        );
        if let Some(parent) = spec.parent {
            ensure!(
                self.indices.contains_key(&parent),
                "parent entity must precede child"
            );
        }
        let id = InstanceId(self.next_instance);
        self.next_instance += 1;
        self.indices.insert(id, self.entities.len());
        self.entities.push(Entity {
            id,
            model: spec.model,
            parent: spec.parent,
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

    /// Advance the fixed-step CPU runtime and sample animation. No GPU object is
    /// touched here; the renderer later uploads only changed instance state.
    pub fn advance(&mut self, assets: &Assets, delta: f64) -> Result<()> {
        ensure!(delta.is_finite(), "scene delta must be finite");
        self.clock.advance_material(delta);
        self.clock.push_delta(delta);
        while self.clock.has_step() {
            self.clock.next_step(true);
        }
        self.update_world_transforms();
        self.sample_animations(assets)?;
        self.revision += 1;
        Ok(())
    }

    fn update_world_transforms(&mut self) {
        for index in 0..self.entities.len() {
            let world = match self.entities[index].parent {
                Some(parent) => {
                    let parent_index = self.indices[&parent];
                    self.entities[parent_index].world_transform
                        * self.entities[index].local_transform
                }
                None => self.entities[index].local_transform,
            };
            self.entities[index].world_transform = world;
        }
    }

    fn sample_animations(&mut self, assets: &Assets) -> Result<()> {
        for index in 0..self.entities.len() {
            let skeleton_id = self.entities[index].skeleton;
            let animation = self.entities[index].animation.as_ref();
            if skeleton_id.is_none() && animation.is_none() {
                continue;
            }
            let skeleton_id = skeleton_id.unwrap();
            let skeleton: &ModelSkeleton = assets.skeleton(skeleton_id)?;
            let time = animation.map_or(0., |state| state.time);
            let pose = if let Some(state) = animation {
                let animations = assets.animations(state.binding.animations)?;
                let clip = animations
                    .animations
                    .get(state.binding.record)
                    .ok_or_else(|| {
                        anyhow::anyhow!("animation record {} is absent", state.binding.record)
                    })?;
                let duration = f64::from(clip.duration_ms) / 1000.;
                ensure!(
                    duration.is_finite() && duration > 0.,
                    "invalid animation duration"
                );
                let local = if state.binding.looping {
                    (time + state.binding.offset).rem_euclid(duration)
                } else {
                    (time + state.binding.offset).clamp(0., duration)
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
            if let Some(state) = &mut entity.animation {
                state.time = self.clock.host_tick as f64 / 60.;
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

    #[test]
    fn scene_ids_are_unique_without_a_renderer() {
        assert_ne!(Scene::new().id(), Scene::new().id());
    }

    #[test]
    fn parent_must_precede_child() {
        let mut scene = Scene::new();
        let parent = scene.add_entity(EntitySpec::default()).unwrap();
        let child = scene
            .add_entity(EntitySpec {
                parent: Some(parent),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(scene.entity(child).unwrap().parent, Some(parent));
    }

    #[test]
    fn skeleton_pose_is_cpu_state_and_does_not_need_a_renderer() {
        use crate::assets::{AssetId, BoneTransform};
        let mut assets = Assets::default();
        let skeleton_id = AssetId::from_key("test-skeleton");
        assets.insert_skeleton(
            skeleton_id,
            ModelSkeleton {
                bone_names: vec!["root".into(), "child".into()],
                parent_indices: vec![-1, 0],
                rest_pose: vec![BoneTransform::IDENTITY; 2],
                body_scaling: None,
            },
        );
        let mut scene = Scene::new();
        let entity = scene
            .add_entity(EntitySpec {
                skeleton: Some(skeleton_id),
                ..Default::default()
            })
            .unwrap();
        scene.advance(&assets, 0.).unwrap();
        let entity = scene.entity(entity).unwrap();
        assert_eq!(entity.pose.as_ref().unwrap().bone_count(), 2);
        assert_eq!(entity.pose_revision, 1);
    }
}
