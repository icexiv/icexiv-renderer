//! Entity motion, inherited clocks and attachments are evaluated in parent-first order.
use super::*;

pub(super) type PoseSampler = Box<dyn FnMut(f64) -> Result<Vec<f32>, SceneError>>;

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
            let entity = &self.entities[index];
            let input = match (entity.motion.clock, entity.parent) {
                (Some(MotionClockMode::Parent), Some(id)) => self.entities[self.indices[&id]].clock,
                _ => scene_time,
            };
            let duration = if let Some(state) = &entity.animation {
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
                entity.duration
            };
            let entity = &mut self.entities[index];
            entity.motion_input = input;
            entity.clock = entity.motion.time.unwrap_or_default()
                + if entity.motion.paused.unwrap_or(false) {
                    0.
                } else {
                    input
                };
            if let Some(duration) = duration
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
            if let Some(actor) = &mut entity.actor { actor.physics.reset(); }
        }
        self.motion_origin = self.clock.host_tick as f64 / 60. - seconds;
        self.evaluate_motion(assets)?;
        self.refresh_collision();
        self.revision += 1;
        Ok(())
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
        self.revision += 1;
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
        let entity = self.entity_mut(id).ok_or_else(|| unknown(id))?;
        let invalid = |reason: &str| SceneError::InvalidMotion {
            entity: id.0.to_string(),
            reason: reason.to_owned(),
        };
        if let Some(state) = &mut entity.animation {
            let clips = &assets.animations(state.binding.animations)?.animations;
            let record = clips
                .iter()
                .position(|clip| {
                    clip.name == name && clip.duration_ms.is_finite() && clip.duration_ms > 0.
                })
                .ok_or_else(|| invalid(&format!("no playable record {name}")))?;
            state.binding.record = record;
            state.binding.offset = 0.;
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
        entity.motion.time = Some(if entity.motion.paused.unwrap_or(false) || synced {
            0.
        } else {
            -entity.motion_input
        });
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
}
