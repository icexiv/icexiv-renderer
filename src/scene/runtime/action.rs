//! Action Documents consume endpoints, collision and pose from the same fixed scene tick.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::Mat4;

use super::{Entity, InstanceId, Scene};
use crate::assets::{
    AssetError, Assets, Resource, VfxBinderMatrix, VfxBinderTargetSnapshot, VfxDamageCircleModel,
    VfxGroundHit, VfxGroundRaycast, world_matrices,
};
use crate::scene::{
    SceneError,
    timeline::{ActionPlayer, BindTarget, DrawAssets},
};

static NEXT_ACTION: AtomicU64 = AtomicU64::new(1);

pub(crate) struct SceneAction {
    pub(super) face_layer: crate::scene::actor::face::FaceLayer,
    pub(super) sampler: Option<super::motion::PoseSampler>,
    pub(crate) generation: u64,
    pub(crate) surfaces: Option<crate::scene::timeline::surfaces::ActionSurfacePlan>,
    pub(crate) player: ActionPlayer,
    pub(crate) draw: DrawAssets,
    // An action may seek ahead of the host clock.
    pub(super) origin: i128,
    pub(super) stopping: bool,
    endpoints: HashMap<BindTarget, (InstanceId, Option<String>)>,
}

impl std::fmt::Debug for SceneAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneAction")
            .field("generation", &self.generation)
            .field("events", &self.player.events.len())
            .field("origin", &self.origin)
            .field("endpoints", &self.endpoints)
            .finish()
    }
}

impl SceneAction {
    pub(super) fn tick(&self, host: u64) -> u64 {
        (i128::from(host) - self.origin).clamp(0, i128::from(u64::MAX)) as u64
    }

    pub(super) fn remove_endpoints(&mut self, removed: &HashSet<InstanceId>) {
        self.endpoints
            .retain(|_, (target, _)| !removed.contains(target));
    }

    pub(crate) fn host(&self, owner: InstanceId, selector: BindTarget) -> Option<InstanceId> {
        self.endpoints
            .get(&selector)
            .map(|(entity, _)| *entity)
            .or((selector.origin == 1).then_some(owner))
    }
}

fn action_error(owner: InstanceId, reason: impl std::fmt::Display) -> SceneError {
    SceneError::Action {
        entity: owner.0,
        reason: reason.to_string(),
    }
}

impl Entity {
    fn bone_worlds(&self, assets: &Assets) -> Result<Vec<[f32; 16]>, SceneError> {
        let Some(id) = self.skeleton else {
            return Ok(Vec::new());
        };
        let sk = assets.skeleton(id)?;
        Ok(match &self.pose {
            Some(pose) => world_matrices(sk, pose),
            None => world_matrices(sk, &crate::assets::SkeletonPose::rest_pose(sk)),
        })
    }

    /// World-space ElementId providers from the currently evaluated base pose.
    pub fn bind_elements(
        &self,
        assets: &Assets,
    ) -> Result<Vec<VfxBinderTargetSnapshot>, SceneError> {
        self.elements(assets, &self.bone_worlds(assets)?)
    }

    fn elements(
        &self,
        assets: &Assets,
        bones: &[[f32; 16]],
    ) -> Result<Vec<VfxBinderTargetSnapshot>, SceneError> {
        let sk = self.skeleton.map(|id| assets.skeleton(id)).transpose()?;
        Ok(self
            .bind_points
            .iter()
            .map(|point| {
                let m = self.world_transform
                    * Mat4::from_cols_array(&crate::assets::vfx::bind_point_world_matrix(
                        point, sk, bones,
                    ));
                VfxBinderTargetSnapshot {
                    id: point.id,
                    matrix: VfxBinderMatrix {
                        basis: [
                            m.x_axis.truncate().into(),
                            m.y_axis.truncate().into(),
                            m.z_axis.truncate().into(),
                        ],
                        position: m.w_axis.truncate().into(),
                    },
                }
            })
            .collect())
    }

