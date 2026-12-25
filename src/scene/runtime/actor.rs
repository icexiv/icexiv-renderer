//! Dressed actor posing, equipment replacement and hand-held models in a CPU scene.
use super::{Entity, EntitySpec, InstanceId, Scene, SceneError};
use crate::assets::{Assets, ModelSkeleton, SkeletonPose, world_matrices};
use crate::scene::actor::{
    decode_actor_locals,
    partial::{self, PartialRig},
};
use crate::scene::bundle::{ActionPoseMode, EntityBundle};
use glam::Mat4;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub(super) struct ActorRig {
    pub(super) physics: crate::scene::physics::Physics,
    partials: Vec<PartialRig>,
    base_inverse: Vec<Mat4>,
    base_skin: Vec<Mat4>,
    visor_angles: [f32; 3],
    // Each qualified partial joint carries its own anchor in the base skeleton.
    joints: HashMap<String, (usize, usize, Option<(usize, usize)>)>,
    wrinkle_override: Option<[[f32; 2]; 6]>,
    pub(super) pose_override: Option<SkeletonPose>,
}

impl ActorRig {
    fn new(
        skeleton: &ModelSkeleton,
        partials: Vec<PartialRig>,
        physics: crate::scene::physics::Physics,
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
            .map(|(i, name)| (name.clone(), (i, i, None)))
            .collect();
        let mut offset = skeleton.bone_count();
        for (r, rig) in partials.iter().enumerate() {
            for (i, &anchor) in rig.anchors.iter().enumerate() {
                joints.insert(partial::key(&rig.path, i), (offset + i, anchor, Some((r, i))));
            }
            offset += rig.anchors.len();
        }
        let mut rig = Self {
            partials,
            physics,
            base_inverse,
            base_skin: Vec::new(),
            visor_angles: [0.; 3],
            joints,
            wrinkle_override: None,
            pose_override: None,
        };
        rig.pose(skeleton, pose)?;
        Ok(rig)
    }

    pub(super) fn rewind(&mut self) {
        self.physics.reset();
        for rig in &mut self.partials {
            rig.rewind();
        }
    }

    fn pose(&mut self, skeleton: &ModelSkeleton, pose: &SkeletonPose) -> Result<(), SceneError> {
        let posed = crate::scene::visor::posed(skeleton, pose, self.visor_angles);
        let skin: Vec<_> = world_matrices(skeleton, &posed)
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
        face: Option<(&crate::scene::actor::face::FaceLayer, f64)>,
    ) -> Result<bool, SceneError> {
        if base_changed {
            self.pose(skeleton, pose)?;
        }
        let mut changed = false;
        for rig in &mut self.partials {
            changed |= rig.sample_at(tick).map_err(actor_error)?;
            let samples = face.map(|(layer, time)| layer.active(&rig.path, time)).into_iter().flatten();
            changed |= rig.sample_action(samples).map_err(actor_error)?;
        }
        Ok(changed)
    }

