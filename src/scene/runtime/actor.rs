//! Dressed actor posing, equipment replacement and hand-held models in a CPU scene.
use super::{Entity, EntitySpec, InstanceId, Scene, SceneError};
use crate::assets::{Assets, ModelSkeleton, SkeletonPose, world_matrices};
use crate::scene::actor::{
    ActorAssets, decode_actor_locals,
    partial::{self, PartialRig},
};
use crate::scene::prop::PropAssets;
use glam::Mat4;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub(super) struct ActorRig {
    partials: Vec<PartialRig>,
    base_inverse: Vec<Mat4>,
    base_skin: Vec<Mat4>,
    // Each qualified partial joint carries its own anchor in the base skeleton.
    joints: HashMap<String, (usize, Option<(usize, usize)>)>,
    pub(super) pose_override: Option<SkeletonPose>,
}

impl ActorRig {
    fn new(
        skeleton: &ModelSkeleton,
        partials: Vec<PartialRig>,
        pose: &SkeletonPose,
    ) -> Result<Self, SceneError> {
        let base_inverse: Vec<_> = world_matrices(skeleton, &SkeletonPose::rest_pose(skeleton))
            .iter()
            .map(|m| Mat4::from_cols_array(m).inverse())
            .collect();
        if base_inverse.iter().any(|m| !m.is_finite()) {
            return Err(actor_error("singular actor bind pose"));
        }
        let mut joints: HashMap<_, _> = skeleton
            .bone_names
            .iter()
            .enumerate()
            .map(|(i, name)| (name.clone(), (i, None)))
            .collect();
        for (r, rig) in partials.iter().enumerate() {
            for (i, &anchor) in rig.anchors.iter().enumerate() {
                joints.insert(partial::key(&rig.path, i), (anchor, Some((r, i))));
            }
        }
        let mut rig = Self {
            partials,
            base_inverse,
            base_skin: Vec::new(),
            joints,
            pose_override: None,
        };
        rig.pose(skeleton, pose)?;
        Ok(rig)
    }

    pub(super) fn rewind(&mut self) {
        for rig in &mut self.partials {
            rig.rewind();
        }
    }

    fn pose(&mut self, skeleton: &ModelSkeleton, pose: &SkeletonPose) -> Result<(), SceneError> {
        let skin: Vec<_> = world_matrices(skeleton, pose)
            .iter()
            .zip(&self.base_inverse)
            .map(|(world, inverse)| Mat4::from_cols_array(world) * *inverse)
            .collect();
        if skin.iter().any(|m| !m.is_finite()) {
            return Err(actor_error("actor joint overflow"));
        }
        self.base_skin = skin;
        Ok(())
    }

    pub(super) fn sample(
        &mut self,
        skeleton: &ModelSkeleton,
        pose: &SkeletonPose,
        tick: u64,
        base_changed: bool,
    ) -> Result<bool, SceneError> {
        if base_changed {
            self.pose(skeleton, pose)?;
        }
        let mut changed = false;
        for rig in &mut self.partials {
            changed |= rig.sample_at(tick).map_err(actor_error)?;
        }
        Ok(changed)
    }

    fn partial_mut(&mut self, path: &str) -> Result<&mut PartialRig, SceneError> {
        self.partials
            .iter_mut()
            .find(|r| r.path == path)
            .ok_or_else(|| actor_error(format!("partial SKLB is not attached: {path}")))
    }
}

fn actor_error(reason: impl std::fmt::Display) -> SceneError {
    SceneError::Actor {
        reason: reason.to_string(),
    }
}

impl Entity {
    pub(crate) fn actor_joint_matrices(&self, names: &[String]) -> Option<Vec<[f32; 16]>> {
        let rig = self.actor.as_ref()?;
        Some(
            names
                .iter()
                .map(|name| {
                    let Some(&(anchor, partial)) = rig.joints.get(name) else {
                        return crate::assets::IDENTITY_MAT4;
                    };
                    let base = rig.base_skin[anchor];
                    partial
                        .map_or(base, |(r, b)| base * rig.partials[r].skin_delta(b))
                        .to_cols_array()
                })
                .collect(),
        )
    }