    fn damage_circle(
        &self,
        assets: &Assets,
        mut bones: Vec<[f32; 16]>,
        elements: &[VfxBinderTargetSnapshot],
    ) -> Result<Option<VfxDamageCircleModel>, SceneError> {
        let (Some(rig), Some(sk)) = (&self.damage_bounds, self.skeleton) else {
            return Ok(None);
        };
        self.append_actor_partial_worlds(&mut bones);
        Ok(rig.posed(assets.skeleton(sk)?, &bones, self.world_transform, elements))
    }
}

impl Scene {
    pub fn set_territory(&mut self, id: u32, source: &mut impl Resource) -> Result<(), SceneError> {
        crate::assets::resource::block_on_ready(self.set_territory_async(id, &crate::assets::SyncResource::new(source)))
    }

    pub async fn set_territory_async(&mut self, id: u32, source: &impl crate::assets::AsyncResource) -> Result<(), SceneError> {
        let region = async { crate::scene::territory::Plan::read(source, id).await?.load(source).await }.await
            .map_err(|e| AssetError::Load {
                kind: "territory",
                reason: format!("{e:#}"),
            })?;
        self.ground.set_territory(Some(region));
        self.territory = Some(id);
        if self.environment.probe.mode == crate::scene::EnvProbeMode::WorldProbe {
            self.probes.resolve(&self.environment.probe, self.territory, None, source).await;
        }
        Ok(())
    }

    pub fn clear_territory(&mut self) {
        self.ground.set_territory(None);
        self.territory = None;
        if self.environment.probe.mode == crate::scene::EnvProbeMode::WorldProbe {
            self.probes = Default::default();
        }
    }

    pub fn ground_hit(&self, start: [f32; 3], end: [f32; 3]) -> Option<VfxGroundHit> {
        self.ground.hit_segment(start, end)
    }

    pub fn set_collision(
        &mut self,
        id: InstanceId,
        triangles: Option<Arc<[[[f32; 3]; 3]]>>,
    ) -> Result<(), SceneError> {
        if triangles
            .iter()
            .flat_map(|m| m.iter().flatten().flatten())
            .any(|v| !v.is_finite())
        {
            return Err(SceneError::InvalidCollision);
        }
        self.entity_mut(id)
            .ok_or_else(|| SceneError::UnknownEntity {
                id: id.0.to_string(),
            })?
            .collision = triangles;
        self.refresh_collision();
        Ok(())
    }

    pub(super) fn refresh_collision(&self) {
        self.ground.refresh(self.entities.iter().filter(|e| e.visible).map(|e| {
            let mesh = e.collision.as_ref().map(|mesh| (mesh, e.world_transform));
            (mesh, e.capsule_source())
        }));
    }

    pub fn play_action(
        &mut self,
        owner: InstanceId,
        mut player: ActionPlayer,
        draw: DrawAssets,
    ) -> Result<(), SceneError> {
        if self.entity(owner).is_none() {
            return Err(SceneError::UnknownEntity {
                id: owner.0.to_string(),
            });
        }
        if let Some(actor) = self.entity_mut(owner).and_then(|e| e.actor.as_mut()) {
            actor.physics.reset();
        }
        self.clear_action_displacement(owner);
        player.environment = self.particles.borrowed();
        player.attach_scene_ground(&self.ground, owner);
        player.reset();
        self.actions.insert(
            owner,
            SceneAction {
                face_layer: Default::default(),
                sampler: None,
                surfaces: None,
                generation: NEXT_ACTION.fetch_add(1, Ordering::Relaxed),
                player,
                draw,
                origin: i128::from(self.clock.host_tick),
                stopping: false,
                endpoints: Default::default(),
            },
        );
        Ok(())
    }

    /// Attach prepared facial C010 windows to the owner's active action clock.
    pub fn set_action_face_layer(
        &mut self,
        owner: InstanceId,
        mut layer: crate::scene::actor::face::FaceLayer,
    ) -> Result<(), SceneError> {
        let action = self.actions.get_mut(&owner)
            .ok_or_else(|| action_error(owner, "no active action"))?;
        action.player.add_load_diagnostics(layer.warnings.drain(..));
        action.face_layer = layer;
        Ok(())
    }