    pub(super) fn simulate(&mut self, tick: u64, world: Mat4) -> bool {
        if !self.physics.needs_step(tick) { return false }
        let mut bones: Vec<_> = self.base_skin.iter().zip(&self.base_inverse)
            .map(|(skin, inv)| *skin * inv.inverse()).collect();
        for rig in &self.partials {
            for (i, &anchor) in rig.anchors.iter().enumerate() {
                bones.push(self.base_skin[anchor] * rig.skin_delta(i) * rig.bind[i]);
            }
        }
        self.physics.step(tick, world, bones)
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
    /// None when the head has no enabled GMP record.
    pub fn visor_state(&self) -> Option<crate::scene::VisorState> {
        self.visor.map(|v| v.state(self.optics.visor_enabled))
    }

    pub(super) fn update_visor(
        &mut self,
        assets: &Assets,
        tick: u64,
        immediate: bool,
    ) -> Result<(), SceneError> {
        let Some(visor) = &mut self.visor else {
            return Ok(());
        };
        if visor.step(tick, self.optics.visor_enabled, immediate) {
            let angles = visor.angles;
            self.pose_visor(assets, angles)?;
        }
        Ok(())
    }

    fn pose_visor(&mut self, assets: &Assets, angles: [f32; 3]) -> Result<(), SceneError> {
        if let (Some(actor), Some(sk), Some(pose)) = (&mut self.actor, self.skeleton, &self.pose) {
            actor.visor_angles = angles;
            actor.pose(assets.skeleton(sk)?, pose)?;
            for rig in &mut actor.partials {
                rig.set_visor_angles(angles).map_err(actor_error)?;
            }
        }
        self.pose_revision += 1;
        Ok(())
    }

    pub(crate) fn actor_wrinkle_weights(&self) -> Option<[[f32; 2]; 6]> {
        let actor = self.actor.as_ref()?;
        actor.wrinkle_override.or_else(|| {
            actor
                .partials
                .iter()
                .find(|rig| rig.path.contains("/skeleton/face/"))
                .map(PartialRig::wrinkle_weights)
        })
    }

    pub(crate) fn actor_joint_matrices(&self, names: &[String]) -> Option<Vec<[f32; 16]>> {
        let rig = self.actor.as_ref()?;
        Some(
            names
                .iter()
                .map(|name| {
                    let Some(&(index, anchor, partial)) = rig.joints.get(name) else {
                        return crate::assets::IDENTITY_MAT4;
                    };
                    let base = rig.base_skin[anchor];
                    let skin = partial.map_or(base, |(r, b)| base * rig.partials[r].skin_delta(b));
                    rig.physics.corrections.get(index).map_or(skin, |m| *m * skin).to_cols_array()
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

    /// Actor-space skin correction for a base or SKLB-qualified partial bone.
    pub fn cloth_correction(&self, path: Option<&str>, bone: usize) -> Option<Mat4> {
        let actor = self.actor.as_ref()?;
        let index = match path {
            Some(path) => actor.joints.get(&partial::key(path, bone))?.0,
            None if bone < actor.base_skin.len() => bone,
            None => return None,
        };
        actor.physics.corrections.get(index).copied()
    }

    /// Bone name, world position, local radius and correction angle in radians
    /// for each bound PHYB joint in simulator order. Empty when disabled.
    pub fn cloth_nodes(&self) -> impl Iterator<Item = (&str, glam::Vec3, f32, f32)> {
        self.actor.iter().flat_map(|actor| actor.physics.nodes())
    }

    /// Number of contact projections in the last fixed step.
    pub fn cloth_contacts(&self) -> usize {
        self.actor.as_ref().map_or(0, |a| a.physics.contacts)
    }

    pub fn actor_partial_rigs(&self) -> impl Iterator<Item = (&str, &ModelSkeleton)> {
        self.actor
            .iter()
            .flat_map(|a| a.partials.iter().map(|r| (r.path.as_str(), &r.skeleton)))
    }
}

/// A PHYB capsule after the most recent simulation tick, in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActorCapsule {
    pub start: glam::Vec3,
    pub end: glam::Vec3,
    pub radius: f32,
}

#[path = "capsule.rs"]
mod capsule;

impl ActorCapsule {
    /// Signed distance from a world point to the capsule surface.
    pub fn clearance(self, point: glam::Vec3) -> f32 {
        let axis = self.end - self.start;
        let t = ((point - self.start).dot(axis) / axis.length_squared().max(1e-12)).clamp(0., 1.);
        point.distance(self.start + axis * t) - self.radius
    }
}

impl Entity {
    pub(super) fn capsule_source(&self) -> Option<(InstanceId, &[ActorCapsule])> {
        let shapes = &self.actor.as_ref()?.physics.capsules;
        (!shapes.is_empty()).then_some((self.id, shapes))
    }
}

impl Scene {
    /// Disabled and reset actors have no cached contacts or capsules.
    pub fn actor_capsules(&self) -> impl Iterator<Item = (InstanceId, ActorCapsule)> + '_ {
        self.entities().iter().filter_map(Entity::capsule_source)
            .flat_map(|(id, shapes)| shapes.iter().copied().map(move |c| (id, c)))
    }

    /// Install any assembled [`EntityBundle`] (actor, weapon, equipment, monster,
    /// furniture, chocobo, or mesh) into the scene graph.
    ///
    /// `spec` describes scene placement and relationships (`name`, `parent`,
    /// `anchor_bone`, `transform`, `motion`, `window`); `bundle` supplies the
    /// loaded visual, skeletal, collision, and resident-VFX content.
    pub fn spawn(
        &mut self,
        assets: &mut Assets,
        mut spec: EntitySpec,
        bundle: impl Into<EntityBundle>,
    ) -> Result<InstanceId, SceneError> {
        let bundle = bundle.into();
        let tick = self.clock.host_tick;
        if let (Some(parent), Some(anchor)) = (spec.parent, &spec.anchor_bone) {
            self.entity(parent)
                .ok_or(SceneError::InvalidParentOrder)?
                .bone_frame(assets, Some(anchor), spec.rigid_anchor)?;
        }
        let mut initial_pose = None;
        let mut actor = None;
        if let Some(skeleton) = bundle.skeleton {
            if bundle.visor.is_some() || !bundle.partials.is_empty()
                || bundle.action_pose_mode == ActionPoseMode::SkeletonLocals
            {
                let pose = skeleton.scaled_rest_pose();
                actor = Some(ActorRig::new(&skeleton, bundle.partials, bundle.physics, &pose)?);
                initial_pose = Some(pose);
            }
            let sk_id = assets.intern_skeleton(skeleton);
            spec.skeleton = Some(sk_id);
            if spec.animation.is_none()
                && let Some(motion) = bundle.default_motion
            {
                spec.animation = Some(motion.into_binding(assets, sk_id));
            }
        }
        let (model, mut diagnostics) = match bundle.texture_ids {
            Some(ids) => {
                let notes = bundle.model.diagnostic_events();
                (
                    assets.insert_model_with_precomputed_texture_ids(bundle.model, ids),
                    notes,
                )
            }
            None => assets.insert_loaded_model(bundle.model),
        };
        spec.optics.race_id = spec.optics.race_id.or(bundle.race_id);
        spec.model = model;
        spec.prepared_options = bundle.options.with_component_preview_layout(false);
        let root = self.add_entity(spec)?;
        {
            let entity = self.entity_mut(root).unwrap();
            entity.actor = actor;
            entity.visor = bundle.visor.map(|entry| crate::scene::visor::Visor::new(entry, tick));
            entity.action_pose_mode = bundle.action_pose_mode;
            entity.center_on_target_ring = bundle.center_on_target_ring;
            if let Some(pose) = initial_pose {
                entity.pose = Some(pose);
                entity.pose_revision += 1;
            }
            entity.bind_points = bundle.bind_points.into();
            entity.damage_bounds = bundle.damage_bounds.map(std::sync::Arc::new);
            entity.hidden_attributes = bundle.hidden_attributes;
            entity.equipment_material_ranges = bundle.equipment_material_ranges;
            entity.in_place_stain_chain.clear();
            entity.update_visor(assets, tick, true)?;
        }
        for piece in bundle.sub_pieces {
            let (piece_model, notes) = assets.insert_loaded_model(piece.model);
            let piece_skeleton = piece.skeleton.map(|sk| assets.intern_skeleton(sk));
            let piece_id = self.add_entity(EntitySpec {
                model: piece_model,
                prepared_options: piece.options.with_component_preview_layout(false),
                skeleton: piece_skeleton,
                parent: Some(root),
                ..Default::default()
            })?;
            let e = self.entity_mut(piece_id).unwrap();
            e.center_on_target_ring = bundle.center_on_target_ring;
            e.assembly_piece = true;
            diagnostics.extend(notes);
        }
        self.diagnostics.extend(diagnostics);
        self.set_collision(root, bundle.collision)?;
        self.set_resident_mounts(root, bundle.mounts)?;
        Ok(root)
    }

    /// Replace an existing entity's assembled content in place without detaching
    /// its children. Compatible skeleton state (pose override and matching partial
    /// rigs) is preserved across the swap.
    pub fn replace(
        &mut self,
        assets: &mut Assets,
        id: InstanceId,
        bundle: impl Into<EntityBundle>,
    ) -> Result<(), SceneError> {
        self.replace_inner(assets, id, bundle.into(), true)
    }

    /// Replace a live actor's assembled wardrobe bundle in place after a single-slot
    /// equipment change (`setActorEquipmentSlot`). Preserves the entity's animation
    /// timeline clock, base skeleton, pose overrides, matching partial rigs, and
    /// `/visor` toggle when the headgear slot (`3`) did not change, and reclaims
    /// the superseded CPU model asset when no other entity references it.
    pub fn replace_actor_equipment(
        &mut self,
        assets: &mut Assets,
        id: InstanceId,
        bundle: impl Into<EntityBundle>,
        head_slot_changed: bool,
    ) -> Result<(), SceneError> {
        let old_model = self
            .entity(id)
            .ok_or_else(|| SceneError::UnknownEntity {
                id: id.0.to_string(),
            })?
            .model;
        self.replace_inner(assets, id, bundle.into(), head_slot_changed)?;
        if !self.entities().iter().any(|e| e.model == old_model) {
            assets.remove_model(old_model);
        }
        Ok(())
    }

    fn replace_inner(
        &mut self,
        assets: &mut Assets,
        id: InstanceId,
        bundle: EntityBundle,
        reset_visor: bool,
    ) -> Result<(), SceneError> {
        let tick = self.clock.host_tick;
        let entity = self.entity(id).ok_or_else(|| SceneError::UnknownEntity {
            id: id.0.to_string(),
        })?;
        let prev_visor_enabled = entity.optics.visor_enabled;
        let prev_visor = entity.visor;
        for child in self
            .entities()
            .iter()
            .filter(|e| e.parent == Some(id) && !e.assembly_piece)
        {
            if let Some(bone) = &child.anchor_bone
                && bundle
                    .skeleton
                    .as_ref()
                    .is_none_or(|sk| sk.bone_index(bone).is_none())
            {
                return Err(SceneError::MissingAnchorBone {
                    entity: entity.name.clone().unwrap_or_else(|| id.0.to_string()),
                    bone: bone.clone(),
                });
            }
        }
        let old_skeleton = entity.skeleton.and_then(|sk| assets.skeleton(sk).ok());
        let same_skeleton = old_skeleton.is_some() && old_skeleton == bundle.skeleton.as_ref();
        let compatible_clip = matches!(
            (old_skeleton, bundle.skeleton.as_ref()),
            (Some(a), Some(b))
                if a.bone_names == b.bone_names && a.parent_indices == b.parent_indices
        );
        let mut next_pose = None;
        let mut next_actor = None;
        if let Some(skeleton) = &bundle.skeleton
            && (bundle.visor.is_some() || !bundle.partials.is_empty()
                || bundle.action_pose_mode == ActionPoseMode::SkeletonLocals)
        {
            let pose = entity
                .pose
                .as_ref()
                .filter(|_| same_skeleton)
                .cloned()
                .unwrap_or_else(|| skeleton.scaled_rest_pose());
            let mut actor = ActorRig::new(skeleton, bundle.partials, bundle.physics, &pose)?;
            if same_skeleton
                && let Some(previous_actor) = &entity.actor
            {
                actor.physics.wind = previous_actor.physics.wind;
                actor.wrinkle_override = previous_actor.wrinkle_override;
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
                        if reset_visor {
                            rig.set_visor_angles([0.; 3]).map_err(actor_error)?;
                        }
                    }
                }
            }
            next_pose = Some(pose);
            next_actor = Some(actor);
        }

        let old_pieces: Vec<_> = self
            .entities()
            .iter()
            .filter(|e| e.parent == Some(id) && e.assembly_piece)
            .map(|e| e.id)
            .collect();
        for piece in old_pieces {
            self.remove_entity(piece)?;
        }

        let skeleton_id = bundle.skeleton.map(|sk| assets.intern_skeleton(sk));
        let (model, mut diagnostics) = match bundle.texture_ids {
            Some(ids) => {
                let notes = bundle.model.diagnostic_events();
                (
                    assets.insert_model_with_precomputed_texture_ids(bundle.model, ids),
                    notes,
                )
            }
            None => assets.insert_loaded_model(bundle.model),
        };
        let default_animation = bundle.default_motion.and_then(|motion| {
            skeleton_id.map(|sk_id| super::AnimationState {
                binding: motion.into_binding(assets, sk_id),
                time: 0.,
            })
        });
        self.history_epoch += 1;
        {
            let entity = self.entity_mut(id).unwrap();
            entity.model = model;
            entity.skeleton = skeleton_id;
            if let Some(pose) = next_pose {
                entity.pose = Some(pose);
                entity.pose_revision += 1;
            } else if !same_skeleton {
                entity.pose = None;
                entity.pose_revision += 1;
            }
            entity.actor = next_actor;
            if reset_visor {
                entity.optics.visor_enabled = false;
                entity.visor = bundle.visor.map(|entry| crate::scene::visor::Visor::new(entry, tick));
            } else {
                entity.optics.visor_enabled = prev_visor_enabled;
                entity.visor = prev_visor
                    .or_else(|| bundle.visor.map(|entry| crate::scene::visor::Visor::new(entry, tick)));
            }
            entity.action_pose_mode = bundle.action_pose_mode;
            entity.center_on_target_ring = bundle.center_on_target_ring;
            if let Some(anim) = default_animation {
                entity.animation = Some(anim);
            } else if !compatible_clip {
                entity.animation = None;
            }
            entity.optics.race_id = bundle.race_id;
            entity.prepared_options = bundle.options.with_component_preview_layout(false);
            entity.bind_points = bundle.bind_points.into();
            entity.damage_bounds = bundle.damage_bounds.map(std::sync::Arc::new);
            entity.hidden_attributes = bundle.hidden_attributes;
            entity.equipment_material_ranges = bundle.equipment_material_ranges;
            entity.in_place_stain_chain.clear();
            entity.update_visor(assets, tick, true)?;
        }
        for piece in bundle.sub_pieces {
            let (piece_model, notes) = assets.insert_loaded_model(piece.model);
            let piece_skeleton = piece.skeleton.map(|sk| assets.intern_skeleton(sk));
            let piece_id = self.add_entity(EntitySpec {
                model: piece_model,
                prepared_options: piece.options.with_component_preview_layout(false),
                skeleton: piece_skeleton,
                parent: Some(id),
                ..Default::default()
            })?;
            let e = self.entity_mut(piece_id).unwrap();
            e.center_on_target_ring = bundle.center_on_target_ring;
            e.assembly_piece = true;
            diagnostics.extend(notes);
        }
        self.diagnostics.extend(diagnostics);
        self.set_collision(id, bundle.collision)?;
        self.set_resident_mounts(id, bundle.mounts)
    }

    /// Set a loaded helmet in place. Smooth GMP records advance on the
    /// simulation clock unless immediate is requested. Unsupported hats are inert.
    pub fn set_visor(
        &mut self,
        assets: &Assets,
        id: InstanceId,
        enabled: bool,
        immediate: bool,
    ) -> Result<(), SceneError> {
        let tick = self.clock.host_tick;
        let &index = self
            .indices
            .get(&id)
            .ok_or_else(|| SceneError::UnknownEntity {
                id: id.0.to_string(),
            })?;
        let entity = &mut self.entities[index];
        if entity.visor.is_none() {
            return Ok(());
        }
        self.revision += 1;
        entity.optics.visor_enabled = enabled;
        entity.update_visor(assets, tick, immediate)
    }

    /// Advance only helmet mechanisms while transport is paused. During
    /// playback Scene::advance already advances them on the host clock.
    pub fn advance_visors(&mut self, assets: &Assets, dt: f32) -> Result<(), SceneError> {
        if !dt.is_finite() || dt < 0. {
            return Err(SceneError::InvalidDelta);
        }
        for entity in &mut self.entities {
            let Some(visor) = &mut entity.visor else {
                continue;
            };
            if visor.advance(dt, entity.optics.visor_enabled, false) {
                let angles = visor.angles;
                entity.pose_visor(assets, angles)?;
            }
        }
        self.revision += 1;
        Ok(())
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

    /// Enable with a world-space wind vector (zero for still air), disable with None.
    /// Reapplying the current setting reseeds from animation on the next tick.
    pub fn set_actor_cloth(&mut self, id: InstanceId, wind: Option<glam::Vec3>) -> Result<(), SceneError> {
        if wind.is_some_and(|w| !w.is_finite()) { return Err(actor_error("invalid wind")); }
        let entity = self.actor_entity_mut(id)?;
        let physics = &mut entity.actor.as_mut().unwrap().physics;
        let had_capsules = !physics.capsules.is_empty();
        physics.wind = wind;
        physics.reset();
        entity.pose_revision += 1;
        if had_capsules { self.refresh_collision(); }
        Ok(())
    }

    /// Override the six [right, left] wrinkle pairs. Passing None resumes the face animation.
    pub fn set_actor_wrinkle_weights(
        &mut self,
        id: InstanceId,
        weights: Option<[[f32; 2]; 6]>,
    ) -> Result<(), SceneError> {
        let entity = self.actor_entity_mut(id)?;
        entity.actor.as_mut().unwrap().wrinkle_override = weights;
        entity.pose_revision += 1;
        Ok(())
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
        entity.actor.as_mut().unwrap().partial_mut(path)?.clear().map_err(actor_error)?;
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

    fn locals(skeleton: &ModelSkeleton) -> Vec<f32> {
        skeleton
            .rest_pose
            .iter()
            .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale))
            .collect()
    }

    #[test]
    fn donor_joint_preserves_its_offset_from_a_moving_wearer_anchor() {
        let mut base = bones(&["head"]);
        base.rest_pose[0].translation = [0., 1., 0.];
        let mut donor = bones(&["head", "strand"]);
        donor.rest_pose[0].translation = [0., 2., 0.];
        donor.rest_pose[1].translation = [1., 0., 0.];
        let mut rig = PartialRig::new("donor".into(), donor.clone(), &base, None, true).unwrap();
        let base_bind = Mat4::from_translation(Vec3::Y);
        let pose = Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2) * base_bind;
        let mut worlds = vec![pose.to_cols_array()];
        rig.append_bone_worlds(&mut worlds, &[base_bind.inverse()]);
        let point = |m| Mat4::from_cols_array(&m).transform_point3(Vec3::ZERO);
        assert!(point(worlds[1]).abs_diff_eq(pose.transform_point3(Vec3::ZERO), 1e-5));
        assert!(point(worlds[2]).abs_diff_eq(pose.transform_point3(Vec3::X), 1e-5));

        // Rotate the donor about its own anchor. The same skin matrix used by
        // the GPU must give the posed joint position for a unit-weight vertex.
        let mut animated = locals(&donor);
        animated[3..7].copy_from_slice(&glam::Quat::from_rotation_z(0.5).to_array());
        rig.set_locals(&animated).unwrap();
        let skin = pose * base_bind.inverse() * rig.skin_delta(1);
        let bind_vertex = Vec3::X + Vec3::Y;
        let expected = pose.transform_point3(glam::Quat::from_rotation_z(0.5) * Vec3::X);
        assert!(skin.transform_point3(bind_vertex).abs_diff_eq(expected, 1e-5));
    }