    pub(crate) fn append_actor_partial_worlds(&self, bones: &mut Vec<[f32; 16]>) {
        if let Some(actor) = &self.actor {
            for rig in &actor.partials {
                rig.append_bone_worlds(bones, &actor.base_inverse);
            }
        }
    }

    pub fn actor_partial_rigs(&self) -> impl Iterator<Item = (&str, &ModelSkeleton)> {
        self.actor
            .iter()
            .flat_map(|a| a.partials.iter().map(|r| (r.path.as_str(), &r.skeleton)))
    }
}

impl Scene {
    /// Insert a dressed model and its base and partial rigs. The spec supplies
    /// placement, attachment, name and optional base animation.
    pub fn add_actor(
        &mut self,
        assets: &mut Assets,
        mut spec: EntitySpec,
        data: ActorAssets,
    ) -> Result<InstanceId, SceneError> {
        let pose = data.skeleton.scaled_rest_pose();
        let actor = ActorRig::new(&data.skeleton, data.partials, &pose)?;
        spec.skeleton = Some(assets.intern_skeleton(data.skeleton));
        let (model, diagnostics) = assets.insert_loaded_model(data.model);
        spec.model = model;
        spec.prepared_options = data.options.with_component_preview_layout(false);
        let id = self.add_entity(spec)?;
        let entity = self.entity_mut(id).unwrap();
        entity.actor = Some(actor);
        entity.center_on_target_ring = true;
        entity.pose = Some(pose);
        entity.pose_revision += 1;
        entity.bind_points = data.bind_points.into();
        entity.damage_bounds = Some(std::sync::Arc::new(data.damage_bounds));
        self.diagnostics.extend(diagnostics);
        self.set_resident_mounts(id, data.vfx_mounts)?;
        Ok(id)
    }

    /// Replace equipment or appearance on an existing actor without detaching its children.
    pub fn update_actor(
        &mut self,
        assets: &mut Assets,
        id: InstanceId,
        data: ActorAssets,
    ) -> Result<(), SceneError> {
        let entity = self.entity(id).ok_or_else(|| SceneError::UnknownEntity {
            id: id.0.to_string(),
        })?;
        let previous_actor = entity
            .actor
            .as_ref()
            .ok_or_else(|| actor_error("entity is not an actor"))?;
        let skeleton = assets.skeleton(
            entity
                .skeleton
                .ok_or_else(|| actor_error("actor has no base skeleton"))?,
        )?;
        for child in self.entities().iter().filter(|e| e.parent == Some(id)) {
            if let Some(bone) = &child.anchor_bone
                && data.skeleton.bone_index(bone).is_none()
            {
                return Err(SceneError::MissingAnchorBone {
                    entity: entity.name.clone().unwrap_or_else(|| id.0.to_string()),
                    bone: bone.clone(),
                });
            }
        }
        let same_skeleton = skeleton == &data.skeleton;
        let pose = entity
            .pose
            .as_ref()
            .filter(|_| same_skeleton)
            .cloned()
            .unwrap_or_else(|| data.skeleton.scaled_rest_pose());
        let mut actor = ActorRig::new(&data.skeleton, data.partials, &pose)?;
        if same_skeleton {
            actor
                .pose_override
                .clone_from(&previous_actor.pose_override);
            for rig in &mut actor.partials {
                if let Some(prev) = previous_actor
                    .partials
                    .iter()
                    .find(|r| r.path == rig.path && r.skeleton == rig.skeleton)
                {
                    *rig = prev.clone();
                }
            }
        }
        let compatible_clip = skeleton.bone_names == data.skeleton.bone_names
            && skeleton.parent_indices == data.skeleton.parent_indices;
        let skeleton = assets.intern_skeleton(data.skeleton);
        let (model, diagnostics) = assets.insert_loaded_model(data.model);
        let entity = self.entity_mut(id).unwrap();
        entity.model = model;
        entity.skeleton = Some(skeleton);
        entity.pose = Some(pose);
        entity.pose_revision += 1;
        entity.actor = Some(actor);
        if !compatible_clip {
            entity.animation = None;
        }
        entity.prepared_options = data.options.with_component_preview_layout(false);
        entity.bind_points = data.bind_points.into();
        entity.damage_bounds = Some(std::sync::Arc::new(data.damage_bounds));
        self.diagnostics.extend(diagnostics);
        self.set_resident_mounts(id, data.vfx_mounts)
    }

