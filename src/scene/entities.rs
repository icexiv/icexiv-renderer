//! Render instances are addressed by scene ID. A link stores an earlier node index;
//! traversal order is established once, rather than rediscovered at each draw.
use super::*;
use anyhow::{Context, ensure};
use crate::assets::{ModelSkeleton, SkeletonPose};
use glam::Mat4;
use crate::render::{ModelInstance, ModelRenderContext};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize)]
pub struct ResidentInfo {
    pub entity: String,
    pub count: usize,
    pub enabled: bool,
}

type Frame = [f32; 16];
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSpec {
    pub id: String,
    pub parent: Option<String>,
    pub anchor: Option<String>,
    #[serde(default)]
    pub rigid_anchor: bool,
    pub transform: Option<Frame>,
    #[serde(default)]
    pub time: f64,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub parent_clock: bool,
    pub window: Option<[f64; 2]>,
    pub duration: Option<f64>,
    #[serde(default)]
    pub endpoints: Vec<Endpoint>,
}
#[derive(Deserialize)]
pub struct Endpoint {
    pub target: timeline::BindTarget,
    pub anchor: Option<String>,
    pub owner: Option<String>,
}
pub(crate) struct Piece {
    mesh: ModelInstance,
    rig: Option<ModelSkeleton>,
    bones: Vec<Frame>,
    pub(crate) points: Vec<crate::assets::avfx::VfxBindPoint>,
}
impl Piece {
    pub(crate) fn new(mesh: ModelInstance, rig: Option<&ModelSkeleton>) -> Self {
        Self {
            mesh,
            bones: rig
                .map(|s| crate::assets::world_matrices(s, &SkeletonPose::rest_pose(s)))
                .unwrap_or_default(),
            rig: rig.cloned(),
            points: vec![],
        }
    }
}
pub(super) enum Body {
    Models(Vec<Piece>, Option<standalone::StandaloneMotion>),
    Actor(actor::Actor, Box<dyn FnMut(f64) -> Result<Vec<f32>>>),
}
struct Node {
    action: Option<EntityAction>,
    action_pose: Option<Box<dyn FnMut(f64) -> Result<Vec<f32>>>>,
    spec: NodeSpec,
    parent: Option<usize>,
    local: Mat4,
    world: Mat4,
    clock: f64,
    body: Body,
    bounds: Vec<([f32; 3], f32)>,
    sampled: Option<f64>,
    input: f64,
    enabled: bool,
    visible: bool,
    mounts: WeaponVfxAttachments,
    resident_enabled: bool,
    resident_origin: Option<f32>,
    particles: Option<WeaponVfxParticles>,
}
struct EntityAction {
    player: timeline::ActionPlayer,
    draw: composite::Composite,
    origin: i64,
}
impl EntityAction {
    fn tick(&self, host: u64) -> u64 {
        (host as i64 - self.origin).max(0) as u64
    }
}
impl Node {
    fn meshes(&self) -> Box<dyn Iterator<Item = &ModelInstance> + '_> {
        match &self.body {
            Body::Models(p, _) => Box::new(p.iter().map(|p| &p.mesh)),
            Body::Actor(a, ..) => Box::new(std::iter::once(&a.mesh)),
        }
    }
    fn anchor(&self, name: Option<&str>) -> Result<Mat4> {
        self.link_frame(name, false)
    }
    fn link_frame(&self, name: Option<&str>, rigid: bool) -> Result<Mat4> {
        let Some(name) = name else {
            return Ok(self.world);
        };
        let frame = match &self.body {
            Body::Actor(a, ..) => a.bone_world(name),
            Body::Models(parts, _) => {
                let mut found = None;
                for p in parts {
                    if let Some(i) = p.rig.as_ref().and_then(|s| s.bone_index(name)) {
                        ensure!(
                            found.is_none() || found == Some(p.bones[i]),
                            "ambiguous anchor {name}"
                        );
                        found = Some(p.bones[i]);
                    }
                }
                found
            }
        }
        .with_context(|| format!("{} has no bone {name}", self.spec.id))?;
        let m = Mat4::from_cols_array(&frame);
        let m = if rigid {
            let (_, r, t) = m.to_scale_rotation_translation();
            ensure!(
                r.is_finite() && r.length_squared() > 1e-8,
                "singular rigid anchor {name}"
            );
            Mat4::from_rotation_translation(r.normalize(), t)
        } else {
            m
        };
        Ok(self.world * m)
    }
    fn sample(&mut self, ctx: &ModelRenderContext, time: f64, world: Mat4) -> Result<()> {
        self.input = time;
        let duration = match &self.body {
            Body::Models(_, Some(m)) => Some(m.duration()),
            _ => self.spec.duration,
        };
        self.clock = self.spec.time + if self.spec.paused { 0. } else { time };
        if let Some(d) = duration {
            if self.clock > d {
                self.clock = self.clock.rem_euclid(d);
            }
        }
        if self.sampled != Some(self.clock) {
            match &mut self.body {
                Body::Models(p, Some(m)) => {
                    let first = &mut p[0];
                    m.sample_entity(self.clock, &mut first.mesh, ctx);
                    first.bones = crate::assets::world_matrices(first.rig.as_ref().unwrap(), &m.pose);
                }
                Body::Actor(a, sampler) => {
                    let locals = sampler(self.clock)?;
                    a.sample_entity(ctx, &locals)?;
                }
                Body::Models(_, None) => {}
            }
        }
        if self.world != world || self.sampled.is_none() {
            let frame = world.to_cols_array();
            let scale = world
                .x_axis
                .length()
                .max(world.y_axis.length())
                .max(world.z_axis.length());
            let update = |mesh: &mut ModelInstance, (center, radius): ([f32; 3], f32)| {
                mesh.set_world(ctx, &frame);
                mesh.set_bounds_sphere(
                    world.transform_point3(center.into()).into(),
                    radius * scale,
                );
            };
            match &mut self.body {
                Body::Models(p, _) => {
                    for (p, &b) in p.iter_mut().zip(&self.bounds) {
                        update(&mut p.mesh, b)
                    }
                }
                Body::Actor(a, ..) => update(&mut a.mesh, self.bounds[0]),
            }
        }
        self.world = world;
        self.sampled = Some(self.clock);
        Ok(())
    }
    fn elements(&self) -> Result<Vec<crate::assets::VfxBinderTargetSnapshot>> {
        let mut out = vec![];
        match &self.body {
            Body::Actor(a, ..) => out = a.action_elements()?,
            Body::Models(parts, _) => {
                for p in parts {
                    for pt in &p.points {
                        let bone = match pt.parent_bone.as_ref() {
                            Some(name) => p
                                .rig
                                .as_ref()
                                .and_then(|sk| sk.bone_index(name))
                                .map(|i| Mat4::from_cols_array(&p.bones[i]))
                                .with_context(|| format!("missing ElementId bone {name}"))?,
                            None => Mat4::IDENTITY,
                        };
                        let m = bone * Mat4::from_cols_array(&pt.local_matrix());
                        out.push(crate::assets::VfxBinderTargetSnapshot {
                            id: pt.id,
                            matrix: crate::assets::VfxBinderMatrix {
                                basis: [
                                    m.x_axis.truncate().into(),
                                    m.y_axis.truncate().into(),
                                    m.z_axis.truncate().into(),
                                ],
                                position: m.w_axis.truncate().into(),
                            },
                        });
                    }
                }
            }
        }
        for e in &mut out {
            e.matrix.position = self.world.transform_point3(e.matrix.position.into()).into();
            for v in &mut e.matrix.basis {
                *v = self.world.transform_vector3((*v).into()).into();
            }
        }
        Ok(out)
    }
    fn advance(
        &mut self,
        ctx: &ModelRenderContext,
        view: crate::assets::VfxCameraViewSnapshot,
        t: f32,
        random: &particles::ParticleEnvironment,
    ) -> Result<()> {
        if self.mounts.attachments.is_empty() || !self.resident_enabled {
            return Ok(());
        }
        let origin = *self.resident_origin.get_or_insert(t);
        let local_t = (t - origin).max(0.0);
        let (mesh, pose) = match &self.body {
            Body::Models(p, m) => (&p[0].mesh, m.as_ref().map(|m| &m.pose)),
            Body::Actor(a, ..) => (&a.mesh, Some(&a.last_pose)),
        };
        if self.particles.is_none() {
            self.particles = Some(
                ctx.create_weapon_vfx_particles_with_stream(
                    mesh,
                    &self.mounts,
                    view,
                    Some(random.0.clone()),
                )
                .map_err(anyhow::Error::msg)?,
            );
        }
        let particles = self.particles.as_mut().unwrap();
        particles
            .set_instance_pose(pose, self.world)
            .map_err(anyhow::Error::msg)?;
        particles
            .set_camera_view(mesh, view)
            .map_err(anyhow::Error::msg)?;
        particles.advance_to(local_t);
        Ok(())
    }
}
#[derive(Default)]
pub(crate) struct Instances {
    nodes: Vec<Node>,
    ids: HashMap<String, usize>,
    start: f64,
    offset: f64,
}
impl Instances {
    pub(super) fn add(
        &mut self,
        spec: NodeSpec,
        body: Body,
        mounts: WeaponVfxAttachments,
    ) -> Result<()> {
        ensure!(
            !spec.id.is_empty() && !self.ids.contains_key(&spec.id) && self.nodes.len() < 256,
            "invalid instance ID"
        );
        let parent = spec
            .parent
            .as_ref()
            .map(|id| {
                self.ids
                    .get(id)
                    .copied()
                    .context("parent must precede child")
            })
            .transpose()?;
        let local = spec
            .transform
            .map(|m| Mat4::from_cols_array(&m))
            .unwrap_or(Mat4::IDENTITY);
        ensure!(
            local.is_finite()
                && local.determinant().abs() > 1e-8
                && spec.time.is_finite()
                && local.row(3).abs_diff_eq(glam::Vec4::W, 1e-6),
            "invalid instance transform or clock"
        );
        let mut n = Node {
            action: None,
            action_pose: None,
            spec,
            parent,
            local,
            world: Mat4::IDENTITY,
            clock: 0.,
            body,
            bounds: vec![],
            sampled: None,
            input: 0.,
            enabled: true,
            visible: true,
            mounts,
            resident_enabled: true,
            resident_origin: None,
            particles: None,
        };
        n.bounds = n.meshes().map(ModelInstance::bounds_sphere).collect();
        self.ids.insert(n.spec.id.clone(), self.nodes.len());
        self.nodes.push(n);
        Ok(())
    }
    pub(crate) fn frame(&self, id: &str, bone: Option<&str>) -> Result<Frame> {
        Ok(self.nodes[*self.ids.get(id).context("unknown entity")?]
            .anchor(bone)?
            .to_cols_array())
    }
    pub(crate) fn meshes(&self) -> impl Iterator<Item = &ModelInstance> {
        self.nodes
            .iter()
            .filter(|n| n.visible)
            .flat_map(Node::meshes)
    }
    pub(crate) fn has_residents(&self) -> bool {
        self.nodes.iter().any(|n| !n.mounts.attachments.is_empty())
    }
    pub(crate) fn residents(&self) -> Vec<ResidentInfo> {
        self.nodes
            .iter()
            .filter(|n| !n.mounts.attachments.is_empty())
            .map(|n| ResidentInfo {
                entity: n.spec.id.clone(),
                count: n.mounts.attachments.len(),
                enabled: n.resident_enabled,
            })
            .collect()
    }
    pub(crate) fn set_resident_enabled(&mut self, id: &str, on: bool) -> Result<()> {
        let i = *self.ids.get(id).context("unknown entity")?;
        self.nodes[i].resident_enabled = on;
        Ok(())
    }
    pub(crate) fn replay_resident(&mut self, id: Option<&str>) -> Result<()> {
        if let Some(id) = id {
            let i = *self.ids.get(id).context("unknown entity")?;
            self.nodes[i].particles = None;
            self.nodes[i].resident_origin = None;
        } else {
            self.reset_effects();
        }
        Ok(())
    }
    pub(crate) fn remove(&mut self, id: &str) -> Result<()> {
        let root = *self.ids.get(id).context("unknown entity")?;
        let mut drop = vec![false; self.nodes.len()];
        drop[root] = true;
        for i in root + 1..self.nodes.len() {
            drop[i] = self.nodes[i].parent.is_some_and(|p| drop[p]);
        }
        let mut old = std::mem::take(&mut self.nodes);
        for (i, n) in old.drain(..).enumerate() {
            if !drop[i] {
                self.nodes.push(n);
            }
        }
        self.ids.clear();
        for (i, n) in self.nodes.iter_mut().enumerate() {
            n.parent = n.spec.parent.as_ref().map(|p| self.ids[p]);
            self.ids.insert(n.spec.id.clone(), i);
        }
        Ok(())
    }
    pub(crate) fn reset_effects(&mut self) {
        for n in &mut self.nodes {
            n.particles = None;
            n.resident_origin = None;
        }
    }
    pub(crate) fn batches(&self) -> impl Iterator<Item = &crate::render::VfxParticles> {
        self.nodes
            .iter()
            .filter(|n| n.visible && n.resident_enabled)
            .filter_map(|n| n.particles.as_ref().map(|p| p.particles()))
    }
    pub(crate) fn action_batches(&self) -> impl Iterator<Item = &crate::render::VfxParticles> {
        self.nodes
            .iter()
            .filter(|n| n.visible)
            .filter_map(|n| n.action.as_ref()?.draw.batch.as_ref())
    }
    pub(crate) fn playbacks(&self) -> impl Iterator<Item = &WeaponVfxParticles> {
        self.nodes
            .iter()
            .filter(|n| n.visible && n.resident_enabled)
            .filter_map(|n| n.particles.as_ref())
    }
    pub(crate) fn lights(&self) -> impl Iterator<Item = ([f32; 4], [f32; 4])> + '_ {
        self.nodes
            .iter()
            .filter(|n| n.visible && n.resident_enabled)
            .filter_map(|n| Some((n.world, n.particles.as_ref()?.preview_point_lights())))
            .flat_map(|(world, (positions, colors))| {
                positions
                    .into_iter()
                    .zip(colors)
                    .filter(|(_, c)| c[3] > 0.)
                    .map(move |(p, c)| {
                        let pos = world.transform_point3(glam::Vec3::from_slice(&p));
                        ([pos.x, pos.y, pos.z, p[3]], c)
                    })
            })
    }
    pub(crate) fn upload(&mut self, ctx: &ModelRenderContext, t: f32) {
        for (i, n) in self.nodes.iter_mut().enumerate() {
            if let Some(a) = &mut n.action {
                a.draw.upload(ctx, &a.player, (i + 1) * 2048);
            }
            if n.visible && n.resident_enabled {
                if let Some(p) = &mut n.particles {
                    let mesh = match &n.body {
                        Body::Models(v, _) => &v[0].mesh,
                        Body::Actor(a, ..) => &a.mesh,
                    };
                    let local_t = (t - n.resident_origin.unwrap_or(t)).max(0.0);
                    p.update(ctx, mesh, local_t);
                }
            }
        }
    }
    pub(crate) fn advance(
        &mut self,
        ctx: &ModelRenderContext,
        view: crate::assets::VfxCameraViewSnapshot,
        t: f32,
        host_tick: u64,
        random: &particles::ParticleEnvironment,
    ) -> Result<()> {
        for n in &mut self.nodes {
            if n.visible && n.resident_enabled {
                n.advance(ctx, view, t, random)?;
            }
            if let Some(a) = &mut n.action {
                a.player.set_camera_view(view)?;
                a.player.advance_to(a.tick(host_tick) as f64 / 60.)?;
            }
        }
        Ok(())
    }
    pub(crate) fn seek(&mut self, now: f64, t: f64) {
        self.start = now;
        self.offset = t;
    }
    pub(crate) fn clock(&self, id: &str) -> Option<f64> {
        self.ids.get(id).map(|&i| self.nodes[i].clock)
    }
    pub(crate) fn visible(&self, id: &str) -> Option<bool> {
        self.ids.get(id).map(|&i| self.nodes[i].visible)
    }
    pub(crate) fn select(
        &mut self,
        id: &str,
        record: &str,
        duration: Option<f64>,
        synced: bool,
    ) -> Result<()> {
        let n = &mut self.nodes[*self.ids.get(id).context("unknown animation entity")?];
        match &mut n.body {
            Body::Models(_, Some(m)) => m.select(record)?,
            Body::Actor(..) => {
                if let Some(d) = duration {
                    ensure!(d.is_finite() && d > 0., "invalid PAP duration");
                    n.spec.duration = Some(d);
                }
            }
            _ => bail!("entity has no PAP"),
        }
        n.spec.time = if n.spec.paused || synced {
            0.
        } else {
            -n.input
        };
        n.sampled = None;
        Ok(())
    }
    pub(crate) fn enable(&mut self, id: &str, v: bool) -> Result<()> {
        self.nodes[*self.ids.get(id).context("unknown entity")?].enabled = v;
        Ok(())
    }
}
impl EffectPlayer {
    pub fn play_entity_action(
        &mut self,
        id: &str,
        mut player: timeline::ActionPlayer,
        draw: timeline::DrawAssets,
    ) -> Result<()> {
        let i = *self
            .instances
            .ids
            .get(id)
            .context("unknown action entity")?;
        player.reset();
        let mut batch = composite::Composite::default();
        batch.batch = Some(
            self.renderer
                .context()
                .create_vfx_particles(&draw.textures, &draw.models),
        );
        self.instances.nodes[i].action = Some(EntityAction {
            player,
            draw: batch,
            origin: self.host_tick as i64,
        });
        Ok(())
    }
    pub fn entity_action_age(&self, id: &str) -> Option<f64> {
        let a = self.instances.nodes[*self.instances.ids.get(id)?]
            .action
            .as_ref()?;
        Some(a.tick(self.host_tick) as f64 / 60.)
    }
    pub(crate) fn entity_program(&mut self, id: &str) -> Result<&mut timeline::ActionPlayer> {
        let i = *self.instances.ids.get(id).context("unknown entity")?;
        Ok(&mut self.instances.nodes[i]
            .action
            .as_mut()
            .context("entity has no action")?
            .player)
    }
    pub fn seek_entity_action(&mut self, id: &str, t: f64) -> Result<()> {
        ensure!(t.is_finite() && (0.0..=3600.).contains(&t), "invalid seek");
        let i = *self.instances.ids.get(id).context("unknown entity")?;
        let a = self.instances.nodes[i]
            .action
            .as_mut()
            .context("entity has no active action")?;
        let end = (t * 60.).round() as u64;
        let old = a.tick(self.host_tick);
        let start = if end < old {
            a.player.reset();
            0
        } else {
            old
        };
        for tick in start..=end {
            self.instances.nodes[i].action.as_mut().unwrap().origin =
                self.host_tick as i64 - tick as i64;
            self.evaluate_entities()?;
            self.instances.nodes[i]
                .action
                .as_mut()
                .unwrap()
                .player
                .advance_to(tick as f64 / 60.)?;
        }
        Ok(())
    }
    pub fn stop_entity_action(&mut self, id: &str) -> Result<()> {
        let i = *self.instances.ids.get(id).context("unknown entity")?;
        let n = &mut self.instances.nodes[i];
        n.action = None;
        n.action_pose = None;
        n.sampled = None;
        // Command-window children are owned by this program, not by the asset.
        self.instances.nodes.retain(|n| {
            !(n.spec.id.starts_with("@timeline/") && n.spec.parent.as_deref() == Some(id))
        });
        self.instances.ids.clear();
        for (i, n) in self.instances.nodes.iter_mut().enumerate() {
            n.parent = n
                .spec
                .parent
                .as_ref()
                .and_then(|p| self.instances.ids.get(p).copied());
            if n.parent.is_none()
                && n.spec
                    .parent
                    .take_if(|p| !self.instances.ids.contains_key(p))
                    .is_some()
            {
                n.local = n.world;
                n.spec.anchor = None;
                n.spec.parent_clock = false;
            }
            self.instances.ids.insert(n.spec.id.clone(), i);
            n.spec.endpoints.retain(|e| e.owner.as_deref() != Some(id));
        }
        Ok(())
    }
    pub fn bind_entity_endpoint(&mut self, id: &str, endpoint: Endpoint) -> Result<()> {
        let i = *self
            .instances
            .ids
            .get(id)
            .context("unknown endpoint entity")?;
        self.instances.nodes[i].spec.endpoints.push(endpoint);
        Ok(())
    }
    pub fn set_entity_action_pose(
        &mut self,
        id: &str,
        sample: Option<Box<dyn FnMut(f64) -> Result<Vec<f32>>>>,
    ) -> Result<()> {
        let n = &mut self.instances.nodes[*self
            .instances
            .ids
            .get(id)
            .context("unknown action target")?];
        n.action_pose = sample;
        n.sampled = None;
        Ok(())
    }
    pub fn add_scene_object<R: crate::assets::resource::Resource + Clone>(
        &mut self,
        node: NodeSpec,
        source: &mut R,
        spec: &standalone::StandaloneSpec,
        animation: Option<&standalone::StandaloneAnimation>,
    ) -> Result<()> {
        let ctx = self.renderer.context();
        let center_on_target_ring = matches!(
            spec,
            standalone::StandaloneSpec::Chara { .. } | standalone::StandaloneSpec::Chocobo { .. }
        );
        let (pieces, mounts, motion) =
            Self::prepare_object(source, spec, animation, 0, |data, opts, sk| {
                let mut mesh = ctx.create_model_with_skeleton(data, opts, sk);
                if center_on_target_ring {
                    // Match FFXIV's in-game target ring center (local x=0, z=0) so long
                    // tails or wings don't pull the camera orbit pivot behind the creature.
                    let (raw_center, raw_radius) = mesh.bounds_sphere();
                    mesh.set_bounds_sphere([0.0, raw_center[1], 0.0], raw_radius);
                }
                Piece::new(mesh, sk)
            })?;
        self.instances.add(
            node,
            Body::Models(pieces, motion),
            Self::forward_depth_mounts(mounts),
        )
    }
    pub fn add_scene_weapon<R: crate::assets::resource::Resource>(
        &mut self,
        node: NodeSpec,
        source: &mut R,
        main: u64,
        resident: bool,
        anim: Option<&standalone::StandaloneAnimation>,
    ) -> Result<()> {
        let data = prop::PropAssets::load(source, main)?;
        let sk = data.skeleton.as_ref();
        let mesh = self.renderer.context().create_model_with_skeleton(
            &data.model,
            data.options.with_component_preview_layout(false),
            sk,
        );
        let mut piece = Piece::new(mesh, sk);
        for p in data
            .model
            .loaded_paths
            .iter()
            .filter(|p| p.ends_with(".mdl"))
        {
            piece.points.extend(pose::mdl_points(&source.read(p)?)?);
        }
        let motion = anim
            .map(|a| {
                standalone::StandaloneMotion::load(
                    sk.context("weapon motion needs SKLB")?,
                    &source.read(&a.pap)?,
                    &a.record,
                    0,
                )
            })
            .transpose()?;
        self.instances.add(
            node,
            Body::Models(vec![piece], motion),
            if resident {
                data.mounts
            } else {
                Default::default()
            },
        )
    }
    pub fn add_scene_actor(
        &mut self,
        node: NodeSpec,
        data: actor::ActorAssets,
        sample: impl FnMut(f64) -> Result<Vec<f32>> + 'static,
    ) -> Result<()> {
        let pose = data.skeleton.scaled_rest_pose();
        let mut actor = actor::Actor::build(
            self.renderer.context(),
            data,
            &pose,
            0,
            None,
            crate::assets::IDENTITY_MAT4,
        )?;
        let mounts = std::mem::take(&mut actor.vfx_mounts);
        self.instances
            .add(node, Body::Actor(actor, Box::new(sample)), mounts)
    }
    pub fn entity_world(&self, id: &str, bone: Option<&str>) -> Result<Frame> {
        self.instances.frame(id, bone)
    }
    pub fn entity_playback(&self, id: &str) -> Option<standalone::StandalonePlayback<'_>> {
        match &self.instances.nodes[*self.instances.ids.get(id)?].body {
            Body::Models(_, Some(m)) => Some(m.playback()),
            _ => None,
        }
    }
    pub fn clear_entities(&mut self) {
        self.instances = Default::default();
        self.host_tick = 0;
        self.tick = 0;
        self.resident_origin = 0;
        self.remainder = 0.0;
        self.resident_visible = true;
    }
    /// Reparent a rigid instance without touching its meshes, motion or particle
    /// history. Detaching without an explicit transform preserves the world frame.
    pub fn set_entity_attachment(
        &mut self,
        id: &str,
        parent: Option<&str>,
        anchor: Option<&str>,
        local: Option<Frame>,
        rigid: bool,
    ) -> Result<()> {
        let graph = &mut self.instances;
        let child = *graph.ids.get(id).context("unknown child")?;
        let parent = parent
            .map(|p| graph.ids.get(p).copied().context("unknown parent"))
            .transpose()?;
        ensure!(
            parent.is_some() || anchor.is_none(),
            "root cannot have a parent bone"
        );
        let mut ancestor = parent;
        while let Some(i) = ancestor {
            ensure!(i != child, "attachment cycle at {id}");
            ancestor = graph.nodes[i].parent;
        }
        if let Some(p) = parent {
            graph.nodes[p].anchor(anchor)?;
        }
        let frame = local.map(|m| Mat4::from_cols_array(&m)).unwrap_or_else(|| {
            if parent.is_none() {
                graph.nodes[child].world
            } else {
                Mat4::IDENTITY
            }
        });
        ensure!(
            frame.is_finite()
                && frame.determinant().abs() > 1e-8
                && frame.row(3).abs_diff_eq(glam::Vec4::W, 1e-6),
            "invalid local transform"
        );
        let parent_id = parent.map(|p| graph.nodes[p].spec.id.clone());
        let n = &mut graph.nodes[child];
        n.spec.parent = parent_id;
        n.spec.anchor = anchor.map(str::to_owned);
        n.spec.rigid_anchor = rigid;
        n.local = frame;
        if parent.is_none() {
            n.spec.parent_clock = false;
        }
        // Only the moved subtree can now precede its parent. Preserve relative
        // order of both partitions, then rebuild index references in one pass.
        if parent.is_some_and(|p| p >= child) {
            let mut subtree = vec![false; graph.nodes.len()];
            subtree[child] = true;
            let mut moved = Vec::new();
            for i in child + 1..subtree.len() {
                subtree[i] = graph.nodes[i].parent.is_some_and(|p| subtree[p]);
            }
            let mut old = std::mem::take(&mut graph.nodes);
            for (i, n) in old.drain(..).enumerate() {
                if subtree[i] {
                    moved.push(n)
                } else {
                    graph.nodes.push(n)
                }
            }
            graph.nodes.extend(moved);
            graph.ids.clear();
            for (i, n) in graph.nodes.iter_mut().enumerate() {
                n.parent = n.spec.parent.as_ref().map(|p| graph.ids[p]);
                graph.ids.insert(n.spec.id.clone(), i);
            }
        } else {
            graph.nodes[child].parent = parent;
        }
        self.evaluate_entities()
    }
    pub fn evaluate_entities(&mut self) -> Result<()> {
        self.entities_with_host(|_, _| Ok(()))
    }
    pub(crate) fn entities_with_host(
        &mut self,
        mut host: impl FnMut(&mut Self, f64) -> Result<()>,
    ) -> Result<()> {
        let t = self.host_tick as f64 / 60. - self.instances.start + self.instances.offset;
        host(self, t)?;
        for i in 0..self.instances.nodes.len() {
            let n = &self.instances.nodes[i];
            let (world, time) = if let Some(p) = n.parent {
                let parent = &self.instances.nodes[p];
                (
                    parent.link_frame(n.spec.anchor.as_deref(), n.spec.rigid_anchor)? * n.local,
                    if n.spec.parent_clock { parent.clock } else { t },
                )
            } else {
                (n.local, t)
            };
            let age = n
                .action
                .as_ref()
                .map(|a| a.tick(self.host_tick) as f64 / 60.);
            let parent_age = n
                .parent
                .and_then(|p| self.instances.nodes[p].action.as_ref())
                .map(|a| a.tick(self.host_tick) as f64 / 60.);
            let visible = n.enabled
                && n.parent.is_none_or(|p| self.instances.nodes[p].visible)
                && n.spec
                    .window
                    .is_none_or(|[start, end]| parent_age.is_some_and(|a| a >= start && a < end));
            let n = &mut self.instances.nodes[i];
            n.visible = visible;
            let pose = match (n.action_pose.as_mut(), age) {
                (Some(sample), Some(t)) => Some(sample(t)?),
                _ => None,
            };
            let placed = match (&n.body, &pose) {
                (Body::Models(..), Some(m)) => {
                    let m: Frame = m
                        .as_slice()
                        .try_into()
                        .context("expected action placement matrix")?;
                    world * Mat4::from_cols_array(&m)
                }
                _ => world,
            };
            n.sample(self.renderer.context(), time, placed)?;
            if let (Body::Actor(a, ..), Some(locals)) = (&mut n.body, pose) {
                a.sample_entity(self.renderer.context(), &locals)?;
            }
        }
        let mut frames = vec![];
        for n in &self.instances.nodes {
            for e in &n.spec.endpoints {
                if let Some(owner) = &e.owner {
                    frames.push((
                        *self
                            .instances
                            .ids
                            .get(owner)
                            .context("unknown action endpoint owner")?,
                        e.target,
                        n.anchor(e.anchor.as_deref())?,
                        n.elements()?,
                    ));
                }
            }
        }
        for (i, target, m, els) in frames {
            if let Some(a) = &mut self.instances.nodes[i].action {
                a.player.set_scene_endpoint(target, m, els)?;
            }
        }
        Ok(())
    }
}