    #[test]
    fn wrinkle_pairs_follow_face_locals_and_resume_after_override() {
        let mut assets = Assets::new();
        let mut scene = Scene::new();
        let base = bones(&["root"]);
        let path = "test/skeleton/face/rig";
        let mut face = bones(&["root", "j_f_wrinkle_a_l", "j_f_wrinkle_a_r", "j_f_mayu_l"]);
        for bone in &mut face.rest_pose[1..3] {
            bone.translation = [1.; 3];
        }
        let mut pose = locals(&face);
        let partial = PartialRig::new(path.into(), face, &base, None, false).unwrap();
        let actor = scene
            .spawn(
                &mut assets,
                EntitySpec::default(),
                crate::scene::actor::ActorAssets {
                    visor: None,
                    race_id: None,
                    physics: Default::default(),
                    model: crate::scene::empty_model_data(),
                    skeleton: base,
                    partials: vec![partial],
                    options: Default::default(),
                    bind_points: vec![],
                    damage_bounds: Default::default(),
                    vfx_mounts: Default::default(),
                    equipment_material_ranges: vec![],
                    texture_ids: None,
                },
            )
            .unwrap();
        let weights = |s: &Scene| s.entity(actor).unwrap().actor_wrinkle_weights().unwrap();
        assert_eq!(weights(&scene), [[0.; 2]; 6]);
        scene
            .set_actor_wrinkle_weights(actor, Some([[0.25; 2]; 6]))
            .unwrap();
        pose[30] = 1.; // Unrelated eyebrow motion has no effect.
        for (i, component) in [0, 1, 2, 7, 8, 9].into_iter().enumerate() {
            pose[(2 - i % 2) * 10 + component] += (i + 1) as f32 * 0.25;
        }
        scene.set_actor_partial_locals(actor, path, &pose).unwrap();
        assert_eq!(weights(&scene), [[0.25; 2]; 6]);
        scene.set_actor_wrinkle_weights(actor, None).unwrap();
        for (i, pair) in weights(&scene).iter().enumerate() {
            assert_eq!(pair[i % 2], (i + 1) as f32 * 0.25);
            assert_eq!(pair[1 - i % 2], 0.);
        }
        scene.clear_actor_partial(actor, path).unwrap();
        assert_eq!(weights(&scene), [[0.; 2]; 6]);
    }

