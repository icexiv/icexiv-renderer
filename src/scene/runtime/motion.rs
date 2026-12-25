//! Entity motion, inherited clocks and attachments are evaluated in parent-first order.
use super::*;

pub(super) type PoseSampler = Box<dyn FnMut(f64) -> Result<Vec<f32>, SceneError>>;

pub(super) enum PendingLoop {
    Animation {
        record: usize,
    },
    ActorSampler {
        duration: f64,
        sampler: PoseSampler,
    },
}

pub(in crate::scene) fn rest_locals(rig: &ModelSkeleton) -> Vec<f32> {
    rig.rest_pose
        .iter()
        .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale))
        .collect()
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn load_actor_pap_clip(
    sklb: &[u8],
    pap: Vec<u8>,
    record: Option<&super::super::protocol::RecordSelector>,
) -> Result<(String, crate::animation::PapPose), crate::animation::AnimationError> {
    use super::super::protocol::RecordSelector;
    match record.cloned().unwrap_or(RecordSelector::Index(0)) {
        RecordSelector::Name(name) => {
            let pose = crate::animation::PapPose::named(sklb, pap, name.as_bytes())?;
            Ok((name, pose))
        }
        RecordSelector::Index(index) => {
            let resolved_name = crate::animation::parse_pap(&pap)
                .ok()
                .and_then(|parsed| {
                    parsed
                        .records()
                        .nth(index)
                        .map(|r| String::from_utf8_lossy(r.name).into_owned())
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| index.to_string());
            let pose = crate::animation::PapPose::new(sklb, pap, index)?;
            Ok((resolved_name, pose))
        }
    }
}

pub(super) fn valid_transform(matrix: Mat4) -> bool {
    matrix.is_finite()
        && matrix.determinant().abs() > 1e-8
        && matrix.row(3).abs_diff_eq(glam::Vec4::W, 1e-6)
}

fn unknown(id: InstanceId) -> SceneError {
    SceneError::UnknownEntity {
        id: id.0.to_string(),
    }
}

impl Scene {
    pub(super) fn evaluate_motion(&mut self, assets: &Assets) -> Result<(), SceneError> {
        let scene_time = self.clock.host_tick as f64 / 60. - self.motion_origin;
        for index in 0..self.entities.len() {
            let id = self.entities[index].id;
            let input = match (self.entities[index].motion.clock, self.entities[index].parent) {
                (Some(MotionClockMode::Parent), Some(pid)) => self.entities[self.indices[&pid]].clock,
                _ => scene_time,
            };
            let paused = self.entities[index].motion.paused.unwrap_or(false);
            let mut elapsed = self.entities[index].motion.time.unwrap_or_default()
                + if paused {
                    0.
                } else {
                    input - self.entities[index].clip_origin
                };

            let intro_duration = if self.pending_loops.contains_key(&id) {
                if let Some(state) = &self.entities[index].animation {
                    let set = assets.animations(state.binding.animations)?;
                    let clip = set.animations.get(state.binding.record).ok_or_else(|| {
                        SceneError::InvalidAnimation {
                            record: state.binding.record,
                            reason: "animation record is absent".to_owned(),
                        }
                    })?;
                    Some(f64::from(clip.duration_ms) / 1000.)
                } else {
                    self.entities[index].duration
                }
            } else {
                None
            };

            if let Some(intro_dur) = intro_duration
                && intro_dur > 0.
                && elapsed >= intro_dur
                && let Some(next) = self.pending_loops.remove(&id)
            {
                let entity = &mut self.entities[index];
                elapsed -= intro_dur;
                if !paused {
                    entity.clip_origin += intro_dur;
                } else {
                    entity.motion.time = Some(elapsed);
                }
                match next {
                    PendingLoop::Animation { record } => {
                        if let Some(state) = &mut entity.animation {
                            state.binding.record = record;
                            state.binding.offset = 0.;
                            state.binding.looping = true;
                        }
                    }
                    PendingLoop::ActorSampler { duration, sampler } => {
                        entity.duration = Some(duration);
                        self.actor_samplers.insert(id, sampler);
                    }
                }
                if !self.transitioned_entities.contains(&id) {
                    self.transitioned_entities.push(id);
                }
            }

            let duration = if let Some(state) = &self.entities[index].animation {
                let binding = &state.binding;
                let set = assets.animations(binding.animations)?;
                let clip = set.animations.get(binding.record).ok_or_else(|| {
                    SceneError::InvalidAnimation {
                        record: binding.record,
                        reason: "animation record is absent".to_owned(),
                    }
                })?;
                binding
                    .looping
                    .then_some(f64::from(clip.duration_ms) / 1000.)
            } else {
                self.entities[index].duration
            };
            let entity = &mut self.entities[index];
            entity.motion_input = input;
            entity.clock = elapsed.max(0.);
            if !self.pending_loops.contains_key(&id)
                && let Some(duration) = duration
                && duration > 0.
                && entity.clock > duration
            {
                entity.clock = entity.clock.rem_euclid(duration);
            }
        }
        self.update_visibility();
        self.sample_animations(assets)?;
        self.update_world_transforms(assets)
    }

    pub(super) fn update_visibility(&mut self) {
        for index in 0..self.entities.len() {
            let entity = &self.entities[index];
            let parent = entity.parent.and_then(|id| self.entity(id));
            let visible = entity.enabled
                && parent.is_none_or(|p| p.visible)
                && entity.window.is_none_or(|[start, end]| {
                    parent
                        .and_then(|p| self.action_age(p.id))
                        .is_some_and(|age| start <= age && age < end)
                });
            self.entities[index].visible = visible;
        }
    }

    /// Set the scene motion clock without restarting resident or action documents.
    pub fn seek_motion(&mut self, assets: &Assets, seconds: f64) -> Result<(), SceneError> {
        if !seconds.is_finite() || seconds < 0. {
            return Err(SceneError::InvalidDelta);
        }
        for entity in &mut self.entities {
            if entity.motion.clock != Some(MotionClockMode::Parent)
                && !entity.motion.paused.unwrap_or(false)
            {
                entity.clip_origin = 0.;
            }
            if let Some(actor) = &mut entity.actor { actor.physics.reset(); }
        }
        self.history_epoch += 1;
        self.motion_origin = self.clock.host_tick as f64 / 60. - seconds;
        self.evaluate_motion(assets)?;
        self.refresh_collision();
        self.revision += 1;
        Ok(())
    }

    /// Returns true if `id` is currently playing a one-shot intro clip queued to
    /// transition automatically into a looping clip.
    pub fn has_pending_loop(&self, id: InstanceId) -> bool {
        self.pending_loops.contains_key(&id)
    }

    /// Drain the IDs of entities whose one-shot intro clip finished and handed
    /// off to their looping clip since the last call.
    pub fn take_transitioned_entities(&mut self) -> Vec<InstanceId> {
        std::mem::take(&mut self.transitioned_entities)
    }

    fn current_motion_input(&self, id: InstanceId) -> f64 {
        let scene_time = self.clock.host_tick as f64 / 60. - self.motion_origin;
        let entity = self.entity(id).expect("validated entity id");
        match (entity.motion.clock, entity.parent) {
            (Some(MotionClockMode::Parent), Some(pid)) => self.entities[self.indices[&pid]].clock,
            _ => scene_time,
        }
    }

    /// Host-provided base pose using ten local TRS floats per bone, in skeleton order.
    pub fn set_actor_sampler(
        &mut self,
        owner: InstanceId,
        duration: Option<f64>,
        sampler: impl FnMut(f64) -> Result<Vec<f32>, SceneError> + 'static,
    ) -> Result<(), SceneError> {
        let entity = self.entity(owner).ok_or_else(|| unknown(owner))?;
        if entity.actor.is_none() {
            return Err(SceneError::Actor {
                reason: "pose sampler requires an actor".to_owned(),
            });
        }
        if duration.is_some_and(|t| !t.is_finite() || t <= 0.) {
            return Err(SceneError::InvalidMotion { entity: owner.0.to_string(), reason: "invalid actor motion duration".into() });
        }
        let entity = self.entity_mut(owner).unwrap();
        entity.actor.as_mut().unwrap().physics.reset();
        entity.duration = duration;
        self.actor_samplers.insert(owner, Box::new(sampler));
        self.pending_loops.remove(&owner);
        self.transitioned_entities.retain(|&e| e != owner);
        self.revision += 1;
        Ok(())
    }

    /// Install an actor pose sampler, optionally preceded by a one-shot intro
    /// sampler that plays for `intro_duration` seconds before seamlessly handing
    /// off to the looping sampler. Resets the entity's clip clock to 0.
    pub fn set_actor_sampler_with_intro(
        &mut self,
        owner: InstanceId,
        loop_duration: Option<f64>,
        loop_sampler: impl FnMut(f64) -> Result<Vec<f32>, SceneError> + 'static,
        intro: Option<(f64, Box<dyn FnMut(f64) -> Result<Vec<f32>, SceneError>>)>,
    ) -> Result<(), SceneError> {
        let entity = self.entity(owner).ok_or_else(|| unknown(owner))?;
        if entity.actor.is_none() {
            return Err(SceneError::Actor {
                reason: "pose sampler requires an actor".to_owned(),
            });
        }
        if loop_duration.is_some_and(|t| !t.is_finite() || t <= 0.) {
            return Err(SceneError::InvalidMotion {
                entity: owner.0.to_string(),
                reason: "invalid actor motion duration".into(),
            });
        }
        if let Some((intro_dur, _)) = &intro {
            if !intro_dur.is_finite() || *intro_dur <= 0. {
                return Err(SceneError::InvalidMotion {
                    entity: owner.0.to_string(),
                    reason: "invalid actor intro duration".into(),
                });
            }
            if loop_duration.is_none() {
                return Err(SceneError::InvalidMotion {
                    entity: owner.0.to_string(),
                    reason: "actor intro transition requires a finite loop duration".into(),
                });
            }
        }
        let input = self.current_motion_input(owner);
        let active_duration = intro.as_ref().map(|(d, _)| *d).or(loop_duration);
        let entity = self.entity_mut(owner).unwrap();
        let actor = entity.actor.as_mut().unwrap();
        actor.physics.reset();
        actor.pose_override = None;
        if entity.motion.paused.unwrap_or(false) {
            entity.motion.time = Some(0.);
            entity.clip_origin = 0.;
        } else {
            entity.motion.time = None;
            entity.clip_origin = input;
            entity.motion_input = input;
        }
        entity.clock = 0.;
        entity.duration = active_duration;
        self.pending_loops.remove(&owner);
        self.transitioned_entities.retain(|&e| e != owner);
        match intro {
            Some((_, intro_sampler)) => {
                self.actor_samplers.insert(owner, intro_sampler);
                self.pending_loops.insert(
                    owner,
                    PendingLoop::ActorSampler {
                        duration: loop_duration.expect("validated loop duration"),
                        sampler: Box::new(loop_sampler),
                    },
                );
            }
            None => {
                self.actor_samplers.insert(owner, Box::new(loop_sampler));
            }
        }
        self.revision += 1;
        Ok(())
    }

    /// Replace an actor's PAP clip in place without rebuilding the model,
    /// equipment, materials, attached children, or resident VFX.
    ///
    /// Both `loop_clip` and optional `intro_clip` are retargeted onto `owner`'s
    /// base skeleton. When `intro_clip` is supplied, it plays once and then
    /// automatically transitions into `loop_clip` with zero dropped frame time.
    pub fn set_actor_clip(
        &mut self,
        assets: &Assets,
        owner: InstanceId,
        mut loop_clip: crate::animation::PapPose,
        mut intro_clip: Option<crate::animation::PapPose>,
    ) -> Result<(), SceneError> {
        let entity = self.entity(owner).ok_or_else(|| unknown(owner))?;
        if entity.actor.is_none() {
            return Err(SceneError::Actor {
                reason: "set_actor_clip requires an actor".to_owned(),
            });
        }
        let skeleton_id = entity.skeleton.ok_or_else(|| SceneError::Actor {
            reason: "actor has no base skeleton".to_owned(),
        })?;
        let skeleton = assets.skeleton(skeleton_id)?;
        let names = skeleton.bone_names.clone();
        let rest = rest_locals(skeleton);

        let loop_duration = loop_clip.duration_seconds();
        if !loop_duration.is_finite() || loop_duration <= 0. {
            return Err(SceneError::InvalidMotion {
                entity: owner.0.to_string(),
                reason: "invalid actor clip duration".into(),
            });
        }
        // Validate retargeting on frame 0 before mutating live scene state.
        loop_clip
            .sample(0.)
            .and_then(|_| loop_clip.retargeted_local_pose(names.iter().map(String::as_bytes), &rest))
            .map_err(|e| SceneError::Actor {
                reason: e.to_string(),
            })?;

        let intro = if let Some(mut intro) = intro_clip.take() {
            let intro_duration = intro.duration_seconds();
            if !intro_duration.is_finite() || intro_duration <= 0. {
                return Err(SceneError::InvalidMotion {
                    entity: owner.0.to_string(),
                    reason: "invalid actor intro duration".into(),
                });
            }
            intro
                .sample(0.)
                .and_then(|_| {
                    intro.retargeted_local_pose(names.iter().map(String::as_bytes), &rest)
                })
                .map_err(|e| SceneError::Actor {
                    reason: e.to_string(),
                })?;
            let intro_names = names.clone();
            let intro_rest = rest.clone();
            let sampler: PoseSampler = Box::new(move |time| {
                let t = time.clamp(0., intro.duration_seconds());
                intro
                    .sample(t)
                    .and_then(|_| {
                        intro.retargeted_local_pose(
                            intro_names.iter().map(String::as_bytes),
                            &intro_rest,
                        )
                    })
                    .map_err(|e| SceneError::Actor {
                        reason: e.to_string(),
                    })
            });
            Some((intro_duration, sampler))
        } else {
            None
        };

        let loop_sampler = move |time: f64| {
            let t = time.clamp(0., loop_clip.duration_seconds());
            loop_clip
                .sample(t)
                .and_then(|_| {
                    loop_clip.retargeted_local_pose(names.iter().map(String::as_bytes), &rest)
                })
                .map_err(|e| SceneError::Actor {
                    reason: e.to_string(),
                })
        };

        self.set_actor_sampler_with_intro(owner, Some(loop_duration), loop_sampler, intro)?;
        self.evaluate_motion(assets)?;
        self.refresh_collision();
        Ok(())
    }

    /// Sample the current action's actor TRS or its model's 4×4 placement at action age.
    pub fn set_action_pose_sampler(
        &mut self,
        owner: InstanceId,
        sampler: impl FnMut(f64) -> Result<Vec<f32>, SceneError> + 'static,
    ) -> Result<(), SceneError> {
        self.actions
            .get_mut(&owner)
            .ok_or_else(|| SceneError::Action {
                entity: owner.0,
                reason: "no active action".to_owned(),
            })?
            .sampler = Some(Box::new(sampler));
        self.revision += 1;
        Ok(())
    }

    /// Select a playable record from the entity's PAP, or update the duration of a
    /// host-sampled actor. Synchronized selections preserve the source clock.
    pub fn select_motion_record(
        &mut self,
        assets: &Assets,
        id: InstanceId,
        name: &str,
        duration: Option<f64>,
        synced: bool,
    ) -> Result<(), SceneError> {
        self.select_motion_record_with_intro(assets, id, name, None, duration, synced)
    }

    /// Select a playable record from the entity's PAP, optionally playing a one-shot
    /// `intro_name` record from the same PAP before automatically looping `name`.
    pub fn select_motion_record_with_intro(
        &mut self,
        assets: &Assets,
        id: InstanceId,
        name: &str,
        intro_name: Option<&str>,
        duration: Option<f64>,
        synced: bool,
    ) -> Result<(), SceneError> {
        let input = if self.entity(id).is_some() {
            self.current_motion_input(id)
        } else {
            return Err(unknown(id));
        };
        let entity = self.entity_mut(id).unwrap();
        let invalid = |reason: &str| SceneError::InvalidMotion {
            entity: id.0.to_string(),
            reason: reason.to_owned(),
        };
        let mut pending = None;
        if let Some(state) = &mut entity.animation {
            let clips = &assets.animations(state.binding.animations)?.animations;
            let find_playable = |record_name: &str| {
                clips
                    .iter()
                    .position(|clip| {
                        clip.name == record_name
                            && clip.duration_ms.is_finite()
                            && clip.duration_ms > 0.
                    })
                    .ok_or_else(|| invalid(&format!("no playable record {record_name}")))
            };
            let loop_record = find_playable(name)?;
            if let Some(intro) = intro_name {
                let intro_record = find_playable(intro)?;
                state.binding.record = intro_record;
                state.binding.offset = 0.;
                state.binding.looping = false;
                pending = Some(PendingLoop::Animation {
                    record: loop_record,
                });
            } else {
                state.binding.record = loop_record;
                state.binding.offset = 0.;
                state.binding.looping = true;
            }
        } else if entity.actor.is_some() {
            if duration.is_some_and(|d| !d.is_finite() || d <= 0.) {
                return Err(invalid("invalid record duration"));
            }
            if duration.is_some() {
                entity.duration = duration;
            }
        } else {
            return Err(invalid("entity has no motion source"));
        }
        if let Some(actor) = &mut entity.actor { actor.physics.reset(); }
        if entity.motion.paused.unwrap_or(false) || synced {
            entity.motion.time = Some(0.);
            entity.clip_origin = 0.;
        } else {
            entity.motion.time = None;
            entity.clip_origin = input;
            entity.motion_input = input;
        }
        entity.clock = 0.;
        if let Some(next) = pending {
            self.pending_loops.insert(id, next);
        } else {
            self.pending_loops.remove(&id);
        }
        self.transitioned_entities.retain(|&e| e != id);
        Ok(())
    }

    pub fn entity_world(
        &self,
        assets: &Assets,
        id: InstanceId,
        anchor: Option<&str>,
    ) -> Result<Mat4, SceneError> {
        let entity = self.entity(id).ok_or_else(|| unknown(id))?;
        Ok(entity.world_transform * entity.bone_frame(assets, anchor, false)?)
    }

    /// Detaching without a supplied transform retains the last evaluated world frame.
    pub fn reparent(
        &mut self,
        assets: &Assets,
        id: InstanceId,
        parent: Option<InstanceId>,
        anchor: Option<&str>,
        transform: Option<Mat4>,
        rigid: bool,
    ) -> Result<(), SceneError> {
        let child = self.entity(id).ok_or_else(|| unknown(id))?;
        let local = transform.unwrap_or(if parent.is_none() {
            child.world_transform
        } else {
            Mat4::IDENTITY
        });
        if !valid_transform(local) || (anchor.is_some() && parent.is_none()) {
            return Err(SceneError::InvalidTransform);
        }
        let mut ancestor = parent;
        while let Some(next) = ancestor {
            if next == id {
                return Err(SceneError::AttachmentCycle {
                    id: id.0.to_string(),
                });
            }
            ancestor = self.entity(next).ok_or_else(|| unknown(next))?.parent;
        }
        if let Some(parent) = parent {
            self.entity(parent)
                .unwrap()
                .bone_frame(assets, anchor, rigid)?;
        }
        let after_child = parent.is_some_and(|p| self.indices[&p] >= self.indices[&id]);
        let child = self.entity_mut(id).unwrap();
        child.local_transform = local;
        child.parent = parent;
        child.anchor_bone = anchor.map(str::to_owned);
        child.rigid_anchor = rigid;
        if parent.is_none() {
            child.motion.clock = Some(MotionClockMode::Scene);
        }
        if after_child {
            let mut subtree = std::collections::HashSet::from([id]);
            let (moved, mut others): (Vec<_>, Vec<_>) =
                self.entities.drain(..).partition(|entity| {
                    if entity.parent.is_some_and(|id| subtree.contains(&id)) {
                        subtree.insert(entity.id);
                    }
                    subtree.contains(&entity.id)
                });
            others.extend(moved);
            self.entities = others;
            self.rebuild_indices();
        }
        self.evaluate_motion(assets)?;
        self.refresh_collision();
        Ok(())
    }
}

impl Entity {
    pub(super) fn bone_frame(
        &self,
        assets: &Assets,
        anchor: Option<&str>,
        rigid: bool,
    ) -> Result<Mat4, SceneError> {
        let Some(name) = anchor else {
            return Ok(Mat4::IDENTITY);
        };
        let missing = || SceneError::MissingAnchorBone {
            entity: self.name.clone().unwrap_or_else(|| self.id.0.to_string()),
            bone: name.to_owned(),
        };
        let skeleton = assets.skeleton(self.skeleton.ok_or_else(missing)?)?;
        let index = skeleton.bone_index(name).ok_or_else(missing)?;
        let rest;
        let pose = match &self.pose {
            Some(pose) => pose,
            None => {
                rest = SkeletonPose::rest_pose(skeleton);
                &rest
            }
        };
        let frame = Mat4::from_cols_array(&world_matrices(skeleton, pose)[index]);
        if !rigid {
            return Ok(frame);
        }
        let (_, rotation, translation) = frame.to_scale_rotation_translation();
        if !rotation.is_finite() || rotation.length_squared() <= 1e-8 {
            return Err(SceneError::InvalidTransform);
        }
        Ok(Mat4::from_rotation_translation(
            rotation.normalize(),
            translation,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving(x: f32) -> Mat4 {
        Mat4::from_translation(glam::vec3(x, 0., 0.))
    }

    #[test]
    fn reparent_preserves_order_and_detach_preserves_world() {
        let assets = Assets::new();
        let mut scene = Scene::new();
        let a = scene
            .add_entity(EntitySpec {
                transform: moving(2.),
                ..Default::default()
            })
            .unwrap();
        let b = scene
            .add_entity(EntitySpec {
                parent: Some(a),
                transform: moving(3.),
                ..Default::default()
            })
            .unwrap();
        let c = scene
            .add_entity(EntitySpec {
                transform: moving(8.),
                ..Default::default()
            })
            .unwrap();
        scene
            .reparent(&assets, a, Some(c), None, Some(moving(1.)), false)
            .unwrap();
        assert_eq!(scene.entity_world(&assets, b, None).unwrap(), moving(12.));
        assert!(
            scene
                .reparent(&assets, c, Some(b), None, None, false)
                .is_err()
        );
        scene.set_visible(c, false).unwrap();
        assert!(!scene.entity(b).unwrap().visible);
        scene.reparent(&assets, a, None, None, None, false).unwrap();
        assert_eq!(scene.entity_world(&assets, b, None).unwrap(), moving(12.));
        assert!(scene.entity(b).unwrap().visible);
        scene.remove_entity(a).unwrap();
        assert!(scene.entity(b).is_none());
    }

    #[test]
    fn seek_and_pause_preserve_parent_and_scene_clock_domains() {
        let assets = Assets::new();
        let mut scene = Scene::new();
        let base = scene
            .add_entity(EntitySpec {
                motion: EntityMotionSpec {
                    time: Some(0.5),
                    paused: Some(true),
                    ..Default::default()
                },
                ..Default::default()
            })
            .unwrap();
        let child = scene
            .add_entity(EntitySpec {
                parent: Some(base),
                motion: EntityMotionSpec {
                    time: Some(0.25),
                    clock: Some(MotionClockMode::Parent),
                    ..Default::default()
                },
                ..Default::default()
            })
            .unwrap();
        let independent = scene
            .add_entity(EntitySpec {
                parent: Some(base),
                ..Default::default()
            })
            .unwrap();
        scene.seek_motion(&assets, 2.).unwrap();
        scene.step_ticks(&assets, 30).unwrap();
        assert_eq!(scene.entity(base).unwrap().clock, 0.5);
        assert_eq!(scene.entity(child).unwrap().clock, 0.75);
        assert_eq!(scene.entity(independent).unwrap().clock, 2.5);
        assert_eq!(scene.clock().host_tick, 30);
    }

    #[test]
    fn action_pose_and_summon_window_are_evaluated_at_each_seek_tick() {
        let assets = Assets::new();
        let mut scene = Scene::new();
        let owner = scene.add_entity(EntitySpec::default()).unwrap();
        let child = scene
            .add_entity(EntitySpec {
                name: Some("@timeline/owner/prop".into()),
                parent: Some(owner),
                transform: moving(3.),
                window: Some([0.25, 0.5]),
                summon_id: Some(0),
                ..Default::default()
            })
            .unwrap();
        let preview =
            serde_json::from_str(include_str!("../../../examples/stone-preview.json")).unwrap();
        let (program, draw) =
            crate::scene::timeline::ActionPlayer::load(vec![], preview, |_| unreachable!())
                .unwrap();
        scene.play_action(owner, program, draw).unwrap();
        scene
            .set_action_pose_sampler(owner, |t| Ok(moving(t as f32).to_cols_array().to_vec()))
            .unwrap();
        scene.seek_action(&assets, owner, 0.25).unwrap();
        assert!(scene.entity(child).unwrap().visible);
        assert_eq!(
            scene.entity_world(&assets, child, None).unwrap(),
            moving(3.25)
        );
        scene.seek_action(&assets, owner, 0.5).unwrap();
        assert!(!scene.entity(child).unwrap().visible);
        scene.seek_action(&assets, owner, 0.).unwrap();
        assert_eq!(
            scene.entity_world(&assets, child, None).unwrap(),
            moving(3.)
        );
        assert!(!scene.entity(child).unwrap().visible);
        scene.stop_action(owner);
        assert!(scene.entity(child).is_none());
    }

    #[test]
    fn visual_motion_seeks_pauses_wraps_and_restores_attachments() {
        let assets = Assets::new();
        let mut scene = Scene::new();
        let rotation = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let owner = scene.add_entity(EntitySpec { transform: rotation, ..Default::default() }).unwrap();
        let child = scene.add_entity(EntitySpec { parent: Some(owner), ..Default::default() }).unwrap();
        let preview = serde_json::from_value(serde_json::json!({
            "units_per_second": 30, "bindings": [], "loopRange": [0, 1],
            "visualCommands": [{"kind":"move","backwards":false,"keys":[[0,0,0,0,1],[30,1,0,0,1]],
                "chain":[{"actor":1,"track":2,"command":3,"tmb":"test","duration":30,"start":0,
                    "actor_start":0,"track_start":0,"ability_delay":0}]}]
        })).unwrap();
        let (player,draw) = crate::scene::timeline::ActionPlayer::load(vec![], preview, |_| unreachable!()).unwrap();
        scene.play_action(owner, player, draw).unwrap();
        let check = |scene:&Scene, x:f32| {
            for id in [owner,child] {
                let entity = scene.entity(id).unwrap();
                assert!(entity.world_transform.w_axis.truncate().abs_diff_eq(glam::Vec3::X*x,1e-5));
            }
        };
        scene.seek_action(&assets, owner, 0.75).unwrap();
        check(&scene,0.75);
        scene.pause();
        scene.advance(&assets,0.5).unwrap();
        check(&scene,0.75);
        for (seconds, x) in [(1.,0.),(1.25,0.25),(0.,0.),(0.75,0.75)] {
            scene.seek_action(&assets,owner,seconds).unwrap();
            check(&scene,x);
        }
        scene.stop_action(owner);
        check(&scene,0.);
    }

    #[test]
    fn graceful_action_end_removes_finished_player_and_props() {
        let assets = Assets::new();
        let mut scene = Scene::new();
        let owner = scene.add_entity(EntitySpec::default()).unwrap();
        let child = scene
            .add_entity(EntitySpec {
                name: Some("@timeline/owner/prop".into()),
                parent: Some(owner),
                ..Default::default()
            })
            .unwrap();
        let preview =
            serde_json::from_str(include_str!("../../../examples/stone-preview.json")).unwrap();
        let (program, draw) =
            crate::scene::timeline::ActionPlayer::load(vec![], preview, |_| unreachable!())
                .unwrap();
        scene.play_action(owner, program, draw).unwrap();
        scene.end_action(owner).unwrap();
        scene.advance(&assets, 0.).unwrap();
        assert!(scene.action(owner).is_none());
        assert!(scene.entity(child).is_none());
    }

    fn test_actor_skeleton() -> ModelSkeleton {
        use crate::assets::formats::havok::skeleton::BoneTransform;
        ModelSkeleton {
            bone_names: vec!["n_root".into(), "n_buki_r".into()],
            parent_indices: vec![-1, 0],
            rest_pose: vec![BoneTransform::IDENTITY, BoneTransform::IDENTITY],
            body_scaling: None,
        }
    }

    fn locals_with_hand_x(x: f32) -> Vec<f32> {
        vec![
            0., 0., 0., 0., 0., 0., 1., 1., 1., 1.,
            x, 0., 0., 0., 0., 0., 1., 1., 1., 1.,
        ]
    }

    #[test]
    fn actor_sampler_intro_transitions_seamlessly_to_loop_without_rebuilding_entity() {
        let mut assets = Assets::new();
        let mut scene = Scene::new();
        let actor = scene
            .spawn(
                &mut assets,
                EntitySpec {
                    name: Some("wearer".into()),
                    ..Default::default()
                },
                crate::scene::actor::ActorAssets {
                    visor: None,
                    race_id: None,
                    physics: Default::default(),
                    model: crate::scene::empty_model_data(),
                    skeleton: test_actor_skeleton(),
                    partials: Vec::new(),
                    options: Default::default(),
                    bind_points: Vec::new(),
                    damage_bounds: Default::default(),
                    vfx_mounts: Default::default(),
                    equipment_material_ranges: Vec::new(),
                    texture_ids: None,
                },
            )
            .unwrap();
        let weapon = scene
            .add_entity(EntitySpec {
                name: Some("item".into()),
                parent: Some(actor),
                anchor_bone: Some("n_buki_r".into()),
                ..Default::default()
            })
            .unwrap();
        let model_before = scene.entity(actor).unwrap().model;
        let skel_before = scene.entity(actor).unwrap().skeleton;

        // Advance scene clock to 2.0s before switching clips.
        scene.step_ticks(&assets, 120).unwrap();

        // Install an intro (0.5s: x = 1 + t) -> loop (1.0s: x = 10 + t).
        let intro: PoseSampler = Box::new(|t| Ok(locals_with_hand_x(1.0 + t as f32)));
        scene
            .set_actor_sampler_with_intro(
                actor,
                Some(1.0),
                |t| Ok(locals_with_hand_x(10.0 + t as f32)),
                Some((0.5, intro)),
            )
            .unwrap();
        scene.advance(&assets, 0.).unwrap();

        // Entity model, skeleton, and attached weapon were preserved in place.
        assert_eq!(scene.entity(actor).unwrap().model, model_before);
        assert_eq!(scene.entity(actor).unwrap().skeleton, skel_before);
        assert_eq!(scene.entity(weapon).unwrap().parent, Some(actor));
        assert!(scene.has_pending_loop(actor));
        assert!((scene.entity(actor).unwrap().clock - 0.0).abs() < 1e-6);
        assert!((scene.entity(weapon).unwrap().world_transform.w_axis.x - 1.0).abs() < 1e-4);

        // Halfway through intro (0.25s = 15 ticks).
        scene.step_ticks(&assets, 15).unwrap();
        assert!(scene.has_pending_loop(actor));
        assert!(scene.take_transitioned_entities().is_empty());
        assert!((scene.entity(actor).unwrap().clock - 0.25).abs() < 1e-5);
        assert!((scene.entity(weapon).unwrap().world_transform.w_axis.x - 1.25).abs() < 1e-4);

        // Step past intro end (16 more ticks => 31/60s = 0.516667s >= 0.5s).
        scene.step_ticks(&assets, 16).unwrap();
        assert!(!scene.has_pending_loop(actor));
        assert_eq!(scene.take_transitioned_entities(), vec![actor]);
        let expected_loop_t = 31.0 / 60.0 - 0.5;
        assert!((scene.entity(actor).unwrap().clock - expected_loop_t).abs() < 1e-5);
        assert!(
            (scene.entity(weapon).unwrap().world_transform.w_axis.x - (10.0 + expected_loop_t as f32))
                .abs()
                < 1e-4
        );

        // Stepping one full loop period wraps smoothly without re-emitting transition.
        scene.step_ticks(&assets, 60).unwrap();
        assert!(scene.take_transitioned_entities().is_empty());
        assert!((scene.entity(actor).unwrap().clock - expected_loop_t).abs() < 1e-4);

        // Seeking after clip switch seeks cleanly to positive target seconds.
        scene.seek_motion(&assets, 0.4).unwrap();
        assert!((scene.entity(actor).unwrap().clock - 0.4).abs() < 1e-5);
        assert!((scene.entity(weapon).unwrap().world_transform.w_axis.x - 10.4).abs() < 1e-4);

        // Starting another intro then immediately replacing it cancels the pending intro.
        let intro2: PoseSampler = Box::new(|_| Ok(locals_with_hand_x(50.0)));
        scene
            .set_actor_sampler_with_intro(
                actor,
                Some(1.0),
                |_| Ok(locals_with_hand_x(60.0)),
                Some((0.5, intro2)),
            )
            .unwrap();
        assert!(scene.has_pending_loop(actor));
        scene
            .set_actor_sampler_with_intro(actor, Some(1.0), |_| Ok(locals_with_hand_x(7.0)), None)
            .unwrap();
        assert!(!scene.has_pending_loop(actor));
        scene.step_ticks(&assets, 60).unwrap();
        assert!((scene.entity(weapon).unwrap().world_transform.w_axis.x - 7.0).abs() < 1e-4);
    }

    #[test]
    fn select_motion_record_with_intro_transitions_weapon_animation_to_loop() {
        use crate::assets::formats::havok::animation::{ModelAnimation, ModelAnimationSet};
        let mut assets = Assets::new();
        let skel_id = assets.intern_skeleton(test_actor_skeleton());
        let clip = |name: &str, duration_ms: f32| ModelAnimation {
            name: name.into(),
            duration_ms,
        };
        let mut set = ModelAnimationSet::empty();
        set.animations = vec![
            clip("cbnw_id0", 500.0),
            clip("cbbw_activ", 500.0),
            clip("cbbw_id0", 2000.0),
        ];
        let anim_id = assets.insert_animations(AssetId::from_key("weapon-pap"), set);
        let mut scene = Scene::new();
        let weapon = scene
            .add_entity(EntitySpec {
                name: Some("item".into()),
                skeleton: Some(skel_id),
                animation: Some(AnimationBinding {
                    animations: anim_id,
                    record: 0,
                    offset: 0.0,
                    looping: true,
                }),
                ..Default::default()
            })
            .unwrap();

        // Advance 1.0s before switching.
        scene.step_ticks(&assets, 60).unwrap();

        // Unknown intro fails atomically without altering current animation.
        assert!(
            scene
                .select_motion_record_with_intro(
                    &assets,
                    weapon,
                    "cbbw_id0",
                    Some("missing_intro"),
                    None,
                    false,
                )
                .is_err()
        );
        assert_eq!(scene.entity(weapon).unwrap().animation.as_ref().unwrap().binding.record, 0);

        // Play cbbw_activ (0.5s) once, then automatically loop cbbw_id0 (2.0s).
        scene
            .select_motion_record_with_intro(
                &assets,
                weapon,
                "cbbw_id0",
                Some("cbbw_activ"),
                None,
                false,
            )
            .unwrap();
        let binding = &scene.entity(weapon).unwrap().animation.as_ref().unwrap().binding;
        assert_eq!(binding.record, 1);
        assert!(!binding.looping);
        assert!(scene.has_pending_loop(weapon));
        assert!((scene.entity(weapon).unwrap().clock - 0.0).abs() < 1e-6);

        // Mid-intro (0.25s).
        scene.step_ticks(&assets, 15).unwrap();
        assert_eq!(scene.entity(weapon).unwrap().animation.as_ref().unwrap().binding.record, 1);
        assert!(scene.has_pending_loop(weapon));
        assert!(scene.take_transitioned_entities().is_empty());

        // Cross intro boundary (31/60s >= 0.5s) -> transitions to cbbw_id0 (record 2, looping).
        scene.step_ticks(&assets, 16).unwrap();
        let binding = &scene.entity(weapon).unwrap().animation.as_ref().unwrap().binding;
        assert_eq!(binding.record, 2);
        assert!(binding.looping);
        assert!(!scene.has_pending_loop(weapon));
        assert_eq!(scene.take_transitioned_entities(), vec![weapon]);
        let expected_t = 31.0 / 60.0 - 0.5;
        assert!((scene.entity(weapon).unwrap().clock - expected_t).abs() < 1e-5);

        // Loop wraps cleanly around 2.0s duration.
        scene.step_ticks(&assets, 120).unwrap();
        assert!(scene.take_transitioned_entities().is_empty());
        assert!((scene.entity(weapon).unwrap().clock - expected_t).abs() < 1e-4);
    }

    #[test]
    fn non_loop_range_action_wraps_before_render_without_presenting_end_gap() {
        use std::cell::Cell;
        use std::rc::Rc;

        let mut assets = Assets::new();
        let mut scene = Scene::new();
        let actor = scene
            .spawn(
                &mut assets,
                EntitySpec {
                    name: Some("wearer".into()),
                    ..Default::default()
                },
                crate::scene::actor::ActorAssets {
                    visor: None,
                    race_id: None,
                    physics: Default::default(),
                    model: crate::scene::empty_model_data(),
                    skeleton: test_actor_skeleton(),
                    partials: Vec::new(),
                    options: Default::default(),
                    bind_points: Vec::new(),
                    damage_bounds: Default::default(),
                    vfx_mounts: Default::default(),
                    equipment_material_ranges: Vec::new(),
                    texture_ids: None,
                },
            )
            .unwrap();
        let end = 100.0 / 30.0;
        let prop = scene
            .add_entity(EntitySpec {
                name: Some("@timeline/wearer/c198-0".into()),
                parent: Some(actor),
                window: Some([0.0, end]),
                ..Default::default()
            })
            .unwrap();
        let preview = serde_json::from_value(serde_json::json!({
            "units_per_second": 30,
            "bindings": [],
            "actionEnd": end
        }))
        .unwrap();
        let (player, draw) =
            crate::scene::timeline::ActionPlayer::load(vec![], preview, |_| unreachable!())
                .unwrap();
        scene.play_action(actor, player, draw).unwrap();

        let last_sampled = Rc::new(Cell::new(-1.0_f64));
        let last_sampled_cb = Rc::clone(&last_sampled);
        scene
            .set_action_pose_sampler(actor, move |t| {
                last_sampled_cb.set(t);
                // Return an unmistakable sentinel pose if sampled at or past `end`.
                Ok(locals_with_hand_x(if t >= end { -99.0 } else { 1.0 + t as f32 }))
            })
            .unwrap();

        // Simulate 60 Hz frames: advance -> pre-render wrap -> inspect presented pose.
        let mut wrapped_count = 0usize;
        scene.advance(&assets, 0.0).unwrap();
        for _ in 0..250 {
            scene.advance(&assets, 1.0 / 60.0).unwrap();
            if scene.wrap_action(&assets, actor, [0.0, end]).unwrap() {
                wrapped_count += 1;
            }
            let age = scene.action_age(actor).unwrap();
            assert!(age >= 0.0 && age < end, "presented age {age} must stay in [0, {end})");
            assert!(
                last_sampled.get() < end,
                "presented pose must not be sampled at >= end (got {})",
                last_sampled.get()
            );
            let hand_x = scene
                .entity_world(&assets, actor, Some("n_buki_r"))
                .unwrap()
                .w_axis
                .x;
            assert!(
                (hand_x - (1.0 + age as f32)).abs() < 1e-4,
                "presented hand_x {hand_x} diverged from pose at age {age}"
            );
            assert!(
                scene.entity(prop).unwrap().visible,
                "action prop must remain visible across wrap frame"
            );
        }
        assert_eq!(wrapped_count, 1);

        // Multi-tick step crossing `end` preserves wrapped phase and stays < end.
        scene.seek_action(&assets, actor, end - 1.0 / 60.0).unwrap();
        scene.advance(&assets, 2.0 / 60.0).unwrap();
        assert!(scene.wrap_action(&assets, actor, [0.0, end]).unwrap());
        let age = scene.action_age(actor).unwrap();
        assert!((age - 1.0 / 60.0).abs() < 1e-6);
        assert!(last_sampled.get() < end);

        // Paused seek to exact duration without dt-driven wrap stays at `end`.
        scene.seek_action(&assets, actor, end).unwrap();
        assert!((scene.action_age(actor).unwrap() - end).abs() < 1e-6);
    }

    #[test]
    fn wrap_action_preserves_subrange_phase_and_skips_stopping_actions() {
        let assets = Assets::new();
        let mut scene = Scene::new();
        let owner = scene.add_entity(EntitySpec::default()).unwrap();
        let preview = serde_json::from_value(serde_json::json!({
            "units_per_second": 30,
            "bindings": [],
            "loopRange": [3.5, 5.1],
            "actionEnd": 5.1
        }))
        .unwrap();
        let (player, draw) =
            crate::scene::timeline::ActionPlayer::load(vec![], preview, |_| unreachable!())
                .unwrap();
        scene.play_action(owner, player, draw).unwrap();

        // Advance right onto 5.1s -> wraps to 3.5s.
        scene.seek_action(&assets, owner, 5.1 - 1.0 / 60.0).unwrap();
        scene.advance(&assets, 1.0 / 60.0).unwrap();
        assert!(scene.wrap_action(&assets, owner, [3.5, 5.1]).unwrap());
        assert!((scene.action_age(owner).unwrap() - 3.5).abs() < 1e-6);

        // Advance 2 ticks across 5.1s -> preserves 1-tick overflow at 3.5 + 1/60.
        scene.seek_action(&assets, owner, 5.1 - 1.0 / 60.0).unwrap();
        scene.advance(&assets, 2.0 / 60.0).unwrap();
        assert!(scene.wrap_action(&assets, owner, [3.5, 5.1]).unwrap());
        assert!((scene.action_age(owner).unwrap() - (3.5 + 1.0 / 60.0)).abs() < 1e-6);

        // Stopping actions are never rewound.
        scene.end_action(owner).unwrap();
        assert!(!scene.wrap_action(&assets, owner, [3.5, 5.1]).unwrap());
    }
}