    /// Add a rigged weapon or prop. Set the spec's parent, anchor bone (such
    /// as n_buki_l) and grip transform to equip either hand independently.
    pub fn add_weapon(
        &mut self,
        assets: &mut Assets,
        mut spec: EntitySpec,
        data: PropAssets,
    ) -> Result<InstanceId, SceneError> {
        if let (Some(parent), Some(anchor)) = (spec.parent, &spec.anchor_bone) {
            self.entity(parent)
                .ok_or(SceneError::InvalidParentOrder)?
                .bone_frame(assets, Some(anchor), spec.rigid_anchor)?;
        }
        spec.skeleton = data.skeleton.map(|sk| assets.intern_skeleton(sk));
        let (model, diagnostics) = assets.insert_loaded_model(data.model);
        spec.model = model;
        spec.prepared_options = data.options.with_component_preview_layout(false);
        let id = self.add_entity(spec)?;
        let entity = self.entity_mut(id).unwrap();
        entity.bind_points = data.points.into();
        entity.damage_bounds = data.bounds.map(std::sync::Arc::new);
        self.diagnostics.extend(diagnostics);
        self.set_resident_mounts(id, data.mounts)?;
        Ok(id)
    }

    fn actor_entity_mut(&mut self, id: InstanceId) -> Result<&mut Entity, SceneError> {
        let e = self
            .entity_mut(id)
            .ok_or_else(|| SceneError::UnknownEntity {
                id: id.0.to_string(),
            })?;
        if e.actor.is_none() {
            return Err(actor_error("entity is not an actor"));
        }
        Ok(e)
    }

    /// Host-sampled base pose as parent-local T3/Q4/S3 rows in base SKLB order.
    pub fn set_actor_locals(
        &mut self,
        assets: &Assets,
        id: InstanceId,
        locals: &[f32],
    ) -> Result<(), SceneError> {
        let entity = self.entity(id).ok_or_else(|| SceneError::UnknownEntity {
            id: id.0.to_string(),
        })?;
        let skeleton = assets.skeleton(
            entity
                .skeleton
                .ok_or_else(|| actor_error("actor has no base skeleton"))?,
        )?;
        let pose = decode_actor_locals(skeleton, locals).map_err(actor_error)?;
        self.apply_actor_pose(assets, id, &pose)
    }

    /// Install an already body-scaled pose, such as the output of a PAP sample.
    pub fn apply_actor_pose(
        &mut self,
        assets: &Assets,
        id: InstanceId,
        pose: &SkeletonPose,
    ) -> Result<(), SceneError> {
        let entity = self.actor_entity_mut(id)?;
        let skeleton = assets.skeleton(
            entity
                .skeleton
                .ok_or_else(|| actor_error("actor has no base skeleton"))?,
        )?;
        if pose.bone_count() != skeleton.bone_count() {
            return Err(actor_error("wrong actor pose length"));
        }
        let actor = entity.actor.as_mut().unwrap();
        actor.pose(skeleton, pose)?;
        actor.pose_override = Some(pose.clone());
        entity.pose = Some(pose.clone());
        entity.pose_revision += 1;
        Ok(())
    }

    pub fn clear_actor_pose(&mut self, id: InstanceId) -> Result<(), SceneError> {
        self.actor_entity_mut(id)?
            .actor
            .as_mut()
            .unwrap()
            .pose_override = None;
        Ok(())
    }

    pub fn set_actor_partial_locals(
        &mut self,
        id: InstanceId,
        path: &str,
        locals: &[f32],
    ) -> Result<(), SceneError> {
        let entity = self.actor_entity_mut(id)?;
        entity
            .actor
            .as_mut()
            .unwrap()
            .partial_mut(path)?
            .set_locals(locals)
            .map_err(actor_error)?;
        entity.pose_revision += 1;
        Ok(())
    }

    pub fn clear_actor_partial(&mut self, id: InstanceId, path: &str) -> Result<(), SceneError> {
        let entity = self.actor_entity_mut(id)?;
        entity.actor.as_mut().unwrap().partial_mut(path)?.clear();
        entity.pose_revision += 1;
        Ok(())
    }