    #[test]
    fn changing_outfit_preserves_grip_pose_and_partial_layers() {
        use crate::scene::{actor::ActorAssets, prop::PropAssets};
        let outfit = |base: ModelSkeleton| {
            let partial =
                PartialRig::new("hair".into(), bones(&["root", "strand"]), &base, None, false).unwrap();
            ActorAssets {
                visor: None,
                race_id: None,
                model: crate::scene::empty_model_data(),
                options: Default::default(),
                skeleton: base,
                physics: Default::default(),
                partials: vec![partial],
                bind_points: vec![],
                damage_bounds: Default::default(),
                vfx_mounts: Default::default(),
                equipment_material_ranges: vec![],
                texture_ids: None,
            }
        };
        let mut assets = Assets::new();
        let mut scene = Scene::new();
        let base = bones(&["root", "n_buki_r", "n_buki_l"]);
        let actor = scene
            .spawn(&mut assets, EntitySpec::default(), outfit(base.clone()))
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
                .spawn(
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
            .replace(&mut assets, actor, outfit(base))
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

        let result = scene.replace(&mut assets, actor, outfit(bones(&["root", "n_buki_r"])));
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

    #[test]
    fn replace_swaps_assembly_sub_pieces_while_preserving_user_children() {
        use crate::scene::bundle::{ActionPoseMode, EntityBundle, EntityPiece};
        let make_bundle = |skeleton: ModelSkeleton, sub_count: usize| EntityBundle {
            visor: None,
            race_id: None,
            model: crate::scene::empty_model_data(),
            options: Default::default(),
            skeleton: Some(skeleton),
            sub_pieces: (0..sub_count)
                .map(|_| EntityPiece {
                    model: crate::scene::empty_model_data(),
                    options: Default::default(),
                    skeleton: None,
                })
                .collect(),
            default_motion: None,
            physics: Default::default(),
            partials: Vec::new(),
            mounts: Default::default(),
            bind_points: Vec::new(),
            damage_bounds: None,
            collision: None,
            center_on_target_ring: true,
            action_pose_mode: ActionPoseMode::RootTransform,
            hidden_attributes: Default::default(),
            equipment_material_ranges: Vec::new(),
            texture_ids: None,
        };
        let mut assets = Assets::new();
        let mut scene = Scene::new();
        let mount = scene
            .spawn(
                &mut assets,
                EntitySpec {
                    name: Some("mount".into()),
                    ..Default::default()
                },
                make_bundle(bones(&["root", "n_mount"]), 2),
            )
            .unwrap();
        let rider = scene
            .spawn(
                &mut assets,
                EntitySpec {
                    name: Some("rider".into()),
                    parent: Some(mount),
                    anchor_bone: Some("n_mount".into()),
                    ..Default::default()
                },
                make_bundle(bones(&["root"]), 0),
            )
            .unwrap();
        assert_eq!(
            scene.entities().iter().filter(|e| e.assembly_piece).count(),
            2
        );

        scene
            .replace(&mut assets, mount, make_bundle(bones(&["root", "n_mount"]), 1))
            .unwrap();
        assert_eq!(
            scene.entities().iter().filter(|e| e.assembly_piece).count(),
            1
        );
        assert_eq!(scene.entity(rider).unwrap().parent, Some(mount));
        assert!(matches!(
            scene.replace(&mut assets, mount, make_bundle(bones(&["root"]), 0)),
            Err(SceneError::MissingAnchorBone { .. })
        ));
    }
}