    pub fn bind_action_endpoint(
        &mut self,
        owner: InstanceId,
        selector: BindTarget,
        target: InstanceId,
        bone: Option<String>,
    ) -> Result<(), SceneError> {
        if self.entity(target).is_none() {
            return Err(SceneError::UnknownEntity {
                id: target.0.to_string(),
            });
        }
        let action = self
            .actions
            .get_mut(&owner)
            .ok_or_else(|| action_error(owner, "no active action"))?;
        if !action.player.has_binding(selector) {
            return Err(action_error(owner, "unknown action endpoint"));
        }
        action.endpoints.insert(selector, (target, bone));
        self.surface_revision += 1;
        Ok(())
    }

    pub fn action(&self, owner: InstanceId) -> Option<&ActionPlayer> {
        self.actions.get(&owner).map(|a| &a.player)
    }
    /// Whether the action's effects and scheduled facial windows have ended.
    pub fn action_finished(&self, owner: InstanceId) -> Option<bool> {
        let action = self.actions.get(&owner)?;
        let age = action.tick(self.clock.host_tick) as f64 / 60.;
        Some(action.player.finished() && action.face_layer.finished(age))
    }

    pub fn action_mut(&mut self, owner: InstanceId) -> Option<&mut ActionPlayer> {
        self.actions.get_mut(&owner).map(|a| &mut a.player)
    }
    pub(crate) fn action_appearance(
        &self,
        entity: &Entity,
    ) -> crate::scene::timeline::visual::Appearance {
        // Assembly pieces share their root's role. Attached weapons and
        // summons have independent filter bits in the owning actor's C094.
        let mut root = entity;
        while root.assembly_piece && self.action(root.id).is_none() {
            let Some(parent) = root.parent.and_then(|id| self.entity(id)) else {
                break;
            };
            root = parent;
        }
        let owned = self.actions.get(&root.id).map(|action| {
            let is_weapon = self
                .resident_mounts(root.id)
                .is_some_and(|m| m.model_skin_targets.weapon.is_some());
            (action, if is_weapon { 2 } else { 1 })
        });
        let attached = || {
            let action = self.actions.get(&root.parent?)?;
            let slot = if root.summon_id.is_some() {
                8
            } else {
                match root.anchor_bone.as_deref()? {
                    "n_buki_r" => 2,
                    "n_buki_l" => 4,
                    _ => return None,
                }
            };
            Some((action, slot))
        };
        let Some((action, slot)) = owned.or_else(attached) else {
            return Default::default();
        };
        if action.stopping {
            return Default::default();
        }
        action
            .player
            .appearance(action.tick(self.clock.host_tick) as f64 / 60., slot)
    }

    pub fn action_age(&self, owner: InstanceId) -> Option<f64> {
        Some(self.actions.get(&owner)?.tick(self.clock.host_tick) as f64 / 60.)
    }
    /// Request one graceful command teardown. External AVFX receives its
    /// stop trigger and remains live until its Document and tails finish.
    pub fn end_action(&mut self, owner: InstanceId) -> Result<(), SceneError> {
        let action = self
            .actions
            .get_mut(&owner)
            .ok_or_else(|| action_error(owner, "no active action"))?;
        action.stopping = true;
        action.player.end_commands();
        action.face_layer = Default::default();
        if action.player.finished() {
            self.stop_action(owner);
        }
        Ok(())
    }

    /// Restore the evaluated world poses immediately, including children whose
    /// own actions or bone anchors contribute other transforms.
    fn clear_action_displacement(&mut self, owner: InstanceId) {
        let Some(root) = self.entity(owner) else {
            return;
        };
        let inherited = root
            .parent
            .and_then(|p| self.entity(p))
            .map_or(glam::Vec3::ZERO, |p| p.action_offset);
        let delta = root.action_offset - inherited;
        if delta == glam::Vec3::ZERO {
            return;
        }
        let mut descendants = HashSet::from([owner]);
        for entity in &mut self.entities {
            if entity.id == owner || entity.parent.is_some_and(|p| descendants.contains(&p)) {
                descendants.insert(entity.id);
                entity.world_transform.w_axis -= delta.extend(0.);
                entity.action_offset -= delta;
            }
        }
        self.refresh_collision();
    }

