//! Resident and action use independent resource tables and clocks. The scene
//! merges their document draw ranges before selecting soft/decal pass segments.
use super::*;
use crate::assets::VfxCameraViewSnapshot;
use crate::render::action::{ActionAuraHost, ActionSummon};
use std::collections::{HashMap, HashSet};
use timeline::{ActionPlayer, DrawAssets};

impl EffectPlayer {
    #[cfg(target_arch = "wasm32")]
    pub(super) fn set_mounts(&mut self, mounts: WeaponVfxAttachments) {
        self.pose = pose::OwnerPose::new(&mounts);
        self.mounts = Self::forward_depth_mounts(mounts);
        self.resident_origin = self.clock.tick;
        self.particles = None;
    }

    /// Start an action at its local time zero without restarting the resident
    /// Documents or the host pose clock.
    pub fn play_action(&mut self, mut action: ActionPlayer, draw: DrawAssets) {
        self.clear_action();
        action.environment = self.random.borrowed();
        action.attach_scene_ground(self.scene_ground.clone());
        action.reset();
        self.composite.batch = Some(
            self.renderer
                .context()
                .create_vfx_particles(&draw.textures, &draw.models),
        );
        let targets = self.aura_targets();
        let (ctx, weapon) = self.renderer.scene_parts();
        let models = scene_models(weapon, self.actor.as_ref(), self.offhand.as_ref(), &self.props, &self.standalone, true);
        (self.composite.aura_resources, self.composite.dissolve_resources) = action.prepare_surfaces(ctx, |selector| {
            if selector.origin != 1 { return ActionAuraHost::default(); }
            let mut owner = ActionAuraHost { targets: targets.clone(), models: [models.clone(), models.clone(), models.clone(), Vec::new()], summons: Vec::new() };
            if let Some(offhand) = &self.offhand {
                owner.models[2] = vec![&offhand.mesh];
            }
            for prop in &self.props {
                if let (Some(info), Some(path)) = (prop.timeline, prop.mounts.model_skin_targets.weapon.as_deref())
                    && info.summon_id == 0 {
                    owner.summons.push(ActionSummon { window: info.window, path, meshes: vec![&prop.mesh] });
                }
            }
            owner
        });
        self.action = Some((action, self.clock.tick));
    }

    pub fn clear_action(&mut self) {
        self.action = None;
        self.composite = Default::default();
    }
    pub fn action_player_mut(&mut self) -> Option<&mut ActionPlayer> {
        self.action.as_mut().map(|(p, _)| p)
    }
    /// Deterministically seek the active action (and its C012 AVFX particles)
    /// to `seconds` at 60 Hz simulation cadence without intermediate GPU draws.
    pub fn seek_action_with_host(
        &mut self,
        seconds: f64,
        mut host: impl FnMut(&mut Self, f64) -> Result<()>,
    ) -> Result<()> {
        anyhow::ensure!(
            seconds.is_finite() && seconds >= 0.,
            "invalid action seek time"
        );
        let Some((_, origin)) = self.action else {
            return Ok(());
        };
        let target_tick = (seconds * 60.).round() as u64;
        let current_tick = self.clock.tick.saturating_sub(origin);
        let start_step = if target_tick < current_tick {
            self.random.reset();
            if let Some((action, orig)) = &mut self.action {
                action.environment = self.random.borrowed();
                action.reset();
                *orig = self.clock.tick;
            }
            0
        } else {
            current_tick
        };
        let origin = self.action.as_ref().unwrap().1;
        for step in start_step..=target_tick {
            self.clock.tick = origin + step;
            let t = step as f64 / 60.;
            self.instances.seek(self.clock.host_tick as f64 / 60., t);
            self.entities_with_host(|p, _| host(p, t))?;
            self.advance_action_to(t)?;
        }
        self.clock.remainder = 0.;
        Ok(())
    }
    pub fn trigger_resident(
        &mut self,
        owner_mdl: &str,
        scheduler: i32,
        trigger: i32,
    ) -> Result<bool> {
        let Some(p) = &mut self.particles else {
            return Ok(false);
        };
        p.trigger_attachment_document(owner_mdl, scheduler, trigger)
            .map_err(anyhow::Error::msg)
    }

