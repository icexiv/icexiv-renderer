//! Resident and action use independent resource tables and clocks. The scene
//! merges their document draw ranges before selecting soft/decal pass segments.
use super::*;
use crate::assets::{VfxCameraViewSnapshot, VfxMeshInstance, VfxQuad};
use crate::render::model::VfxParticleStyle;
use std::collections::{HashMap, HashSet};
use timeline::{ActionPlayer, DrawAssets};

#[derive(Default)]
pub(super) struct ActionAuraHost<'a> {
    pub targets: crate::assets::WeaponVfxModelTargets,
    pub models: [Vec<&'a crate::render::ModelInstance>; 4],
    pub summons: Vec<ActionSummon<'a>>,
}

pub(super) struct ActionSummon<'a> {
    pub window: [f64; 2],
    pub path: &'a str,
    pub meshes: Vec<&'a crate::render::ModelInstance>,
}

impl ActionAuraHost<'_> {
    pub(super) fn surfaces(&self) -> crate::render::model::ModelSkinHost<'_> {
        crate::render::model::ModelSkinHost {
            targets: &self.targets, models: self.models.each_ref().map(Vec::as_slice),
        }
    }
}

#[derive(Default)]
pub(super) struct Composite {
    pub(super) batch: Option<crate::render::VfxParticles>,
    pub(super) aura_resources: Vec<Vec<crate::render::WeaponVfxAuraResource>>,
    active_auras: Vec<(usize, usize)>,
    pub(super) dissolve_resources: Vec<Vec<crate::render::model::PreparedDissolve>>,
    active_dissolves: Vec<(usize,usize)>,
    quads: Vec<VfxQuad>,
    meshes: Vec<VfxMeshInstance>,
    quad_tone: Vec<bool>,
    mesh_tone: Vec<bool>,
    quad_styles: Vec<VfxParticleStyle>,
    mesh_styles: Vec<VfxParticleStyle>,
    quad_color: Vec<[f32; 4]>,
    mesh_color: Vec<[f32; 4]>,
}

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
impl Composite {
    pub(super) fn active_dissolves(&self) -> impl Iterator<Item = &crate::render::model::VfxDissolveResource> {
        self.active_dissolves.iter().map(|&(cue, index)| &self.dissolve_resources[cue][index].gpu)
    }
    pub(super) fn active_auras(&self) -> impl Iterator<Item = &crate::render::WeaponVfxAuraResource> {
        self.active_auras.iter().map(|&(c, r)| &self.aura_resources[c][r])
    }
    pub(super) fn upload(
        &mut self,
        ctx: &crate::render::ModelRenderContext,
        action: &ActionPlayer,
        serial_base: usize,
    ) {
        let c = self;
        let Some(batch) = &mut c.batch else {
            return;
        };
        c.active_dissolves.clear();
        action.visit_dissolves(|cue, packet| {
            for (i, resource) in c.dissolve_resources[cue].iter().enumerate() {
                if action.summon_matches(cue, resource.target_list_index, resource.summon_index) && resource.upload(ctx, packet, [0.;3]) {
                    c.active_dissolves.push((cue,i));
                }
            }
        });
        c.active_auras.clear();
        action.visit_auras(|cue, instance| {
            for (idx, resource) in c.aura_resources[cue].iter().enumerate() {
                if action.summon_matches(cue, resource.target_list_index, resource.summon_index)
                    && resource.particle_index == instance.particle_index
                    && resource.target_list_index == instance.aura_target_selector.and_then(|v| usize::try_from(v).ok())
                    && instance.aura_registered_target_slots.is_some_and(|mask| mask & resource.slot_bit != 0)
                {
                    resource.upload_instance(ctx, &instance);
                    c.active_auras.push((cue, idx));
                }
            }
        });
        let capacity = batch.capacity();
        c.quads.clear();
        c.meshes.clear();
        c.quad_tone.clear();
        c.mesh_tone.clear();
        c.quad_styles.clear();
        c.mesh_styles.clear();
        c.quad_color.clear();
        c.mesh_color.clear();
        batch.clear_document_ranges();
        batch.scene_effects.clear();
        action.sample_scene_effects(batch, serial_base);
        let mut order_base = 0u64;
        let mut particle_base = 0;
        action.visit_packets(
            |position, sko, serial, definitions, qs, ms, materials, camera, color| {
                let max_order = qs
                    .iter()
                    .filter_map(|q| q.draw_order)
                    .chain(ms.iter().filter_map(|m| m.draw_order))
                    .max();
                let q_count = qs.len().min(capacity - c.quads.len());
                let m_count = ms.len().min(capacity - c.meshes.len());
                c.quad_color.extend(std::iter::repeat_n(color, q_count));
                c.mesh_color.extend(std::iter::repeat_n(color, m_count));
                c.quads.extend(qs.drain(..q_count).map(|mut q| {
                    let (tone, style) = materials.sample(q.particle_index, q.position, position, camera);
                    c.quad_tone.push(tone);
                    c.quad_styles.push(style);
                    q.draw_order = q.draw_order.map(|order| order.saturating_add(order_base));
                    q.particle_index += particle_base;
                    q
                }));
                c.meshes.extend(ms[..m_count].iter().copied().map(|mut m| {
                    let (tone, style) = materials.sample(m.particle_index, m.position, position, camera);
                    c.mesh_tone.push(tone);
                    c.mesh_styles.push(style);
                    m.draw_order = m.draw_order.map(|order| order.saturating_add(order_base));
                    m.particle_index += particle_base;
                    m
                }));
                if let Some(last) = max_order {
                    let end = order_base.saturating_add(last).saturating_add(1);
                    batch.register_document_range(
                        order_base..end,
                        position,
                        sko,
                        (serial_base + serial + 1) as u32,
                    );
                    // The gap stops a consecutive GPU draw run from merging two Documents.
                    order_base = end.saturating_add(1);
                }
                particle_base += definitions;
            },
        );
        batch.update_documents_with_styles(ctx, &c.quads, &c.quad_tone, &c.quad_color, &c.quad_styles);
        batch.update_mesh_documents_with_styles(ctx, &c.meshes, &c.mesh_tone, &c.mesh_color, &c.mesh_styles);
    }
}