    pub fn set_actor_partial_clip(
        &mut self,
        id: InstanceId,
        path: &str,
        pap: &[u8],
        record: &str,
        looping: bool,
    ) -> Result<f32, SceneError> {
        let tick = self.clock.host_tick;
        let entity = self.actor_entity_mut(id)?;
        let duration = entity
            .actor
            .as_mut()
            .unwrap()
            .partial_mut(path)?
            .play(pap, record, looping, tick)
            .map_err(actor_error)?;
        entity.pose_revision += 1;
        Ok(duration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{BoneTransform, ModelSkeleton};
    use glam::Vec3;

    fn bones(names: &[&str]) -> ModelSkeleton {
        ModelSkeleton {
            bone_names: names.iter().map(|name| name.to_string()).collect(),
            parent_indices: names
                .iter()
                .enumerate()
                .map(|(i, _)| if i == 0 { -1 } else { 0 })
                .collect(),
            rest_pose: vec![BoneTransform::IDENTITY; names.len()],
            body_scaling: None,
        }
    }

    fn outfit(base: ModelSkeleton) -> ActorAssets {
        let partial =
            PartialRig::new("hair".into(), bones(&["root", "strand"]), &base, None).unwrap();
        ActorAssets {
            model: crate::scene::empty_model_data(),
            options: Default::default(),
            skeleton: base,
            partials: vec![partial],
            bind_points: vec![],
            damage_bounds: Default::default(),
            vfx_mounts: Default::default(),
        }
    }

    fn locals(skeleton: &ModelSkeleton) -> Vec<f32> {
        skeleton
            .rest_pose
            .iter()
            .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale))
            .collect()
    }

    #[test]
    fn changing_outfit_preserves_grip_pose_and_partial_layers() {
        let mut assets = Assets::new();
        let mut scene = Scene::new();
        let base = bones(&["root", "n_buki_r", "n_buki_l"]);
        let actor = scene
            .add_actor(&mut assets, EntitySpec::default(), outfit(base.clone()))
            .unwrap();
        let mut hand = locals(&base);
        hand[20] = 2.;
        scene.set_actor_locals(&assets, actor, &hand).unwrap();
        let mut strand = locals(
            scene
                .entity(actor)
                .unwrap()
                .actor_partial_rigs()
                .next()
                .unwrap()
                .1,
        );
        strand[11] = 0.75;
        scene
            .set_actor_partial_locals(actor, "hair", &strand)
            .unwrap();

        let mut equip = |bone: &str| {
            let data = PropAssets {
                model: crate::scene::empty_model_data(),
                skeleton: Some(bones(&["tip"])),
                options: Default::default(),
                mounts: Default::default(),
                points: vec![],
                bounds: None,
            };
            scene
                .add_weapon(
                    &mut assets,
                    EntitySpec {
                        parent: Some(actor),
                        anchor_bone: Some(bone.into()),
                        ..Default::default()
                    },
                    data,
                )
                .unwrap()
        };
        let right = equip("n_buki_r");
        let left = equip("n_buki_l");

        scene
            .update_actor(&mut assets, actor, outfit(base))
            .unwrap();
        scene.step_ticks(&assets, 3).unwrap();
        assert_eq!(scene.entity(left).unwrap().world_transform.w_axis.x, 2.);
        assert_eq!(scene.entity(right).unwrap().world_transform.w_axis.x, 0.);
        let hair_joint = [partial::key("hair", 1)];
        let palette = scene
            .entity(actor)
            .unwrap()
            .actor_joint_matrices(&hair_joint)
            .unwrap();
        assert_eq!(
            Mat4::from_cols_array(&palette[0]).w_axis.truncate(),
            Vec3::Y * 0.75
        );

        let result = scene.update_actor(&mut assets, actor, outfit(bones(&["root", "n_buki_r"])));
        assert!(matches!(result, Err(SceneError::MissingAnchorBone { .. })));
        scene.advance(&assets, 0.).unwrap();
        assert_eq!(scene.entity(left).unwrap().world_transform.w_axis.x, 2.);
        scene.clear_actor_partial(actor, "hair").unwrap();
        assert_eq!(
            scene
                .entity(actor)
                .unwrap()
                .actor_joint_matrices(&hair_joint)
                .unwrap()[0],
            crate::assets::IDENTITY_MAT4
        );
    }
}