    /// Replace the ordered target provider for occurrences using this second endpoint.
    pub fn set_action_target(&mut self, binding: timeline::Binding) -> Result<()> {
        let (action, _) = self
            .action
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("no active action"))?;
        action.set_target_binding(binding)
    }

    pub(super) fn prepare_playback(&mut self, view: VfxCameraViewSnapshot) -> Result<()> {
        if let Some((action, _)) = &mut self.action {
            action.set_camera_view(view)?;
        }
        if self.particles.is_none() {
            let mounts = self.all_mounts();
            if mounts.attachments.is_empty() {
                return Ok(());
            }
            let (ctx, weapon) = self.renderer.scene_parts();
            let models = scene_models(weapon, self.actor.as_ref(), self.offhand.as_ref(), &self.props, &self.standalone, true);
            let offhand: Vec<_> = self.offhand.iter().map(|o| &o.mesh).collect();
            let aux = if offhand.is_empty() { &models } else { &offhand };
            self.particles = Some(
                ctx.create_weapon_vfx_particles_with_stream(
                    &models,
                    crate::render::model::ModelSkinHost { models: [&models, &models, aux, &[]], targets: &mounts.model_skin_targets },
                    &mounts,
                    view,
                    Some(self.random.streams.clone()),
                )
                .map_err(anyhow::Error::msg)?,
            );
            // The scene initializes mounted targets from the owner's rest pose.
            // A dressed actor or hand-prop may already be posed, so immediately
            // push each current pose before the first sampled frame.
            let mut initial_poses: Vec<(String, crate::assets::SkeletonPose)> = Vec::new();
            if let Some(actor) = &self.actor {
                if !actor.vfx_mounts.attachments.is_empty() {
                    let pose = actor.scene_pose()?;
                    initial_poses.extend(
                        actor
                            .vfx_mounts
                            .attachments
                            .iter()
                            .map(|a| (a.model_path.clone(), pose.clone())),
                    );
                }
            }
            for prop in &self.props {
                if let Some(pose) = &prop.last_pose {
                    initial_poses.extend(
                        prop.mounts
                            .attachments
                            .iter()
                            .map(|a| (a.model_path.clone(), pose.clone())),
                    );
                }
            }
            if let Some(motion) = &self.standalone_motion {
                initial_poses.extend(
                    self.standalone_mounts
                        .attachments
                        .iter()
                        .filter(|a| a.data.skeleton.is_some())
                        .map(|a| (a.model_path.clone(), motion.pose.clone())),
                );
            }
            for (path, pose) in initial_poses {
                self.particles
                    .as_mut()
                    .unwrap()
                    .set_attachment_pose(&path, &pose)
                    .map_err(anyhow::Error::msg)?;
            }
        }
        self.renderer
            .set_weapon_vfx_camera_view(self.particles.as_mut().unwrap(), view)
            .map_err(anyhow::Error::msg)
    }

    pub(super) fn advance_documents(&mut self) -> Result<()> {
        if let Some(p) = &mut self.particles {
            p.advance_to((self.clock.tick - self.resident_origin) as f32 / 60.);
        }
        if let Some((_, origin)) = &self.action {
            self.advance_action_to((self.clock.tick - *origin) as f64 / 60.)?;
        }
        Ok(())
    }

    fn advance_action_to(&mut self, seconds: f64) -> Result<()> {
        let trails = self.action.as_ref().filter(|(action, _)| self.actor.is_some() && action.uses_weapon_trails())
            .map(|_| self.equipped_weapon_trails());
        let circle = if self.action.as_ref().is_some_and(|(a, _)| a.uses_damage_circle()) {
            self.sample_actor_partials()?;
            if let Some(actor) = &self.actor {
                actor.damage_circle(actor.placement)?
            } else if let Some(standalone) = &self.standalone_damage_circle {
                standalone.model()?
            } else if let (Some(rig), Some(pose)) = (&self.owner_damage_circle, &self.pose) {
                let points = self.mounts.attachments.first().map_or(self.standalone_points.as_slice(), |m| m.data.bind_points.as_slice());
                let elements = crate::assets::bind_point_pose_targets(points, &pose.bind, &pose.current_pose)
                    .map_err(anyhow::Error::msg)?;
                let bones = crate::assets::world_matrices(&pose.bind, &pose.current_pose);
                let mut model = rig.posed(&pose.bind, &bones, glam::Mat4::IDENTITY, &elements);
                if let (Some(model), Some(root)) = (&mut model, pose.sampled_root) {
                    model.rotation = root.to_scale_rotation_translation().1.to_array();
                }
                model
            } else { None }
        } else { None };
        if let Some((action, _)) = &mut self.action {
            if action.uses_damage_circle() {
                let casters: Vec<_> = action.host_selectors().filter(|t| t.origin == 1).collect();
                for selector in casters { action.set_damage_circle_model(selector, circle.clone())?; }
            }
            if let Some(trails) = trails {
                action.update_equipped_caster_trails(trails);
            }
            action.advance_to(seconds)?;
        }
        Ok(())
    }

    pub(super) fn upload_documents(&mut self, t: f32) {
        if let Some(p) = &mut self.particles {
            let (ctx, weapon) = self.renderer.scene_parts();
            let mut offsets = HashMap::new();
            let models = scene_models(
                weapon,
                self.actor.as_ref(),
                self.offhand.as_ref(),
                &self.props,
                &self.standalone,
                true,
            );
            for instance in &models {
                offsets.extend(
                    instance
                        .mdl_preview_offsets()
                        .map(|(path, offset)| (path.to_owned(), offset)),
                );
            }
            // Mounts supplied by equipment/standalone owners are not part of
            // the weapon MDL. Their logical paths are still valid preview
            // attachments, so an absent layout offset is zero, not "skip".
            let extra_paths: HashSet<String> = self
                .standalone_mounts
                .attachments
                .iter()
                .chain(
                    self.actor
                        .as_ref()
                        .into_iter()
                        .flat_map(|actor| actor.vfx_mounts.attachments.iter()),
                )
                .map(|attachment| attachment.model_path.clone())
                .collect();
            p.update_with_offset(ctx, &models, t, |path| {
                    offsets
                        .get(path)
                        .copied()
                        .or_else(|| extra_paths.contains(path).then_some([0.0; 3]))
                });
        }
        if let Some((action, _)) = &self.action {
            self.composite.upload(
                self.renderer.context(),
                action,
                self.mounts.attachments.len(),
            );
        }
    }
}