    /// Immediately discard an action and its timeline props.
    pub fn stop_action(&mut self, owner: InstanceId) {
        if let Some(actor) = self.entity_mut(owner).and_then(|e| e.actor.as_mut()) {
            actor.physics.reset();
        }
        self.clear_action_displacement(owner);
        self.actions.remove(&owner);
        let props: Vec<_> = self
            .entities
            .iter()
            .filter(|e| {
                e.parent == Some(owner)
                    && e.name
                        .as_deref()
                        .is_some_and(|name| name.starts_with("@timeline/"))
            })
            .map(|e| e.id)
            .collect();
        for child in &mut self.entities {
            if child.parent.is_some_and(|p| props.contains(&p)) {
                child.local_transform = child.world_transform;
                child.parent = None;
                child.anchor_bone = None;
                child.motion.clock = Some(crate::scene::MotionClockMode::Scene);
            }
        }
        for prop in props {
            self.remove_entity(prop)
                .expect("command prop belongs to the scene");
        }
        self.update_visibility();
        self.revision += 1;
    }

    pub(crate) fn actions(&self) -> impl Iterator<Item = (InstanceId, &SceneAction)> {
        self.entities
            .iter()
            .filter(|e| e.visible)
            .filter_map(|e| Some((e.id, self.actions.get(&e.id)?)))
    }

    /// Wrap an active non-persistent action back into `[start, end)` when its age
    /// reaches or passes `end`. Returns `true` if a wrap occurred.
    pub fn wrap_action(
        &mut self,
        assets: &Assets,
        owner: InstanceId,
        range: [f64; 2],
    ) -> Result<bool, SceneError> {
        let [start, end] = range;
        if !start.is_finite() || !end.is_finite() || start < 0. || end <= start {
            return Ok(false);
        }
        let Some(action) = self.actions.get(&owner) else {
            return Ok(false);
        };
        // Persistent Documents keep a monotonic age across skeletal wraps.
        // Rewinding the Scene here would reset their particles.
        if action.stopping || action.player.has_persistent_loop() {
            return Ok(false);
        }
        let Some(age) = self.action_age(owner) else {
            return Ok(false);
        };
        if age < end {
            return Ok(false);
        }
        let wrapped = start + (age - start).rem_euclid(end - start);
        let target = if wrapped >= end || (wrapped * 60.).round() / 60. >= end {
            start
        } else {
            wrapped
        };
        self.seek_action(assets, owner, target)?;
        Ok(true)
    }

    pub fn seek_action(
        &mut self,
        assets: &Assets,
        owner: InstanceId,
        seconds: f64,
    ) -> Result<(), SceneError> {
        if !seconds.is_finite() || !(0.0..=3600.).contains(&seconds) {
            return Err(action_error(
                owner,
                "expected a seek time between 0 and 3600 seconds",
            ));
        }
        let end = (seconds * 60.).round() as u64;
        let action = self
            .actions
            .get_mut(&owner)
            .ok_or_else(|| action_error(owner, "no active action"))?;
        self.history_epoch += 1;
        let old = action.tick(self.clock.host_tick);
        let start = if end < old {
            action.player.reset();
            0
        } else {
            old
        };
        for tick in start..=end {
            self.actions.get_mut(&owner).unwrap().origin =
                i128::from(self.clock.host_tick) - i128::from(tick);
            self.evaluate_motion(assets)?;
            self.refresh_collision();
            self.advance_action(assets, owner)?;
        }
        Ok(())
    }

    pub(super) fn advance_actions(&mut self, assets: &Assets) -> Result<(), SceneError> {
        self.refresh_collision();
        if self.actions.is_empty() {
            return Ok(());
        }
        let mut finished = Vec::new();
        for i in 0..self.entities.len() {
            let id = self.entities[i].id;
            if self.actions.contains_key(&id) {
                self.advance_action(assets, id)?;
                let action = &self.actions[&id];
                if action.stopping && action.player.finished() {
                    finished.push(id);
                }
            }
        }
        for owner in finished {
            self.stop_action(owner);
        }
        Ok(())
    }

    fn advance_action(&mut self, assets: &Assets, owner: InstanceId) -> Result<(), SceneError> {
        self.refresh_action_surfaces(assets, owner)?;
        let a = &self.actions[&owner];
        let selectors: Vec<_> = a.player.host_selectors().collect();
        for selector in selectors {
            let a = &self.actions[&owner];
            let bound = a.endpoints.get(&selector);
            let host = a.host(owner, selector).and_then(|id| self.entity(id));
            let mut endpoint = None;
            let mut circle = None;
            let mut trails = [None; 2];
            if let Some(e) = host {
                let bones = e.bone_worlds(assets)?;
                let elements = e.elements(assets, &bones)?;
                if let Some((_, bone)) = bound {
                    let mut frame = e.world_transform;
                    if let Some(name) = bone {
                        let index = e
                            .skeleton
                            .map(|id| assets.skeleton(id))
                            .transpose()?
                            .and_then(|sk| sk.bone_index(name))
                            .ok_or_else(|| SceneError::MissingAnchorBone {
                                entity: e.name.clone().unwrap_or_else(|| e.id.0.to_string()),
                                bone: name.clone(),
                            })?;
                        frame *= Mat4::from_cols_array(&bones[index]);
                    }
                    endpoint = Some((frame, elements.clone()));
                }
                if a.player.uses_damage_circle() {
                    circle = e.damage_circle(assets, bones, &elements)?;
                }
                if a.player.uses_weapon_trails() {
                    // A standalone weapon is its own main-hand host. The
                    // actor path below obtains these points from its held child.
                    if e.parent.is_none()
                        && self
                            .resident_mounts(e.id)
                            .is_some_and(|mounts| mounts.model_skin_targets.weapon.is_some())
                    {
                        trails[0] = crate::scene::pose::weapon_trail(|id| {
                            elements
                                .iter()
                                .find(|point| point.id == id)
                                .map(|point| point.matrix.position)
                        });
                    }
                    let wearer = match e.anchor_bone.as_deref() {
                        Some("n_buki_l" | "n_buki_r") => e.parent.unwrap_or(e.id),
                        _ => e.id,
                    };
                    for hand in self
                        .entities
                        .iter()
                        .filter(|child| child.parent == Some(wearer))
                    {
                        let slot = match hand.anchor_bone.as_deref() {
                            Some("n_buki_r") => 0,
                            Some("n_buki_l") => 1,
                            _ => continue,
                        };
                        let sk = hand.skeleton.map(|id| assets.skeleton(id)).transpose()?;
                        trails[slot] = crate::scene::pose::posed_weapon_trail(
                            &hand.bind_points,
                            sk,
                            &hand.bone_worlds(assets)?,
                            hand.world_transform,
                        );
                    }
                }
            }
            let player = &mut self.actions.get_mut(&owner).unwrap().player;
            let err = |e| action_error(owner, e);
            if let Some((frame, elements)) = endpoint {
                player
                    .set_scene_endpoint(selector, frame, elements)
                    .map_err(err)?;
            }
            if player.uses_damage_circle() {
                player
                    .set_damage_circle_model(selector, circle)
                    .map_err(err)?;
            }
            if player.uses_weapon_trails() {
                player
                    .set_weapon_trail_points(selector, trails)
                    .map_err(err)?;
            }
        }
        let a = self.actions.get_mut(&owner).unwrap();
        a.player
            .set_camera_view(self.camera_view)
            .and_then(|_| {
                a.player
                    .advance_to(a.tick(self.clock.host_tick) as f64 / 60.)
            })
            .map_err(|e| action_error(owner, e))
    }
}
